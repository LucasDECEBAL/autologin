//! Selecteurs CESAR distants : validation stricte, sans URL ni JavaScript.
//!
//! Port de `remote_selectors.py` pour les regles pures. Le telechargement, le
//! cache et la variable `CHECKMATE_REMOTE_SELECTORS` sont traites par
//! `checkmate-platform`.

use std::collections::BTreeMap;

use serde_json::Value;

use crate::config::Selectors;
use crate::updates::parse_version;

/// Source officielle des selecteurs.
pub const REMOTE_SELECTORS_URL: &str =
    "https://raw.githubusercontent.com/MattiaPARRINELLO/autologin/main/watcher/selectors.json";
/// Taille maximale acceptee.
pub const MAX_PAYLOAD_BYTES: usize = 65_536;
/// Variable d'environnement d'opt-out.
pub const DISABLE_ENV: &str = "CHECKMATE_REMOTE_SELECTORS";

/// Un selecteur ne doit contenir ni URL ni code executable.
#[must_use]
pub fn selector_is_safe(value: &str) -> bool {
    let lowered = value.trim().to_lowercase();
    !lowered.contains("://") && !lowered.starts_with("javascript:") && !lowered.contains("<script")
}

/// Valide un payload distant et rend les selecteurs retenus.
pub fn validate_payload(
    payload: &Value,
    current_version: &str,
) -> Result<BTreeMap<String, Vec<String>>, String> {
    let Some(object) = payload.as_object() else {
        return Err("chargement des selecteurs : objet JSON attendu".to_owned());
    };
    let current = parse_version(current_version);
    let minimum = parse_version(
        object
            .get("min_version")
            .and_then(Value::as_str)
            .unwrap_or("0.0.0"),
    );
    let compatible = match (current, minimum) {
        (Some(current), Some(minimum)) => minimum <= current,
        _ => false,
    };
    if !compatible {
        return Err("chargement des selecteurs : version incompatible".to_owned());
    }
    let Some(Value::Object(selectors)) = object.get("selectors") else {
        return Err("chargement des selecteurs : table absente".to_owned());
    };
    if selectors
        .keys()
        .any(|name| !Selectors::NAMES.contains(&name.as_str()))
    {
        return Err("chargement des selecteurs : cles inconnues".to_owned());
    }
    let mut validated = BTreeMap::new();
    for (name, values) in selectors {
        let Value::Array(items) = values else {
            return Err(format!("selecteur {name} : liste vide attendue"));
        };
        if items.is_empty() {
            return Err(format!("selecteur {name} : liste vide attendue"));
        }
        let mut cleaned = Vec::with_capacity(items.len());
        for item in items {
            let Some(value) = item.as_str().filter(|value| !value.trim().is_empty()) else {
                return Err(format!("selecteur {name} : chaines non vides attendues"));
            };
            if !selector_is_safe(value) {
                return Err(format!("selecteur {name} : contenu interdit"));
            }
            cleaned.push(value.trim().to_owned());
        }
        validated.insert(name.clone(), cleaned);
    }
    Ok(validated)
}

/// Desactivation explicite par la variable d'environnement.
#[must_use]
pub fn disabled_by_env(value: Option<&str>) -> bool {
    value.is_some_and(|value| {
        matches!(
            value.trim().to_lowercase().as_str(),
            "0" | "false" | "non" | "off"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn payload(selector: &str) -> Value {
        json!({
            "min_version": "0.6.0",
            "selectors": {"attendance_button": [selector]}
        })
    }

    #[test]
    fn accepte_un_payload_valide() {
        let values = validate_payload(&payload("button.remote"), "0.7.0-beta.4").expect("valide");
        assert_eq!(values["attendance_button"], vec!["button.remote"]);
    }

    #[test]
    fn refuse_une_version_trop_recente() {
        let mut data = payload("button.remote");
        data["min_version"] = json!("9.0.0");
        assert!(validate_payload(&data, "0.7.0").is_err());
    }

    #[test]
    fn refuse_les_selecteurs_executables() {
        for selector in [
            "javascript:alert(1)",
            "https://example.test/x",
            "<script>x</script>",
        ] {
            assert!(
                validate_payload(&payload(selector), "0.7.0").is_err(),
                "{selector}"
            );
        }
    }

    #[test]
    fn refuse_les_cles_inconnues() {
        let data = json!({
            "min_version": "0.0.0",
            "selectors": {"inconnu": ["button.x"]}
        });
        assert!(validate_payload(&data, "0.7.0").is_err());
    }

    #[test]
    fn opt_out_reconnu() {
        assert!(disabled_by_env(Some("0")));
        assert!(disabled_by_env(Some("off")));
        assert!(!disabled_by_env(None));
        assert!(!disabled_by_env(Some("1")));
    }
}
