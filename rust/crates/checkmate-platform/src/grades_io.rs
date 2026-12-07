//! Veille des notes CESAR : lecture, comparaison et notification.
//!
//! La veille est independante du planning d'emargement. Elle interroge
//! `/mes-notes` a intervalle fixe, y compris hors des creneaux et pendant une
//! attente de plusieurs heures. L'instantane des notes deja vues vit dans
//! `state.json`, sous une cle de premier niveau conservee par Python : une note
//! publiee alors que l'ordinateur etait eteint est donc notifiee au redemarrage.

use checkmate_core::config::Config;
use checkmate_core::grades::{self, GradeSnapshot};
use checkmate_core::schedule::Schedule;
use time::Duration as TimeDuration;
use time::PrimitiveDateTime;
use time::macros::format_description;

use crate::cesar_http::CesarHttp;
use crate::logging::Logger;
use crate::notify::{self, Notice, NoticeUrgency, NotifyOutcome};
use crate::state_io::{StateStore, now};

/// Cle de l'instantane dans `state.json`.
pub const STATE_KEY: &str = "grades";
/// Prochaine tentative de notification apres un echec.
const NOTIFY_RETRY_AT_KEY: &str = "grades_notify_retry_at";
/// Nombre d'echecs consecutifs de notification.
const NOTIFY_FAILURES_KEY: &str = "grades_notify_failures";

/// Ce qui declenche une verification due.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DueKind {
    /// Debut de creneau, ou premier passage.
    Start,
    /// Rappel apres `slot_interval` depuis le debut du creneau.
    Second,
    /// Reprise apres veille, hibernation ou correction d'horloge.
    Resume,
    /// Verification hors creneau.
    Outside,
}

/// Planificateur de la prochaine verification.
///
/// Le rythme suit le planning : une verification au debut de chaque creneau,
/// une deuxieme `slot_interval` plus tard, puis `outside_interval` hors
/// creneau. Une erreur impose un delai croissant, plafonne a
/// `outside_interval`, sans jamais declencher de notification d'erreur.
#[derive(Debug)]
pub struct Monitor {
    next_wall: f64,
    last_wall: Option<f64>,
    outside_seconds: i64,
    slot_seconds: i64,
    window_key: Option<String>,
    start_checked: bool,
    second_checked: bool,
    first: bool,
    failures: u32,
    pending: Option<DueKind>,
}

impl Monitor {
    /// Prepare une premiere verification immediate.
    #[must_use]
    pub fn new(config: &Config) -> Self {
        Self {
            next_wall: 0.0,
            last_wall: None,
            outside_seconds: config.grades.outside_interval.max(60),
            slot_seconds: config.grades.slot_interval.max(60),
            window_key: None,
            start_checked: false,
            second_checked: false,
            first: true,
            failures: 0,
            pending: None,
        }
    }

    /// Vrai si une verification est due.
    ///
    /// Pendant un creneau : au debut puis apres `slot_interval` (2 h par
    /// defaut). Hors creneau : toutes les `outside_interval` (3 h par defaut).
    /// Un saut d'horloge murale plus grand que `max_gap_seconds` (veille,
    /// hibernation, changement d'heure) declenche aussi une verification
    /// immediate.
    pub fn due(
        &mut self,
        schedule: &Schedule,
        now: PrimitiveDateTime,
        max_gap_seconds: f64,
    ) -> bool {
        let wall = epoch(now);
        let resumed = self
            .last_wall
            .is_some_and(|last| (wall - last).abs() > max_gap_seconds.max(1.0));
        self.last_wall = Some(wall);

        let window = schedule.active_window(now);
        let key = schedule.window_key(now);
        let changed = key != self.window_key;
        if changed {
            self.window_key = key;
            self.start_checked = false;
            self.second_checked = false;
        }

        let mut kind = None;
        if resumed {
            // Reveil ou correction d'horloge : on repart immediatement et on
            // efface le backoff precedent.
            self.failures = 0;
            self.next_wall = wall;
        } else if self.failures > 0 {
            // Le backoff reste prioritaire : un debut de creneau ou un
            // changement de planning ne doit pas le contourner.
        } else if self.first {
            self.next_wall = wall;
        } else if changed {
            self.next_wall = if window.is_some() {
                wall
            } else {
                wall + seconds(self.outside_seconds)
            };
        }

        if !resumed
            && self.failures == 0
            && let Some(window) = window
        {
            let start = PrimitiveDateTime::new(now.date(), window.start);
            let end = PrimitiveDateTime::new(now.date(), window.end);
            let second = start + TimeDuration::seconds(self.slot_seconds);
            if !self.start_checked {
                self.next_wall = wall;
                kind = Some(DueKind::Start);
            } else if !self.second_checked {
                if now >= second || second >= end {
                    self.next_wall = wall;
                    kind = Some(DueKind::Second);
                } else {
                    self.next_wall = epoch(second);
                }
            } else {
                self.next_wall = epoch(end).max(wall + 1.0);
            }
        }

        if resumed {
            kind = Some(DueKind::Resume);
        }

        self.first = false;
        let due = wall >= self.next_wall;
        self.pending = due.then_some(kind.unwrap_or(DueKind::Outside));
        due
    }

