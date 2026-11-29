//! Messages diffuses par le mainteneur a toutes les installations.
//!
//! Port de `broadcast.py` : lecture tolerante, filtre des messages deja vus et
//! plafond de notifications. Une panne reseau ne doit jamais bloquer la boucle.

use serde_json::Value;

/// Endpoint public des messages.
pub const DEFAULT_ENDPOINT: &str = "https://main.mprnl.fr/cm-stats/api/messages";
/// Variable d'environnement qui desactive la diffusion.
pub const DISABLE_ENV: &str = "CHECKMATE_BROADCAST";
/// Delai reseau, en secondes.
pub const TIMEOUT_SECONDS: u64 = 5;
/// Taille maximale d'un titre.
pub const MAX_TITLE: usize = 120;
/// Taille maximale d'un texte.
pub const MAX_TEXT: usize = 1000;
/// Notifications maximales par passage.
pub const MAX_NOTICES: usize = 3;
/// Cle d'etat du dernier message vu.
pub const LAST_ID_KEY: &str = "broadcast.last_id";
/// Cle d'etat qui distingue le premier contact.
pub const INITIALIZED_KEY: &str = "broadcast.initialized";
/// Valeur marquant un premier contact effectue.
pub const INITIALIZED_VALUE: &str = "1";

/// Message public destine a toutes les installations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub id: i64,
    pub title: String,
    pub text: String,
}

fn text(item: &serde_json::Map<String, Value>, key: &str) -> String {
    item.get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_owned()
}

fn valid_id(value: Option<&Value>) -> Option<i64> {
    let value = value?;
    if value.is_boolean() {
        return None;
    }
    let id = value.as_i64()?;
    (id > 0).then_some(id)
}

fn take_chars(value: &str, limit: usize) -> String {
    value.chars().take(limit).collect()
}

/// Un message valide, ou `None` si l'entree est inutilisable.
#[must_use]
pub fn parse_one(item: &Value) -> Option<Message> {
    let object = item.as_object()?;
    let id = valid_id(object.get("id"))?;
    let title = text(object, "title");
    let text = text(object, "message");
    if title.is_empty() || text.is_empty() {
        return None;
    }
    Some(Message {
        id,
        title: take_chars(&title, MAX_TITLE),
        text: take_chars(&text, MAX_TEXT),
    })
}

/// Messages lisibles d'une reponse JSON, sans jamais lever d'exception.
#[must_use]
pub fn parse_messages(payload: &Value) -> Vec<Message> {
    let Some(object) = payload.as_object() else {
        return Vec::new();
    };
    let Some(Value::Array(items)) = object.get("messages") else {
        return Vec::new();
    };
    items.iter().filter_map(parse_one).collect()
}

/// Messages jamais affiches, du plus ancien au plus recent.
#[must_use]
pub fn unseen(messages: &[Message], last_id: i64) -> Vec<Message> {
    let mut pending: Vec<Message> = messages
        .iter()
        .filter(|message| message.id > last_id)
        .cloned()
        .collect();
    pending.sort_by_key(|message| message.id);
    pending
}

/// Identifiant le plus haut, ou 0.
#[must_use]
pub fn newest_id(messages: &[Message]) -> i64 {
    messages.iter().map(|message| message.id).max().unwrap_or(0)
}

/// Desactivation par variable d'environnement.
#[must_use]
pub fn disabled_by_env(value: Option<&str>) -> bool {
    value.is_some_and(|value| {
        matches!(
            value.trim().to_lowercase().as_str(),
            "0" | "false" | "non" | "off"
        )
    })
}

/// Diffusion active.
#[must_use]
pub fn is_enabled(config_enabled: bool, environment: Option<&str>) -> bool {
    !disabled_by_env(environment) && config_enabled
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn ignore_les_entrees_inutilisables() {
        let payload = json!({
            "messages": [
                {"id": 3, "title": " Titre ", "message": " Texte "},
                {"id": 0, "title": "Zero", "message": "Ignore"},
                {"id": true, "title": "Bool", "message": "Ignore"},
                {"id": 4, "title": "", "message": "Sans titre"},
                {"id": 5, "title": "Sans texte", "message": ""},
                "pas un objet"
            ]
        });
        assert_eq!(
            parse_messages(&payload),
            vec![Message {
                id: 3,
                title: "Titre".to_owned(),
                text: "Texte".to_owned()
            }]
        );
    }

    #[test]
    fn tolere_une_reponse_inattendue() {
        for payload in [json!(null), json!([]), json!({}), json!({"messages": "x"})] {
            assert_eq!(parse_messages(&payload), Vec::<Message>::new());
        }
    }

    #[test]
    fn filtre_et_trie_les_nouveaux() {
        let messages = vec![
            Message {
                id: 5,
                title: "C".to_owned(),
                text: "c".to_owned(),
            },
            Message {
                id: 2,
                title: "A".to_owned(),
                text: "a".to_owned(),
            },
        ];
        assert_eq!(unseen(&messages, 2).len(), 1);
        assert_eq!(newest_id(&messages), 5);
        assert_eq!(newest_id(&[]), 0);
    }
}
