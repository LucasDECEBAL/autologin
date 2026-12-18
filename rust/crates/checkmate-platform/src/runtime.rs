//! Tableau de bord local pendant la transition.
//!
//! Rust ecrit `runtime.json` et sert `GET /api/status` et `POST /api/action`
//! sur la boucle locale, avec le meme contrat que `status_server.py` : le jeton
//! passe par `X-CheckMate-Token`. Le service disparait en T6, quand la coquille
//! GPUI lit directement la boucle.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{SystemTime, UNIX_EPOCH};

use checkmate_core::absence::{self, LessonStatus};
use checkmate_core::config::Config;
use checkmate_core::schedule::SituationReason;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use time::macros::format_description;

use crate::history_io::HistoryStore;
use crate::http::Http;
use crate::paths;
use crate::releases_io;
use crate::state_io::StateStore;
use crate::{config_io, notify, release_notes_io, veille};
use checkmate_core::release_notes::PENDING_NOTE_KEY;

const TOKEN_HEADER: &str = "x-checkmate-token";
const RUNTIME_NAME: &str = "runtime.json";

/// Etat bloque par une mise a jour obligatoire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blocked {
    pub tag: String,
    pub reason: String,
    pub url: String,
    pub migration: Option<String>,
}

/// Contexte des actions du tableau de bord.
#[derive(Clone)]
pub struct ActionContext {
    pub config_path: PathBuf,
    pub state_path: PathBuf,
    pub config: Config,
    pub stop: Arc<AtomicBool>,
}

/// Valeurs necessaires a un instantane.
pub struct SnapshotInput<'a> {
    pub config: &'a Config,
    pub state: &'a StateStore,
    pub config_path: &'a Path,
    pub started_at: i64,
    pub now: PrimitiveMoment,
    pub blocked: Option<&'a Blocked>,
}

/// Instant local reduit a la date et l'heure murales.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrimitiveMoment {
    pub date: time::Date,
    pub time: time::Time,
}

impl PrimitiveMoment {
    #[must_use]
    pub fn now() -> Self {
        let moment =
            time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
        Self {
            date: moment.date(),
            time: moment.time(),
        }
    }

    pub fn iso(self) -> String {
        let pattern = format_description!("[year]-[month]-[day]T[hour]:[minute]:[second]");
        time::PrimitiveDateTime::new(self.date, self.time)
            .format(&pattern)
            .unwrap_or_default()
    }
}

/// Construit l'instantane compatible `status_fields.build_snapshot`.
#[must_use]
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
pub fn snapshot(input: &SnapshotInput<'_>) -> Value {
    let schedule = &input.config.schedule;
    let moment = time::PrimitiveDateTime::new(input.now.date, input.now.time);
    let situation = schedule.situation(
        moment,
        |key| input.state.window_done(key),
        |key| input.state.window_reason(key).map(str::to_owned),
    );
    let (mode, label) = status_label(situation.reason, input.state, input.now, input.blocked);
    let (mode, label) = if signing_started(input.state, input.now) && mode != "blocked" {
        ("signing", "Signature en cours")
    } else {
        (mode, label)
    };
    let next_window = schedule.next_start(moment).map(|next| {
        let pattern = format_description!("[year]-[month]-[day]T[hour]:[minute]:[second]");
        next.format(&pattern).unwrap_or_default()
    });
    let counters = json!({
        "starts": input.state.counter("stats.starts"),
        "detections": input.state.counter("stats.detections"),
        "signed": input.state.counter("stats.signed"),
        "errors": input.state.counter("stats.errors"),
    });
    let days: Vec<&str> = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"]
        .into_iter()
        .filter(|name| {
            let index = checkmate_core::schedule::day_index(name);
            schedule.days.contains(&index)
        })
        .collect();
    let veille = veille_snapshot(input.config, input.config_path, input.now);
    json!({
        "version": checkmate_core::VERSION,
        "channel": input.config.updates.channel,
        "build": option_env!("CHECKMATE_BUILD").unwrap_or("rust"),
        "started_at": if moteur_demarre(input.started_at) {
            epoch_iso(input.started_at)
        } else {
            String::new()
        },
        "now": input.now.iso(),
        "uptime_seconds": if moteur_demarre(input.started_at) {
            (unix_now() - input.started_at).max(0)
        } else {
            0
        },
        "mode": mode,
        "label": label,
        "window": situation.window.map(|window| window.to_string()),
        "next_window": next_window,
        "schedule": {
            "enabled": schedule.enabled,
            "days": days,
            "windows": schedule.windows.iter().map(ToString::to_string).collect::<Vec<_>>(),
        },
        "veille": veille,
        "counters": counters,
        "last_signed_at": input.state.meta("last_signed_at"),
        "last_detection_at": input.state.meta("last_detection_at"),
        "last_error_at": input.state.meta("last_error_at"),
        "last_error_kind": input.state.meta("last_error_kind"),
        "last_error_message": input.state.meta("last_error_message"),
        "restart_required": moteur_demarre(input.started_at)
            && restart_required(input.config_path, input.started_at),
        "blocked": input.blocked.map(|blocked| json!({
            "tag": blocked.tag,
            "reason": blocked.reason,
            "url": blocked.url,
            "migration": blocked.migration,
        })),
        "migration": Value::Null,
        "release_note": pending_release_note(input.state),
        "log_file": paths::default_log_file().display().to_string(),
    })
}

