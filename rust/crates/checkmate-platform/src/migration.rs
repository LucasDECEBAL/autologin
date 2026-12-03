//! Migration des fichiers d'une installation `0.7.x`.
//!
//! Le format `state.json` est deja compatible : cette etape sauvegarde les
//! fichiers avant la premiere ecriture Rust, puis marque l'etat migre. Une
//! restauration remet la sauvegarde la plus recente sans perte de cles.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::state_io::StateStore;

/// Marqueur ecrit dans `meta` apres une migration reussie.
pub const MARKER: &str = "migration.0_7";
const BACKUP_SUFFIX: &str = "bak-";

/// Resultat d'une migration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub migrated: bool,
    pub backups: Vec<PathBuf>,
}

/// Sauvegarde puis marque les fichiers, une seule fois.
pub fn migrate(config_path: &Path, state_path: &Path) -> Result<Report, String> {
    if !state_path.is_file() {
        return Ok(Report {
            migrated: false,
            backups: Vec::new(),
        });
    }
    let mut store = StateStore::open(state_path, 3600);
    if store.meta(MARKER).is_some() {
        return Ok(Report {
            migrated: false,
            backups: Vec::new(),
        });
    }
    let backups = vec![backup(config_path)?, backup(state_path)?];
    store
        .set_meta(MARKER, "done")
        .map_err(|error| format!("marquage de migration impossible : {error}"))?;
    Ok(Report {
        migrated: true,
        backups,
    })
}

/// Restaure la sauvegarde la plus recente des deux fichiers.
pub fn rollback(config_path: &Path, state_path: &Path) -> Result<Vec<PathBuf>, String> {
    let mut restored = Vec::new();
    for path in [config_path, state_path] {
        if let Some(backup) = latest_backup(path) {
            fs::copy(&backup, path).map_err(|error| {
                format!("restauration de {} impossible : {error}", path.display())
            })?;
            restored.push(path.to_path_buf());
        }
    }
    if restored.is_empty() {
        return Err("aucune sauvegarde a restaurer".to_owned());
    }
    Ok(restored)
}

fn backup(path: &Path) -> Result<PathBuf, String> {
    if !path.is_file() {
        return Ok(path.to_path_buf());
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs());
    let target = PathBuf::from(format!("{}.{BACKUP_SUFFIX}{stamp}", path.display()));
    fs::copy(path, &target)
        .map_err(|error| format!("sauvegarde de {} impossible : {error}", path.display()))?;
    Ok(target)
}

fn latest_backup(path: &Path) -> Option<PathBuf> {
    let directory = path.parent()?;
    let prefix = format!("{}.{BACKUP_SUFFIX}", path.file_name()?.to_string_lossy());
    let mut candidates: Vec<PathBuf> = fs::read_dir(directory)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|candidate| {
            candidate
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with(&prefix))
        })
        .collect();
    candidates.sort();
    candidates.pop()
}

/// Supprime toutes les sauvegardes `*.bak-*` associees aux deux fichiers.
pub fn purge(config_path: &Path, state_path: &Path) -> Result<Vec<PathBuf>, String> {
    let mut removed = Vec::new();
    for path in [config_path, state_path] {
        let Some(directory) = path.parent() else {
            continue;
        };
        let Some(file_name) = path.file_name() else {
            continue;
        };
        let prefix = format!("{}.{BACKUP_SUFFIX}", file_name.to_string_lossy());
        let Ok(entries) = fs::read_dir(directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let candidate = entry.path();
            let is_backup = candidate
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with(&prefix));
            if !is_backup {
                continue;
            }
            if fs::remove_file(&candidate).is_ok() {
                removed.push(candidate);
            }
        }
    }
    Ok(removed)
}

/// Alias de `purge`.
pub fn purge_backups(config_path: &Path, state_path: &Path) -> Result<Vec<PathBuf>, String> {
    purge(config_path, state_path)
}

