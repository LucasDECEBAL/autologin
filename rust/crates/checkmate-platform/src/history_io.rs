//! Lecture et ecriture de `history.json` pour la veille du soir.
//!
//! Le fichier reste local, en JSON indente. L'ecriture passe par un temporaire
//! voisin puis un remplacement, comme `state.json`, pour qu'une coupure ne
//! laisse jamais un historique tronque.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use checkmate_core::absence::{self, DayRecord, History};
use time::Date;

/// Historique adosse a un fichier.
#[derive(Debug)]
pub struct HistoryStore {
    path: PathBuf,
    history: History,
}

impl HistoryStore {
    /// Ouvre le fichier, en repartant d'un historique vide s'il est illisible.
    #[must_use]
    pub fn open(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        let history = read(&path).unwrap_or_else(|error| {
            crate::log::warn(&format!(
                "historique de la veille illisible, reinitialisation : {error}"
            ));
            History::default()
        });
        Self { path, history }
    }

    /// Chemin du fichier.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Historique en lecture.
    #[must_use]
    pub fn history(&self) -> &History {
        &self.history
    }

    /// Historique en ecriture, sans sauvegarde automatique.
    pub fn history_mut(&mut self) -> &mut History {
        &mut self.history
    }

    /// Recharge depuis le disque.
    pub fn reload(&mut self) -> io::Result<()> {
        self.history = read(&self.path)?;
        Ok(())
    }

    /// Ecrit l'historique de facon atomique.
    pub fn save(&self) -> io::Result<()> {
        write(&self.path, &self.history.to_json())
    }

    /// Enregistre une journee puis sauvegarde.
    pub fn record_day(
        &mut self,
        date: Date,
        day: DayRecord,
        fetched_at: Option<&str>,
    ) -> io::Result<()> {
        self.history.record_day(date, day, fetched_at);
        self.save()
    }

    /// Marque le dernier controle puis sauvegarde.
    pub fn set_last_check(&mut self, date: Date, checked_at: &str) -> io::Result<()> {
        self.history.set_last_check(date, checked_at);
        self.save()
    }

    /// Ajoute une absence prevue puis sauvegarde.
    pub fn expect(
        &mut self,
        date: Date,
        course: &str,
        start: &str,
        note: Option<&str>,
        created_at: Option<&str>,
    ) -> io::Result<bool> {
        let inserted = self.history.expect(date, course, start, note, created_at);
        self.save()?;
        Ok(inserted)
    }

    /// Retire une absence prevue puis sauvegarde.
    pub fn remove_expected(&mut self, date: Date, course: &str, start: &str) -> io::Result<bool> {
        let removed = self.history.remove_expected(date, course, start);
        self.save()?;
        Ok(removed)
    }

    /// Purge les donnees plus vieilles que la retention puis sauvegarde.
    pub fn prune(&mut self, today: Date, retention_days: i64) -> io::Result<bool> {
        let changed = self.history.prune(today, retention_days);
        if changed {
            self.save()?;
        }
        Ok(changed)
    }

    /// Efface l'historique et les absences prevues.
    pub fn reset(&mut self) -> io::Result<()> {
        self.history.reset();
        self.save()
    }

    /// Date du dernier controle, si elle est lisible.
    #[must_use]
    pub fn last_check_date(&self) -> Option<Date> {
        self.history
            .last_check_date
            .as_deref()
            .and_then(absence::parse_date)
    }
}

fn read(path: &Path) -> io::Result<History> {
    if !path.is_file() {
        return Ok(History::default());
    }
    let text = fs::read_to_string(path)?;
    History::from_json(&text).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

fn write(path: &Path, payload: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, payload)?;
    replace(&temporary, path)?;
    Ok(())
}

fn replace(temporary: &Path, target: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        if target.exists() {
            fs::remove_file(target)?;
        }
    }
    fs::rename(temporary, target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use checkmate_core::absence::{Lesson, LessonStatus};
    use time::macros::date;

    fn directory(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("checkmate-history-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("dossier");
        path
    }

    fn day() -> DayRecord {
        DayRecord {
            lessons: vec![Lesson {
                start: "10:00".to_owned(),
                end: "11:00".to_owned(),
                course: "Anglais".to_owned(),
                room: Some("A04".to_owned()),
                status: LessonStatus::Absent,
            }],
            source: "test".to_owned(),
            fetched_at: None,
        }
    }

    #[test]
    fn ecrit_et_relit_une_journee() {
        let dir = directory("roundtrip");
        let path = dir.join("history.json");
        let mut store = HistoryStore::open(&path);
        store
            .record_day(date!(2026 - 12 - 09), day(), Some("2026-12-09T19:00:00"))
            .expect("journee");
        store
            .set_last_check(date!(2026 - 12 - 09), "2026-12-09T19:00:00")
            .expect("controle");
        let reloaded = HistoryStore::open(&path);
        assert_eq!(reloaded.last_check_date(), Some(date!(2026 - 12 - 09)));
        let record = reloaded
            .history()
            .day(date!(2026 - 12 - 09))
            .expect("journee");
        assert_eq!(record.lessons[0].course, "Anglais");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn un_fichier_casse_ne_bloque_pas() {
        let dir = directory("broken");
        let path = dir.join("history.json");
        fs::write(&path, "{pas du json").expect("ecriture");
        let store = HistoryStore::open(&path);
        assert_eq!(store.history(), &History::default());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn absences_prevues_et_reset() {
        let dir = directory("expected");
        let path = dir.join("history.json");
        let mut store = HistoryStore::open(&path);
        assert!(
            store
                .expect(
                    date!(2026 - 12 - 09),
                    "Anglais",
                    "10:00",
                    None,
                    Some("2026-12-08T18:00:00")
                )
                .expect("ajout")
        );
        assert!(
            store
                .history()
                .is_expected(date!(2026 - 12 - 09), "Anglais", "10:00")
        );
        assert!(
            store
                .remove_expected(date!(2026 - 12 - 09), "Anglais", "10:00")
                .expect("retrait")
        );
        assert!(
            !store
                .history()
                .is_expected(date!(2026 - 12 - 09), "Anglais", "10:00")
        );
        store
            .record_day(date!(2026 - 12 - 09), day(), None)
            .expect("journee");
        store.reset().expect("reset");
        assert!(!store.history().days.contains_key("2026-12-09"));
        let _ = fs::remove_dir_all(&dir);
    }
}
