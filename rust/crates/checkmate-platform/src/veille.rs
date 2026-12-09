//! Service de la veille du soir : lecture CESAR, historique et notification.
//!
//! La detection reste dans `checkmate_core`. Ce module branche le client HTTP,
//! le fichier `history.json` et les notifications du bureau. Il est utilise par
//! la commande `checkmate veille check` et par la boucle de surveillance.

use std::path::Path;

use checkmate_core::absence::{self, Detection, Lesson};
use checkmate_core::config::Config;
use time::Date;
use time::macros::format_description;

use crate::cesar_http::CesarHttp;
use crate::history_io::HistoryStore;
use crate::notify::{self, Notice, NoticeUrgency};

/// Resultat d'un controle.
#[derive(Debug, Clone)]
pub struct Outcome {
    /// Date controlee.
    pub date: Date,
    /// Detection.
    pub detection: Detection,
    /// Cours lus dans CESAR.
    pub lessons: Vec<Lesson>,
    /// Instant de la lecture, en ISO local.
    pub fetched_at: String,
}

/// Controle une journee avec une source d'absences injectee.
///
/// La source est appelee une seule fois. En cas d'erreur, l'historique n'est
/// ni modifie ni horodate : le prochain controle pourra reessayer.
pub fn check_with_source<F>(
    config: &Config,
    date: Date,
    fetched_at: &str,
    source: F,
) -> Result<Outcome, String>
where
    F: FnOnce(Date) -> Result<Vec<Lesson>, String>,
{
    let mut store = HistoryStore::open(&config.watcher.history_file);
    let lessons = source(date)?;
    let detection = absence::record_and_detect(
        store.history_mut(),
        date,
        lessons.clone(),
        config.veille.detection(),
        config.veille.retention_days,
        fetched_at,
    );
    store
        .save()
        .map_err(|error| format!("historique non enregistré : {error}"))?;
    Ok(Outcome {
        date,
        detection,
        lessons,
        fetched_at: fetched_at.to_owned(),
    })
}

/// Controle une journee sur CESAR, puis notifie si necessaire.
pub fn check(config: &Config, date: Date, dry_run: bool) -> Result<Outcome, String> {
    let mut session = CesarHttp::open(config).map_err(|error| error.0)?;
    let fetched_at = now_iso();
    let outcome = check_with_source(config, date, &fetched_at, |day| {
        session.absences(day).map_err(|error| error.0)
    })?;
    if !dry_run
        && config.veille.notify
        && config.notifications.enabled
        && outcome.detection.unusual()
    {
        notify_detection(&outcome.detection);
    }
    Ok(outcome)
}

/// Envoie la notification de resume avec l'action d'ouverture de la veille.
pub fn notify_detection(detection: &Detection) {
    let count = detection.findings.len();
    let title = match count {
        1 => "1 absence inhabituelle".to_owned(),
        count => format!("{count} absences inhabituelles"),
    };
    let mut items = detection
        .findings
        .iter()
        .map(|finding| format!("{} à {}", finding.course, finding.start))
        .collect::<Vec<_>>();
    if items.len() > 4 {
        items.truncate(4);
        items.push(format!("et {} autres", count.saturating_sub(4)));
    }
    let body = format!(
        "{}. Ouvre la veille pour confirmer ou marquer ces absences comme prévues.",
        items.join(", ")
    );
    let notice = Notice::new(title, body)
        .with_urgency(NoticeUrgency::Normal)
        .with_action("open-veille", "Ouvrir la veille");
    // Sur Windows, `send_and_wait` attend le clic ; un thread evite de bloquer
    // la boucle de surveillance ou la commande.
    std::thread::spawn(move || {
        let _ = notify::send_and_wait(&notice);
    });
}

/// Instant local ISO, sans dependance a l'horloge de `checkmate-core`.
#[must_use]
pub fn now_iso() -> String {
    let moment =
        time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
    moment
        .format(&format_description!(
            "[year]-[month]-[day]T[hour]:[minute]:[second]"
        ))
        .unwrap_or_default()
}

/// Date locale du jour.
#[must_use]
pub fn today() -> Date {
    time::OffsetDateTime::now_local()
        .unwrap_or_else(|_| time::OffsetDateTime::now_utc())
        .date()
}

/// Chemin de l'historique pour une configuration.
#[must_use]
pub fn history_path(config: &Config) -> &Path {
    &config.watcher.history_file
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use checkmate_core::absence::{DayRecord, LessonStatus};
    use checkmate_core::config::{DefaultPaths, default_config};
    use time::macros::date;

    use super::*;

    fn directory(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("checkmate-veille-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("dossier");
        path
    }

    fn config_with_history(dir: &Path) -> Config {
        let mut paths = DefaultPaths::placeholder();
        paths.history_file = dir.join("history.json");
        let mut config = default_config(&paths, "1.0.0-rc.7");
        config.watcher.history_file = paths.history_file;
        config
    }

    fn lesson(course: &str, start: &str, status: LessonStatus) -> Lesson {
        Lesson {
            start: start.to_owned(),
            end: "11:00".to_owned(),
            course: course.to_owned(),
            room: None,
            status,
        }
    }

    #[test]
    fn enregistre_et_detecte_une_journee() {
        let dir = directory("check");
        let config = config_with_history(&dir);
        let mut history = HistoryStore::open(&config.watcher.history_file);
        for weeks in 1..=8 {
            let day = date!(2026 - 12 - 09) - time::Duration::weeks(weeks);
            history
                .record_day(
                    day,
                    DayRecord {
                        lessons: vec![lesson("Anglais", "10:00", LessonStatus::Present)],
                        source: "test".to_owned(),
                        fetched_at: None,
                    },
                    None,
                )
                .expect("reference");
        }
        let outcome = check_with_source(
            &config,
            date!(2026 - 12 - 09),
            "2026-12-09T19:00:00",
            |_| Ok(vec![lesson("Anglais", "10:00", LessonStatus::Absent)]),
        )
        .expect("controle");
        assert!(outcome.detection.unusual());
        assert_eq!(outcome.detection.findings.len(), 1);
        let reloaded = HistoryStore::open(&config.watcher.history_file);
        assert_eq!(reloaded.last_check_date(), Some(date!(2026 - 12 - 09)));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn une_source_en_erreur_ne_touche_pas_l_historique() {
        let dir = directory("source-error");
        let config = config_with_history(&dir);
        let error = check_with_source(
            &config,
            date!(2026 - 12 - 09),
            "2026-12-09T19:00:00",
            |_| Err("CESAR indisponible".to_owned()),
        )
        .expect_err("erreur");
        assert!(error.contains("CESAR"));
        assert!(!config.watcher.history_file.exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