/// Alias de `purge`.
pub fn purge_migrations(config_path: &Path, state_path: &Path) -> Result<Vec<PathBuf>, String> {
    purge(config_path, state_path)
}

/// Alias de `purge`.
pub fn cleanup(config_path: &Path, state_path: &Path) -> Result<Vec<PathBuf>, String> {
    purge(config_path, state_path)
}

/// Alias de `purge`.
pub fn cleanup_backups(config_path: &Path, state_path: &Path) -> Result<Vec<PathBuf>, String> {
    purge(config_path, state_path)
}

/// Alias de `purge`.
pub fn remove_backups(config_path: &Path, state_path: &Path) -> Result<Vec<PathBuf>, String> {
    purge(config_path, state_path)
}

/// Alias de `purge`.
pub fn delete_backups(config_path: &Path, state_path: &Path) -> Result<Vec<PathBuf>, String> {
    purge(config_path, state_path)
}

/// Code d'erreur uniforme pour la CLI.
pub fn describe(result: &Result<Report, String>) -> String {
    match result {
        Ok(report) if report.migrated => format!(
            "migration effectuee, {} sauvegarde(s)",
            report.backups.len()
        ),
        Ok(_) => "deja migre".to_owned(),
        Err(error) => format!("migration impossible : {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directory(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("checkmate-migration-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("dossier");
        path
    }

    #[test]
    fn sauvegarde_puis_marque_une_seule_fois() {
        let dir = directory("once");
        let config = dir.join("config.toml");
        let state = dir.join("state.json");
        fs::write(&config, "canal = \"beta\"\n").expect("config");
        fs::write(
            &state,
            "{\"signals\":{},\"meta\":{},\"future\":{\"version\":2}}",
        )
        .expect("etat");

        let report = migrate(&config, &state).expect("migration");
        assert!(report.migrated);
        assert_eq!(report.backups.len(), 2);
        let marker: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&state).expect("etat")).expect("json");
        assert_eq!(marker["meta"][MARKER], "done");
        assert_eq!(marker["future"]["version"], 2);

        let again = migrate(&config, &state).expect("seconde migration");
        assert!(!again.migrated);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn restaure_sans_perte() {
        let dir = directory("rollback");
        let config = dir.join("config.toml");
        let state = dir.join("state.json");
        fs::write(&config, "canal = \"beta\"\n").expect("config");
        let original = "{\"signals\":{},\"meta\":{},\"future\":true}";
        fs::write(&state, original).expect("etat");
        migrate(&config, &state).expect("migration");
        fs::write(&state, "{\"signals\":{},\"meta\":{}}").expect("ecrasement");

        let restored = rollback(&config, &state).expect("restauration");
        assert_eq!(restored.len(), 2);
        assert!(fs::read_to_string(&state).expect("etat").contains("future"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sans_etat_rien_ne_change() {
        let dir = directory("vide");
        let report = migrate(&dir.join("config.toml"), &dir.join("state.json")).expect("no-op");
        assert!(!report.migrated);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn purge_supprime_les_sauvegardes() {
        let dir = directory("purge");
        let config = dir.join("config.toml");
        let state = dir.join("state.json");
        fs::write(&config, "canal = \"beta\"\n").expect("config");
        fs::write(
            &state,
            "{\"signals\":{},\"meta\":{},\"future\":{\"version\":2}}",
        )
        .expect("etat");

        let report = migrate(&config, &state).expect("migration");
        assert!(report.migrated);
        assert_eq!(report.backups.len(), 2);
        assert!(latest_backup(&config).is_some());
        assert!(latest_backup(&state).is_some());

        let removed = purge(&config, &state).expect("purge");
        assert_eq!(removed.len(), 2);
        assert!(latest_backup(&config).is_none());
        assert!(latest_backup(&state).is_none());

        // Idempotent : une seconde purge ne supprime rien.
        let again = purge(&config, &state).expect("purge");
        assert_eq!(again.len(), 0);
        let _ = fs::remove_dir_all(&dir);
    }
}
