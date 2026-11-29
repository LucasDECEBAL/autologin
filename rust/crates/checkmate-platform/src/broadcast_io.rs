//! Lecture et memorisation des messages diffuses.
//!
//! `check_broadcast` reproduit la sequence de `watcher._check_broadcast` :
//! premier contact silencieux, puis notification des messages jamais vus,
//! plafonnee. Une panne reseau rend une liste vide sans toucher a l'etat.

use checkmate_core::broadcast::{
    self, DEFAULT_ENDPOINT, DISABLE_ENV, INITIALIZED_KEY, INITIALIZED_VALUE, LAST_ID_KEY,
    MAX_NOTICES, Message,
};
use checkmate_core::config::Config;

use crate::http::Http;
use crate::state_io::StateStore;

/// Lit les messages publies, sans jamais lever d'exception vers l'appelant.
#[must_use]
pub fn fetch_messages(client: &Http, endpoint: &str) -> Vec<Message> {
    let user_agent = format!("checkmate-watcher/{}", checkmate_core::VERSION);
    let response = match client.get(endpoint, "application/json", &user_agent) {
        Ok(response) if response.is_success() => response,
        Ok(response) => {
            crate::log::info(&format!(
                "diffusion indisponible (statut {})",
                response.status
            ));
            return Vec::new();
        }
        Err(error) => {
            crate::log::info(&format!("diffusion indisponible : {error}"));
            return Vec::new();
        }
    };
    let Ok(payload) = serde_json::from_str::<serde_json::Value>(&response.body) else {
        return Vec::new();
    };
    broadcast::parse_messages(&payload)
}

fn last_id(state: &StateStore) -> i64 {
    state
        .meta(LAST_ID_KEY)
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(0)
}

/// Verifie les messages. Rend ceux qui doivent etre notifies.
pub fn check_broadcast(
    client: &Http,
    config: &Config,
    state: &mut StateStore,
    notify: bool,
) -> Vec<Message> {
    let enabled = broadcast::is_enabled(
        config.broadcast.enabled,
        std::env::var(DISABLE_ENV).ok().as_deref(),
    );
    if !enabled {
        return Vec::new();
    }
    let endpoint = if config.broadcast.endpoint.is_empty() {
        DEFAULT_ENDPOINT
    } else {
        config.broadcast.endpoint.as_str()
    };
    let messages = fetch_messages(client, endpoint);
    if state.meta(INITIALIZED_KEY) != Some(INITIALIZED_VALUE) {
        let _ = state.set_meta(LAST_ID_KEY, broadcast::newest_id(&messages).to_string());
        let _ = state.set_meta(INITIALIZED_KEY, INITIALIZED_VALUE);
        return Vec::new();
    }
    if !notify {
        return Vec::new();
    }
    let pending: Vec<Message> = broadcast::unseen(&messages, last_id(state))
        .into_iter()
        .take(MAX_NOTICES)
        .collect();
    for message in &pending {
        let _ = state.set_meta(LAST_ID_KEY, message.id.to_string());
    }
    pending
}

/// Endpoint utile pour les diagnostics.
#[must_use]
pub fn endpoint(config: &Config) -> String {
    if config.broadcast.endpoint.is_empty() {
        DEFAULT_ENDPOINT.to_owned()
    } else {
        config.broadcast.endpoint.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use checkmate_core::config::{DefaultPaths, default_config};

    #[test]
    fn endpoint_par_defaut() {
        let mut config = default_config(&DefaultPaths::placeholder(), "1.0.0-beta.4");
        assert_eq!(endpoint(&config), DEFAULT_ENDPOINT);
        config.broadcast.endpoint = "https://example.test/messages".to_owned();
        assert_eq!(endpoint(&config), "https://example.test/messages");
    }
}
