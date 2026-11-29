//! Compteurs d'usage anonymes : construction du payload et opt-out.
//!
//! Port de `watcher/src/checkmate_watcher/analytics.py` pour les regles pures.
//! Aucune donnee CESAR, aucun identifiant de compte, aucune adresse IP. Seul un
//! identifiant d'installation aleatoire compte les utilisateurs uniques.

use serde::Serialize;

use crate::state::State;

/// Endpoint de collecte.
pub const DEFAULT_ENDPOINT: &str = "https://main.mprnl.fr/cm-stats/api/event";
/// Variable d'environnement qui desactive l'envoi.
pub const DISABLE_ENV: &str = "CHECKMATE_ANALYTICS";
/// Valeur publique envoyee dans l'en-tete d'ingestion.
pub const REQUEST_TAG: &str = "checkmate-stats-public-ingest";
/// Nom de l'en-tete d'ingestion.
pub const INGEST_HEADER: &str = "X-CheckMate-Key";
/// Delai d'envoi, en secondes.
pub const TIMEOUT_SECONDS: u64 = 5;
/// Cle d'etat qui garantit un seul envoi d'installation.
pub const INSTALL_SENT_KEY: &str = "analytics.install_sent";

/// Evenement envoye au collecteur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Payload {
    pub install: String,
    pub event: String,
    pub version: String,
    pub os: String,
}

/// Nom de plateforme normalise, comme `analytics._platform_name`.
#[must_use]
pub fn platform_name(system: &str) -> &'static str {
    match system.to_lowercase().as_str() {
        "windows" => "windows",
        "darwin" | "macos" => "macos",
        "linux" => "linux",
        _ => "other",
    }
}

/// Desactivation par variable d'environnement ou par configuration.
#[must_use]
pub fn enabled(config_enabled: bool, environment: Option<&str>) -> bool {
    if environment.is_some_and(|value| {
        matches!(
            value.trim().to_lowercase().as_str(),
            "0" | "false" | "non" | "off"
        )
    }) {
        return false;
    }
    config_enabled
}

/// Un identifiant d'installation est valide entre 8 et 64 caracteres.
#[must_use]
pub fn valid_install_id(value: &str) -> bool {
    (8..=64).contains(&value.len())
}

/// Construit le payload, cle par cle comme Python.
#[must_use]
pub fn payload(install: &str, event: &str, version: &str, system: &str) -> Payload {
    Payload {
        install: install.to_owned(),
        event: event.to_owned(),
        version: version.to_owned(),
        os: platform_name(system).to_owned(),
    }
}

/// Enregistre l'installation une seule fois et dit si l'envoi doit partir.
pub fn record_startup(state: &mut State) -> bool {
    if state.meta(INSTALL_SENT_KEY) == Some("1") {
        return false;
    }
    state.set_meta(INSTALL_SENT_KEY, "1");
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payload_sans_identite() {
        let value =
            serde_json::to_value(payload("abc12345", "install", "1.0.0", "linux")).expect("json");
        assert_eq!(value["install"], "abc12345");
        assert_eq!(value["event"], "install");
        assert_eq!(value["version"], "1.0.0");
        assert_eq!(value["os"], "linux");
        assert!(value.get("username").is_none());
    }

    #[test]
    fn opt_out_respecte() {
        assert!(!enabled(true, Some("0")));
        assert!(!enabled(true, Some("off")));
        assert!(enabled(true, None));
        assert!(!enabled(false, None));
    }

    #[test]
    fn installation_envoyee_une_seule_fois() {
        let mut state = State::default();
        assert!(record_startup(&mut state));
        assert!(!record_startup(&mut state));
    }

    #[test]
    fn identifiant_borne() {
        assert!(!valid_install_id("court"));
        assert!(valid_install_id("0123456789abcdef0123456789abcdef"));
        assert!(!valid_install_id(&"a".repeat(65)));
    }
}
