//! Journal principal : console et fichier tournant.
//!
//! Meme format que `logging_setup.py` : `HH:MM:SS NIVEAU nom: message`, fichier
//! `checkmate-watcher.log`, rotation a 2 Mo avec 5 archives. Le niveau est
//! configurable par `CHECKMATE_LOG_LEVEL` (`debug`, `info`, `warning`,
//! `error`) ou par l'option `--verbose` de la CLI.
//!
//! Aucun appelant ne doit passer un secret : la couche appelante filtre les
//! valeurs sensibles avant d'ecrire.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use time::OffsetDateTime;
use time::macros::format_description;

/// Taille maximale d'un journal avant rotation.
pub const MAX_BYTES: u64 = 2_000_000;
/// Nombre d'archives conservees (`.1` a `.5`).
pub const BACKUP_COUNT: u32 = 5;
/// Nom du journal principal.
pub const LOG_NAME: &str = "checkmate-watcher.log";

/// Niveau de journalisation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Debug,
    Info,
    Warning,
    Error,
}

impl Level {
    /// Libelle identique a `logging`.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Debug => "DEBUG",
            Self::Info => "INFO",
            Self::Warning => "WARNING",
            Self::Error => "ERROR",
        }
    }

    /// Lit un niveau depuis un texte, insensible a la casse.
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_lowercase().as_str() {
            "debug" => Some(Self::Debug),
            "info" => Some(Self::Info),
            "warning" | "warn" => Some(Self::Warning),
            "error" => Some(Self::Error),
            _ => None,
        }
    }
}

/// Journal configure.
#[derive(Debug, Clone)]
pub struct Logger {
    level: Level,
    file: Option<PathBuf>,
    console: bool,
    max_bytes: u64,
    backups: u32,
}

impl Logger {
    /// Configure le journal principal.
    #[must_use]
    pub fn setup(verbose: bool) -> Self {
        let level = std::env::var("CHECKMATE_LOG_LEVEL")
            .ok()
            .and_then(|value| Level::parse(&value))
            .unwrap_or(if verbose { Level::Debug } else { Level::Info });
        Self {
            level,
            file: Some(crate::paths::default_log_file()),
            console: true,
            max_bytes: MAX_BYTES,
            backups: BACKUP_COUNT,
        }
    }

    /// Journal sans fichier, utile aux tests et a la CLI ponctuelle.
    #[must_use]
    pub fn console_only(level: Level) -> Self {
        Self {
            level,
            file: None,
            console: true,
            max_bytes: MAX_BYTES,
            backups: BACKUP_COUNT,
        }
    }

    /// Journal de test avec des limites reduites.
    #[must_use]
    pub fn for_tests(level: Level, file: PathBuf, max_bytes: u64, backups: u32) -> Self {
        Self {
            level,
            file: Some(file),
            console: false,
            max_bytes,
            backups,
        }
    }

    /// Chemin du fichier, s'il y en a un.
    #[must_use]
    pub fn file(&self) -> Option<&Path> {
        self.file.as_deref()
    }

    /// Niveau actif.
    #[must_use]
    pub fn level(&self) -> Level {
        self.level
    }

    /// Ecrit une ligne si le niveau est suffisant.
    pub fn log(&self, level: Level, name: &str, message: &str) {
        if level < self.level {
            return;
        }
        let now = OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc());
        let stamp = now
            .format(&format_description!("[hour]:[minute]:[second]"))
            .unwrap_or_default();
        let line = format!("{} {} {}: {}", stamp, level.label(), name, message);
        if self.console {
            println!("{line}");
        }
        if let Some(path) = &self.file {
            let _ = append_rotating(path, &line, self.max_bytes, self.backups);
        }
    }

    /// Message d'information.
    pub fn info(&self, name: &str, message: &str) {
        self.log(Level::Info, name, message);
    }

    /// Message de debogage.
    pub fn debug(&self, name: &str, message: &str) {
        self.log(Level::Debug, name, message);
    }

    /// Avertissement.
    pub fn warn(&self, name: &str, message: &str) {
        self.log(Level::Warning, name, message);
    }

    /// Erreur.
    pub fn error(&self, name: &str, message: &str) {
        self.log(Level::Error, name, message);
    }
}

fn append_rotating(path: &Path, line: &str, max_bytes: u64, backups: u32) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let incoming = line.len() as u64 + 1;
    if let Ok(metadata) = fs::metadata(path)
        && metadata.len() + incoming >= max_bytes
    {
        rotate(path, backups)?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(file, "{line}")
}

fn rotate(path: &Path, backups: u32) -> io::Result<()> {
    if backups == 0 {
        let _ = fs::remove_file(path);
        return Ok(());
    }
    let archived = |index: u32| PathBuf::from(format!("{}.{index}", path.display()));
    let _ = fs::remove_file(archived(backups));
    for index in (1..backups).rev() {
        let source = archived(index);
        if source.is_file() {
            let _ = fs::rename(&source, archived(index + 1));
        }
    }
    if path.is_file() {
        fs::rename(path, archived(1))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directory(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("checkmate-log-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("dossier");
        path
    }

    #[test]
    fn ecrit_le_format_python() {
        let dir = directory("format");
        let path = dir.join(LOG_NAME);
        let logger = Logger::for_tests(Level::Info, path.clone(), MAX_BYTES, 5);
        logger.info("checkmate", "demarrage");
        let text = fs::read_to_string(&path).expect("lecture");
        assert!(text.contains(" INFO checkmate: demarrage"));
        assert_eq!(text.len(), text.lines().next().map_or(0, str::len) + 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn respecte_le_niveau() {
        let dir = directory("level");
        let path = dir.join(LOG_NAME);
        let logger = Logger::for_tests(Level::Warning, path.clone(), MAX_BYTES, 5);
        logger.debug("checkmate", "invisible");
        logger.info("checkmate", "invisible");
        logger.warn("checkmate", "visible");
        let text = fs::read_to_string(&path).expect("lecture");
        assert!(!text.contains("invisible"));
        assert!(text.contains("WARNING checkmate: visible"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn tourne_a_la_taille_et_conserve_cinq_archives() {
        let dir = directory("rotation");
        let path = dir.join(LOG_NAME);
        let logger = Logger::for_tests(Level::Info, path.clone(), 120, 5);
        for index in 0..30 {
            logger.info("checkmate", &format!("ligne numero {index}"));
        }
        assert!(path.is_file());
        for index in 1..=5 {
            assert!(
                dir.join(format!("{LOG_NAME}.{index}")).is_file(),
                "archive {index} absente"
            );
        }
        assert!(!dir.join(format!("{LOG_NAME}.6")).exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
