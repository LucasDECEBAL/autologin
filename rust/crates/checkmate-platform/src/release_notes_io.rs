//! Resumes de version embarques a la compilation.
//!
//! Le fichier `assets/release_notes.json` est la source unique des resumes lus
//! par le binaire.

use serde_json::Value;

use checkmate_core::release_notes::{self, dismiss_release_celebration};
use checkmate_core::state::State;

const NOTES_JSON: &str = include_str!("../assets/release_notes.json");

/// Contenu complet des resumes, ou objet vide si le fichier est invalide.
#[must_use]
pub fn notes() -> Value {
    serde_json::from_str(NOTES_JSON).unwrap_or_else(|_| Value::Object(serde_json::Map::new()))
}

/// Resume d'une version, au format Python.
#[must_use]
pub fn note(version: &str) -> Option<Value> {
    release_notes::release_note(&notes(), version).cloned()
}

/// Met a jour la derniere version vue et rend le resume a afficher.
pub fn prepare_celebration(state: &mut State, current_version: &str) -> Option<Value> {
    release_notes::prepare_release_celebration(state, &notes(), current_version)
}

/// Memorise la fermeture de la fenetre.
pub fn dismiss(state: &mut State, version: &str) {
    dismiss_release_celebration(state, version);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_resume_0_7_0_est_disponible() {
        let note = note("0.7.0").expect("resume");
        assert_eq!(note["version"], "0.7.0");
        assert_eq!(note["features"].as_array().map(Vec::len), Some(6));
        assert_eq!(note["features"][5]["title"], "Des messages de l'équipe");
    }

    #[test]
    fn le_resume_1_0_rc_est_disponible() {
        let note = note("1.0.0-rc.1").expect("resume");
        assert_eq!(note["version"], "1.0.0-rc.1");
        assert_eq!(note["metrics"].as_array().map(Vec::len), Some(3));
        assert_eq!(note["features"].as_array().map(Vec::len), Some(7));
    }

    #[test]
    fn le_resume_1_0_0_est_disponible() {
        let note = note("1.0.0").expect("resume");
        assert_eq!(note["version"], "1.0.0");
        assert_eq!(note["features"].as_array().map(Vec::len), Some(8));
    }

    #[test]
    fn version_inconnue_sans_resume() {
        assert!(note("1.0.1").is_none());
    }
}
