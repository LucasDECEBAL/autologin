//! Stockage du mot de passe CESAR.
//!
//! Ordre de preference : Secret Service sous Linux, Credential Manager sous
//! Windows, Keychain sous macOS, via la crate `keyring`. Si le trousseau est
//! absent ou verrouille, un repli local chiffre prend le relais.
//!
//! Le repli derive sa cle de l'identifiant de la machine et du compte, puis
//! chiffre un petit dictionnaire avec ChaCha20-Poly1305. Il protege contre une
//! lecture accidentelle du fichier, pas contre un attaquant qui execute deja du
//! code sous le meme compte. Ce compromis est documente dans le guide.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use rand::Rng;
use sha2::{Digest, Sha256};

use crate::paths;

/// Service par defaut, identique au Python.
pub const DEFAULT_SERVICE: &str = "checkmate-watcher";

fn entry(service: &str, username: &str) -> Result<keyring::Entry, keyring::Error> {
    keyring::Entry::new(service, username)
}

/// Un trousseau repond au moins a la construction d'une entree.
#[must_use]
pub fn keyring_available() -> bool {
    entry(DEFAULT_SERVICE, "probe").is_ok()
}

/// Lit un mot de passe, trousseau d'abord, repli chiffre ensuite.
#[must_use]
pub fn get_password(service: &str, username: &str) -> Option<String> {
    if let Ok(entry) = entry(service, username)
        && let Ok(value) = entry.get_password()
        && !value.is_empty()
    {
        return Some(value);
    }
    fallback_get(service, username)
}

/// Emplacement qui a accepte le mot de passe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreTarget {
    /// Trousseau du systeme.
    Keyring,
    /// Repli local chiffre.
    Fallback,
}

/// Ecrit un mot de passe et indique l'emplacement retenu.
///
/// Le trousseau est essaye d'abord ; s'il refuse l'ecriture, le repli chiffre
/// prend le relais. Rend `None` si aucune source n'a accepte la valeur.
pub fn store_password(service: &str, username: &str, password: &str) -> Option<StoreTarget> {
    if let Ok(entry) = entry(service, username)
        && entry.set_password(password).is_ok()
        && entry.get_password().ok().as_deref() == Some(password)
    {
        let _ = fallback_delete(service, username);
        return Some(StoreTarget::Keyring);
    }
    fallback_set(service, username, password)
        .ok()
        .map(|()| StoreTarget::Fallback)
}

/// Ecrit un mot de passe. Rend `true` si une source a accepte la valeur.
pub fn set_password(service: &str, username: &str, password: &str) -> bool {
    store_password(service, username, password).is_some()
}

/// Supprime un mot de passe des deux sources.
pub fn delete_password(service: &str, username: &str) -> bool {
    let keyring_ok = entry(service, username)
        .and_then(|entry| entry.delete_credential())
        .is_ok();
    let fallback_ok = fallback_delete(service, username).is_ok();
    keyring_ok || fallback_ok
}

fn fallback_path() -> PathBuf {
    paths::default_credentials_fallback_file()
}

fn machine_seed() -> Vec<u8> {
    let machine = fs::read_to_string("/etc/machine-id")
        .or_else(|_| fs::read_to_string("/var/lib/dbus/machine-id"))
        .unwrap_or_else(|_| {
            std::env::var("COMPUTERNAME")
                .or_else(|_| std::env::var("HOSTNAME"))
                .unwrap_or_else(|_| "checkmate".to_owned())
        });
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_else(|_| "utilisateur".to_owned());
    format!("{machine}\u{1f}{user}\u{1f}{DEFAULT_SERVICE}").into_bytes()
}

fn fallback_key() -> [u8; 32] {
    Sha256::digest(machine_seed()).into()
}

fn cipher() -> ChaCha20Poly1305 {
    ChaCha20Poly1305::new(&Key::from(fallback_key()))
}

fn nonce(bytes: &[u8]) -> Nonce {
    let mut value = [0_u8; 12];
    value.copy_from_slice(&bytes[..12]);
    Nonce::from(value)
}

fn read_store(path: &Path) -> BTreeMap<String, String> {
    let Ok(bytes) = fs::read(path) else {
        return BTreeMap::new();
    };
    if bytes.len() <= 12 {
        return BTreeMap::new();
    }
    let (nonce_bytes, ciphertext) = bytes.split_at(12);
    let Ok(plaintext) = cipher().decrypt(&nonce(nonce_bytes), ciphertext) else {
        return BTreeMap::new();
    };
    serde_json::from_slice(&plaintext).unwrap_or_default()
}

fn write_store(path: &Path, store: &BTreeMap<String, String>) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let plaintext = serde_json::to_vec(store).unwrap_or_default();
    let mut nonce_bytes = [0_u8; 12];
    rand::rng().fill_bytes(&mut nonce_bytes);
    let nonce_value = Nonce::from(nonce_bytes);
    let encrypted = cipher()
        .encrypt(&nonce_value, plaintext.as_slice())
        .map_err(|_| std::io::Error::other("chiffrement du repli impossible"))?;
    let mut payload = nonce_bytes.to_vec();
    payload.extend_from_slice(&encrypted);
    let temporary = path.with_extension("bin.tmp");
    fs::write(&temporary, &payload)?;
    restrict_permissions(&temporary);
    replace(&temporary, path)?;
    restrict_permissions(path);
    Ok(())
}

fn replace(temporary: &Path, target: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        if target.exists() {
            fs::remove_file(target)?;
        }
    }
    fs::rename(temporary, target)
}

fn store_key(service: &str, username: &str) -> String {
    format!("{service}\u{1f}{username}")
}

fn fallback_get(service: &str, username: &str) -> Option<String> {
    read_store(&fallback_path())
        .get(&store_key(service, username))
        .cloned()
}

fn fallback_set(service: &str, username: &str, password: &str) -> std::io::Result<()> {
    let path = fallback_path();
    let mut store = read_store(&path);
    store.insert(store_key(service, username), password.to_owned());
    write_store(&path, &store)
}

fn fallback_delete(service: &str, username: &str) -> std::io::Result<()> {
    let path = fallback_path();
    if !path.is_file() {
        return Ok(());
    }
    let mut store = read_store(&path);
    store.remove(&store_key(service, username));
    write_store(&path, &store)
}

fn restrict_permissions(path: &Path) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_repli_chiffre_fait_un_aller_retour() {
        let directory =
            std::env::temp_dir().join(format!("checkmate-credentials-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("dossier");
        let path = directory.join("credentials.bin");
        let mut store = BTreeMap::new();
        store.insert(store_key("service", "eleve"), "secret".to_owned());
        write_store(&path, &store).expect("ecriture");
        let bytes = fs::read(&path).expect("lecture");
        assert!(!bytes.windows(6).any(|window| window == b"secret"));
        assert_eq!(
            read_store(&path).get(&store_key("service", "eleve")),
            Some(&"secret".to_owned())
        );
        let _ = fs::remove_dir_all(&directory);
    }
}
