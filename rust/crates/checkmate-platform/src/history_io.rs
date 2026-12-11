//! Lecture et ecriture de `history.json` pour la veille du soir.
//!
//! Le fichier reste local, en JSON indente. L'ecriture passe par un temporaire
//! voisin puis un remplacement, comme `state.json`, pour qu'une coupure ne
//! laisse jamais un historique tronque.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use checkmate_core::absence::{self, DayRecord, History};
use fs2::FileExt;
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
        let history = read_or_default(&path);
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

    /// Ecrit l'historique de facon atomique, sous verrou.
    ///
    /// Les modifications doivent passer par `update` : `save` ecrit l'etat en
    /// memoire et peut donc ecraser une ecriture concurrente.
    pub fn save(&self) -> io::Result<()> {
        let _guard = Lock::acquire(&self.path)?;
        write(&self.path, &self.history.to_json())
    }

    /// Applique une modification sous verrou, apres relecture du fichier.
    ///
    /// Le verrou couvre la lecture, la modification et l'ecriture : une absence
    /// prevue ajoutee par l'API pendant un controle n'est pas perdue. Un fichier
    /// illisible repart d'un historique vide, comme `open`, pour ne pas bloquer
    /// les controles ni la reinitialisation.
    pub fn update<T>(&mut self, update: impl FnOnce(&mut History) -> T) -> io::Result<T> {
        let _guard = Lock::acquire(&self.path)?;
        self.history = read_or_default(&self.path);
        let result = update(&mut self.history);
        write(&self.path, &self.history.to_json())?;
        Ok(result)
    }

    /// Enregistre une journee puis sauvegarde.
    pub fn record_day(
        &mut self,
        date: Date,
        day: DayRecord,
        fetched_at: Option<&str>,
    ) -> io::Result<()> {
        self.update(|history| history.record_day(date, day, fetched_at))
    }

    /// Marque le dernier controle puis sauvegarde.
    pub fn set_last_check(&mut self, date: Date, checked_at: &str) -> io::Result<()> {
        self.update(|history| history.set_last_check(date, checked_at))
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
        self.update(|history| history.expect(date, course, start, note, created_at))
    }

    /// Retire une absence prevue puis sauvegarde.
    pub fn remove_expected(&mut self, date: Date, course: &str, start: &str) -> io::Result<bool> {
        self.update(|history| history.remove_expected(date, course, start))
    }

    /// Purge les donnees plus vieilles que la retention puis sauvegarde.
    pub fn prune(&mut self, today: Date, retention_days: i64) -> io::Result<bool> {
        self.update(|history| history.prune(today, retention_days))
    }

    /// Efface l'historique et les absences prevues.
    pub fn reset(&mut self) -> io::Result<()> {
        self.update(History::reset)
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

/// Lit l'historique, en repartant d'un etat vide s'il est illisible.
fn read_or_default(path: &Path) -> History {
    read(path).unwrap_or_else(|error| {
        crate::log::warn(&format!(
            "historique de la veille illisible, reinitialisation : {error}"
        ));
        History::default()
    })
}

/// Verrou exclusif sur `<history>.lock`, relache a la destruction.
struct Lock {
    file: fs::File,
}

impl Lock {
    fn acquire(path: &Path) -> io::Result<Self> {
        let lock_path = path.with_extension("lock");
        if let Some(parent) = lock_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let file = fs::OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&lock_path)?;
        file.lock_exclusive()?;
        Ok(Self { file })
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = FileExt::unlock(&self.file);
    }
}

fn write(path: &Path, payload: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, payload)?;
    restrict_permissions(&temporary)?;
    replace(&temporary, path)?;
    Ok(())
}

#[cfg(unix)]
fn restrict_permissions(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let mut permissions = fs::metadata(path)?.permissions();
    permissions.set_mode(0o600);
    fs::set_permissions(path, permissions)
}

#[cfg(not(unix))]
#[allow(clippy::unnecessary_wraps)]
fn restrict_permissions(_path: &Path) -> io::Result<()> {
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
    fn un_fichier_casse_ne_bloque_pas_la_reinitialisation() {
        let dir = directory("broken-reset");
        let path = dir.join("history.json");
        fs::write(&path, "{pas du json").expect("ecriture");
        let mut store = HistoryStore::open(&path);
        store.reset().expect("reinitialisation");
        let text = fs::read_to_string(&path).expect("lecture");
        let history = History::from_json(&text).expect("historique valide");
        assert_eq!(history, History::default());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn un_fichier_casse_ne_bloque_pas_une_absence_prevue() {
        let dir = directory("broken-expect");
        let path = dir.join("history.json");
        fs::write(&path, "{pas du json").expect("ecriture");
        let mut store = HistoryStore::open(&path);
        store
            .expect(
                date!(2026 - 12 - 09),
                "Anglais",
                "10:00",
                None,
                Some("2026-12-08T18:00:00"),
            )
            .expect("absence prevue");
        let reloaded = HistoryStore::open(&path);
        assert!(
            reloaded
                .history()
                .is_expected(date!(2026 - 12 - 09), "Anglais", "10:00")
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn deux_magasins_ne_perdent_pas_les_absences_prevues() {
        let dir = directory("concurrent");
        let path = dir.join("history.json");
        let mut engine = HistoryStore::open(&path);
        let mut api = HistoryStore::open(&path);
        api.expect(
            date!(2026 - 12 - 09),
            "Anglais",
            "10:00",
            None,
            Some("2026-12-08T18:00:00"),
        )
        .expect("absence prevue");
        engine
            .record_day(date!(2026 - 12 - 09), day(), None)
            .expect("journee");
        let reloaded = HistoryStore::open(&path);
        assert!(
            reloaded
                .history()
                .is_expected(date!(2026 - 12 - 09), "Anglais", "10:00")
        );
        assert!(reloaded.history().day(date!(2026 - 12 - 09)).is_some());
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn le_fichier_est_prive() {
        use std::os::unix::fs::PermissionsExt;

        let dir = directory("private");
        let path = dir.join("history.json");
        let mut store = HistoryStore::open(&path);
        store
            .record_day(date!(2026 - 12 - 09), day(), None)
            .expect("journee");
        let mode = fs::metadata(&path).expect("metadata").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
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
