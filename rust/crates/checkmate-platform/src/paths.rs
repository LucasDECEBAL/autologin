//! Emplacements des fichiers, alignes sur `platformdirs` cote Python.
//!
//! Les chemins doivent rester identiques a `watcher/src/checkmate_watcher/paths.py`
//! tant que Python et Rust partagent les fichiers. Les differences de systeme
//! reproduisent `platformdirs` : `~/.config`, `~/.local/share`,
//! `~/.local/state/<app>/log` sous Linux, `%LOCALAPPDATA%` sous Windows,
//! `~/Library/Logs` sous macOS.

use std::path::PathBuf;

/// Nom de dossier utilise par l'application.
pub const APP_NAME: &str = "checkmate-watcher";

/// Racine des fichiers de configuration.
#[must_use]
pub fn config_dir() -> PathBuf {
    crate::config_dir().unwrap_or_else(|| home().join(".config").join(APP_NAME))
}

/// Racine des donnees persistantes.
#[must_use]
pub fn data_dir() -> PathBuf {
    crate::data_dir().unwrap_or_else(|| home().join(".local/share").join(APP_NAME))
}

/// Racine des journaux.
#[must_use]
pub fn log_dir() -> PathBuf {
    crate::log_dir().unwrap_or_else(|| home().join(".local/state").join(APP_NAME).join("log"))
}

/// Fichier de configuration principal.
#[must_use]
pub fn default_config_path() -> PathBuf {
    config_dir().join("config.toml")
}

/// Signature enregistree.
#[must_use]
pub fn default_signature_path() -> PathBuf {
    config_dir().join("signature.json")
}

/// Profil du navigateur.
#[must_use]
pub fn default_profile_dir() -> PathBuf {
    data_dir().join("profile")
}

/// Etat persistant.
#[must_use]
pub fn default_state_file() -> PathBuf {
    data_dir().join("state.json")
}

/// Cookies HTTP du transport CESAR.
#[must_use]
pub fn default_http_cookies_file() -> PathBuf {
    data_dir().join("http-cookies.json")
}

/// Historique local de la veille du soir.
#[must_use]
pub fn default_history_file() -> PathBuf {
    data_dir().join("history.json")
}

/// Cache des selecteurs distants.
#[must_use]
pub fn default_selectors_cache_file() -> PathBuf {
    data_dir().join("selectors-cache.json")
}

/// Journal tournant du moteur.
#[must_use]
pub fn default_log_file() -> PathBuf {
    log_dir().join("checkmate-watcher.log")
}

/// Dossier des archives de mise a jour.
#[must_use]
pub fn default_update_dir() -> PathBuf {
    data_dir().join("updates")
}

/// Identifiant anonyme d'installation.
#[must_use]
pub fn default_install_id_file() -> PathBuf {
    data_dir().join("install-id")
}

/// Cache court des releases GitHub.
#[must_use]
pub fn default_releases_cache_file() -> PathBuf {
    data_dir().join("releases-cache.json")
}

/// Dossier des traces de signature jointes au support.
#[must_use]
pub fn default_diagnostics_dir() -> PathBuf {
    data_dir().join("diagnostics")
}

/// Racine des Chrome for Testing telecharges.
#[must_use]
pub fn default_chromium_dir() -> PathBuf {
    data_dir().join("chromium")
}

/// Dossier des archives de support.
#[must_use]
pub fn default_support_dir() -> PathBuf {
    data_dir().join("support")
}

/// Bureau de l'utilisateur, ou dossier de donnees s'il n'existe pas.
#[must_use]
pub fn desktop_dir() -> PathBuf {
    dirs::desktop_dir().unwrap_or_else(data_dir)
}

/// Repli chiffre du trousseau.
#[must_use]
pub fn default_credentials_fallback_file() -> PathBuf {
    data_dir().join("credentials-fallback.bin")
}

/// Dossier personnel de l'utilisateur, ou `.` si inconnu.
#[must_use]
pub fn home() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

/// Valeurs par defaut fournies au chargement pur de la configuration.
#[must_use]
pub fn config_defaults() -> checkmate_core::config::DefaultPaths {
    checkmate_core::config::DefaultPaths {
        home: home(),
        profile_dir: default_profile_dir(),
        state_file: default_state_file(),
        http_cookies_file: default_http_cookies_file(),
        signature_file: default_signature_path(),
        history_file: default_history_file(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_chemins_se_terminent_par_les_bons_noms() {
        assert_eq!(
            default_config_path()
                .file_name()
                .and_then(|name| name.to_str()),
            Some("config.toml")
        );
        assert_eq!(
            default_state_file()
                .file_name()
                .and_then(|name| name.to_str()),
            Some("state.json")
        );
        assert!(default_log_file().ends_with("checkmate-watcher.log"));
    }
}