    /// Repousse la prochaine verification apres un succes.
    pub fn defer_success(&mut self, schedule: &Schedule, now: PrimitiveDateTime) {
        self.failures = 0;
        let Some(kind) = self.pending.take() else {
            return;
        };
        match kind {
            DueKind::Start => self.start_checked = true,
            DueKind::Second => {
                self.start_checked = true;
                self.second_checked = true;
            }
            DueKind::Resume | DueKind::Outside => {}
        }
        self.plan_next(schedule, now);
    }

    /// Repousse la verification apres une erreur, avec backoff exponentiel.
    ///
    /// Le delai part de 5 minutes et double a chaque echec, sans depasser
    /// `outside_interval`. Aucune notification n'est envoyee : l'erreur est
    /// seulement journalisee par `check`.
    pub fn defer_error(&mut self, _schedule: &Schedule, now: PrimitiveDateTime) {
        self.pending = None;
        self.failures = self.failures.saturating_add(1);
        let exponent = i32::try_from(self.failures.min(10)).unwrap_or(10);
        let delay = (300.0 * 2_f64.powi(exponent - 1)).min(seconds(self.outside_seconds));
        self.next_wall = epoch(now) + delay;
    }

    fn plan_next(&mut self, schedule: &Schedule, now: PrimitiveDateTime) {
        let wall = epoch(now);
        let Some(window) = schedule.active_window(now) else {
            self.next_wall = wall + seconds(self.outside_seconds);
            return;
        };
        let start = PrimitiveDateTime::new(now.date(), window.start);
        let end = PrimitiveDateTime::new(now.date(), window.end);
        let second = start + TimeDuration::seconds(self.slot_seconds);
        if !self.start_checked {
            self.start_checked = true;
        }
        if !self.second_checked && second > now && second < end {
            self.next_wall = epoch(second);
        } else {
            self.second_checked = true;
            self.next_wall = epoch(end).max(wall + 1.0);
        }
    }
}

#[allow(clippy::cast_precision_loss)]
fn seconds(value: i64) -> f64 {
    value.max(60) as f64
}

#[allow(clippy::cast_precision_loss)]
fn epoch(moment: PrimitiveDateTime) -> f64 {
    moment.assume_utc().unix_timestamp() as f64
}