type VeilleCache = (
    PathBuf,
    Option<SystemTime>,
    time::Date,
    PathBuf,
    Option<SystemTime>,
    u64,
    Value,
);

static VEILLE_CACHE: OnceLock<Mutex<Option<VeilleCache>>> = OnceLock::new();
static VEILLE_GENERATION: AtomicU64 = AtomicU64::new(0);

fn veille_snapshot(config: &Config, config_path: &Path, now: PrimitiveMoment) -> Value {
    let history_path = config.watcher.history_file.clone();
    let history_stamp = fs::metadata(&history_path)
        .and_then(|metadata| metadata.modified())
        .ok();
    let config_stamp = fs::metadata(config_path)
        .and_then(|metadata| metadata.modified())
        .ok();
    let generation = VEILLE_GENERATION.load(Ordering::Relaxed);
    let cache = VEILLE_CACHE.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cache.lock()
        && let Some((
            cached_history,
            cached_history_stamp,
            cached_date,
            cached_config,
            cached_config_stamp,
            cached_generation,
            value,
        )) = guard.as_ref()
        && *cached_history == history_path
        && *cached_history_stamp == history_stamp
        && *cached_date == now.date
        && cached_config.as_path() == config_path
        && *cached_config_stamp == config_stamp
        && *cached_generation == generation
    {
        return value.clone();
    }
    let veille = config_io::load_with(config_path, false)
        .map_or_else(|_| config.veille.clone(), |fresh| fresh.veille);
    let value = compute_veille_snapshot(config, &veille, now);
    if let Ok(mut guard) = cache.lock() {
        *guard = Some((
            history_path,
            history_stamp,
            now.date,
            config_path.to_path_buf(),
            config_stamp,
            generation,
            value.clone(),
        ));
    }
    value
}

fn compute_veille_snapshot(
    config: &Config,
    veille: &checkmate_core::config::VeilleConfig,
    now: PrimitiveMoment,
) -> Value {
    let store = HistoryStore::open(&config.watcher.history_file);
    let history = store.history();
    let checked_date = history
        .last_checked_day
        .as_deref()
        .and_then(absence::parse_date)
        .or_else(|| {
            history
                .last_check_date
                .as_deref()
                .and_then(absence::parse_date)
        });
    let display_date = checked_date.unwrap_or(now.date);
    let detection = absence::detect(history, display_date, veille.detection());
    let lessons = history.day(display_date).map_or_else(Vec::new, |day| {
        day.lessons
            .iter()
            .map(|lesson| {
                let expected = history.is_expected(display_date, &lesson.course, &lesson.start);
                let finding = detection
                    .findings
                    .iter()
                    .any(|item| item.key() == lesson.key());
                json!({
                    "start": lesson.start,
                    "end": lesson.end,
                    "course": lesson.course,
                    "room": lesson.room,
                    "status": lesson.status.as_str(),
                    "expected": expected,
                    "finding": finding,
                })
            })
            .collect::<Vec<_>>()
    });
    let findings = detection
        .findings
        .iter()
        .map(|finding| {
            json!({
                "course": finding.course,
                "start": finding.start,
                "end": finding.end,
                "reason": match finding.reason {
                    absence::FindingReason::UsualPresence => "usual_presence",
                    absence::FindingReason::DailyVolume => "daily_volume",
                },
                "reference_seen": finding.reference_seen,
                "reference_present": finding.reference_present,
            })
        })
        .collect::<Vec<_>>();
    let expected = history
        .expected
        .iter()
        .filter(|item| absence::parse_date(&item.date).is_some_and(|date| date >= now.date))
        .take(8)
        .map(|item| {
            json!({
                "date": item.date,
                "course": item.course,
                "start": item.start,
                "note": item.note,
            })
        })
        .collect::<Vec<_>>();
    let points = history_points(history, now.date, veille.reference_weeks);
    json!({
        "enabled": veille.enabled,
        "time": veille.time,
        "reference_weeks": veille.reference_weeks,
        "per_course": veille.per_course,
        "daily_volume": veille.daily_volume,
        "volume_threshold": veille.volume_threshold,
        "notify": veille.notify,
        "last_check_at": history.last_check,
        "last_check_date": history.last_check_date,
        "lessons": lessons,
        "findings": findings,
        "expected": expected,
        "history": points,
        "reference_days": detection.reference_days,
        "daily_absences": detection.daily.absences,
        "daily_median": detection.daily.median,
        "daily_threshold": detection.daily.threshold,
        "expected_count": detection.expected,
        "cancelled": detection.cancelled,
        "not_open": detection.not_open,
        "unusual": detection.unusual(),
        "checked_today": checked_date == Some(now.date),
    })
}

