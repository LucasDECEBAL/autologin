//! Regles pures des mises a jour : versions, releases, canaux et politique.
//!
//! Port de `watcher/src/checkmate_watcher/updates.py` et de
//! `release_channel.py`. Aucune entree/sortie : le client GitHub et le
//! telechargement vivent dans `checkmate-platform`.

use std::collections::BTreeMap;
use std::fmt;

/// Depot GitHub des releases.
pub const GITHUB_REPO: &str = "MattiaPARRINELLO/autologin";
/// URL de l'API des releases.
pub const RELEASES_URL: &str =
    "https://api.github.com/repos/MattiaPARRINELLO/autologin/releases?per_page=30";
/// Prefixe des tags applicatifs.
pub const TAG_PREFIX: &str = "watcher-";
/// Etage beta.
pub const STAGE_BETA: u8 = 0;
/// Etage release candidate.
pub const STAGE_RELEASE_CANDIDATE: u8 = 1;
/// Etage stable.
pub const STAGE_STABLE: u8 = 2;
/// Canal stable.
pub const STABLE_CHANNEL: &str = "stable";
/// Canal beta.
pub const BETA_CHANNEL: &str = "beta";
/// Canaux acceptes.
pub const CHANNELS: [&str; 2] = [STABLE_CHANNEL, BETA_CHANNEL];
/// Agent HTTP envoye a GitHub.
pub const USER_AGENT: &str = "checkmate-watcher";
/// Nom du fichier de sommes.
pub const CHECKSUMS_NAME: &str = "SHA256SUMS.txt";
/// Prefixe de l'archive Linux.
pub const LINUX_PREFIX: &str = "CheckMate-linux-";
/// Prefixe de l'installeur Windows.
pub const WINDOWS_PREFIX: &str = "CheckMate-Setup-";

/// Un fichier joint a une release.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
}

/// Version ordonnable : beta < release candidate < stable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    /// 0 = beta, 1 = rc, 2 = stable.
    pub stage: u8,
    pub number: u64,
}

impl Version {
    /// Vrai pour une beta.
    #[must_use]
    pub fn is_beta(self) -> bool {
        self.stage == STAGE_BETA
    }

    /// Vrai pour une release candidate.
    #[must_use]
    pub fn is_release_candidate(self) -> bool {
        self.stage == STAGE_RELEASE_CANDIDATE
    }

    /// Vrai pour une beta ou une release candidate.
    #[must_use]
    pub fn is_prerelease(self) -> bool {
        self.stage < STAGE_STABLE
    }
}

impl fmt::Display for Version {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let base = format!("{}.{}.{}", self.major, self.minor, self.patch);
        if self.is_beta() {
            write!(formatter, "{base}-beta.{}", self.number)
        } else if self.is_release_candidate() {
            write!(formatter, "{base}-rc.{}", self.number)
        } else {
            formatter.write_str(&base)
        }
    }
}

/// Une release publiee.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub tag: String,
    pub version: Version,
    pub url: String,
    pub name: String,
    pub prerelease: bool,
    pub downloads: u64,
    pub assets: Vec<Asset>,
    pub migration_reason: Option<String>,
    pub required_reason: Option<String>,
    pub markers_declared: bool,
    pub teaser: Option<String>,
}

impl Release {
    /// Version affichable.
    #[must_use]
    pub fn version_text(&self) -> String {
        self.version.to_string()
    }

    /// Asset par nom exact.
    #[must_use]
    pub fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.iter().find(|asset| asset.name == name)
    }

    /// Asset commencant par `prefix` et finissant par `suffix`.
    #[must_use]
    pub fn find_asset(&self, prefix: &str, suffix: &str) -> Option<&Asset> {
        self.assets
            .iter()
            .find(|asset| asset.name.starts_with(prefix) && asset.name.ends_with(suffix))
    }
}