/// Verifie les notes et notifie les nouvelles.
///
/// La fonction ne panique pas sur une panne CESAR : elle journalise, avance le
/// compteur d'erreurs et laisse l'instantane intact pour reessayer au cycle
/// suivant. Elle rend le nombre de nouvelles notes, ou l'erreur rencontree.
pub fn check(
    config: &Config,
    state: &mut StateStore,
    session: &mut Option<CesarHttp>,
    logger: &Logger,
) -> Result<usize, String> {
    if !config.grades.enabled {
        return Ok(0);
    }
    let _ = state.increment("stats.grades_checks", 1);
    let page = match fetch_page(config, session) {
        Ok(page) => page,
        Err(error) => {
            let _ = state.increment("stats.grades_errors", 1);
            logger.warn("notes", &format!("verification impossible : {error}"));
            return Err(error);
        }
    };
    let parsed = match grades::parse_grades(&page) {
        Ok(parsed) => parsed,
        Err(error) => {
            let _ = state.increment("stats.grades_errors", 1);
            logger.warn("notes", &error);
            return Err(error);
        }
    };
    // Le watcher ou une commande externe a pu ecrire `state.json` pendant la
    // requete reseau. Recharger evite de remplacer un marquage d'emargement.
    let _ = state.reload();
    let previous = state.extra(STATE_KEY).cloned();
    let mut snapshot = GradeSnapshot::from_value(previous.as_ref());
    let first_run = !snapshot.is_initialized();
    let new_items = snapshot
        .unseen(&parsed.items)
        .into_iter()
        .cloned()
        .collect::<Vec<_>>();
    let stamp = now_iso();
    snapshot.record(&parsed.items, now());
    // Le premier passage (ou un ancien etat sans historique) remplit
    // l'historique sans notifier. Les changements suivants notifient.
    let backfill = new_items.is_empty() && snapshot.history().is_empty();
    let to_remember = if backfill { &parsed.items } else { &new_items };
    if !to_remember.is_empty() {
        snapshot.remember(to_remember, &stamp, &parsed.category);
    }
    // Le remplissage initial, ou des notifications desactivees, ne doit pas
    // laisser une file d'attente qui serait envoyee plus tard.
    if backfill || (first_run && !config.grades.notify_existing) || !config.notifications.enabled {
        snapshot.mark_notified();
    }
    if let Err(error) = state.set_extra_merged(STATE_KEY, snapshot.to_value()) {
        // Ne pas laisser l'instantane en memoire dans un etat que le disque n'a
        // pas accepte : le prochain cycle doit pouvoir rejouer la detection.
        let _ = state.reload();
        let _ = state.increment("stats.grades_errors", 1);
        logger.warn("notes", &format!("etat non enregistre : {error}"));
        return Err(format!("etat non enregistre : {error}"));
    }
    let _ = state.set_meta("last_grades_check_at", stamp.clone());
    if first_run && !config.grades.notify_existing {
        logger.info(
            "notes",
            &format!(
                "{} note(s) existante(s) enregistree(s) sans notification",
                parsed.items.len()
            ),
        );
        return Ok(0);
    }
    if new_items.is_empty() {
        let _ = retry_pending(config, state, logger);
        logger.debug(
            "notes",
            &format!("{} note(s) suivie(s), aucune nouvelle", parsed.items.len()),
        );
        return Ok(0);
    }
    let count = i64::try_from(new_items.len()).unwrap_or(i64::MAX);
    let _ = state.increment("stats.grades_new", count);
    let _ = state.set_meta("last_grade_at", stamp);
    let _ = send_pending(config, state, &mut snapshot, logger);
    logger.info(
        "notes",
        &format!("{} nouvelle(s) note(s) detectee(s)", new_items.len()),
    );
    Ok(new_items.len())
}

/// Reessaie les notifications de notes restees en attente.
///
/// Le delai suit un backoff de 5 minutes a 1 heure. La fonction ne journalise
/// que des compteurs, jamais le contenu des notes.
pub fn retry_pending(config: &Config, state: &mut StateStore, logger: &Logger) -> bool {
    if !config.notifications.enabled {
        return false;
    }
    let wall = now();
    if let Some(retry_at) = state
        .meta(NOTIFY_RETRY_AT_KEY)
        .and_then(|value| value.parse::<f64>().ok())
        && wall < retry_at
    {
        return false;
    }
    let previous = state.extra(STATE_KEY).cloned();
    let mut snapshot = GradeSnapshot::from_value(previous.as_ref());
    if snapshot.pending().is_empty() {
        return false;
    }
    send_pending(config, state, &mut snapshot, logger)
}

/// Envoie les notes en attente et met a jour l'instantane selon l'issue.
fn send_pending(
    config: &Config,
    state: &mut StateStore,
    snapshot: &mut GradeSnapshot,
    logger: &Logger,
) -> bool {
    if !config.notifications.enabled {
        return false;
    }
    let count = snapshot.pending().len();
    if count == 0 {
        return false;
    }
    let notice = {
        let pending = snapshot.pending();
        Notice::new(
            grades::notification_title_entries(&pending),
            grades::notification_body_entries(&pending),
        )
        .with_urgency(NoticeUrgency::Normal)
    };
    match notify::send(&notice) {
        NotifyOutcome::Shown | NotifyOutcome::FallbackShown => {
            snapshot.mark_notified();
            if let Err(error) = state.set_extra_merged(STATE_KEY, snapshot.to_value()) {
                logger.warn("notes", &format!("etat non enregistre : {error}"));
                return false;
            }
            let _ = state.remove_meta(NOTIFY_RETRY_AT_KEY);
            let _ = state.set_meta(NOTIFY_FAILURES_KEY, "0");
            logger.info("notes", &format!("{count} note(s) notifiee(s)"));
            true
        }
        NotifyOutcome::Unavailable(_) => {
            let failures = state.counter(NOTIFY_FAILURES_KEY).saturating_add(1);
            let _ = state.set_meta(NOTIFY_FAILURES_KEY, failures.to_string());
            let exponent = i32::try_from(failures.min(6)).unwrap_or(6);
            let delay = (300.0 * 2_f64.powi(exponent - 1)).min(3_600.0);
            let _ = state.set_meta(NOTIFY_RETRY_AT_KEY, format!("{}", now() + delay));
            logger.warn(
                "notes",
                "notification indisponible, nouvelle tentative differee",
            );
            false
        }
    }
}