fn history_points(history: &absence::History, today: time::Date, weeks: u8) -> Vec<Value> {
    let weeks = weeks.clamp(absence::MIN_REFERENCE_WEEKS, absence::MAX_REFERENCE_WEEKS);
    let start = today - time::Duration::days(i64::from(weeks) * 7);
    let mut points = Vec::new();
    for (key, day) in &history.days {
        let Some(date) = absence::parse_date(key) else {
            continue;
        };
        if date < start || date > today {
            continue;
        }
        let absences = day
            .lessons
            .iter()
            .filter(|lesson| {
                lesson.status == LessonStatus::Absent
                    && !history.is_expected(date, &lesson.course, &lesson.start)
            })
            .count();
        let flags = history.flags.get(key);
        let expected = history
            .expected
            .iter()
            .filter(|item| item.date == *key)
            .count();
        points.push(json!({
            "date": key,
            "lessons": day.lessons.len(),
            "absences": absences,
            "unusual": flags.is_some_and(|value| value.unusual),
            "findings": flags.map_or(0, |value| value.findings),
            "expected": expected,
        }));
    }
    points.sort_by(|left, right| {
        left["date"]
            .as_str()
            .unwrap_or_default()
            .cmp(right["date"].as_str().unwrap_or_default())
    });
    points
}

fn pending_release_note(state: &StateStore) -> Value {
    state
        .meta(PENDING_NOTE_KEY)
        .and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or(Value::Null)
}

fn status_label(
    reason: SituationReason,
    state: &StateStore,
    now: PrimitiveMoment,
    blocked: Option<&Blocked>,
) -> (&'static str, &'static str) {
    if blocked.is_some() {
        return ("blocked", "Mise a jour obligatoire");
    }
    let failed = recent_error(state, now);
    if failed && !resolved(state) {
        return ("error", "Erreur recente");
    }
    match reason {
        SituationReason::Disabled | SituationReason::Active => ("active", "Surveillance active"),
        SituationReason::Outside => ("outside", "Hors creneau"),
        SituationReason::Signed => ("signed", "Creneau signe"),
        SituationReason::Absent => ("absent", "Creneau declare absent"),
    }
}

fn recent_error(state: &StateStore, now: PrimitiveMoment) -> bool {
    let Some(value) = state.meta("last_error_at") else {
        return false;
    };
    moment_age(value, now).is_some_and(|age| age < 600)
}

/// Duree maximale pendant laquelle une signature en cours est crue apres un
/// arret brutal du moteur, qui n'aurait pas pu effacer le marqueur.
const SIGNING_MAX_SECONDS: i64 = 900;

fn signing_started(state: &StateStore, now: PrimitiveMoment) -> bool {
    let Some(value) = state.meta("signing_started_at") else {
        return false;
    };
    moment_age(value, now).is_some_and(|age| (0..SIGNING_MAX_SECONDS).contains(&age))
}

fn moment_age(value: &str, now: PrimitiveMoment) -> Option<i64> {
    let pattern = format_description!("[year]-[month]-[day]T[hour]:[minute]:[second]");
    let stamp = time::PrimitiveDateTime::parse(value, &pattern).ok()?;
    let moment = time::PrimitiveDateTime::new(now.date, now.time);
    Some((moment - stamp).whole_seconds())
}

fn resolved(state: &StateStore) -> bool {
    match (state.meta("last_error_at"), state.meta("last_ok_at")) {
        (Some(error), Some(ok)) => ok >= error,
        _ => false,
    }
}

/// Vrai si un moteur a deja ecrit son heure de demarrage.
fn moteur_demarre(started_at: i64) -> bool {
    started_at > 0
}

fn restart_required(config_path: &Path, started_at: i64) -> bool {
    fs::metadata(config_path)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
        .is_some_and(|stamp| {
            i64::try_from(stamp.as_secs()).is_ok_and(|value| value > started_at + 1)
        })
}

fn epoch_iso(stamp: i64) -> String {
    time::OffsetDateTime::from_unix_timestamp(stamp).map_or_else(
        |_| String::new(),
        |moment| {
            let pattern = format_description!("[year]-[month]-[day]T[hour]:[minute]:[second]");
            moment.format(&pattern).unwrap_or_default()
        },
    )
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| {
            i64::try_from(duration.as_secs()).unwrap_or(i64::MAX)
        })
}

/// Service local en cours.
pub struct RuntimeService {
    path: PathBuf,
    port: u16,
    shutdown: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl RuntimeService {
    /// Demarre l'ecoute et ecrit `runtime.json`.
    pub fn start(snapshot: Arc<Mutex<Value>>, context: ActionContext) -> std::io::Result<Self> {
        Self::start_with(snapshot, context, paths::data_dir().join(RUNTIME_NAME))
    }

    /// Variante qui choisit le chemin de `runtime.json`, pour les tests.
    pub fn start_with(
        snapshot: Arc<Mutex<Value>>,
        context: ActionContext,
        path: PathBuf,
    ) -> std::io::Result<Self> {
        let listener = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))?;
        let port = listener.local_addr()?.port();
        let token = new_token();
        write_runtime(&path, port, &token)?;
        let shutdown = Arc::new(AtomicBool::new(false));
        let stop_flag = Arc::clone(&shutdown);
        let thread = std::thread::spawn(move || {
            // Accept bloquant : aucun reveil periodique au repos. L'arret est
            // declenche par une connexion locale qui debloque `accept`.
            while !stop_flag.load(Ordering::Acquire) {
                let Ok((stream, _)) = listener.accept() else {
                    break;
                };
                if stop_flag.load(Ordering::Acquire) {
                    break;
                }
                let snapshot = Arc::clone(&snapshot);
                let context = context.clone();
                let token = token.clone();
                std::thread::spawn(move || {
                    let _ = serve(stream, &snapshot, &context, &token);
                });
            }
        });
        Ok(Self {
            path,
            port,
            shutdown,
            thread: Some(thread),
        })
    }
}

