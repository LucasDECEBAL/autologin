//! Erreur du navigateur, sans secret et lisible par l'utilisateur.

use std::fmt;

/// Panne de telechargement, de lancement ou de pilotage du navigateur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserError(pub String);

impl BrowserError {
    /// Construit une erreur depuis un message.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for BrowserError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for BrowserError {}

impl From<String> for BrowserError {
    fn from(message: String) -> Self {
        Self(message)
    }
}

impl From<&str> for BrowserError {
    fn from(message: &str) -> Self {
        Self(message.to_owned())
    }
}

/// Marqueurs d'une fenetre ou d'un navigateur deja ferme.
///
/// Chromiumoxide remonte ces messages quand la cible disparait pendant une
/// commande. Les traduire en erreur dediee permet de distinguer un utilisateur
/// qui a ferme la fenetre d'une vraie panne du site.
pub const CLOSED_MARKERS: [&str; 7] = [
    "target closed",
    "browser closed",
    "browser has been closed",
    "connection closed",
    "channel closed",
    "session closed",
    "websocket is closed",
];

/// Vrai si l'erreur signale un navigateur ferme pendant l'action.
#[must_use]
pub fn is_closed(message: &str) -> bool {
    let lowered = message.to_lowercase();
    CLOSED_MARKERS.iter().any(|marker| lowered.contains(marker))
}

/// Erreur de signature, avec le cas « navigateur ferme » isole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignError {
    pub message: String,
    pub browser_closed: bool,
}

impl SignError {
    /// Erreur ordinaire.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            browser_closed: false,
        }
    }

    /// Erreur causee par une fermeture du navigateur.
    #[must_use]
    pub fn closed() -> Self {
        Self {
            message: "navigateur ferme pendant la signature".to_owned(),
            browser_closed: true,
        }
    }

    /// Convertit une erreur de pilotage en erreur de signature.
    #[must_use]
    pub fn from_browser(error: &BrowserError) -> Self {
        if is_closed(&error.0) {
            Self::closed()
        } else {
            Self::new(error.0.clone())
        }
    }
}

impl fmt::Display for SignError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for SignError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detecte_une_fermeture() {
        assert!(is_closed("Target closed"));
        assert!(is_closed("Browser has been closed"));
        assert!(!is_closed("canvas de signature sans dimensions"));
        assert!(SignError::from_browser(&BrowserError::new("Target closed")).browser_closed);
        assert!(!SignError::from_browser(&BrowserError::new("timeout")).browser_closed);
    }
}
