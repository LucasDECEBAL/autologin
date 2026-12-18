//! Boucle de surveillance Rust.
//!
//! Orchestration de la detection HTTP, du planning et de l'etat. La signature
//! se fait par CDP Rust (navigateur de signature). Les decisions sont prises par
//! `checkmate_core::engine` pour rester testables sans horloge ni reseau.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use checkmate_browser::SignError;
use checkmate_browser::sign::{self as browser_sign, SignOptions};
use checkmate_core::absence::{self, CheckDecision};
use checkmate_core::config::Config;
use checkmate_core::engine::{self, AnswerDecision, SignalOptions, SignalPlan};
use checkmate_core::policy;
use checkmate_core::release_notes::PENDING_NOTE_KEY;
use checkmate_core::updates::Release;
use time::macros::format_description;
use time::{Date, PrimitiveDateTime};

use crate::cesar_http::CesarHttp;
use crate::config_io;
use crate::history_io::HistoryStore;
use crate::instance::{self, Acquisition};
use crate::logging::Logger;
use crate::migration;
use crate::notify::{self, Notice, NoticeUrgency};
use crate::release_notes_io;
use crate::releases_io;
use crate::runtime::{self, Blocked, PrimitiveMoment, SnapshotInput};
use crate::selectors_io;
use crate::state_io::{StateStore, now};
use crate::{http::Http, paths, veille};

/// Options de la commande `checkmate run`.
#[derive(Debug, Clone)]
pub struct Options {
    pub config_path: PathBuf,
    pub once: bool,
    pub dry_run: bool,
    pub auto_override: Option<bool>,
}

const SIGNATURE_TIMEOUT: Duration = Duration::from_mins(15);
/// Delai avant de retenter un controle du soir en echec.
const VEILLE_RETRY: Duration = Duration::from_mins(15);
/// Intervalle de verification de l'heure du soir pendant une attente.
const VEILLE_PROBE: Duration = Duration::from_secs(60);

/// Etat de la veille conserve par le watcher entre les tours.
///
/// La configuration `[veille]` et la date du dernier controle sont relues
/// lorsque leurs fichiers changent : un reglage enregistre depuis l'ecran ou
/// un controle lance par le CLI est pris en compte sans redemarrage.
struct VeilleState {
    config: Config,
    config_path: PathBuf,
    config_stamp: Option<SystemTime>,
    history_path: PathBuf,
    history_stamp: Option<SystemTime>,
    last_check: Option<Date>,
}

impl VeilleState {
    fn new(config: &Config, config_path: &Path) -> Self {
        let mut state = Self {
            config: config.clone(),
            config_path: config_path.to_path_buf(),
            config_stamp: file_stamp(config_path),
            history_path: config.watcher.history_file.clone(),
            history_stamp: None,
            last_check: None,
        };
        state.refresh_history();
        state
    }

    fn refresh(&mut self) {
        self.refresh_config();
        if self.history_path != self.config.watcher.history_file {
            self.history_path
                .clone_from(&self.config.watcher.history_file);
            self.history_stamp = None;
        }
        self.refresh_history();
    }

    fn refresh_config(&mut self) {
        let stamp = file_stamp(&self.config_path);
        if stamp == self.config_stamp {
            return;
        }
        if let Ok(fresh) = config_io::load_with(&self.config_path, false) {
            self.config = fresh;
        }
        self.config_stamp = stamp;
    }

    fn refresh_history(&mut self) {
        let stamp = file_stamp(&self.history_path);
        if stamp == self.history_stamp {
            return;
        }
        self.last_check = HistoryStore::open(&self.history_path).last_check_date();
        self.history_stamp = stamp;
    }

    fn mark_checked(&mut self, date: Date) {
        self.last_check = Some(date);
        self.history_stamp = file_stamp(&self.history_path);
    }
}

fn file_stamp(path: &Path) -> Option<SystemTime> {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
}