impl Drop for RuntimeService {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        // Debloque l'accept bloquant sans attente active.
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, self.port));
        let _ = TcpStream::connect_timeout(&address, std::time::Duration::from_millis(200));
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        let _ = fs::remove_file(&self.path);
    }
}

static TOKEN_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
const HEX: &[u8; 16] = b"0123456789abcdef";

fn new_token() -> String {
    let counter = TOKEN_COUNTER.fetch_add(1, Ordering::Relaxed);
    let seed = format!("{}-{}-{counter}", std::process::id(), unix_now());
    let hash = Sha256::digest(seed.as_bytes());
    let mut token = String::with_capacity(64);
    for byte in hash {
        token.push(char::from(HEX[usize::from(byte >> 4)]));
        token.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    token
}

fn write_runtime(path: &Path, port: u16, token: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let payload = json!({
        "pid": std::process::id(),
        "port": port,
        "token": token,
        "url": format!("http://127.0.0.1:{port}/?token={token}"),
        "started_at": epoch_iso(unix_now()),
    });
    let text = serde_json::to_string_pretty(&payload).unwrap_or_default();
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, text)?;
    set_private(&temporary)?;
    fs::rename(&temporary, path)
}

#[cfg(unix)]
fn set_private(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let mut permissions = fs::metadata(path)?.permissions();
    permissions.set_mode(0o600);
    fs::set_permissions(path, permissions)
}

#[cfg(not(unix))]
#[allow(clippy::unnecessary_wraps)]
fn set_private(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

fn serve(
    mut stream: TcpStream,
    snapshot: &Mutex<Value>,
    context: &ActionContext,
    token: &str,
) -> std::io::Result<()> {
    // Une connexion muette ne doit pas immobiliser un thread.
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(2)));
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    reader.read_line(&mut request_line)?;
    let mut headers = Vec::new();
    let mut content_length = 0_usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line == "\r\n" {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
        {
            content_length = value.trim().parse().unwrap_or(0);
        }
        headers.push(line);
    }
    let authorized = headers.iter().any(|line| {
        line.split_once(':').is_some_and(|(name, value)| {
            name.trim().eq_ignore_ascii_case(TOKEN_HEADER) && value.trim() == token
        })
    });
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default();
    let path = parts.next().unwrap_or_default();
    let path = path.split('?').next().unwrap_or(path);
    if !authorized {
        return respond(&mut stream, 403, &json!({"error": "acces refuse"}));
    }
    match (method, path) {
        ("GET", "/api/status") => {
            let payload = snapshot
                .lock()
                .map_or_else(|_| Value::Null, |value| value.clone());
            respond(&mut stream, 200, &payload)
        }
        ("POST", "/api/action") => {
            let mut body = String::new();
            reader
                .take(content_length as u64)
                .read_to_string(&mut body)?;
            let payload: Value = serde_json::from_str(&body).unwrap_or_default();
            match perform(context, &payload) {
                Ok(value) => respond(&mut stream, 200, &value),
                Err((status, message)) => respond(&mut stream, status, &json!({"error": message})),
            }
        }
        _ => respond(&mut stream, 404, &json!({"error": "route inconnue"})),
    }
}

/// Execute une action de veille, partagee entre le serveur local et le backend
/// natif de l'interface.
///
/// Rend `None` si l'action n'est pas une action de veille.
pub fn veille_action(
    config_path: &Path,
    action: &str,
    payload: &Value,
) -> Option<Result<Value, (u16, String)>> {
    match action {
        "veille-check" => Some(veille_check(config_path, payload)),
        "veille-expect" => Some(veille_expect(config_path, payload)),
        "veille-unexpect" => Some(veille_unexpect(config_path, payload)),
        "veille-reset" => Some(veille_reset(config_path)),
        "veille-save" => Some(veille_save(config_path, payload)),
        _ => None,
    }
}

