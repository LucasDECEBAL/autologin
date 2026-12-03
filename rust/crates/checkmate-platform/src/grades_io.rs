//! Veille des notes CESAR : lecture, comparaison et notification.
//!
//! La veille est independante du planning d'emargement. Elle interroge
//! `/mes-notes` a intervalle fixe, y compris hors des creneaux et pendant une
//! attente de plusieurs heures. L'instantane des notes deja vues vit dans
//! `state.json`, sous une cle de premier niveau conservee par Python : une note
//! publiee alors que l'ordinateur etait eteint est donc notifiee au redemarrage.

use std::time::{Duration, Instant};

use checkmate_core::config::Config;
use checkmate_core::grades::{self, GradeSnapshot};
use time::macros::format_description;

use crate::cesar_http::CesarHttp;
use crate::logging::Logger;
use crate::notify::{self, Notice, NoticeUrgency};
use crate::state_io::{StateStore, now};

/// Cle de l'instantane dans `state.json`.
pub const STATE_KEY: &str = "grades";

/// Planificateur de la prochaine verification.
#[derive(Debug)]
pub struct Monitor {
    next_check: Instant,
    last_wall: f64,
    interval_seconds: f64,
}

impl Monitor {
    /// Prepare une premiere verification immediate.
    #[must_use]
    pub fn new(config: &Config) -> Self {
        Self {
            next_check: Instant::now(),
            last_wall: now(),
            interval_seconds: interval_seconds(config),
        }
    }

    /// Vrai si une verification est due.
    ///
    /// `max_gap_seconds` est le delai normal entre deux appels. Un saut
    /// d'horloge murale plus grand (veille, hibernation, changement d'heure)
    /// declenche aussi une verification immediate.
    pub fn due(&mut self, max_gap_seconds: f64) -> bool {
        let wall = now();
        if wall > self.last_wall + max_gap_seconds.max(1.0) {
            self.next_check = Instant::now();
        }
        self.last_wall = wall;
        Instant::now() >= self.next_check
    }

    /// Repousse la prochaine verification.
    pub fn defer(&mut self) {
        self.next_check = Instant::now() + Duration::from_secs_f64(self.interval_seconds);
    }
}

#[allow(clippy::cast_precision_loss)]
fn interval_seconds(config: &Config) -> f64 {
    config.grades.poll_interval.max(60) as f64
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
    let to_remember = if new_items.is_empty() && snapshot.history().is_empty() {
        &parsed.items
    } else {
        &new_items
    };
    if !to_remember.is_empty() {
        snapshot.remember(to_remember, &stamp);
    }
    if let Err(error) = state.set_extra(STATE_KEY, snapshot.to_value()) {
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
        logger.debug(
            "notes",
            &format!("{} note(s) suivie(s), aucune nouvelle", parsed.items.len()),
        );
        return Ok(0);
    }
    let count = i64::try_from(new_items.len()).unwrap_or(i64::MAX);
    let _ = state.increment("stats.grades_new", count);
    let _ = state.set_meta("last_grade_at", stamp);
    if config.notifications.enabled {
        let notice = Notice::new(
            grades::notification_title(new_items.len()),
            grades::notification_body(&new_items),
        )
        .with_urgency(NoticeUrgency::Normal);
        let _ = notify::send(&notice);
    }
    logger.info(
        "notes",
        &format!("{} nouvelle(s) note(s) detectee(s)", new_items.len()),
    );
    Ok(new_items.len())
}

/// Lit la page des notes, en ouvrant la session CESAR si besoin.
pub fn fetch_page(config: &Config, session: &mut Option<CesarHttp>) -> Result<String, String> {
    if session.is_none() {
        *session = Some(CesarHttp::open(config).map_err(|error| error.0)?);
    }
    let result = session
        .as_mut()
        .ok_or_else(|| "session CESAR indisponible".to_owned())
        .and_then(|active| {
            active
                .grades(&config.grades.path)
                .map(|page| page.body)
                .map_err(|error| error.0)
        });
    match result {
        Ok(body) => Ok(body),
        Err(error) => {
            *session = None;
            Err(error)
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

    fn config() -> Config {
        default_config(&DefaultPaths::placeholder(), "1.0.0-beta.18")
    }

    #[test]
    fn la_premiere_verification_est_immediate() {
        let mut monitor = Monitor::new(&config());
        assert!(monitor.due(30.0));
        monitor.defer();
        assert!(!monitor.due(30.0));
    }

    #[test]
    fn detecte_une_reprise_plus_courte_que_l_intervalle() {
        let mut monitor = Monitor::new(&config());
        monitor.defer();
        monitor.last_wall = now() - 45.0;
        assert!(monitor.due(30.0));
    }

    #[test]
    fn un_cycle_normal_ne_declenche_pas_de_reprise() {
        let mut monitor = Monitor::new(&config());
        monitor.defer();
        monitor.last_wall = now() - 10.0;
        assert!(!monitor.due(30.0));
    }

    #[test]
    fn un_intervalle_court_reste_borne() {
        let mut configuration = config();
        configuration.grades.poll_interval = 1;
        let monitor = Monitor::new(&configuration);
        assert!((monitor.interval_seconds - 60.0).abs() < f64::EPSILON);
    }
}