fn parse_u64(chars: &[char], start: usize) -> Option<(u64, usize)> {
    let mut index = start;
    let mut value = 0_u64;
    let mut digits = 0;
    while index < chars.len() && chars[index].is_ascii_digit() {
        value = value
            .checked_mul(10)?
            .checked_add(u64::from(chars[index] as u8 - b'0'))?;
        index += 1;
        digits += 1;
    }
    (digits > 0).then_some((value, index))
}

fn parse_at(chars: &[char], start: usize) -> Option<(Version, usize)> {
    let (major, index) = parse_u64(chars, start)?;
    if chars.get(index) != Some(&'.') {
        return None;
    }
    let (minor, index) = parse_u64(chars, index + 1)?;
    if chars.get(index) != Some(&'.') {
        return None;
    }
    let (patch, mut index) = parse_u64(chars, index + 1)?;
    let mut version = Version {
        major,
        minor,
        patch,
        stage: STAGE_STABLE,
        number: 0,
    };
    let rest: String = chars[index..].iter().collect();
    let suffix = [("-beta", STAGE_BETA), ("-rc", STAGE_RELEASE_CANDIDATE)]
        .into_iter()
        .find_map(|(prefix, stage)| rest.strip_prefix(prefix).map(|after| (after, stage)));
    if let Some((after, stage)) = suffix {
        let after_chars: Vec<char> = after.chars().collect();
        let mut cursor = 0;
        if after_chars.first() == Some(&'.') {
            cursor = 1;
        }
        let parsed = parse_u64(&after_chars, cursor);
        let number = parsed.map_or(1, |(value, _)| value);
        let end = parsed.map_or(cursor, |(_, end)| end);
        let prefix_len = rest.len() - after.len();
        index += prefix_len + end;
        version.stage = stage;
        version.number = number;
    }
    Some((version, index))
}

/// Lit une version `X.Y.Z` ou `X.Y.Z-beta.N`, ordonnable.
#[must_use]
pub fn parse_version(text: &str) -> Option<Version> {
    let chars: Vec<char> = text.chars().collect();
    (0..chars.len()).find_map(|start| {
        if !chars[start].is_ascii_digit() {
            return None;
        }
        parse_at(&chars, start).map(|(version, _)| version)
    })
}

fn marker_values(body: &str) -> (BTreeMap<&'static str, Option<String>>, bool, bool) {
    let mut migration = None;
    let mut required = None;
    let mut seen_migration = false;
    let mut seen_required = false;
    for line in body.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed
            .get(..10)
            .filter(|prefix| prefix.eq_ignore_ascii_case("checkmate-"))
            .and_then(|_| trimmed.get(10..))
        else {
            continue;
        };
        let Some((kind, value)) = rest.split_once(':') else {
            continue;
        };
        let kind = kind.trim();
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        let reason = (value != "0").then(|| value.to_owned());
        if kind.eq_ignore_ascii_case("MIGRATION") {
            migration = reason;
            seen_migration = true;
        } else if kind.eq_ignore_ascii_case("REQUIRED") {
            required = reason;
            seen_required = true;
        }
    }
    let mut values = BTreeMap::new();
    values.insert("MIGRATION", migration);
    values.insert("REQUIRED", required);
    (values, seen_migration && seen_required, false)
}

fn release_markers(body: &str) -> (Option<String>, Option<String>, bool) {
    let (values, declared, _) = marker_values(body);
    let migration = values.get("MIGRATION").cloned().flatten();
    let required = values.get("REQUIRED").cloned().flatten();
    (migration, required, declared)
}

fn release_teaser(body: &str) -> Option<String> {
    for line in body.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed
            .get(..17)
            .filter(|prefix| prefix.eq_ignore_ascii_case("checkmate-summary"))
            .and_then(|_| trimmed.get(17..))
        else {
            continue;
        };
        let Some((_, value)) = rest.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        return (value != "0").then(|| value.to_owned());
    }
    None
}