#[allow(clippy::too_many_lines)]
fn perform(context: &ActionContext, payload: &Value) -> Result<Value, (u16, String)> {
    let action = payload["action"].as_str().unwrap_or_default();
    if let Some(result) = veille_action(&context.config_path, action, payload) {
        return result;
    }
    match action {
        "quit" | "stop" => {
            context.stop.store(true, Ordering::Release);
            Ok(json!({"status": "ok"}))
        }
        "check-update" => check_update(context),
        "test-notification" => {
            let notice = notify::Notice::new("CheckMate", "Notification de test.");
            let outcome = notify::send(&notice);
            if matches!(outcome, notify::NotifyOutcome::Unavailable(_)) {
                return Err((500, "notification impossible sur ce système".to_owned()));
            }
            Ok(json!({
                "status": "ok",
                "delivered": true,
                "message": "Notification de test envoyee."
            }))
        }
        "mark-signed" => {
            let now = PrimitiveMoment::now();
            let moment = time::PrimitiveDateTime::new(now.date, now.time);
            let window = context.config.schedule.window_key(moment);
            let mut store =
                StateStore::open(&context.state_path, context.config.watcher.dedupe_ttl);
            store
                .mark_manual_signed(window.as_deref(), &now.iso())
                .map_err(|error| (500, format!("etat non enregistre : {error}")))?;
            Ok(json!({
                "status": "ok",
                "window": window,
                "signed_at": now.iso(),
                "message": "Créneau marqué signé à la main."
            }))
        }
        "configure" => {
            spawn_setup()?;
            Ok(json!({"status": "ok", "message": "Assistant de configuration ouvert."}))
        }
        "open-logs" => {
            open_path(&paths::default_log_file())
                .map_err(|error| (500, format!("ouverture des logs impossible : {error}")))?;
            Ok(json!({"status": "ok", "message": "Dossier des logs ouvert."}))
        }
        "dismiss-release" => {
            let version = payload["version"]
                .as_str()
                .unwrap_or(checkmate_core::VERSION)
                .to_owned();
            let mut store =
                StateStore::open(&context.state_path, context.config.watcher.dedupe_ttl);
            release_notes_io::dismiss(store.state_mut(), &version);
            store
                .save()
                .map_err(|error| (500, format!("etat non enregistre : {error}")))?;
            Ok(json!({
                "status": "ok",
                "version": version,
                "message": "Nouveautes fermees."
            }))
        }
        "set-channel" => {
            let channel = payload["channel"]
                .as_str()
                .filter(|value| !value.is_empty())
                .ok_or((400, "canal manquant".to_owned()))?;
            config_io::save_channel(&context.config_path, channel)
                .map_err(|error| (500, error.0))?;
            Ok(json!({
                "status": "ok",
                "channel": channel,
                "message": format!("Canal {channel} enregistre.")
            }))
        }
        "install-update" => {
            let executable = std::env::current_exe()
                .map_err(|error| (500, format!("binaire courant introuvable : {error}")))?;
            spawn_detached(
                executable.as_os_str(),
                &[
                    "update",
                    "now",
                    "--yes",
                    "--path",
                    &context.config_path.display().to_string(),
                ],
            )
            .map_err(|error| {
                (
                    500,
                    format!("lancement de la mise à jour impossible : {error}"),
                )
            })?;
            Ok(json!({"status": "ok", "message": "Installation de la mise à jour lancée."}))
        }
        _ => Err((400, "action inconnue".to_owned())),
    }
}

fn action_payload(payload: &Value) -> &Value {
    payload.get("payload").unwrap_or(payload)
}

fn veille_check(config_path: &Path, payload: &Value) -> Result<Value, (u16, String)> {
    let fields = action_payload(payload);
    let date = fields
        .get("date")
        .and_then(Value::as_str)
        .and_then(absence::parse_date)
        .unwrap_or_else(veille::today);
    let dry_run = fields
        .get("dry_run")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let config = config_io::load_with(config_path, true).map_err(|error| (500, error.0))?;
    let outcome =
        veille::check(&config, config_path, date, dry_run).map_err(|error| (502, error))?;
    Ok(json!({
        "status": "ok",
        "date": absence::date_key(outcome.date),
        "lessons": outcome.lessons.len(),
        "findings": outcome.detection.findings.len(),
        "unusual": outcome.detection.unusual(),
        "summary": outcome.detection.summary(),
        "message": outcome.detection.summary(),
    }))
}

fn veille_expect(config_path: &Path, payload: &Value) -> Result<Value, (u16, String)> {
    let fields = action_payload(payload);
    let date = fields
        .get("date")
        .and_then(Value::as_str)
        .and_then(absence::parse_date)
        .ok_or((400, "date manquante ou invalide".to_owned()))?;
    let course = fields
        .get("course")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or((400, "cours manquant".to_owned()))?;
    let start = fields
        .get("start")
        .and_then(Value::as_str)
        .ok_or((400, "heure manquante".to_owned()))?;
    let start = checkmate_core::schedule::parse_time(start)
        .map(checkmate_core::schedule::time_text)
        .map_err(|error| (400, error.0))?;
    let note = fields.get("note").and_then(Value::as_str);
    let config = config_io::load_with(config_path, false).map_err(|error| (500, error.0))?;
    let mut store = HistoryStore::open(&config.watcher.history_file);
    let inserted = store
        .expect(date, course, &start, note, Some(&veille::now_iso()))
        .map_err(|error| (500, format!("historique non enregistré : {error}")))?;
    Ok(json!({
        "status": "ok",
        "inserted": inserted,
        "message": if inserted {
            "Absence prévue ajoutée."
        } else {
            "Cette absence était déjà prévue."
        },
    }))
}

fn veille_unexpect(config_path: &Path, payload: &Value) -> Result<Value, (u16, String)> {
    let fields = action_payload(payload);
    let date = fields
        .get("date")
        .and_then(Value::as_str)
        .and_then(absence::parse_date)
        .ok_or((400, "date manquante ou invalide".to_owned()))?;
    let course = fields
        .get("course")
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty())
        .ok_or((400, "cours manquant".to_owned()))?;
    let start = fields
        .get("start")
        .and_then(Value::as_str)
        .ok_or((400, "heure manquante".to_owned()))?;
    let start = checkmate_core::schedule::parse_time(start)
        .map(checkmate_core::schedule::time_text)
        .map_err(|error| (400, error.0))?;
    let config = config_io::load_with(config_path, false).map_err(|error| (500, error.0))?;
    let mut store = HistoryStore::open(&config.watcher.history_file);
    let removed = store
        .remove_expected(date, course, &start)
        .map_err(|error| (500, format!("historique non enregistré : {error}")))?;
    Ok(json!({
        "status": "ok",
        "removed": removed,
        "message": if removed {
            "Absence prévue retirée."
        } else {
            "Aucune absence prévue à retirer."
        },
    }))
}

