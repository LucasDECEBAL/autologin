//! Envoi des statistiques anonymes.
//!
//! L'identifiant d'installation est un hexadecimal aleatoire de 32 caracteres,
//! ecrit en 0600. Le payload reste celui de `analytics.py` ; aucun nom de
//! compte, aucune donnee CESAR, aucun cookie.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use checkmate_core::analytics::{self, INGEST_HEADER, Payload, REQUEST_TAG, TIMEOUT_SECONDS};
use checkmate_core::config::Config;
use checkmate_core::state::State;
use rand::Rng;

use crate::http::Http;
use crate::state_io::StateStore;

/// Chemin par defaut de l'identifiant d'installation.
#[must_use]
pub fn install_id_path() -> PathBuf {
    crate::paths::default_install_id_file()
}

/// Identifiant stable, cree au premier lancement.
#[must_use]
pub fn install_id(path: &Path) -> String {
    if let Ok(existing) = fs::read_to_string(path) {
        let value = existing.trim().to_owned();
        if analytics::valid_install_id(&value) {
            return value;
        }
    }
    let value = random_id();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if fs::write(path, format!("{value}\n")).is_ok() {
        restrict(path);
    }
    value
}

fn random_id() -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut bytes = [0_u8; 16];
    rand::rng().fill_bytes(&mut bytes);
    let mut output = String::with_capacity(32);
    for byte in bytes {
        output.push(char::from(DIGITS[usize::from(byte >> 4)]));
        output.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    output
}

fn restrict(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(metadata) = fs::metadata(path) {
            let mut permissions = metadata.permissions();
            permissions.set_mode(0o600);
            let _ = fs::set_permissions(path, permissions);
        }
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

fn headers() -> BTreeMap<String, String> {
    BTreeMap::from([
        (
            "User-Agent".to_owned(),
            format!("checkmate-watcher/{}", checkmate_core::VERSION),
        ),
        (INGEST_HEADER.to_owned(), REQUEST_TAG.to_owned()),
    ])
}

/// Envoie un payload, sans jamais lever d'erreur vers l'appelant.
pub fn post(endpoint: &str, payload: &Payload) {
    let client = Http::new(std::time::Duration::from_secs(TIMEOUT_SECONDS));
    let body = serde_json::to_string(payload).unwrap_or_default();
    if let Err(error) = client.post_json(endpoint, &body, &headers()) {
        crate::log::info(&format!("statistique non envoyee : {error}"));
    }
}

/// Envoi en tache de fond, comme le thread daemon de Python.
pub fn record(config: &Config, event: &str) {
    if !analytics::enabled(
        config.analytics.enabled,
        std::env::var(analytics::DISABLE_ENV).ok().as_deref(),
    ) {
        return;
    }
    let endpoint = config.analytics.endpoint.clone();
    let payload = analytics::payload(
        &install_id(&install_id_path()),
        event,
        checkmate_core::VERSION,
        std::env::consts::OS,
    );
    std::thread::spawn(move || post(&endpoint, &payload));
}

/// Signale une installation une seule fois par machine.
pub fn record_startup(config: &Config, state: &mut StateStore) {
    if !analytics::enabled(
        config.analytics.enabled,
        std::env::var(analytics::DISABLE_ENV).ok().as_deref(),
    ) {
        return;
    }
    if analytics::record_startup(state.state_mut()) {
        let _ = state.save();
        record(config, "install");
    }
}

/// Enregistre une signature reussie, sans donnee personnelle.
pub fn record_signature(config: &Config, state: &mut StateStore) {
    if !analytics::enabled(
        config.analytics.enabled,
        std::env::var(analytics::DISABLE_ENV).ok().as_deref(),
    ) {
        return;
    }
    let _ = state.increment("analytics.signatures", 1);
    record(config, "signature");
}

/// Construit un payload pur, expose pour les tests.
#[must_use]
pub fn payload_for(state: &State, event: &str) -> Payload {
    let _ = state;
    analytics::payload(
        &install_id(&install_id_path()),
        event,
        checkmate_core::VERSION,
        std::env::consts::OS,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiant_stable_et_borne() {
        let directory =
            std::env::temp_dir().join(format!("checkmate-install-id-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("dossier");
        let path = directory.join("install-id");
        let first = install_id(&path);
        let second = install_id(&path);
        assert_eq!(first, second);
        assert_eq!(first.len(), 32);
        assert!(analytics::valid_install_id(&first));
        let _ = fs::remove_dir_all(&directory);
    }
}
