//! Stockage du mot de passe CESAR dans le trousseau du systeme.
//!
//! Secret Service sous Linux, Credential Manager sous Windows et Keychain sous
//! macOS, via la crate `keyring`. Aucun mot de passe n'est journalise.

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

/// Lit un mot de passe.
#[must_use]
pub fn get_password(service: &str, username: &str) -> Option<String> {
    let entry = entry(service, username).ok()?;
    entry.get_password().ok().filter(|value| !value.is_empty())
}

/// Ecrit un mot de passe et verifie la relecture.
pub fn set_password(service: &str, username: &str, password: &str) -> bool {
    let Ok(entry) = entry(service, username) else {
        return false;
    };
    entry.set_password(password).is_ok() && entry.get_password().ok().as_deref() == Some(password)
}

/// Supprime un mot de passe.
pub fn delete_password(service: &str, username: &str) -> bool {
    entry(service, username)
        .and_then(|entry| entry.delete_credential())
        .is_ok()
}