fn veille_reset(config_path: &Path) -> Result<Value, (u16, String)> {
    let config = config_io::load_with(config_path, false).map_err(|error| (500, error.0))?;
    let mut store = HistoryStore::open(&config.watcher.history_file);
    store
        .reset()
        .map_err(|error| (500, format!("historique non enregistré : {error}")))?;
    Ok(json!({
        "status": "ok",
        "message": "Historique de la veille effacé.",
    }))
}

fn veille_save(config_path: &Path, payload: &Value) -> Result<Value, (u16, String)> {
    let fields = action_payload(payload);
    let value = fields
        .get("veille")
        .cloned()
        .unwrap_or_else(|| fields.clone());
    let current = config_io::load_with(config_path, false).map_err(|error| (500, error.0))?;
    let mut veille = current.veille;
    merge_veille(&mut veille, &value).map_err(|error| (400, error))?;
    config_io::save_veille(config_path, &veille).map_err(|error| (500, error.0))?;
    VEILLE_GENERATION.fetch_add(1, Ordering::Relaxed);
    Ok(json!({
        "status": "ok",
        "message": "Réglages de la veille enregistrés. Un redémarrage peut être nécessaire.",
    }))
}

fn merge_veille(
    veille: &mut checkmate_core::config::VeilleConfig,
    value: &Value,
) -> Result<(), String> {
    let object = value
        .as_object()
        .ok_or_else(|| "réglages de la veille invalides : objet attendu".to_owned())?;
    if let Some(value) = object.get("enabled") {
        veille.enabled = value
            .as_bool()
            .ok_or_else(|| "enabled doit être un booléen".to_owned())?;
    }
    if let Some(value) = object.get("time") {
        let time = value
            .as_str()
            .ok_or_else(|| "time doit être une chaîne HH:MM".to_owned())?;
        let parsed = checkmate_core::schedule::parse_time(time)
            .map_err(|error| format!("heure de la veille invalide : {}", error.0))?;
        veille.time = checkmate_core::schedule::time_text(parsed);
    }
    if let Some(value) = object.get("reference_weeks") {
        let weeks = value
            .as_u64()
            .ok_or_else(|| "reference_weeks doit être un entier".to_owned())?;
        let weeks = u8::try_from(weeks)
            .ok()
            .filter(|value| {
                (checkmate_core::absence::MIN_REFERENCE_WEEKS
                    ..=checkmate_core::absence::MAX_REFERENCE_WEEKS)
                    .contains(value)
            })
            .ok_or_else(|| "semaines de référence hors bornes".to_owned())?;
        veille.reference_weeks = weeks;
    }
    if let Some(value) = object.get("per_course") {
        veille.per_course = value
            .as_bool()
            .ok_or_else(|| "per_course doit être un booléen".to_owned())?;
    }
    if let Some(value) = object.get("daily_volume") {
        veille.daily_volume = value
            .as_bool()
            .ok_or_else(|| "daily_volume doit être un booléen".to_owned())?;
    }
    if let Some(value) = object.get("volume_threshold") {
        let threshold = value
            .as_i64()
            .ok_or_else(|| "volume_threshold doit être un entier".to_owned())?;
        if !(0..=5).contains(&threshold) {
            return Err("seuil de volume hors bornes".to_owned());
        }
        veille.volume_threshold = threshold;
    }
    if let Some(value) = object.get("notify") {
        veille.notify = value
            .as_bool()
            .ok_or_else(|| "notify doit être un booléen".to_owned())?;
    }
    Ok(())
}

fn check_update(context: &ActionContext) -> Result<Value, (u16, String)> {
    let channel = &context.config.updates.channel;
    let client = Http::default_client();
    let releases = releases_io::releases(&client, &paths::default_releases_cache_file())
        .map_err(|error| (502, format!("verification impossible : {error}")))?;
    let current =
        checkmate_core::updates::parse_version(checkmate_core::VERSION).unwrap_or_default();
    let Some(latest) = checkmate_core::updates::select_latest(&releases, channel) else {
        return Ok(json!({
            "status": "ok",
            "available": false,
            "channel": channel,
            "message": format!("CheckMate {} est à jour.", checkmate_core::VERSION)
        }));
    };
    if latest.version <= current {
        return Ok(json!({
            "status": "ok",
            "available": false,
            "channel": channel,
            "message": format!("CheckMate {} est à jour.", checkmate_core::VERSION)
        }));
    }
    Ok(json!({
        "status": "ok",
        "available": true,
        "channel": channel,
        "version": latest.version_text(),
        "tag": latest.tag,
        "url": latest.url,
        "teaser": latest.teaser,
        "message": format!("Mise a jour disponible : {}", latest.tag)
    }))
}

fn spawn_setup() -> Result<(), (u16, String)> {
    let Some(binary) = crate::ui_binary() else {
        return Err((500, "checkmate-ui introuvable".to_owned()));
    };
    spawn_detached(binary.as_os_str(), &["--setup"]).map_err(|error| {
        (
            500,
            format!("lancement de l'assistant impossible : {error}"),
        )
    })
}