/// Point d'entree de la boucle. Rend le code de sortie du processus.
#[allow(clippy::too_many_lines)]
pub fn run(options: &Options, logger: &Logger) -> i32 {
    let config = match config_io::load_with(&options.config_path, !options.dry_run) {
        Ok(config) => config,
        Err(error) => {
            logger.error("watcher", &error.0);
            return 2;
        }
    };
    let config = selectors_io::with_remote_selectors(config);
    match migration::migrate(&options.config_path, &config.watcher.state_file) {
        Ok(report) if report.migrated => {
            logger.info("watcher", "fichiers 0.7.x sauvegardes puis marques migres");
        }
        Err(error) => logger.warn("watcher", &error),
        Ok(_) => {}
    }
    let auto = options.auto_override.unwrap_or(config.watcher.auto_sign);
    let mut state = StateStore::open(&config.watcher.state_file, config.watcher.dedupe_ttl);
    if !options.dry_run
        && let Some(note) =
            release_notes_io::prepare_celebration(state.state_mut(), checkmate_core::VERSION)
        && let Ok(text) = serde_json::to_string(&note)
    {
        let _ = state.set_meta(PENDING_NOTE_KEY, text);
    }
    if state.meta("stop_requested") == Some("1") {
        // Marqueur laisse par une instance precedente : le nouveau processus
        // demarre parce qu'on veut qu'il tourne.
        let _ = state.remove_meta("stop_requested");
        logger.info("watcher", "marqueur d'arret perime ignore");
    }
    let _ = state.increment("stats.starts", 1);
    logger.info(
        "watcher",
        &format!("CheckMate {} demarre", checkmate_core::VERSION),
    );

    let (stop, sigint) = install_stop_flag();
    let snapshot = Arc::new(Mutex::new(serde_json::Value::Null));
    #[allow(clippy::cast_possible_truncation)]
    let started_at = now() as i64;
    let _ = state.set_meta("started_at", started_at.to_string());
    let _ = state.save();
    // Publie avant de lancer l'icone : sinon elle interroge `/api/status` pendant
    // la recuperation des releases et recoit `null`.
    if !options.once {
        publish(
            &snapshot,
            &config,
            &state,
            &options.config_path,
            started_at,
            None,
        );
    }
    let instance = if options.once {
        None
    } else {
        Some(instance::acquire_watcher())
    };
    if matches!(instance, Some(Acquisition::Existing)) {
        logger.info("watcher", "une instance surveille déjà, tableau de bord");
        let _ = instance::request_focus();
        return 0;
    }
    let mut tray = if options.once {
        None
    } else {
        spawn_tray(logger, &options.config_path)
    };

    if let Some(required) = required_release(&config) {
        logger.error(
            "watcher",
            &format!("mise a jour obligatoire : {}", required.tag),
        );
        if options.once {
            return 3;
        }
        let _ = state.set_meta("required_blocked_tag", required.tag.clone());
        let _ = state.set_meta(
            "required_blocked_reason",
            required
                .required_reason
                .clone()
                .unwrap_or_else(|| "securite".to_owned()),
        );
        let _ = state.set_meta("required_blocked_url", required.url.clone());
        let _ = state.save();
        let blocked = Blocked {
            tag: required.tag.clone(),
            reason: required
                .required_reason
                .clone()
                .unwrap_or_else(|| "securite".to_owned()),
            url: required.url.clone(),
            migration: None,
        };
        publish(
            &snapshot,
            &config,
            &state,
            &options.config_path,
            started_at,
            Some(&blocked),
        );
        notify(
            &config,
            "Mise a jour obligatoire",
            &format!(
                "CheckMate {} ou plus est requis : {}\n{}",
                required.version_text(),
                required.required_reason.as_deref().unwrap_or("securite"),
                required.url
            ),
            NoticeUrgency::Critical,
        );
        while !stop.load(Ordering::Relaxed) {
            publish(
                &snapshot,
                &config,
                &state,
                &options.config_path,
                started_at,
                Some(&blocked),
            );
            sleep_seconds(engine::BLOCKED_POLL_SECONDS, &stop);
        }
        return stop_exit_code(sigint.load(Ordering::Relaxed));
    }

    let mut veille_attempt: Option<Instant> = None;
    let mut veille_state = VeilleState::new(&config, &options.config_path);
    if let Some(pause) = pause(&config, &state) {
        logger.info(
            "watcher",
            &format!(
                "{}, reprise vers {}",
                pause.reason.label(),
                format_moment(pause.resume)
            ),
        );
        if options.once {
            return 0;
        }
        // Sans cet instantane, `/api/status` repond `null` pendant toute
        // l'attente : l'icone et le tableau de bord n'ont rien a afficher.
        publish(
            &snapshot,
            &config,
            &state,
            &options.config_path,
            started_at,
            None,
        );
        wait_for_new_window(
            &config,
            pause.window_key.as_deref(),
            &stop,
            tray.as_mut(),
            logger,
            veille_attempt,
            &mut veille_state,
        );
        if stop.load(Ordering::Relaxed) {
            return stop_exit_code(sigint.load(Ordering::Relaxed));
        }
    }

    let mut session: Option<CesarHttp> = None;
    let mut consecutive_errors: u32 = 0;
    let mut cooldowns: BTreeMap<String, f64> = BTreeMap::new();
    let mut heartbeat_at = Instant::now() + Duration::from_secs_f64(engine::HEARTBEAT_SECONDS);

    loop {
        if stop.load(Ordering::Relaxed) {
            logger.info("watcher", "arret demande");
            return stop_exit_code(sigint.load(Ordering::Relaxed));
        }
        // Une commande externe (`mark-signed`, `state`) ecrit un autre
        // StateStore : sans relecture, la boucle garde son instantane et ne
        // voit jamais le creneau marque.
        let _ = state.reload();
        if state.meta("stop_requested") == Some("1") {
            logger.info("watcher", "arrêt demandé par l'interface");
            // Sans effacement, un service relancé automatiquement s'arreterait
            // aussitot, en boucle.
            let _ = state.remove_meta("stop_requested");
            stop.store(true, Ordering::Release);
        }
        if let Some(guard) = tray.as_mut() {
            guard.ensure_alive(logger);
        }
        publish(
            &snapshot,
            &config,
            &state,
            &options.config_path,
            started_at,
            None,
        );
        if !options.once {
            try_veille(
                &mut veille_state,
                options.dry_run,
                &mut veille_attempt,
                logger,
            );
        }
        if let Some(pause) = pause(&config, &state) {
            logger.info(
                "watcher",
                &format!(
                    "{}, pause jusqu'a {}",
                    pause.reason.label(),
                    format_moment(pause.resume)
                ),
            );
            session = None;
            wait_for_new_window(
                &config,
                pause.window_key.as_deref(),
                &stop,
                tray.as_mut(),
                logger,
                veille_attempt,
                &mut veille_state,
            );
            continue;
        }
        if session.is_none() {
            match CesarHttp::open(&config) {
                Ok(opened) => session = Some(opened),
                Err(error) => {
                    consecutive_errors += 1;
                    fail(&mut state, logger, &config, &error.0);
                    if options.once {
                        return 1;
                    }
                    if engine::should_restart(consecutive_errors) {
                        consecutive_errors = 0;
                    }
                    let attente = if error.0.contains(checkmate_core::login::REFUSED_LOGIN) {
                        engine::CREDENTIALS_BACKOFF_SECONDS
                    } else {
                        poll_seconds(&config)
                    };
                    sleep_seconds(attente, &stop);
                    continue;
                }
            }
        }
        let outcome = session.as_mut().map(|active| active.check(local_date()));
        match outcome {
            Some(Ok(signal)) => {
                consecutive_errors = 0;
                record_success(&mut state, logger);
                let Some(signal) = signal else {
                    if Instant::now() >= heartbeat_at {
                        logger.info("watcher", "surveillance active, aucun emargement");
                        heartbeat_at =
                            Instant::now() + Duration::from_secs_f64(engine::HEARTBEAT_SECONDS);
                    }
                    continue;
                };
                let logic = SignalOptions {
                    dry_run: options.dry_run,
                    auto,
                    notifications_enabled: config.notifications.enabled,
                };
                let plan = engine::plan_signal(
                    state.seen(&signal.key),
                    cooldowns.get(&signal.key).copied(),
                    now(),
                    logic,
                );
                match plan {
                    SignalPlan::AlreadySeen => {
                        logger.debug("watcher", &format!("deja traite : {}", signal.key));
                    }
                    SignalPlan::Cooldown => {
                        logger.debug("watcher", "nouvelle demande en attente");
                    }
                    SignalPlan::DryRun => {
                        logger.info(
                            "watcher",
                            &format!("[dry-run] emargement : {}", signal.label),
                        );
                    }
                    SignalPlan::NoAnswer => {
                        cooldowns.insert(
                            signal.key.clone(),
                            engine::cooldown_until(now(), config.watcher.prompt_retry),
                        );
                        notify(
                            &config,
                            "Émargement en attente",
                            "Pas de réponse. Une nouvelle demande sera faite plus tard.",
                            NoticeUrgency::Normal,
                        );
                    }
                    SignalPlan::AutoSign | SignalPlan::Prompt => {
                        let _ = state.increment("stats.detections", 1);
                        let _ = state.set_meta("last_detection_at", now_iso());
                        // Le créneau est figé avant l'attente : une réponse tardive
                        // ne doit pas marquer le créneau suivant comme signé.
                        let window_key = config.schedule.window_key(local_now());
                        let decision = resolve_decision(&config, &signal.label, plan);
                        let cookie = session.as_ref().and_then(CesarHttp::session_cookie);
                        handle_decision(
                            &config,
                            &options.config_path,
                            &mut state,
                            &mut cooldowns,
                            &signal.key,
                            window_key.as_deref(),
                            plan,
                            decision,
                            cookie,
                            logger,
                        );
                    }
                }
            }
            Some(Err(error)) => {
                consecutive_errors += 1;
                fail(&mut state, logger, &config, &error.0);
                // La signature se fait par CDP Rust ; on garde la session HTTP et
                // on reessaie apres erreur.
                session = None;
                if engine::should_restart(consecutive_errors) {
                    logger.warn("watcher", "redémarrage de la session après 3 erreurs");
                    consecutive_errors = 0;
                }
            }
            None => {}
        }
        if options.once {
            return 0;
        }
        sleep_seconds(poll_seconds(&config), &stop);
    }
}

