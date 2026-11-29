//! Client des releases GitHub avec cache court.
//!
//! Port de `updates.fetch_releases` pour les entrees/sorties. Le cache evite de
//! marteler l'API et sert de repli hors ligne ou en cas de rate limit. Une
//! panne complete rend une erreur que l'appelant traite en echec ouvert.

use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use checkmate_core::updates::{self, RELEASES_URL, Release, USER_AGENT};

use crate::http::Http;

/// Duree de validite du cache de releases, en secondes.
pub const CACHE_TTL_SECONDS: u64 = 300;

/// Mise a jour impossible.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateError(pub String);

impl std::fmt::Display for UpdateError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for UpdateError {}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs())
}

fn parse_payload(payload: &serde_json::Value) -> Option<Vec<Release>> {
    let items = payload.as_array()?;
    Some(
        items
            .iter()
            .filter_map(updates::parse_release)
            .collect::<Vec<_>>(),
    )
}

fn read_cache(path: &Path) -> Option<Vec<Release>> {
    let text = fs::read_to_string(path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    let fetched = value.get("fetched_at")?.as_u64()?;
    if now().saturating_sub(fetched) > CACHE_TTL_SECONDS {
        return None;
    }
    parse_payload(value.get("releases")?)
}

fn read_stale_cache(path: &Path) -> Option<Vec<Release>> {
    let text = fs::read_to_string(path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    parse_payload(value.get("releases")?)
}

fn write_cache(path: &Path, releases: &serde_json::Value) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let payload = serde_json::json!({
        "fetched_at": now(),
        "releases": releases,
    });
    let text = serde_json::to_string(&payload).unwrap_or_default();
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, text)?;
    replace(&temporary, path)?;
    Ok(())
}

fn replace(temporary: &Path, target: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        if target.exists() {
            fs::remove_file(target)?;
        }
    }
    fs::rename(temporary, target)
}

/// Liste les releases, avec cache court et repli hors ligne.
pub fn fetch_releases(client: &Http, cache_path: &Path) -> Result<Vec<Release>, UpdateError> {
    let response = client
        .get(RELEASES_URL, "application/vnd.github+json", USER_AGENT)
        .map_err(|error| UpdateError(format!("reseau GitHub indisponible : {error}")))?;
    if response.is_success() {
        let payload: serde_json::Value = serde_json::from_str(&response.body)
            .map_err(|error| UpdateError(format!("reponse GitHub illisible : {error}")))?;
        let releases = parse_payload(&payload).unwrap_or_default();
        let _ = write_cache(cache_path, &payload);
        return Ok(releases);
    }
    if response.rate_limited() {
        if let Some(releases) = read_stale_cache(cache_path) {
            crate::log::warn("rate limit GitHub, cache de releases utilise");
            return Ok(releases);
        }
        return Err(UpdateError("rate limit GitHub atteint".to_owned()));
    }
    if let Some(releases) = read_stale_cache(cache_path) {
        crate::log::warn("GitHub indisponible, cache de releases utilise");
        return Ok(releases);
    }
    Err(UpdateError(format!("GitHub a repondu {}", response.status)))
}

/// Releases disponibles : cache frais, sinon reseau, sinon cache perime.
pub fn releases(client: &Http, cache_path: &Path) -> Result<Vec<Release>, UpdateError> {
    if let Some(releases) = read_cache(cache_path) {
        return Ok(releases);
    }
    fetch_releases(client, cache_path).or_else(|error| read_stale_cache(cache_path).ok_or(error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_court_relit_les_releases() {
        let directory =
            std::env::temp_dir().join(format!("checkmate-releases-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("dossier");
        let path = directory.join("releases-cache.json");
        let payload = serde_json::json!([
            {"tag_name": "watcher-v0.7.0", "name": "CheckMate 0.7.0"}
        ]);
        write_cache(&path, &payload).expect("cache");
        let cached = read_cache(&path).expect("lecture");
        assert_eq!(cached[0].tag, "watcher-v0.7.0");
        let _ = fs::remove_dir_all(&directory);
    }
}
