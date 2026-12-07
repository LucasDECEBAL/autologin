//! Etat persistant compatible avec `watcher/src/checkmate_watcher/state.py`.
//!
//! Le format JSON reste identique : `signals`, `windows`, `window_reasons` et
//! `meta`. Les cles inconnues sont conservees telles quelles (migration douce)
//! pour qu'une version plus recente ne perde pas de donnees apres un
//! aller-retour Rust. Toute la logique de TTL est pure ; le disque est gere par
//! `checkmate-platform`.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

/// Duree de vie par defaut des signaux, en secondes.
pub const DEFAULT_TTL: i64 = 3600;
/// Un creneau termine est oublie apres une semaine.
pub const WINDOW_TTL_SECONDS: f64 = 7.0 * 24.0 * 3600.0;

/// Motifs de creneau acceptes.
pub const WINDOW_REASONS: [&str; 2] = ["signed", "absent"];

/// Etat charge depuis `state.json`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct State {
    signals: BTreeMap<String, f64>,
    windows: BTreeMap<String, f64>,
    window_reasons: BTreeMap<String, String>,
    meta: BTreeMap<String, String>,
    /// Cles de premier niveau inconnues, reemises sans modification.
    extra: BTreeMap<String, Value>,
}

fn number_map(value: Option<&Value>) -> BTreeMap<String, f64> {
    let Some(Value::Object(items)) = value else {
        return BTreeMap::new();
    };
    items
        .iter()
        .filter_map(|(key, item)| {
            let number = match item {
                Value::Number(number) => number.as_f64()?,
                Value::Bool(flag) => f64::from(u8::from(*flag)),
                _ => return None,
            };
            Some((key.clone(), number))
        })
        .collect()
}

fn meta_map(value: Option<&Value>) -> BTreeMap<String, String> {
    let Some(Value::Object(items)) = value else {
        return BTreeMap::new();
    };
    items
        .iter()
        .filter_map(|(key, item)| item.as_str().map(|text| (key.clone(), text.to_owned())))
        .collect()
}

impl State {
    /// Lit un etat depuis un texte JSON. Un JSON non-objet produit une erreur.
    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        let value: Value = serde_json::from_str(text)?;
        let Value::Object(items) = value else {
            return Err(serde_json::Error::io(std::io::Error::other(
                "etat JSON : objet attendu",
            )));
        };
        Ok(Self::from_object(&items))
    }

    fn from_object(items: &Map<String, Value>) -> Self {
        let known = ["signals", "windows", "window_reasons", "meta"];
        let mut extra = BTreeMap::new();
        for (key, value) in items {
            if !known.contains(&key.as_str()) {
                extra.insert(key.clone(), value.clone());
            }
        }
        Self {
            signals: number_map(items.get("signals")),
            windows: number_map(items.get("windows")),
            window_reasons: meta_map(items.get("window_reasons")),
            meta: meta_map(items.get("meta")),
            extra,
        }
    }

    /// Serialise l'etat au format Python : deux espaces, UTF-8 non echappe.
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut root = Map::new();
        root.insert("signals".to_owned(), numbers(&self.signals));
        root.insert("windows".to_owned(), numbers(&self.windows));
        root.insert(
            "window_reasons".to_owned(),
            Value::Object(
                self.window_reasons
                    .iter()
                    .map(|(key, value)| (key.clone(), Value::String(value.clone())))
                    .collect(),
            ),
        );
        root.insert(
            "meta".to_owned(),
            Value::Object(
                self.meta
                    .iter()
                    .map(|(key, value)| (key.clone(), Value::String(value.clone())))
                    .collect(),
            ),
        );
        for (key, value) in &self.extra {
            root.insert(key.clone(), value.clone());
        }
        serde_json::to_string_pretty(&Value::Object(root)).unwrap_or_default()
    }

    /// Supprime les signaux plus vieux que le TTL. Rend vrai si l'etat a change.
    #[allow(clippy::cast_precision_loss)]
    pub fn prune(&mut self, now: f64, ttl: i64) -> bool {
        let before = self.signals.len();
        self.signals
            .retain(|_, timestamp| now - *timestamp < ttl as f64);
        before != self.signals.len()
    }

    /// Le signal a deja ete vu et n'a pas expire.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn seen(&self, key: &str, now: f64, ttl: i64) -> bool {
        self.signals
            .get(key)
            .is_some_and(|timestamp| now - *timestamp < ttl as f64)
    }

    /// Marque un signal puis purge les anciens.
    pub fn mark(&mut self, key: &str, now: f64, ttl: i64) {
        self.signals.insert(key.to_owned(), now);
        self.prune(now, ttl);
    }

    /// Valeur de metadonnee.
    #[must_use]
    pub fn meta(&self, key: &str) -> Option<&str> {
        self.meta.get(key).map(String::as_str)
    }

    /// Ecrit une metadonnee.
    pub fn set_meta(&mut self, key: &str, value: impl Into<String>) {
        self.meta.insert(key.to_owned(), value.into());
    }

    /// Efface une metadonnee.
    pub fn remove_meta(&mut self, key: &str) {
        self.meta.remove(key);
    }

    /// Compteur stocke dans `meta` sous forme de texte.
    #[must_use]
    pub fn counter(&self, key: &str) -> i64 {
        self.meta
            .get(key)
            .and_then(|value| value.parse::<i64>().ok())
            .unwrap_or(0)
    }

    /// Incremente un compteur.
    pub fn increment(&mut self, key: &str, amount: i64) {
        let value = self.counter(key) + amount;
        self.set_meta(key, value.to_string());
    }

    /// Le creneau a deja ete traite.
    #[must_use]
    pub fn window_done(&self, key: &str) -> bool {
        self.windows.contains_key(key)
    }

    /// Motif d'un creneau termine.
    #[must_use]
    pub fn window_reason(&self, key: &str) -> Option<&str> {
        if !self.windows.contains_key(key) {
            return None;
        }
        Some(
            self.window_reasons
                .get(key)
                .map_or("signed", String::as_str),
        )
    }

    /// Marque un creneau termine, avec un motif valide.
    pub fn mark_window(&mut self, key: &str, now: f64, reason: &str) -> Result<(), String> {
        if !WINDOW_REASONS.contains(&reason) {
            return Err("motif de créneau inconnu".to_owned());
        }
        self.windows.insert(key.to_owned(), now);
        self.window_reasons
            .insert(key.to_owned(), reason.to_owned());
        let expired: Vec<String> = self
            .windows
            .iter()
            .filter(|(_, timestamp)| now - **timestamp > WINDOW_TTL_SECONDS)
            .map(|(key, _)| key.clone())
            .collect();
        for key in expired {
            self.windows.remove(&key);
            self.window_reasons.remove(&key);
        }
        Ok(())
    }

    /// Valeur JSON conservee hors du format historique.
    #[must_use]
    pub fn extra(&self, key: &str) -> Option<&Value> {
        self.extra.get(key)
    }

    /// Ecrit une valeur JSON hors du format historique.
    pub fn set_extra(&mut self, key: &str, value: Value) {
        self.extra.insert(key.to_owned(), value);
    }

    /// Accesseur en lecture des signaux, pour les diagnostics.
    #[must_use]
    pub fn signals(&self) -> &BTreeMap<String, f64> {
        &self.signals
    }

    /// Accesseur en lecture des creneaux.
    #[must_use]
    pub fn windows(&self) -> &BTreeMap<String, f64> {
        &self.windows
    }

    /// Accesseur en lecture des metadonnees.
    #[must_use]
    pub fn metas(&self) -> &BTreeMap<String, String> {
        &self.meta
    }
}