fn json_text(value: Option<&serde_json::Value>) -> String {
    value
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

fn json_u64(value: Option<&serde_json::Value>) -> u64 {
    value
        .and_then(serde_json::Value::as_u64)
        .unwrap_or_default()
}

fn release_assets(assets: Option<&serde_json::Value>) -> Vec<Asset> {
    let Some(serde_json::Value::Array(items)) = assets else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let serde_json::Value::Object(object) = item else {
                return None;
            };
            let name = json_text(object.get("name"));
            if name.is_empty() {
                return None;
            }
            Some(Asset {
                name,
                url: json_text(object.get("browser_download_url")),
                size: json_u64(object.get("size")),
            })
        })
        .collect()
}

fn release_downloads(assets: Option<&serde_json::Value>) -> u64 {
    let Some(serde_json::Value::Array(items)) = assets else {
        return 0;
    };
    items
        .iter()
        .filter_map(|item| item.as_object())
        .map(|object| json_u64(object.get("download_count")))
        .sum()
}

/// Lit une release GitHub. `None` si le tag n'est pas applicatif ou illisible.
#[must_use]
pub fn parse_release(payload: &serde_json::Value) -> Option<Release> {
    let tag = json_text(payload.get("tag_name"));
    if !tag.starts_with(TAG_PREFIX) {
        return None;
    }
    let version = parse_version(&tag)?;
    let body = json_text(payload.get("body"));
    let assets = payload.get("assets");
    let (migration_reason, required_reason, markers_declared) = release_markers(&body);
    let name = match payload.get("name").and_then(serde_json::Value::as_str) {
        Some(value) if !value.is_empty() => value.to_owned(),
        _ => tag.clone(),
    };
    Some(Release {
        tag,
        version,
        url: json_text(payload.get("html_url")),
        name,
        prerelease: payload
            .get("prerelease")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(false),
        downloads: release_downloads(assets),
        assets: release_assets(assets),
        migration_reason,
        required_reason,
        markers_declared,
        teaser: release_teaser(&body),
    })
}

fn accepts(channel: &str, release: &Release) -> bool {
    channel.trim().eq_ignore_ascii_case(BETA_CHANNEL) || !release.prerelease
}

/// Releases retenues pour un canal.
#[must_use]
pub fn channel_candidates<'a>(releases: &'a [Release], channel: &str) -> Vec<&'a Release> {
    releases
        .iter()
        .filter(|release| accepts(channel, release))
        .collect()
}

/// Derniere release d'un canal.
#[must_use]
pub fn select_latest<'a>(releases: &'a [Release], channel: &str) -> Option<&'a Release> {
    channel_candidates(releases, channel)
        .into_iter()
        .max_by_key(|release| release.version)
}

/// Asset a installer pour la plateforme courante.
#[must_use]
pub fn platform_asset<'a>(release: &'a Release, platform: &str) -> Option<&'a Asset> {
    if platform.starts_with("win") {
        return release.find_asset(WINDOWS_PREFIX, ".exe");
    }
    if platform.starts_with("linux") {
        return release.find_asset(LINUX_PREFIX, ".tar.gz");
    }
    None
}

/// Lit un fichier `sha256sum` : somme puis nom de fichier.
#[must_use]
pub fn parse_checksums(text: &str) -> BTreeMap<String, String> {
    let mut result = BTreeMap::new();
    for line in text.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 2 {
            continue;
        }
        let digest = parts[0].to_lowercase();
        if digest.len() != 64
            || !digest
                .chars()
                .all(|character| character.is_ascii_hexdigit())
        {
            continue;
        }
        let name = parts[parts.len() - 1].trim_start_matches('*');
        result.insert(name.to_owned(), digest);
    }
    result
}

/// Canal de publication d'un tag de release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseChannel {
    pub name: String,
    pub expected_branch: String,
    pub prerelease: bool,
    pub version: String,
    /// `python` pour les 0.x, `rust` a partir de 1.0.
    pub family: String,
}