/// Lit la page des notes, en ouvrant la session CESAR si besoin.
///
/// Quand `[grades] grade_scale` est renseigne, la categorie correspondante est
/// selectionnee via l'action Live `changeGradeScale` avant la lecture.
pub fn fetch_page(config: &Config, session: &mut Option<CesarHttp>) -> Result<String, String> {
    if session.is_none() {
        *session = Some(CesarHttp::open(config).map_err(|error| error.0)?);
    }
    let page = {
        let active = session
            .as_mut()
            .ok_or_else(|| "session CESAR indisponible".to_owned())?;
        match active.grades(&config.grades.path) {
            Ok(page) => page.body,
            Err(error) => {
                *session = None;
                return Err(error.0);
            }
        }
    };
    let filter = config.grades.grade_scale.trim();
    if filter.is_empty() {
        return Ok(page);
    }
    let component = grades::grade_scale_component(&page)
        .ok_or_else(|| "composant de notes CESAR absent".to_owned())?;
    let needle = filter.to_uppercase();
    let tab = component
        .tabs
        .iter()
        .find(|tab| tab.label.to_uppercase().contains(&needle))
        .ok_or_else(|| format!("categorie de notes « {filter} » introuvable sur CESAR"))?
        .clone();
    if tab.active {
        return Ok(page);
    }
    let payload = grades::grade_scale_payload(&component.props, &tab.id)
        .ok_or_else(|| "instantane de notes CESAR invalide".to_owned())?;
    let active = session
        .as_mut()
        .ok_or_else(|| "session CESAR indisponible".to_owned())?;
    match active.change_grade_scale(&config.grades.path, &payload) {
        Ok(response) => Ok(response.body),
        Err(error) => {
            *session = None;
            Err(error.0)
        }
    }
}

