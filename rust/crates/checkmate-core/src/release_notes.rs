//! Resumes versionnes affiches apres les mises a jour stables importantes.
//!
//! Le contenu vit dans `checkmate-platform/assets/release_notes.json` ; la
//! lecture du fichier est faite par la couche plateforme.

use serde_json::Value;

use crate::state::State;
use crate::updates::parse_version;

/// Derniere version vue par l'application.
pub const LAST_VERSION_KEY: &str = "app.last_version";
/// Version dont la fenetre des nouveautes a ete fermee.
pub const CELEBRATED_VERSION_KEY: &str = "release.celebrated_version";
/// Resume en attente d'affichage, stocke en JSON dans l'etat.
pub const PENDING_NOTE_KEY: &str = "release.pending_note";

/// Vrai si le passage merite d'ouvrir la fenetre des nouveautes.
#[must_use]
pub fn is_significant_update(previous: &str, current: &str) -> bool {
    let (Some(before), Some(after)) = (parse_version(previous), parse_version(current)) else {
        return false;
    };
    if after <= before || after.is_beta() {
        return false;
    }
    let same_target =
        (before.major, before.minor, before.patch) == (after.major, after.minor, after.patch);
    if same_target {
        if before.is_beta() {
            return true;
        }
        return before.is_prerelease() && !after.is_prerelease();
    }
    (after.major, after.minor) != (before.major, before.minor)
}

/// Resume d'une version, si elle en a un.
#[must_use]
pub fn release_note<'a>(notes: &'a Value, version: &str) -> Option<&'a Value> {
    let parsed = parse_version(version)?;
    notes
        .get(parsed.to_string())
        .filter(|note| note.is_object())
}

/// Vrai si ce passage doit ouvrir les nouveautes.
///
/// Le popup n'apparait qu'a la premiere version 1.x vue sur la machine :
/// premiere installation ou mise a jour depuis une 0.x. Une mise a jour
/// 1.0.0 vers 1.0.1 ne rouvre rien.
#[must_use]
pub fn should_celebrate(previous: Option<&str>, current: &str) -> bool {
    let Some(after) = parse_version(current) else {
        return false;
    };
    if after.major >= 1 {
        return previous
            .and_then(parse_version)
            .is_none_or(|before| before.major < 1);
    }
    let Some(previous) = previous else {
        return false;
    };
    is_significant_update(previous, current)
}

/// Met a jour `app.last_version` et rend le resume a afficher, si besoin.
pub fn prepare_release_celebration(
    state: &mut State,
    notes: &Value,
    current_version: &str,
) -> Option<Value> {
    let previous = state.meta(LAST_VERSION_KEY).map(str::to_owned);
    state.set_meta(LAST_VERSION_KEY, current_version);
    if state.meta(CELEBRATED_VERSION_KEY) == Some(current_version) {
        return None;
    }
    if !should_celebrate(previous.as_deref(), current_version) {
        return None;
    }
    release_note(notes, current_version)
        .or_else(|| {
            let parsed = parse_version(current_version)?;
            release_note(notes, &format!("{}.0.0", parsed.major))
        })
        .cloned()
}

/// Memorise la fermeture de la fenetre pour cette version.
pub fn dismiss_release_celebration(state: &mut State, version: &str) {
    state.set_meta(CELEBRATED_VERSION_KEY, version);
    state.remove_meta(PENDING_NOTE_KEY);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn notes() -> Value {
        json!({
            "0.7.0": { "version": "0.7.0" },
            "1.0.0": { "version": "1.0.0" }
        })
    }

    #[test]
    fn seules_les_versions_stables_importantes_ouvrent_le_popup() {
        assert!(is_significant_update("0.6.9", "0.7.0"));
        assert!(is_significant_update("0.7.0", "0.8.0"));
        assert!(is_significant_update("0.9.0", "1.0.0"));
        assert!(!is_significant_update("0.7.0", "0.7.1"));
        assert!(!is_significant_update("0.6.9", "0.7.0-beta.1"));
        assert!(!is_significant_update("0.7.0-beta.4", "0.7.0-beta.5"));
        assert!(is_significant_update("0.7.0-beta.4", "0.7.0-rc.1"));
        assert!(!is_significant_update("0.7.0-rc.1", "0.7.0-rc.2"));
        assert!(is_significant_update("0.7.0-beta.4", "0.7.0"));
        assert!(is_significant_update("0.7.0-rc.1", "0.7.0"));
        assert!(!is_significant_update("0.7.0", "0.6.9"));
        assert!(!is_significant_update("inconnue", "0.7.0"));
    }

    #[test]
    fn premiere_execution_sans_popup() {
        let mut state = State::default();
        assert!(prepare_release_celebration(&mut state, &notes(), "0.7.0").is_none());
        assert_eq!(state.meta(LAST_VERSION_KEY), Some("0.7.0"));
    }

    #[test]
    fn premiere_installation_en_1_ouvre_le_popup() {
        let mut state = State::default();
        let note = prepare_release_celebration(&mut state, &notes(), "1.0.0");
        assert_eq!(
            note.and_then(|value| value["version"].as_str().map(str::to_owned))
                .as_deref(),
            Some("1.0.0")
        );
    }

    #[test]
    fn mise_a_jour_0_vers_1_ouvre_le_popup() {
        let mut state = State::default();
        state.set_meta(LAST_VERSION_KEY, "0.7.1");
        assert!(prepare_release_celebration(&mut state, &notes(), "1.0.0").is_some());
    }

    #[test]
    fn mise_a_jour_1_vers_1_sans_popup() {
        let mut state = State::default();
        state.set_meta(LAST_VERSION_KEY, "1.0.0");
        assert!(prepare_release_celebration(&mut state, &notes(), "1.0.1").is_none());
    }

    #[test]
    fn prerelease_1_vers_1_sans_popup() {
        let mut state = State::default();
        state.set_meta(LAST_VERSION_KEY, "1.0.0-rc.6");
        assert!(prepare_release_celebration(&mut state, &notes(), "1.0.0").is_none());
    }

    #[test]
    fn prerelease_1_utilise_le_resume_1_0_0() {
        let mut state = State::default();
        state.set_meta(LAST_VERSION_KEY, "0.7.1");
        let note = prepare_release_celebration(&mut state, &notes(), "1.0.0-rc.7");
        assert_eq!(
            note.and_then(|value| value["version"].as_str().map(str::to_owned))
                .as_deref(),
            Some("1.0.0")
        );
    }

    #[test]
    fn mise_a_jour_importante_avec_resume() {
        let mut state = State::default();
        state.set_meta(LAST_VERSION_KEY, "0.6.9");
        let note = prepare_release_celebration(&mut state, &notes(), "0.7.0");
        assert_eq!(
            note.and_then(|value| value["version"].as_str().map(str::to_owned))
                .as_deref(),
            Some("0.7.0")
        );
        assert_eq!(state.meta(LAST_VERSION_KEY), Some("0.7.0"));
    }

    #[test]
    fn popup_deja_ferme() {
        let mut state = State::default();
        state.set_meta(LAST_VERSION_KEY, "0.6.9");
        state.set_meta(CELEBRATED_VERSION_KEY, "0.7.0");
        assert!(prepare_release_celebration(&mut state, &notes(), "0.7.0").is_none());
        dismiss_release_celebration(&mut state, "0.7.1");
        assert_eq!(state.meta(CELEBRATED_VERSION_KEY), Some("0.7.1"));
    }
}