/// Valide un tag et rend le canal attendu.
pub fn channel_for_tag(tag: &str) -> Result<ReleaseChannel, String> {
    const EXPECTED: &str = "tag de release attendu : watcher-vX.Y.Z[-beta.N|-rc.N]";
    let Some(rest) = tag.strip_prefix(TAG_PREFIX) else {
        return Err(EXPECTED.to_owned());
    };
    let Some(rest) = rest.strip_prefix('v') else {
        return Err(EXPECTED.to_owned());
    };
    let valid = {
        let mut parts = rest.splitn(2, '-');
        let base = parts.next().unwrap_or_default();
        let numbers: Vec<&str> = base.split('.').collect();
        let base_ok = numbers.len() == 3
            && numbers
                .iter()
                .all(|number| !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()));
        let suffix_ok = match parts.next() {
            None => true,
            Some(suffix) => ["beta", "rc"].into_iter().any(|label| {
                suffix.strip_prefix(label).is_some_and(|tail| {
                    let tail = tail.strip_prefix('.').unwrap_or(tail);
                    !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit())
                })
            }),
        };
        base_ok && suffix_ok
    };
    if !valid {
        return Err(EXPECTED.to_owned());
    }
    let version =
        parse_version(tag).ok_or_else(|| format!("version illisible dans le tag {tag}"))?;
    let name = if version.is_prerelease() {
        BETA_CHANNEL
    } else {
        STABLE_CHANNEL
    };
    let expected_branch = if version.is_prerelease() {
        "beta"
    } else {
        "main"
    };
    let family = if version.major >= 1 { "rust" } else { "python" };
    Ok(ReleaseChannel {
        name: name.to_owned(),
        expected_branch: expected_branch.to_owned(),
        prerelease: version.is_prerelease(),
        version: format!("{}.{}.{}", version.major, version.minor, version.patch),
        family: family.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn release(tag: &str, prerelease: bool) -> Release {
        Release {
            tag: tag.to_owned(),
            version: parse_version(tag).expect("version"),
            url: format!("https://example.com/{tag}"),
            name: tag.to_owned(),
            prerelease,
            downloads: 0,
            assets: Vec::new(),
            migration_reason: None,
            required_reason: None,
            markers_declared: false,
            teaser: None,
        }
    }

    #[test]
    fn lit_les_versions_et_les_ordonne() {
        assert_eq!(
            parse_version("watcher-v1.2.3"),
            Some(Version {
                major: 1,
                minor: 2,
                patch: 3,
                stage: STAGE_STABLE,
                number: 0
            })
        );
        assert_eq!(
            parse_version("v1.6.0"),
            Some(Version {
                major: 1,
                minor: 6,
                patch: 0,
                stage: STAGE_STABLE,
                number: 0
            })
        );
        assert_eq!(parse_version("pas une version"), None);
        let beta1 = parse_version("watcher-v0.6.0-beta.1").expect("beta1");
        let beta2 = parse_version("watcher-v0.6.0-beta.2").expect("beta2");
        let rc1 = parse_version("watcher-v0.6.0-rc.1").expect("rc1");
        let rc2 = parse_version("watcher-v0.6.0-rc.2").expect("rc2");
        let stable = parse_version("watcher-v0.6.0").expect("stable");
        assert!(beta1 < beta2 && beta2 < rc1 && rc1 < rc2 && rc2 < stable);
        assert_eq!(parse_version("watcher-v0.6.0-beta1"), Some(beta1));
        assert_eq!(parse_version("watcher-v0.6.0-rc1"), Some(rc1));
        assert_eq!(beta1.to_string(), "0.6.0-beta.1");
        assert_eq!(rc1.to_string(), "0.6.0-rc.1");
    }

    #[test]
    fn lit_les_marqueurs_et_le_teaser() {
        let payload = json!({
            "tag_name": "watcher-v0.7.0",
            "body": "CHECKMATE-MIGRATION: format v2\nCHECKMATE-REQUIRED: securite\nCHECKMATE-SUMMARY: Chrome reste ferme."
        });
        let release = parse_release(&payload).expect("release");
        assert!(release.markers_declared);
        assert_eq!(release.migration_reason.as_deref(), Some("format v2"));
        assert_eq!(release.required_reason.as_deref(), Some("securite"));
        assert_eq!(release.teaser.as_deref(), Some("Chrome reste ferme."));
    }

    #[test]
    fn marqueurs_zero_et_teaser_desactive() {
        let payload = json!({
            "tag_name": "watcher-v0.7.0",
            "body": "CHECKMATE-MIGRATION: 0\nCHECKMATE-REQUIRED: 0\nCHECKMATE-SUMMARY: 0"
        });
        let release = parse_release(&payload).expect("release");
        assert!(release.markers_declared);
        assert!(release.migration_reason.is_none());
        assert!(release.teaser.is_none());
    }

    #[test]
    fn ignore_les_tags_legacy() {
        assert!(parse_release(&json!({"tag_name": "v1.6.0"})).is_none());
    }

    #[test]
    fn respecte_les_canaux() {
        let releases = vec![
            release("watcher-v0.6.0", false),
            release("watcher-v0.7.0-beta.1", true),
            release("watcher-v0.7.0-beta.2", true),
        ];
        assert_eq!(
            select_latest(&releases, "stable").map(|r| r.tag.as_str()),
            Some("watcher-v0.6.0")
        );
        assert_eq!(
            select_latest(&releases, "beta").map(|r| r.tag.as_str()),
            Some("watcher-v0.7.0-beta.2")
        );
    }

    #[test]
    fn choisit_l_asset_de_la_plateforme() {
        let mut item = release("watcher-v0.4.2", true);
        item.assets = vec![
            Asset {
                name: "CheckMate-Setup-0.4.2.exe".to_owned(),
                url: "u".to_owned(),
                size: 42,
            },
            Asset {
                name: "CheckMate-linux-0.4.2.tar.gz".to_owned(),
                url: "v".to_owned(),
                size: 0,
            },
        ];
        assert_eq!(
            platform_asset(&item, "win32").map(|a| a.name.as_str()),
            Some("CheckMate-Setup-0.4.2.exe")
        );
        assert_eq!(platform_asset(&item, "linux").map(|a| a.size), Some(0));
        assert!(platform_asset(&item, "darwin").is_none());
    }

    #[test]
    fn lit_les_sommes_sha256() {
        let digest = "a".repeat(64);
        let other = "b".repeat(64);
        let text = format!("{digest}  paquet.tar.gz\n{other} *autre.zip\nignore\n");
        let checksums = parse_checksums(&text);
        assert_eq!(checksums.get("paquet.tar.gz"), Some(&digest));
        assert_eq!(checksums.get("autre.zip"), Some(&other));
    }

    #[test]
    fn valide_les_tags_de_canal() {
        let beta = channel_for_tag("watcher-v0.6.0-beta.1").expect("beta");
        assert_eq!(beta.name, "beta");
        assert_eq!(beta.expected_branch, "beta");
        assert!(beta.prerelease);
        assert_eq!(beta.family, "python");
        let stable = channel_for_tag("watcher-v0.6.0").expect("stable");
        assert_eq!(stable.name, "stable");
        assert_eq!(stable.version, "0.6.0");
        assert_eq!(stable.family, "python");
        assert!(channel_for_tag("v0.6.0").is_err());
        assert!(channel_for_tag("watcher-").is_err());
        assert!(channel_for_tag("watcher-v0.6.0-alpha.1").is_err());
        assert!(channel_for_tag("watcher-v0.6.0-rc").is_err());
        let rc = channel_for_tag("watcher-v0.6.0-rc.1").expect("rc");
        assert_eq!(rc.name, "beta");
        assert_eq!(rc.expected_branch, "beta");
        assert!(rc.prerelease);
        assert_eq!(rc.version, "0.6.0");
    }

    #[test]
    fn la_famille_passe_au_rust_a_partir_de_1_0() {
        let beta = channel_for_tag("watcher-v1.0.0-beta.13").expect("beta");
        assert_eq!(beta.family, "rust");
        assert_eq!(beta.name, "beta");
        let stable = channel_for_tag("watcher-v1.2.3").expect("stable");
        assert_eq!(stable.family, "rust");
        assert_eq!(stable.name, "stable");
    }
}