fn now_iso() -> String {
    let moment =
        time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
    moment
        .format(&format_description!(
            "[year]-[month]-[day]T[hour]:[minute]:[second]"
        ))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use checkmate_core::config::{DefaultPaths, default_config};
    use checkmate_core::schedule::Window;
    use time::{Date, Month, Time};

    /// Ecart maximal entre deux appels : assez grand pour ne jamais simuler
    /// une reprise dans les tests de cadence.
    const NO_RESUME: f64 = f64::INFINITY;

    fn config() -> Config {
        default_config(&DefaultPaths::placeholder(), "1.0.0-beta.18")
    }

    fn window(start: (u8, u8), end: (u8, u8)) -> Window {
        Window {
            start: Time::from_hms(start.0, start.1, 0).unwrap(),
            end: Time::from_hms(end.0, end.1, 0).unwrap(),
        }
    }

    /// Lundi 7 decembre 2026, jour couvert par `schedule()`.
    fn schedule() -> Schedule {
        Schedule {
            enabled: true,
            days: vec![0],
            windows: vec![window((9, 0), (12, 0)), window((13, 30), (16, 30))],
        }
    }

    /// Planning sans creneau : la veille suit seulement `outside_interval`.
    fn outside_schedule() -> Schedule {
        Schedule {
            enabled: true,
            days: Vec::new(),
            windows: vec![window((9, 0), (12, 0))],
        }
    }

    fn at(day: u8, hour: u8, minute: u8) -> PrimitiveDateTime {
        PrimitiveDateTime::new(
            Date::from_calendar_date(2026, Month::December, day).unwrap(),
            Time::from_hms(hour, minute, 0).unwrap(),
        )
    }

    #[test]
    fn la_premiere_verification_est_immediate() {
        let mut monitor = Monitor::new(&config());
        let schedule = schedule();
        assert!(monitor.due(&schedule, at(7, 8, 0), NO_RESUME));
        monitor.defer_success(&schedule, at(7, 8, 0));
        assert!(!monitor.due(&schedule, at(7, 8, 1), NO_RESUME));
    }

    #[test]
    fn le_debut_de_creneau_declenche_une_verification() {
        let mut monitor = Monitor::new(&config());
        let schedule = schedule();
        assert!(monitor.due(&schedule, at(7, 9, 0), NO_RESUME));
        monitor.defer_success(&schedule, at(7, 9, 0));
        assert!(!monitor.due(&schedule, at(7, 10, 59), NO_RESUME));
        assert!(monitor.due(&schedule, at(7, 11, 0), NO_RESUME));
        monitor.defer_success(&schedule, at(7, 11, 0));
        assert!(!monitor.due(&schedule, at(7, 11, 59), NO_RESUME));
        assert!(!monitor.due(&schedule, at(7, 12, 0), NO_RESUME));
    }

    #[test]
    fn un_second_creneau_redemarre_la_cadence() {
        let mut monitor = Monitor::new(&config());
        let schedule = schedule();
        assert!(monitor.due(&schedule, at(7, 9, 0), NO_RESUME));
        monitor.defer_success(&schedule, at(7, 9, 0));
        assert!(monitor.due(&schedule, at(7, 13, 30), NO_RESUME));
        monitor.defer_success(&schedule, at(7, 13, 30));
        assert!(!monitor.due(&schedule, at(7, 15, 29), NO_RESUME));
        assert!(monitor.due(&schedule, at(7, 15, 30), NO_RESUME));
    }

    #[test]
    fn hors_creneau_la_verification_revient_toutes_les_trois_heures() {
        let mut monitor = Monitor::new(&config());
        let schedule = outside_schedule();
        assert!(monitor.due(&schedule, at(7, 8, 0), NO_RESUME));
        monitor.defer_success(&schedule, at(7, 8, 0));
        assert!(!monitor.due(&schedule, at(7, 10, 59), NO_RESUME));
        assert!(monitor.due(&schedule, at(7, 11, 0), NO_RESUME));
        monitor.defer_success(&schedule, at(7, 11, 0));
        assert!(!monitor.due(&schedule, at(7, 13, 59), NO_RESUME));
        assert!(monitor.due(&schedule, at(7, 14, 0), NO_RESUME));
    }

    #[test]
    fn une_reprise_apres_veille_declenche_une_verification() {
        let mut monitor = Monitor::new(&config());
        let schedule = schedule();
        assert!(monitor.due(&schedule, at(7, 8, 0), 300.0));
        monitor.defer_success(&schedule, at(7, 8, 0));
        // L'ordinateur dort jusqu'a 10:00 : l'ecart mural depasse le seuil.
        assert!(monitor.due(&schedule, at(7, 10, 0), 300.0));
        monitor.defer_success(&schedule, at(7, 10, 0));
        assert!(!monitor.due(&schedule, at(7, 10, 1), 300.0));
        assert!(monitor.due(&schedule, at(7, 11, 0), 300.0));
    }

    #[test]
    fn un_cycle_normal_ne_declenche_pas_de_reprise() {
        let mut monitor = Monitor::new(&config());
        let schedule = schedule();
        assert!(monitor.due(&schedule, at(7, 8, 0), 300.0));
        monitor.defer_success(&schedule, at(7, 8, 0));
        assert!(!monitor.due(&schedule, at(7, 8, 4), 300.0));
    }

    #[test]
    fn une_erreur_impose_un_backoff_croissant() {
        let mut monitor = Monitor::new(&config());
        let schedule = outside_schedule();
        assert!(monitor.due(&schedule, at(7, 8, 0), NO_RESUME));
        monitor.defer_error(&schedule, at(7, 8, 0));
        // Premiere erreur : 5 minutes.
        assert!(!monitor.due(&schedule, at(7, 8, 4), NO_RESUME));
        assert!(monitor.due(&schedule, at(7, 8, 5), NO_RESUME));
        monitor.defer_error(&schedule, at(7, 8, 5));
        // Deuxieme erreur : 10 minutes.
        assert!(!monitor.due(&schedule, at(7, 8, 14), NO_RESUME));
        assert!(monitor.due(&schedule, at(7, 8, 15), NO_RESUME));
    }

    #[test]
    #[allow(clippy::cast_possible_truncation)]
    fn le_backoff_ne_depasse_pas_l_intervalle_hors_creneau() {
        let mut configuration = config();
        configuration.grades.outside_interval = 3_600;
        let mut monitor = Monitor::new(&configuration);
        let schedule = outside_schedule();
        let mut moment = at(7, 8, 0);
        assert!(monitor.due(&schedule, moment, NO_RESUME));
        for _ in 0..10 {
            monitor.defer_error(&schedule, moment);
            let delay = (monitor.next_wall - epoch(moment)).round();
            assert!((300.0..=3_600.0).contains(&delay));
            moment += TimeDuration::seconds(delay as i64);
            assert!(monitor.due(&schedule, moment, NO_RESUME));
        }
    }

    #[test]
    fn un_intervalle_court_reste_borne() {
        let mut configuration = config();
        configuration.grades.outside_interval = 1;
        configuration.grades.slot_interval = 1;
        let monitor = Monitor::new(&configuration);
        assert_eq!(monitor.outside_seconds, 60);
        assert_eq!(monitor.slot_seconds, 60);
    }
}
