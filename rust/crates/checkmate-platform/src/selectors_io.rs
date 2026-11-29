//! Selecteurs CESAR distants : telechargement, cache hors ligne et opt-out.
//!
//! La validation stricte vit dans `checkmate-core`. Ici on gere le reseau HTTPS,
//! le cache local et la priorite des valeurs distantes sur les valeurs locales.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use checkmate_core::config::Config;
use checkmate_core::remote_selectors::{
    self, DISABLE_ENV, MAX_PAYLOAD_BYTES, REMOTE_SELECTORS_URL,
};

use crate::http::Http;

/// Cache par defaut des selecteurs.
#[must_use]
pub fn default_cache_path() -> PathBuf {
    crate::paths::default_selectors_cache_file()
}

fn write_cache(path: &Path, payload: &serde_json::Value) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let text = serde_json::to_string_pretty(payload).unwrap_or_default();
    if fs::write(path, text).is_ok() {
        restrict(path);
    }
}

fn restrict(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(metadata) = fs::metadata(path) {
            let mut permissions = metadata.permissions();
            permissions.set_mode(0o600);
            let _ = fs::set_permissions(path, permissions);
        }
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

fn read_cache(path: &Path) -> Option<serde_json::Value> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// Telecharge, valide et met en cache les selecteurs, sinon replie sur le cache.
#[must_use]
pub fn load_remote_selectors(
    client: &Http,
    current_version: &str,
    cache_path: &Path,
    url: &str,
    timeout: std::time::Duration,
) -> BTreeMap<String, Vec<String>> {
    let _ = timeout;
    let remote = fetch(client, url).and_then(|payload| {
        let validated = remote_selectors::validate_payload(&payload, current_version)?;
        write_cache(cache_path, &payload);
        crate::log::info("selecteurs CESAR distants charges");
        Ok(validated)
    });
    if let Ok(selectors) = remote {
        return selectors;
    }
    let cached = read_cache(cache_path)
        .and_then(|payload| remote_selectors::validate_payload(&payload, current_version).ok());
    if let Some(selectors) = cached {
        crate::log::info("selecteurs CESAR charges depuis le cache local");
        return selectors;
    }
    BTreeMap::new()
}

fn fetch(client: &Http, url: &str) -> Result<serde_json::Value, String> {
    if !url.starts_with("https://") {
        return Err("chargement des selecteurs : HTTPS obligatoire".to_owned());
    }
    let user_agent = format!("CheckMate/{}", checkmate_core::VERSION);
    let response = client.get(url, "application/json", &user_agent)?;
    if !response.is_success() {
        return Err(format!("statut {}", response.status));
    }
    if response.body.len() > MAX_PAYLOAD_BYTES {
        return Err("chargement des selecteurs : fichier trop volumineux".to_owned());
    }
    serde_json::from_str(&response.body).map_err(|error| error.to_string())
}

fn enabled() -> bool {
    !remote_selectors::disabled_by_env(std::env::var(DISABLE_ENV).ok().as_deref())
}

/// Applique les selecteurs distants a la configuration locale.
#[must_use]
pub fn with_remote_selectors(mut config: Config) -> Config {
    if !enabled() {
        return config;
    }
    let client = Http::new(std::time::Duration::from_secs(2));
    let remote = load_remote_selectors(
        &client,
        checkmate_core::VERSION,
        &default_cache_path(),
        REMOTE_SELECTORS_URL,
        std::time::Duration::from_secs(2),
    );
    if remote.is_empty() {
        return config;
    }
    config.selectors.merge(&remote);
    config
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuse_une_url_non_https_sans_reseau() {
        let client = Http::new(std::time::Duration::from_millis(1));
        assert!(fetch(&client, "http://example.test/x").is_err());
    }

    #[test]
    fn cache_illisible_est_ignore() {
        let directory =
            std::env::temp_dir().join(format!("checkmate-selectors-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("dossier");
        let path = directory.join("cache.json");
        fs::write(&path, "{pas du json").expect("ecriture");
        let client = Http::new(std::time::Duration::from_millis(1));
        let selectors = load_remote_selectors(
            &client,
            "1.0.0",
            &path,
            "http://example.test/x",
            std::time::Duration::from_millis(1),
        );
        assert!(selectors.is_empty());
        let _ = fs::remove_dir_all(&directory);
    }
}