fn resolve_decision(config: &Config, label: &str, plan: SignalPlan) -> AnswerDecision {
    if plan == SignalPlan::AutoSign {
        let delay = config.watcher.auto_sign_delay.max(0);
        if delay > 0 {
            std::thread::sleep(Duration::from_secs(delay.unsigned_abs()));
        }
        return AnswerDecision::Sign;
    }
    let timeout = config.watcher.confirm_timeout.max(1);
    match notify::ask(&config.notifications.app_name, label, timeout) {
        notify::PromptOutcome::Answered(notify::PromptAnswer::Present) => AnswerDecision::Sign,
        notify::PromptOutcome::Answered(notify::PromptAnswer::Absent) => AnswerDecision::Absent,
        notify::PromptOutcome::Answered(notify::PromptAnswer::ManualSigned) => {
            AnswerDecision::ManualSigned
        }
        notify::PromptOutcome::NoAnswer => {
            notify(
                config,
                "Émargement raté",
                "Aucune réponse avant la fin du délai. Rien n'a été signé.",
                NoticeUrgency::Critical,
            );
            notify::play_sound();
            AnswerDecision::NoAnswer
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_decision(
    config: &Config,
    config_path: &std::path::Path,
    state: &mut StateStore,
    cooldowns: &mut BTreeMap<String, f64>,
    key: &str,
    window_key: Option<&str>,
    plan: SignalPlan,
    decision: AnswerDecision,
    cookie: Option<String>,
    logger: &Logger,
) {
    match decision {
        AnswerDecision::Sign => {
            if plan == SignalPlan::AutoSign {
                logger.info("watcher", "signature automatique");
            }
            sign(
                config,
                config_path,
                state,
                cooldowns,
                key,
                window_key,
                cookie,
                logger,
            );
        }
        AnswerDecision::Absent => {
            if let Some(window) = window_key {
                let _ = state.mark_window(window, "absent");
            }
            let _ = state.mark(key);
            let _ = state.set_meta("last_absent_at", now_iso());
            logger.info("watcher", "créneau marqué absent, reprise au suivant");
            notify(
                config,
                "Emargement ignore",
                "Tu as indique être absent. Aucune signature envoyee.",
                NoticeUrgency::Normal,
            );
        }
        AnswerDecision::ManualSigned => {
            let stamp = now_iso();
            if let Err(error) = state.mark_manual_signed(window_key, &stamp) {
                logger.warn(
                    "watcher",
                    &format!("signature manuelle non enregistrée : {error}"),
                );
            }
            match state.mark(key) {
                Ok(()) => {
                    logger.info("watcher", "créneau marqué signé à la main");
                    notify(
                        config,
                        "Signature manuelle",
                        "Le créneau est marqué signé à la main. Aucune signature automatique n'a été envoyée.",
                        NoticeUrgency::Normal,
                    );
                }
                Err(error) => {
                    logger.error(
                        "watcher",
                        &format!("signature manuelle non enregistrée : {error}"),
                    );
                    notify(
                        config,
                        "Signature manuelle non enregistrée",
                        "L'état n'a pas pu être enregistré. Vérifie le créneau avant la prochaine ouverture.",
                        NoticeUrgency::Critical,
                    );
                }
            }
        }
        AnswerDecision::NoAnswer => {
            cooldowns.insert(
                key.to_owned(),
                engine::cooldown_until(now(), config.watcher.prompt_retry),
            );
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn sign(
    config: &Config,
    config_path: &std::path::Path,
    state: &mut StateStore,
    cooldowns: &mut BTreeMap<String, f64>,
    key: &str,
    window_key: Option<&str>,
    cookie: Option<String>,
    logger: &Logger,
) {
    // La fenetre d'animation est un processus separe : elle apparait meme
    // quand le tableau de bord est ferme, et se referme d'elle-meme.
    spawn_signature_window(config_path);
    // L'interface lit cet etat pendant que le navigateur signe, pour afficher
    // la fenetre d'attente ; il est efface quel que soit le resultat.
    let _ = state.set_meta("signing_started_at", now_iso());
    let outcome = sign_with_browser(config, cookie);
    let _ = state.remove_meta("signing_started_at");
    match outcome {
        Ok(outcome) if outcome.signed() => {
            let _ = state.mark(key);
            let _ = state.increment("stats.signed", 1);
            let _ = state.set_meta("last_signed_at", now_iso());
            if let Some(window) = window_key {
                let _ = state.mark_window(window, "signed");
            }
            logger.info("watcher", "presence signee");
            let body = outcome.confirmation.as_deref().map_or_else(
                || "Émargement enregistré sur CESAR.".to_owned(),
                |text| format!("Emargement signe : {text}"),
            );
            notify(config, "Presence pointee", &body, NoticeUrgency::Normal);
        }
        Ok(outcome) if outcome.no_signal() => {
            logger.warn("watcher", "émargement absent à l'ouverture du navigateur");
            cooldowns.insert(
                key.to_owned(),
                engine::cooldown_until(now(), config.watcher.prompt_retry),
            );
        }
        Ok(outcome) => {
            let message = outcome
                .message
                .unwrap_or_else(|| "signature impossible".to_owned());
            let _ = state.increment("stats.errors", 1);
            record_error(state, &message);
            logger.error("watcher", &format!("échec de la signature : {message}"));
            cooldowns.insert(
                key.to_owned(),
                engine::cooldown_until(now(), config.watcher.prompt_retry),
            );
            notify(
                config,
                "Échec du pointage",
                &message,
                NoticeUrgency::Critical,
            );
        }
        Err(error) => {
            let _ = state.increment("stats.errors", 1);
            record_error(state, &error.message);
            logger.error("watcher", &format!("échec de la signature : {error}"));
            cooldowns.insert(
                key.to_owned(),
                engine::cooldown_until(now(), config.watcher.prompt_retry),
            );
        }
    }
}

/// Etat du moteur de signature pour `checkmate self-test`.
pub fn signature_engine_status(config: &Config) -> Result<String, String> {
    if let Some(configured) = &config.watcher.executable_path {
        let path = std::path::Path::new(configured);
        if path.is_file() {
            return Ok(format!("Chromium impose : {}", path.display()));
        }
        return Err(format!("executable_path introuvable : {}", path.display()));
    }
    match checkmate_browser::download::installed(&paths::default_chromium_dir()) {
        Ok(Some(path)) => Ok(format!("Chromium pret : {}", path.display())),
        Ok(None) => {
            let release = checkmate_browser::download::pinned().map_err(|error| error.0)?;
            Ok(format!(
                "Chromium {} téléchargé au premier lancement",
                release.version
            ))
        }
        Err(error) => Err(error.0),
    }
}

fn sign_with_browser(
    config: &Config,
    cookie: Option<String>,
) -> Result<browser_sign::Outcome, SignError> {
    let options = SignOptions {
        config: config.clone(),
        chromium_root: paths::default_chromium_dir(),
        diagnostics_dir: paths::default_diagnostics_dir(),
        session_cookie: cookie,
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|error| SignError::new(format!("moteur asynchrone indisponible : {error}")))?;
    runtime.block_on(async {
        tokio::time::timeout(SIGNATURE_TIMEOUT, browser_sign::sign(&options))
            .await
            .map_err(|_| SignError::new("signature expiree apres 15 minutes"))?
    })
}

#[allow(clippy::cast_precision_loss)]
fn poll_seconds(config: &Config) -> f64 {
    config.watcher.poll_interval.max(1) as f64
}

fn publish(
    snapshot: &Mutex<serde_json::Value>,
    config: &Config,
    state: &StateStore,
    config_path: &std::path::Path,
    started_at: i64,
    blocked: Option<&Blocked>,
) {
    let value = runtime::snapshot(&SnapshotInput {
        config,
        state,
        config_path,
        started_at,
        now: PrimitiveMoment::now(),
        blocked,
    });
    if let Ok(mut slot) = snapshot.lock() {
        *slot = value;
    }
}

fn required_release(config: &Config) -> Option<Release> {
    if !config.updates.enabled {
        return None;
    }
    let client = Http::default_client();
    let releases = releases_io::releases(&client, &paths::default_releases_cache_file()).ok()?;
    policy::update_policy(checkmate_core::VERSION, &config.updates.channel, &releases).required
}

fn pause(config: &Config, state: &StateStore) -> Option<engine::Pause> {
    engine::pause_reason(
        &config.schedule,
        local_now(),
        |key| state.window_done(key),
        |key| state.window_reason(key).map(str::to_owned),
    )
}

fn wait_for_new_window(
    config: &Config,
    current_key: Option<&str>,
    stop: &AtomicBool,
    tray: Option<&mut TrayGuard>,
    logger: &Logger,
    veille_attempt: Option<Instant>,
    veille: &mut VeilleState,
) {
    let mut tray = tray;
    let mut last_veille_probe: Option<Instant> = None;
    loop {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let now = local_now();
        let schedule = &config.schedule;
        let changed = match current_key {
            None => schedule.active_window(now).is_some(),
            Some(key) => schedule.window_key(now).as_deref() != Some(key),
        };
        let probe = last_veille_probe.is_none_or(|at| at.elapsed() >= VEILLE_PROBE);
        if changed || (probe && veille_due(veille, veille_attempt)) {
            return;
        }
        if probe {
            last_veille_probe = Some(Instant::now());
        }
        let remaining = engine::seconds_until_next(schedule, now);
        sleep_seconds(engine::wait_chunk(remaining), stop);
        if let Some(guard) = tray.as_deref_mut() {
            guard.ensure_alive(logger);
        }
    }
}

fn veille_decision(config: &Config, last_check: Option<Date>) -> CheckDecision {
    let Ok(time) = checkmate_core::schedule::parse_time(&config.veille.time) else {
        return CheckDecision::Disabled;
    };
    absence::check_decision(config.veille.enabled, time, local_now(), last_check)
}

fn veille_due(veille: &mut VeilleState, attempt: Option<Instant>) -> bool {
    if attempt.is_some_and(|at| at.elapsed() < VEILLE_RETRY) {
        return false;
    }
    veille.refresh();
    matches!(
        veille_decision(&veille.config, veille.last_check),
        CheckDecision::Check { .. }
    )
}

fn try_veille(
    veille: &mut VeilleState,
    dry_run: bool,
    attempt: &mut Option<Instant>,
    logger: &Logger,
) {
    if attempt.is_some_and(|at| at.elapsed() < VEILLE_RETRY) {
        return;
    }
    veille.refresh();
    let CheckDecision::Check { date } = veille_decision(&veille.config, veille.last_check) else {
        return;
    };
    logger.info(
        "veille",
        &format!("controle du {} en cours", absence::date_key(date)),
    );
    match veille::check(&veille.config, &veille.config_path, date, dry_run) {
        Ok(outcome) => {
            *attempt = None;
            veille.mark_checked(local_date());
            if outcome.detection.unusual() {
                logger.info(
                    "veille",
                    &format!(
                        "{} ({} cours lus)",
                        outcome.detection.summary(),
                        outcome.lessons.len()
                    ),
                );
            } else {
                logger.info("veille", "journee normale");
            }
        }
        Err(error) => {
            *attempt = Some(Instant::now());
            logger.warn("veille", &format!("controle impossible : {error}"));
        }
    }
}

fn fail(state: &mut StateStore, logger: &Logger, config: &Config, message: &str) {
    let _ = state.increment("stats.errors", 1);
    record_error(state, message);
    logger.error("watcher", message);
    notify(config, "Surveillance CESAR", message, NoticeUrgency::Normal);
}

fn record_error(state: &mut StateStore, message: &str) {
    let kind = if message.contains(checkmate_core::login::REFUSED_LOGIN) {
        "credentials"
    } else {
        "watcher"
    };
    let _ = state.set_meta("last_error_at", now_iso());
    let _ = state.set_meta("last_error_kind", kind);
    let _ = state.set_meta("last_error_message", message);
}

fn record_success(state: &mut StateStore, logger: &Logger) {
    let Some(error_at) = state.meta("last_error_at").map(str::to_owned) else {
        return;
    };
    let ok_at = state.meta("last_ok_at").map(str::to_owned);
    if ok_at.is_some_and(|value| value >= error_at) {
        return;
    }
    let _ = state.set_meta("last_ok_at", now_iso());
    logger.info("watcher", "erreur precedente resolue");
}

fn notify(config: &Config, title: &str, body: &str, urgency: NoticeUrgency) {
    if !config.notifications.enabled {
        return;
    }
    let notice = Notice::new(title, body).with_urgency(urgency);
    let _ = notify::send(&notice);
}

fn sleep_seconds(seconds: f64, stop: &AtomicBool) {
    let deadline = Instant::now() + Duration::from_secs_f64(seconds.max(0.0));
    while Instant::now() < deadline {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        // Un reveil par seconde suffit pour l'arret, et divise par cinq les
        // reveils inutiles d'un cycle de dix secondes.
        std::thread::sleep(remaining.min(Duration::from_secs(1)));
    }
}

struct TrayGuard {
    child: Option<std::process::Child>,
    config_path: PathBuf,
}

impl TrayGuard {
    /// Relance l'icone si elle s'est arretee.
    ///
    /// `try_wait` moissonne le processus termine, ce qui evite le zombie et
    /// permet de detecter une icone morte sans bloquer la boucle.
    fn ensure_alive(&mut self, logger: &Logger) {
        if self.running() {
            return;
        }
        self.child = spawn_child(&self.config_path);
        if self.child.is_some() {
            logger.info("watcher", "icone de notification relancee");
        } else {
            logger.warn("watcher", "icone de notification indisponible");
        }
    }

    fn running(&mut self) -> bool {
        matches!(
            self.child.as_mut().map(std::process::Child::try_wait),
            Some(Ok(None))
        )
    }
}

impl Drop for TrayGuard {
    fn drop(&mut self) {
        let Some(child) = self.child.as_mut() else {
            return;
        };
        let _ = child.kill();
        let _ = child.wait();
    }
}

fn spawn_tray(logger: &Logger, config_path: &std::path::Path) -> Option<TrayGuard> {
    let guard = spawn_child(config_path).map(|child| TrayGuard {
        child: Some(child),
        config_path: config_path.to_path_buf(),
    });
    if guard.is_none() {
        logger.warn("watcher", "icone de notification indisponible");
    }
    guard
}

/// Lance la fenetre d'animation de signature, sans attendre son code de sortie.
fn spawn_signature_window(config_path: &std::path::Path) {
    if crate::headless_by_environment() {
        return;
    }
    let Some(binary) = ui_binary() else {
        return;
    };
    let mut command = std::process::Command::new(binary);
    configure_child(&mut command);
    // Le service peut avoir perdu DISPLAY ; systemd le fournit encore.
    for (key, value) in crate::graphical_environment() {
        command.env(key, value);
    }
    command.arg("--signature").arg("--config").arg(config_path);
    // La fenetre se ferme seule : un thread la moissonne pour ne pas laisser
    // de zombie jusqu'a l'arret du moteur.
    if let Ok(mut child) = command.spawn() {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
}

/// Reglages communs aux processus d'interface lances par le moteur.
fn configure_child(command: &mut std::process::Command) {
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        // Les avertissements de l'interface doivent finir dans le journal du
        // service, sinon une fenetre morte reste invisible a l'utilisateur.
        .stderr(std::process::Stdio::inherit());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW : pas de console visible, mais les handles
        // standard restent heritables pour journaliser les erreurs.
        command.creation_flags(0x0800_0000);
    }
}

fn spawn_child(config_path: &std::path::Path) -> Option<std::process::Child> {
    let binary = ui_binary()?;
    let mut command = std::process::Command::new(binary);
    configure_child(&mut command);
    command.arg("--tray").arg("--config").arg(config_path);
    command.spawn().ok()
}

fn ui_binary() -> Option<PathBuf> {
    if let Ok(value) = std::env::var("CHECKMATE_UI_BINARY") {
        let path = PathBuf::from(value);
        if path.is_file() {
            return Some(path);
        }
    }
    let name = if cfg!(windows) {
        "checkmate-ui.exe"
    } else {
        "checkmate-ui"
    };
    let mut candidates = Vec::new();
    if let Ok(executable) = std::env::current_exe()
        && let Some(directory) = executable.parent()
    {
        candidates.push(directory.join(name));
        candidates.push(directory.join("_internal").join(name));
    }
    if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&path).map(|entry| entry.join(name)));
    }
    candidates.into_iter().find(|candidate| candidate.is_file())
}

/// Code de sortie apres un arret demande par signal.
///
/// Parite avec Python : SIGINT (Ctrl+C) rend 130, SIGTERM (arret propre,
/// notamment systemd) rend 0.
pub fn stop_exit_code(sigint_received: bool) -> i32 {
    if sigint_received { 130 } else { 0 }
}

/// Installe les gestionnaires de signaux d'arret.
///
/// Renvoie le drapeau d'arret combine et un drapeau indiquant qu'un SIGINT
/// (Ctrl+C) a ete recu, pour distinguer le code de sortie 130 (parite
/// Python) d'un arret propre sur SIGTERM (code 0).
fn install_stop_flag() -> (Arc<AtomicBool>, Arc<AtomicBool>) {
    let stop = Arc::new(AtomicBool::new(false));
    let sigint = Arc::new(AtomicBool::new(false));
    let _ = signal_hook::flag::register(signal_hook::consts::SIGINT, Arc::clone(&sigint));
    let _ = signal_hook::flag::register(signal_hook::consts::SIGINT, Arc::clone(&stop));
    let _ = signal_hook::flag::register(signal_hook::consts::SIGTERM, Arc::clone(&stop));
    (stop, sigint)
}

fn local_now() -> PrimitiveDateTime {
    let moment =
        time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
    PrimitiveDateTime::new(moment.date(), moment.time())
}

fn local_date() -> time::Date {
    local_now().date()
}

fn now_iso() -> String {
    let pattern = format_description!("[year]-[month]-[day]T[hour]:[minute]:[second]");
    local_now().format(&pattern).unwrap_or_default()
}

fn format_moment(moment: PrimitiveDateTime) -> String {
    let pattern = format_description!("[day]/[month] [hour]:[minute]");
    moment.format(&pattern).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use checkmate_core::config::{DefaultPaths, default_config};
    use time::macros::date;

    fn directory(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("checkmate-watcher-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("dossier");
        path
    }

    #[test]
    fn l_etat_de_veille_suit_les_fichiers() {
        let dir = directory("veille-state");
        let config_path = dir.join("config.toml");
        let history_path = dir.join("history.json");
        let mut paths = DefaultPaths::placeholder();
        paths.history_file = history_path.clone();
        let mut startup = default_config(&paths, checkmate_core::VERSION);
        startup.cesar.base_url = "https://cesar.example.fr/".to_owned();
        startup.cesar.username = "eleve".to_owned();
        startup.watcher.history_file = history_path.clone();
        config_io::save(&config_path, &startup, Some("secret"), None).expect("config");
        let mut state = VeilleState::new(&startup, &config_path);
        assert_eq!(state.config.veille.time, "19:00");

        std::thread::sleep(Duration::from_millis(20));
        let mut veille = startup.veille.clone();
        veille.time = "20:00".to_owned();
        config_io::save_veille(&config_path, &veille).expect("reglages");
        state.refresh();
        assert_eq!(state.config.veille.time, "20:00");

        let mut store = HistoryStore::open(&history_path);
        store
            .set_last_check(date!(2026 - 12 - 18), "2026-12-18T19:00:00")
            .expect("controle");
        state.refresh();
        assert_eq!(state.last_check, Some(date!(2026 - 12 - 18)));

        std::thread::sleep(Duration::from_millis(20));
        let mut other = HistoryStore::open(&history_path);
        other
            .set_last_check(date!(2026 - 12 - 19), "2026-12-19T19:00:00")
            .expect("controle externe");
        state.refresh();
        assert_eq!(state.last_check, Some(date!(2026 - 12 - 19)));
        let _ = fs::remove_dir_all(&dir);
    }
}
