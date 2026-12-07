//! Lecture et ecriture de `state.json`, avec les memes regles que `state.py`.
//!
//! Le fichier reste en JSON indente de deux espaces. L'ecriture passe par un
//! temporaire voisin puis un remplacement, comme Python, pour qu'une coupure ne
//! laisse jamais un etat tronque.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use checkmate_core::state::State;
use serde_json::Value;

/// Etat persistant adosse a un fichier.
#[derive(Debug)]
pub struct StateStore {
    path: PathBuf,
    ttl: i64,
    state: State,
}

/// Instant courant en secondes depuis l'epoque.
#[must_use]
pub fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |duration| duration.as_secs_f64())
}

impl StateStore {
    /// Ouvre le fichier, en repartant d'un etat vide s'il est illisible.
    #[must_use]
    pub fn open(path: impl Into<PathBuf>, ttl: i64) -> Self {
        let path = path.into();
        let state = read(&path).unwrap_or_else(|error| {
            crate::log::warn(&format!("etat illisible, reinitialisation : {error}"));
            State::default()
        });
        Self { path, ttl, state }
    }

    /// Chemin du fichier.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// TTL applique aux signaux.
    #[must_use]
    pub fn ttl(&self) -> i64 {
        self.ttl
    }

    /// Etat en lecture.
    #[must_use]
    pub fn state(&self) -> &State {
        &self.state
    }

    /// Etat en ecriture, sans sauvegarde automatique.
    pub fn state_mut(&mut self) -> &mut State {
        &mut self.state
    }

    /// Recharge depuis le disque.
    pub fn reload(&mut self) -> io::Result<()> {
        self.state = read(&self.path)?;
        Ok(())
    }

    /// Ecrit l'etat de facon atomique.
    pub fn save(&self) -> io::Result<()> {
        write(&self.path, &self.state.to_json())
    }

    /// Le signal est recent.
    #[must_use]
    pub fn seen(&self, key: &str) -> bool {
        self.state.seen(key, now(), self.ttl)
    }

    /// Marque un signal et sauvegarde.
    pub fn mark(&mut self, key: &str) -> io::Result<()> {
        self.state.mark(key, now(), self.ttl);
        self.save()
    }

    /// Lit une metadonnee.
    #[must_use]
    pub fn meta(&self, key: &str) -> Option<&str> {
        self.state.meta(key)
    }

    /// Ecrit une metadonnee et sauvegarde.
    pub fn set_meta(&mut self, key: &str, value: impl Into<String>) -> io::Result<()> {
        self.state.set_meta(key, value);
        self.save()
    }

    /// Valeur JSON hors format historique.
    #[must_use]
    pub fn extra(&self, key: &str) -> Option<&Value> {
        self.state.extra(key)
    }

    /// Ecrit une valeur JSON hors format historique et sauvegarde.
    pub fn set_extra(&mut self, key: &str, value: Value) -> io::Result<()> {
        self.state.set_extra(key, value);
        self.save()
    }

    /// Ecrit une valeur JSON en repartant de la derniere version du disque.
    ///
    /// Cette fusion ciblee reduit la fenetre de perte quand un autre processus
    /// (par exemple `checkmate mark-signed`) a modifie l'etat pendant une
    /// requete reseau ou l'envoi d'une notification.
    pub fn set_extra_merged(&mut self, key: &str, value: Value) -> io::Result<()> {
        self.reload()?;
        self.state.set_extra(key, value);
        self.save()
    }

    /// Efface une metadonnee et sauvegarde.
    pub fn remove_meta(&mut self, key: &str) -> io::Result<()> {
        self.state.remove_meta(key);
        self.save()
    }

    /// Compteur stocke dans `meta`.
    #[must_use]
    pub fn counter(&self, key: &str) -> i64 {
        self.state.counter(key)
    }

    /// Incremente un compteur et sauvegarde.
    pub fn increment(&mut self, key: &str, amount: i64) -> io::Result<()> {
        self.state.increment(key, amount);
        self.save()
    }

    /// Le creneau a deja ete traite.
    #[must_use]
    pub fn window_done(&self, key: &str) -> bool {
        self.state.window_done(key)
    }

    /// Motif d'un creneau termine.
    #[must_use]
    pub fn window_reason(&self, key: &str) -> Option<&str> {
        self.state.window_reason(key)
    }

    /// Marque un creneau et sauvegarde.
    pub fn mark_window(&mut self, key: &str, reason: &str) -> Result<(), String> {
        self.state.mark_window(key, now(), reason)?;
        self.save().map_err(|error| error.to_string())
    }

    /// Enregistre une signature faite a la main sur CESAR.
    ///
    /// Le creneau courant est marque comme signe pour ne plus redemander, et
    /// l'horodatage reste distinct des signatures automatiques.
    pub fn mark_manual_signed(&mut self, window: Option<&str>, stamp: &str) -> Result<(), String> {
        if let Some(window) = window {
            self.state.mark_window(window, now(), "signed")?;
        }
        self.state.set_meta("last_signed_at", stamp.to_owned());
        self.state.set_meta("last_manual_sign_at", stamp.to_owned());
        self.state.increment("stats.manual_signed", 1);
        self.save().map_err(|error| error.to_string())
    }
}