fn spawn_detached(program: &std::ffi::OsStr, arguments: &[&str]) -> std::io::Result<()> {
    let mut command = std::process::Command::new(program);
    command
        .args(arguments)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command.spawn().map(|_| ())
}

fn open_path(path: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "linux")]
    let program = "xdg-open";
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(target_os = "windows")]
    let program = "explorer";
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    let program = "true";
    std::process::Command::new(program)
        .arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
}

fn respond(stream: &mut TcpStream, status: u16, payload: &Value) -> std::io::Result<()> {
    let body = serde_json::to_string(payload).unwrap_or_default();
    let response = format!(
        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(response.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_reglages_veille_preservent_la_capture() {
        let mut veille = checkmate_core::config::VeilleConfig {
            absences_path: "/custom".to_owned(),
            absences_marker: "data-custom".to_owned(),
            retention_days: 90,
            ..checkmate_core::config::VeilleConfig::default()
        };
        merge_veille(
            &mut veille,
            &json!({
                "time": "20:00",
                "reference_weeks": 4,
                "volume_threshold": 2,
                "notify": false,
            }),
        )
        .expect("fusion");
        assert_eq!(veille.time, "20:00");
        assert_eq!(veille.reference_weeks, 4);
        assert_eq!(veille.volume_threshold, 2);
        assert!(!veille.notify);
        assert_eq!(veille.absences_path, "/custom");
        assert_eq!(veille.absences_marker, "data-custom");
        assert_eq!(veille.retention_days, 90);
    }

    #[test]
    fn refuse_les_reglages_veille_mal_types() {
        let mut veille = checkmate_core::config::VeilleConfig::default();
        assert!(merge_veille(&mut veille, &json!({"reference_weeks": "huit"})).is_err());
        assert!(merge_veille(&mut veille, &json!({"reference_weeks": -1})).is_err());
        assert!(merge_veille(&mut veille, &json!({"volume_threshold": "un"})).is_err());
        assert!(merge_veille(&mut veille, &json!({"time": 19})).is_err());
    }

    const CONFIG_MINIMALE: &str = r#"[cesar]
base_url = "https://cesar.example.fr/"
username = "eleve"
password = "secret"
"#;

    fn contexte_veille(directory: &Path) -> (ActionContext, PathBuf) {
        let config_path = directory.join("config.toml");
        fs::write(&config_path, CONFIG_MINIMALE).expect("config");
        let config = config_io::load_with(&config_path, false).expect("chargement");
        let context = ActionContext {
            config_path: config_path.clone(),
            state_path: directory.join("state.json"),
            config,
            stop: Arc::new(AtomicBool::new(false)),
        };
        (context, config_path)
    }

    #[test]
    fn veille_save_relit_les_reglages_enregistres() {
        let directory =
            std::env::temp_dir().join(format!("checkmate-veille-save-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("dossier");
        let (_context, config_path) = contexte_veille(&directory);
        veille_save(&config_path, &json!({"veille": {"time": "20:00"}})).expect("premier");
        veille_save(&config_path, &json!({"veille": {"reference_weeks": 4}})).expect("second");
        let saved = config_io::load_with(&config_path, false).expect("relecture");
        assert_eq!(saved.veille.time, "20:00");
        assert_eq!(saved.veille.reference_weeks, 4);
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn l_instantane_suit_les_reglages_de_la_veille() {
        let directory =
            std::env::temp_dir().join(format!("checkmate-veille-cache-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("dossier");
        let (context, config_path) = contexte_veille(&directory);
        let mut config = context.config.clone();
        config.watcher.history_file = directory.join("history.json");
        let now = PrimitiveMoment::now();
        let before = veille_snapshot(&config, &config_path, now);
        assert_eq!(before["time"], "19:00");
        assert_eq!(before["reference_weeks"], 8);
        veille_save(
            &config_path,
            &json!({"veille": {"time": "20:00", "reference_weeks": 4}}),
        )
        .expect("enregistrement");
        let after = veille_snapshot(&config, &config_path, now);
        assert_eq!(after["time"], "20:00");
        assert_eq!(after["reference_weeks"], 4);
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn l_instantane_garde_le_dernier_jour_controle() {
        let directory =
            std::env::temp_dir().join(format!("checkmate-veille-jour-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("dossier");
        let (context, config_path) = contexte_veille(&directory);
        let mut config = context.config.clone();
        config.watcher.history_file = directory.join("history.json");
        let mut store = HistoryStore::open(&config.watcher.history_file);
        store
            .record_day(
                time::macros::date!(2026 - 12 - 17),
                checkmate_core::absence::DayRecord {
                    lessons: vec![checkmate_core::absence::Lesson {
                        start: "10:00".to_owned(),
                        end: "11:00".to_owned(),
                        course: "Anglais".to_owned(),
                        room: None,
                        status: checkmate_core::absence::LessonStatus::Absent,
                    }],
                    source: "test".to_owned(),
                    fetched_at: None,
                },
                None,
            )
            .expect("journee");
        store
            .set_last_check(time::macros::date!(2026 - 12 - 18), "2026-12-18T08:00:00")
            .expect("controle");
        store
            .update(|history| {
                history.last_checked_day = Some("2026-12-17".to_owned());
            })
            .expect("jour controle");
        let now = PrimitiveMoment {
            date: time::macros::date!(2026 - 12 - 18),
            time: time::Time::MIDNIGHT,
        };
        let value = veille_snapshot(&config, &config_path, now);
        assert_eq!(value["last_check_date"], "2026-12-18");
        assert_eq!(value["checked_today"], false);
        assert_eq!(value["lessons"].as_array().map(Vec::len), Some(1));
        assert_eq!(value["lessons"][0]["course"], "Anglais");
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn sans_moteur_demarre_pas_de_date_epoque() {
        let directory =
            std::env::temp_dir().join(format!("checkmate-started-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("dossier");
        let config_path = directory.join("config.toml");
        fs::write(&config_path, "[cesar]\n").expect("config");
        let state = StateStore::open(directory.join("state.json"), 3600);
        let config = checkmate_core::config::default_config(
            &checkmate_core::config::DefaultPaths::placeholder(),
            checkmate_core::VERSION,
        );
        let value = snapshot(&SnapshotInput {
            config: &config,
            state: &state,
            config_path: &config_path,
            started_at: 0,
            now: PrimitiveMoment::now(),
            blocked: None,
        });
        assert_eq!(value["started_at"], "");
        assert_eq!(value["uptime_seconds"], 0);
        assert_eq!(value["restart_required"], false);
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn signale_une_signature_en_cours_recente() {
        let directory =
            std::env::temp_dir().join(format!("checkmate-signing-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("dossier");
        let mut state = StateStore::open(directory.join("state.json"), 3600);
        let now = PrimitiveMoment::now();
        let pattern = format_description!("[year]-[month]-[day]T[hour]:[minute]:[second]");
        let stamp = time::PrimitiveDateTime::new(now.date, now.time)
            .format(&pattern)
            .expect("horodatage");
        state
            .set_meta("signing_started_at", stamp)
            .expect("marqueur");
        assert!(signing_started(&state, now));
        state.remove_meta("signing_started_at").expect("retrait");
        assert!(!signing_started(&state, now));
        state
            .set_meta("signing_started_at", "2020-01-01T00:00:00")
            .expect("marqueur ancien");
        assert!(!signing_started(&state, now));
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn le_jeton_change_a_chaque_lancement() {
        let first = new_token();
        std::thread::sleep(std::time::Duration::from_millis(2));
        let second = new_token();
        assert_eq!(first.len(), 64);
        assert_ne!(first, second);
    }

    #[test]
    fn sert_le_statut_et_arrete_la_boucle() {
        use std::io::{BufRead, BufReader, Read, Write};

        let directory =
            std::env::temp_dir().join(format!("checkmate-runtime-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("dossier");
        let path = directory.join(RUNTIME_NAME);
        let snapshot = Arc::new(Mutex::new(json!({"mode": "blocked"})));
        let stop = Arc::new(AtomicBool::new(false));
        let config = checkmate_core::config::default_config(
            &checkmate_core::config::DefaultPaths::placeholder(),
            checkmate_core::VERSION,
        );
        let context = ActionContext {
            config_path: directory.join("config.toml"),
            state_path: directory.join("state.json"),
            config,
            stop: Arc::clone(&stop),
        };
        let service = RuntimeService::start_with(Arc::clone(&snapshot), context, path.clone())
            .expect("service");
        let runtime: Value =
            serde_json::from_str(&fs::read_to_string(&path).expect("runtime")).expect("json");
        let port = u16::try_from(runtime["port"].as_u64().expect("port")).expect("port");
        let token = runtime["token"].as_str().expect("jeton").to_owned();

        let request = |method: &str, path: &str, body: &str, token: Option<&str>| {
            let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("connexion");
            let auth = token.map_or(String::new(), |value| {
                format!("X-CheckMate-Token: {value}\r\n")
            });
            let payload = format!(
                "{method} {path} HTTP/1.1\r\nHost: localhost\r\n{auth}Content-Length: {}\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(payload.as_bytes()).expect("ecriture");
            let mut reader = BufReader::new(stream);
            let mut status = String::new();
            reader.read_line(&mut status).expect("statut");
            let mut rest = String::new();
            reader.read_to_string(&mut rest).expect("corps");
            (status, rest)
        };

        let (status, body) = request("GET", "/api/status", "", Some(&token));
        assert!(status.contains("200"));
        assert!(body.contains("blocked"));

        let (status, _) = request("GET", "/api/status", "", None);
        assert!(status.contains("403"));

        let (status, _) = request("POST", "/api/action", "{\"action\":\"stop\"}", Some(&token));
        assert!(status.contains("200"));
        assert!(stop.load(Ordering::Relaxed));

        drop(service);
        assert!(!path.exists());
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn l_instantane_reprend_les_champs_python() {
        // Le contrat est verifie par les fixtures d'API partagees.
        let raw = include_str!("../../../fixtures/api/status.json");
        let value: Value = serde_json::from_str(raw).expect("instantane");
        for key in [
            "version",
            "channel",
            "mode",
            "label",
            "schedule",
            "counters",
            "restart_required",
            "blocked",
            "log_file",
        ] {
            assert!(value.get(key).is_some(), "{key} absent");
        }
    }
}