fn numbers(values: &BTreeMap<String, f64>) -> Value {
    Value::Object(
        values
            .iter()
            .map(|(key, value)| (key.clone(), Value::from(*value)))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aller_retour_sans_perte_avec_un_etat_python() {
        let source = r#"{
  "signals": {
    "2026-11-16#0": 1700000000.0
  },
  "windows": {
    "2026-11-16#0": 1700000100.0
  },
  "window_reasons": {
    "2026-11-16#0": "absent"
  },
  "meta": {
    "broadcast.last_id": "7",
    "app.last_version": "1.0.0-beta.4"
  }
}"#;
        let state = State::from_json(source).expect("etat");
        let reparsed = State::from_json(&state.to_json()).expect("relecture");
        assert_eq!(state, reparsed);
        assert_eq!(state.window_reason("2026-11-16#0"), Some("absent"));
        assert_eq!(state.meta("broadcast.last_id"), Some("7"));
    }

    #[test]
    fn conserve_les_cles_inconnues() {
        let source = r#"{"signals": {}, "future": {"a": 1}, "meta": {}}"#;
        let mut state = State::from_json(source).expect("etat");
        assert_eq!(
            state.extra("future").and_then(|value| value.get("a")),
            Some(&Value::from(1))
        );
        state.set_extra("grades", serde_json::json!({"seen": {"cle": 1.0}}));
        let value: Value = serde_json::from_str(&state.to_json()).expect("json");
        assert_eq!(value["future"]["a"], 1);
        assert_eq!(value["grades"]["seen"]["cle"], 1.0);
    }

    #[test]
    fn applique_le_ttl_des_signaux() {
        let mut state = State::default();
        state.mark("cle", 1_000.0, 3_600);
        assert!(state.seen("cle", 1_500.0, 3_600));
        assert!(!state.seen("cle", 4_600.0, 3_600));
        assert!(state.prune(4_600.0, 3_600));
        assert!(state.signals().is_empty());
    }

    #[test]
    fn oublie_les_creneaux_de_plus_d_une_semaine() {
        let mut state = State::default();
        state.mark_window("vieux", 0.0, "signed").expect("creneau");
        state
            .mark_window("recent", 7.0 * 24.0 * 3600.0 + 1.0, "absent")
            .expect("creneau");
        assert!(!state.window_done("vieux"));
        assert!(state.window_done("recent"));
        assert!(state.mark_window("x", 0.0, "inconnu").is_err());
    }

    #[test]
    fn compteurs_en_texte() {
        let mut state = State::default();
        state.increment("analytics.signatures", 1);
        state.increment("analytics.signatures", 2);
        assert_eq!(state.counter("analytics.signatures"), 3);
        state.set_meta("analytics.signatures", "pas un nombre");
        assert_eq!(state.counter("analytics.signatures"), 0);
    }
}