fn read(path: &Path) -> io::Result<State> {
    if !path.is_file() {
        return Ok(State::default());
    }
    let text = fs::read_to_string(path)?;
    State::from_json(&text).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

fn write(path: &Path, payload: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, payload)?;
    set_private(&temporary)?;
    replace(&temporary, path)?;
    Ok(())
}

#[cfg(unix)]
fn set_private(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let mut permissions = fs::metadata(path)?.permissions();
    permissions.set_mode(0o600);
    fs::set_permissions(path, permissions)
}

#[cfg(not(unix))]
#[allow(clippy::unnecessary_wraps)]
fn set_private(_path: &Path) -> io::Result<()> {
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
    use checkmate_core::state::DEFAULT_TTL;

    fn directory(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("checkmate-state-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("dossier");
        path
    }

    #[test]
    fn relit_un_etat_ecrit_par_python() {
        let dir = directory("python");
        let path = dir.join("state.json");
        fs::write(
            &path,
            "{\n  \"signals\": {\n    \"x\": 1700000000.0\n  },\n  \"meta\": {\n    \"broadcast.last_id\": \"4\"\n  },\n  \"future\": true\n}",
        )
        .expect("ecriture");
        let store = StateStore::open(&path, DEFAULT_TTL);
        assert!(store.state().signals().contains_key("x"));
        assert_eq!(store.meta("broadcast.last_id"), Some("4"));
        store.save().expect("sauvegarde");
        let text = fs::read_to_string(&path).expect("lecture");
        assert!(text.contains("\"future\": true"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn l_etat_est_prive() {
        use std::os::unix::fs::PermissionsExt;

        let dir = directory("private");
        let path = dir.join("state.json");
        let mut store = StateStore::open(&path, DEFAULT_TTL);
        store.set_meta("cle", "valeur").expect("meta");
        let mode = fs::metadata(&path).expect("metadata").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn un_fichier_casse_ne_bloque_pas() {
        let dir = directory("broken");
        let path = dir.join("state.json");
        fs::write(&path, "{pas du json").expect("ecriture");
        let store = StateStore::open(&path, DEFAULT_TTL);
        assert_eq!(store.state(), &State::default());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn compteurs_et_creneaux_passent_par_le_disque() {
        let dir = directory("counters");
        let path = dir.join("state.json");
        let mut store = StateStore::open(&path, DEFAULT_TTL);
        store.increment("signatures", 1).expect("compteur");
        store
            .mark_window("2026-11-16#0", "absent")
            .expect("creneau");
        let reloaded = StateStore::open(&path, DEFAULT_TTL);
        assert_eq!(reloaded.counter("signatures"), 1);
        assert_eq!(reloaded.window_reason("2026-11-16#0"), Some("absent"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn une_signature_manuelle_marque_le_creneau() {
        let dir = directory("manual");
        let path = dir.join("state.json");
        let mut store = StateStore::open(&path, DEFAULT_TTL);
        store
            .mark_manual_signed(Some("2026-11-16#1"), "2026-11-16T13:30:00")
            .expect("signature manuelle");
        let reloaded = StateStore::open(&path, DEFAULT_TTL);
        assert!(reloaded.window_done("2026-11-16#1"));
        assert_eq!(reloaded.window_reason("2026-11-16#1"), Some("signed"));
        assert_eq!(reloaded.meta("last_signed_at"), Some("2026-11-16T13:30:00"));
        assert_eq!(reloaded.counter("stats.manual_signed"), 1);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn reload_voit_un_marquage_ecrit_par_un_autre_processus() {
        let dir = directory("reload");
        let path = dir.join("state.json");
        let mut engine = StateStore::open(&path, DEFAULT_TTL);
        let mut action = StateStore::open(&path, DEFAULT_TTL);
        action
            .mark_manual_signed(Some("2026-11-16#1"), "2026-11-16T13:30:00")
            .expect("signature manuelle");
        assert!(!engine.window_done("2026-11-16#1"));
        engine.reload().expect("relecture");
        assert!(engine.window_done("2026-11-16#1"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn une_fusion_ciblee_conserve_le_marquage_concurrent() {
        let dir = directory("merge");
        let path = dir.join("state.json");
        let mut engine = StateStore::open(&path, DEFAULT_TTL);
        let mut action = StateStore::open(&path, DEFAULT_TTL);
        action
            .mark_manual_signed(Some("2026-11-16#1"), "2026-11-16T13:30:00")
            .expect("signature manuelle");
        // `engine` n'a pas encore vu le marquage : la fusion doit le conserver.
        engine
            .set_extra_merged("grades", serde_json::json!({"initialized": true}))
            .expect("fusion");
        let reloaded = StateStore::open(&path, DEFAULT_TTL);
        assert!(reloaded.window_done("2026-11-16#1"));
        assert_eq!(
            reloaded.extra("grades"),
            Some(&serde_json::json!({"initialized": true}))
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
