//! Politique de mise a jour : cible, version minimale exige et migration.
//!
//! Port de `UpdatePolicy` dans `updates.py`. Les marqueurs `CHECKMATE-REQUIRED`
//! et `CHECKMATE-MIGRATION` sont lus par `updates::parse_release`; ici on
//! calcule ce qui bloque le demarrage et ce qu'il faut installer d'abord.

use crate::updates::{BETA_CHANNEL, Release, Version, channel_candidates, parse_version};

/// Politique de mise a jour : cible, minimum exige et migration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdatePolicy {
    pub current: Option<Version>,
    pub latest: Option<Release>,
    pub required: Option<Release>,
    pub migration: Option<Release>,
    pub channel: String,
}

impl UpdatePolicy {
    /// Une version plus recente est proposee.
    #[must_use]
    pub fn available(&self) -> bool {
        match (self.current, self.latest.as_ref()) {
            (Some(current), Some(latest)) => latest.version > current,
            _ => false,
        }
    }

    /// Migration prioritaire, sinon derniere version disponible.
    #[must_use]
    pub fn install_target(&self) -> Option<&Release> {
        self.migration
            .as_ref()
            .or_else(|| self.latest.as_ref().filter(|_| self.available()))
    }

    /// Le demarrage doit etre bloque par une version minimale.
    #[must_use]
    pub fn blocks_startup(&self) -> bool {
        self.required.is_some()
    }
}

/// Calcule la politique pour une version courante.
#[must_use]
pub fn update_policy(current: &str, channel: &str, releases: &[Release]) -> UpdatePolicy {
    let Some(current_version) = parse_version(current) else {
        return UpdatePolicy {
            current: None,
            latest: None,
            required: None,
            migration: None,
            channel: channel.to_owned(),
        };
    };
    let candidates = channel_candidates(releases, channel);
    let latest = candidates
        .iter()
        .max_by_key(|release| release.version)
        .map(|release| (*release).clone());
    let window: Vec<&Release> = candidates
        .into_iter()
        .filter(|release| release.version > current_version)
        .collect();
    let required = window
        .iter()
        .filter(|release| release.required_reason.is_some())
        .max_by_key(|release| release.version)
        .map(|release| (*release).clone());
    let migration = window
        .iter()
        .filter(|release| release.migration_reason.is_some())
        .min_by_key(|release| release.version)
        .map(|release| (*release).clone());
    UpdatePolicy {
        current: Some(current_version),
        latest,
        required,
        migration,
        channel: channel.to_owned(),
    }
}

/// Met a jour si une version plus recente existe.
#[must_use]
pub fn check_for_update(current: &str, channel: &str, releases: &[Release]) -> Option<Release> {
    let policy = update_policy(current, channel, releases);
    policy.available().then_some(policy.latest).flatten()
}

/// Canal beta accepte les prereleases, stable non.
#[must_use]
pub fn accept_prerelease(channel: &str) -> bool {
    channel.trim().eq_ignore_ascii_case(BETA_CHANNEL)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::updates::{Asset, parse_version};

    fn release(tag: &str, prerelease: bool) -> Release {
        Release {
            tag: tag.to_owned(),
            version: parse_version(tag).expect("version"),
            url: format!("https://example.com/{tag}"),
            name: tag.to_owned(),
            prerelease,
            downloads: 0,
            assets: Vec::<Asset>::new(),
            migration_reason: None,
            required_reason: None,
            markers_declared: false,
            teaser: None,
        }
    }

    #[test]
    fn politique_migration_et_obligation() {
        let mut beta = release("watcher-v0.7.0-beta.1", true);
        beta.migration_reason = Some("format v2".to_owned());
        beta.markers_declared = true;
        let mut stable = release("watcher-v0.7.0", false);
        stable.required_reason = Some("securite".to_owned());
        stable.markers_declared = true;
        let policy = update_policy("0.6.6", "beta", &[beta, stable]);
        assert!(policy.available());
        assert_eq!(
            policy.migration.as_ref().map(|r| r.tag.as_str()),
            Some("watcher-v0.7.0-beta.1")
        );
        assert_eq!(
            policy.required.as_ref().map(|r| r.tag.as_str()),
            Some("watcher-v0.7.0")
        );
        assert_eq!(
            policy.install_target().map(|r| r.tag.as_str()),
            Some("watcher-v0.7.0-beta.1")
        );
        assert!(policy.blocks_startup());
    }

    #[test]
    fn stable_refuse_les_prereleases() {
        let releases = [release("watcher-v0.2.0", true)];
        assert!(check_for_update("0.1.0", "stable", &releases).is_none());
        assert!(!accept_prerelease("stable"));
        assert!(accept_prerelease("beta"));
    }

    #[test]
    fn beta_choisit_le_rust_1_0_sans_melanger_le_stable_0x() {
        let releases = [
            release("watcher-v0.7.5", false),
            release("watcher-v1.0.0-beta.14", true),
        ];
        let beta = update_policy("1.0.0-beta.13", "beta", &releases);
        assert_eq!(
            beta.install_target().map(|r| r.tag.as_str()),
            Some("watcher-v1.0.0-beta.14")
        );

        let stable = update_policy("0.7.4", "stable", &releases);
        assert_eq!(
            stable.install_target().map(|r| r.tag.as_str()),
            Some("watcher-v0.7.5")
        );
    }

    #[test]
    fn version_illisible_donne_une_politique_vide() {
        let policy = update_policy("inconnue", "stable", &[]);
        assert!(policy.current.is_none());
        assert!(!policy.available());
        assert!(policy.install_target().is_none());
        assert!(!policy.blocks_startup());
    }
}
