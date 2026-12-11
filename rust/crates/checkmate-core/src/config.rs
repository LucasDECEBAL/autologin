//! Chargement, validation et ecriture de `config.toml`.
//!
//! Port de `watcher/src/checkmate_watcher/config.py`. Cette crate ne touche pas
//! au disque : le texte TOML, l'environnement et le trousseau sont fournis par
//! `checkmate-platform`. Les messages d'erreur restent identiques au Python
//! pour que les tests de parite et le guide utilisateur ne divergent pas.

use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

use crate::absence;
use crate::schedule::{self, Schedule, ScheduleError};

/// Service par defaut du trousseau.
pub const DEFAULT_SERVICE: &str = "checkmate-watcher";
/// Canal des versions stables.
pub const STABLE_CHANNEL: &str = "stable";
/// Canal des versions beta.
pub const BETA_CHANNEL: &str = "beta";
/// Canaux acceptes.
pub const CHANNELS: [&str; 2] = [STABLE_CHANNEL, BETA_CHANNEL];
/// Endpoint des statistiques anonymes.
pub const DEFAULT_ANALYTICS_ENDPOINT: &str = "https://main.mprnl.fr/cm-stats/api/event";
/// Endpoint des messages du mainteneur.
pub const DEFAULT_BROADCAST_ENDPOINT: &str = "https://main.mprnl.fr/cm-stats/api/messages";
/// Borne basse du remplissage de signature.
pub const MIN_PADDING_RATIO: f64 = 0.1;
/// Borne haute du remplissage de signature.
pub const MAX_PADDING_RATIO: f64 = 1.0;

/// Configuration invalide ou incomplete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError(pub String);

impl ConfigError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

impl From<ScheduleError> for ConfigError {
    fn from(error: ScheduleError) -> Self {
        Self(format!("[schedule] {error}"))
    }
}

/// Emplacements par defaut, fournis par la couche plateforme.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DefaultPaths {
    pub home: PathBuf,
    pub profile_dir: PathBuf,
    pub state_file: PathBuf,
    pub http_cookies_file: PathBuf,
    pub signature_file: PathBuf,
    pub history_file: PathBuf,
}

impl DefaultPaths {
    /// Valeurs neutres, utiles aux tests purs qui ne lisent pas de chemin.
    #[must_use]
    pub fn placeholder() -> Self {
        Self {
            home: PathBuf::from("/tmp"),
            profile_dir: PathBuf::from("profile"),
            state_file: PathBuf::from("state.json"),
            http_cookies_file: PathBuf::from("http-cookies.json"),
            signature_file: PathBuf::from("signature.json"),
            history_file: PathBuf::from("history.json"),
        }
    }
}

/// Selecteurs CSS du parcours CESAR.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selectors {
    pub attendance_button: Vec<String>,
    pub signature_canvas: Vec<String>,
    pub signature_save: Vec<String>,
    pub confirmation: Vec<String>,
    pub login_username: Vec<String>,
    pub login_password: Vec<String>,
    pub login_submit: Vec<String>,
}

impl Selectors {
    /// Valeurs initiales, identiques a `DEFAULT_SELECTORS`.
    #[must_use]
    pub fn defaults() -> Self {
        fn list(values: &[&str]) -> Vec<String> {
            values.iter().map(|value| (*value).to_owned()).collect()
        }
        Self {
            attendance_button: list(&[
                "button.buttonPresent",
                "button[class*='buttonPresent']",
                "button[data-live-action-param*='present']",
            ]),
            signature_canvas: list(&[
                "canvas[data-written-signature-target='canvas']",
                "canvas[data-written-signature-target]",
                ".swal2-container canvas",
            ]),
            signature_save: list(&[
                "button[data-live-action-param='signed']",
                "button[data-live-action-param*='sign']",
                ".swal2-container button.btn-primary",
            ]),
            confirmation: list(&[".swal2-html-container"]),
            login_username: list(&["input#username"]),
            login_password: list(&["input#password"]),
            login_submit: list(&["button[type='submit'].btn-primary"]),
        }
    }

    /// Ordre d'ecriture des selecteurs dans le TOML.
    pub const NAMES: [&'static str; 7] = [
        "attendance_button",
        "signature_canvas",
        "signature_save",
        "confirmation",
        "login_username",
        "login_password",
        "login_submit",
    ];

    /// Remplace un selecteur par son nom.
    pub fn set(&mut self, name: &str, values: Vec<String>) -> bool {
        match name {
            "attendance_button" => self.attendance_button = values,
            "signature_canvas" => self.signature_canvas = values,
            "signature_save" => self.signature_save = values,
            "confirmation" => self.confirmation = values,
            "login_username" => self.login_username = values,
            "login_password" => self.login_password = values,
            "login_submit" => self.login_submit = values,
            _ => return false,
        }
        true
    }

    /// Valeurs d'un selecteur par son nom.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&[String]> {
        let values = match name {
            "attendance_button" => &self.attendance_button,
            "signature_canvas" => &self.signature_canvas,
            "signature_save" => &self.signature_save,
            "confirmation" => &self.confirmation,
            "login_username" => &self.login_username,
            "login_password" => &self.login_password,
            "login_submit" => &self.login_submit,
            _ => return None,
        };
        Some(values)
    }

    /// Fusionne des selecteurs distants valides avec les valeurs locales.
    pub fn merge(&mut self, remote: &BTreeMap<String, Vec<String>>) {
        for (name, values) in remote {
            self.set(name, values.clone());
        }
    }
}

/// Compte CESAR.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CesarConfig {
    pub base_url: String,
    pub username: String,
    pub password: String,
    pub keyring_service: String,
    pub login_path: String,
    pub dashboard_path: String,
}

impl CesarConfig {
    /// URL du formulaire de connexion.
    #[must_use]
    pub fn login_url(&self) -> String {
        format!("{}{}", self.base_url.trim_end_matches('/'), self.login_path)
    }

    /// URL du tableau de bord.
    #[must_use]
    pub fn dashboard_url(&self) -> String {
        format!(
            "{}{}",
            self.base_url.trim_end_matches('/'),
            self.dashboard_path
        )
    }
}

/// Reglages de la boucle de surveillance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatcherConfig {
    pub poll_interval: i64,
    pub dedupe_ttl: i64,
    pub confirm_timeout: i64,
    pub prompt_retry: i64,
    pub transport: String,
    pub auto_sign: bool,
    pub auto_sign_delay: i64,
    pub headless: bool,
    pub visible_on_sign: bool,
    pub executable_path: Option<String>,
    pub profile_dir: PathBuf,
    pub state_file: PathBuf,
    pub http_cookies_file: PathBuf,
    pub history_file: PathBuf,
}

/// Signature enregistree.
#[derive(Debug, Clone, PartialEq)]
pub struct SignatureConfig {
    pub file: PathBuf,
    pub padding_ratio: f64,
}

/// Notifications bureau.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationConfig {
    pub app_name: String,
    pub icon: String,
    pub enabled: bool,
}

/// Mises a jour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdatesConfig {
    pub enabled: bool,
    pub channel: String,
}

/// Statistiques anonymes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalyticsConfig {
    pub enabled: bool,
    pub endpoint: String,
}

/// Messages diffuses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BroadcastConfig {
    pub enabled: bool,
    pub endpoint: String,
}

/// Veille du soir et detection des absences.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
#[allow(clippy::struct_excessive_bools)]
pub struct VeilleConfig {
    /// Active le controle quotidien.
    pub enabled: bool,
    /// Heure du controle, au format `HH:MM`.
    pub time: String,
    /// Fenetre de reference, en semaines.
    pub reference_weeks: u8,
    /// Active le signal par cours.
    pub per_course: bool,
    /// Active le signal de volume quotidien.
    pub daily_volume: bool,
    /// Nombre d'absences au-dessus de la mediane avant alerte.
    pub volume_threshold: i64,
    /// Conservation de l'historique, en jours.
    pub retention_days: i64,
    /// Envoie une notification quand une absence est inhabituelle.
    pub notify: bool,
    /// Chemin CESAR de la page des absences.
    pub absences_path: String,
    /// Attribut HTML qui porte la liste des cours et absences.
    pub absences_marker: String,
}

impl Default for VeilleConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            time: "19:00".to_owned(),
            reference_weeks: absence::DEFAULT_REFERENCE_WEEKS,
            per_course: true,
            daily_volume: true,
            volume_threshold: absence::DEFAULT_VOLUME_THRESHOLD,
            retention_days: absence::DEFAULT_RETENTION_DAYS,
            notify: true,
            absences_path: "/mes-absences".to_owned(),
            absences_marker: absence::ABSENCES_MARKER.to_owned(),
        }
    }
}

impl VeilleConfig {
    /// Reglages de detection associes.
    #[must_use]
    pub fn detection(&self) -> absence::DetectionConfig {
        absence::DetectionConfig {
            reference_weeks: self.reference_weeks,
            per_course: self.per_course,
            daily_volume: self.daily_volume,
            volume_threshold: self.volume_threshold,
        }
    }
}

/// Configuration complete de l'application.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub cesar: CesarConfig,
    pub watcher: WatcherConfig,
    pub signature: SignatureConfig,
    pub notifications: NotificationConfig,
    pub selectors: Selectors,
    pub schedule: Schedule,
    pub veille: VeilleConfig,
    pub updates: UpdatesConfig,
    pub analytics: AnalyticsConfig,
    pub broadcast: BroadcastConfig,
}

/// Canal par defaut selon la version du binaire.
#[must_use]
pub fn default_channel(version: &str) -> String {
    if version.contains("-beta") || version.contains("-rc") {
        BETA_CHANNEL.to_owned()
    } else {
        STABLE_CHANNEL.to_owned()
    }
}

fn default_updates(enabled: bool, version: &str) -> UpdatesConfig {
    UpdatesConfig {
        enabled,
        channel: default_channel(version),
    }
}

/// Configuration recommandee par l'assistant.
#[must_use]
pub fn default_config(paths: &DefaultPaths, version: &str) -> Config {
    Config {
        cesar: CesarConfig {
            base_url: "https://cesar.emineo-education.fr".to_owned(),
            username: String::new(),
            password: String::new(),
            keyring_service: DEFAULT_SERVICE.to_owned(),
            login_path: "/connexion".to_owned(),
            dashboard_path: "/".to_owned(),
        },
        watcher: WatcherConfig {
            poll_interval: 10,
            dedupe_ttl: 3600,
            confirm_timeout: 300,
            prompt_retry: 300,
            transport: "http".to_owned(),
            auto_sign: false,
            auto_sign_delay: 20,
            headless: true,
            visible_on_sign: true,
            executable_path: None,
            profile_dir: paths.profile_dir.clone(),
            state_file: paths.state_file.clone(),
            http_cookies_file: paths.http_cookies_file.clone(),
            history_file: paths.history_file.clone(),
        },
        signature: SignatureConfig {
            file: paths.signature_file.clone(),
            padding_ratio: 0.9,
        },
        notifications: NotificationConfig {
            app_name: "CheckMate".to_owned(),
            icon: "dialog-information".to_owned(),
            enabled: true,
        },
        selectors: Selectors::defaults(),
        schedule: Schedule {
            enabled: true,
            days: crate::schedule::parse_days(&crate::schedule::DEFAULT_DAYS.map(str::to_owned))
                .unwrap_or_default(),
            windows: crate::schedule::parse_windows(
                &crate::schedule::DEFAULT_WINDOWS.map(str::to_owned),
            )
            .unwrap_or_default(),
        },
        veille: VeilleConfig::default(),
        updates: default_updates(true, version),
        analytics: AnalyticsConfig {
            enabled: true,
            endpoint: DEFAULT_ANALYTICS_ENDPOINT.to_owned(),
        },
        broadcast: BroadcastConfig {
            enabled: true,
            endpoint: DEFAULT_BROADCAST_ENDPOINT.to_owned(),
        },
    }
}

fn table<'a>(root: &'a toml::Table, name: &str) -> Result<&'a toml::Table, ConfigError> {
    match root.get(name) {
        None => Ok(empty_table()),
        Some(toml::Value::Table(table)) => Ok(table),
        Some(_) => Err(ConfigError::new(format!(
            "[{name}] doit être une table TOML"
        ))),
    }
}

fn empty_table() -> &'static toml::Table {
    static EMPTY: std::sync::OnceLock<toml::Table> = std::sync::OnceLock::new();
    EMPTY.get_or_init(toml::Table::new)
}

fn require(table: &toml::Table, key: &str, table_name: &str) -> Result<String, ConfigError> {
    match table.get(key).and_then(toml::Value::as_str) {
        Some(value) if !value.trim().is_empty() => Ok(value.trim().to_owned()),
        _ => Err(ConfigError::new(format!(
            "[{table_name}] {key} est obligatoire"
        ))),
    }
}

#[allow(clippy::cast_possible_truncation)]
fn integer(table: &toml::Table, key: &str, default: i64) -> Result<i64, ConfigError> {
    match table.get(key) {
        None => Ok(default),
        Some(toml::Value::Integer(value)) => Ok(*value),
        Some(toml::Value::Float(value)) => Ok(*value as i64),
        Some(toml::Value::String(value)) => value
            .trim()
            .parse::<i64>()
            .map_err(|_| ConfigError::new(format!("[{key}] doit être un entier"))),
        Some(_) => Err(ConfigError::new(format!("[{key}] doit être un entier"))),
    }
}

fn boolean(table: &toml::Table, key: &str, default: bool) -> Result<bool, ConfigError> {
    match table.get(key) {
        None => Ok(default),
        Some(toml::Value::Boolean(value)) => Ok(*value),
        Some(toml::Value::Integer(value)) => Ok(*value != 0),
        Some(toml::Value::String(value)) => Ok(!matches!(
            value.trim().to_lowercase().as_str(),
            "" | "0" | "false" | "non" | "off"
        )),
        Some(_) => Err(ConfigError::new(format!("[{key}] doit être un booléen"))),
    }
}

fn text(table: &toml::Table, key: &str, default: &str) -> String {
    match table.get(key) {
        Some(toml::Value::String(value)) => value.clone(),
        Some(value) => value.to_string(),
        None => default.to_owned(),
    }
}

fn optional_text(table: &toml::Table, key: &str) -> Option<String> {
    match table.get(key) {
        Some(toml::Value::String(value)) if !value.is_empty() => Some(value.clone()),
        Some(toml::Value::String(_)) | None => None,
        Some(value) => Some(value.to_string()),
    }
}

#[allow(clippy::cast_precision_loss)]
fn float(table: &toml::Table, key: &str, default: f64) -> Result<f64, ConfigError> {
    match table.get(key) {
        None => Ok(default),
        Some(toml::Value::Float(value)) => Ok(*value),
        Some(toml::Value::Integer(value)) => Ok(*value as f64),
        Some(toml::Value::String(value)) => value
            .trim()
            .parse::<f64>()
            .map_err(|_| ConfigError::new(format!("[{key}] doit être un nombre"))),
        Some(_) => Err(ConfigError::new(format!("[{key}] doit être un nombre"))),
    }
}

fn expand_path(value: &str, paths: &DefaultPaths, environment: &Environment<'_>) -> PathBuf {
    let mut text = value.to_owned();
    if let Some(rest) = text.strip_prefix('~') {
        let home = paths.home.to_string_lossy();
        text = format!("{home}{rest}");
    }
    expand_environment(&text, environment).into()
}

fn expand_environment(value: &str, environment: &Environment<'_>) -> String {
    // Remplacement minimal de `$VAR` et `${VAR}`, comme `os.path.expandvars`.
    let mut output = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(character) = chars.next() {
        if character != '$' {
            output.push(character);
            continue;
        }
        let braced = chars.peek() == Some(&'{');
        if braced {
            chars.next();
        }
        let mut name = String::new();
        while let Some(next) = chars.peek().copied() {
            if next.is_ascii_alphanumeric() || next == '_' {
                name.push(next);
                chars.next();
            } else {
                break;
            }
        }
        if braced {
            if chars.peek() == Some(&'}') {
                chars.next();
                if name.is_empty() {
                    output.push_str("${}");
                } else if let Some(value) = environment(&name) {
                    output.push_str(&value);
                } else {
                    output.push_str("${");
                    output.push_str(&name);
                    output.push('}');
                }
                continue;
            }
            output.push_str("${");
            output.push_str(&name);
            continue;
        }
        if name.is_empty() {
            output.push('$');
        } else if let Some(value) = environment(&name) {
            output.push_str(&value);
        } else {
            output.push('$');
            output.push_str(&name);
        }
    }
    output
}

fn path(
    table: &toml::Table,
    key: &str,
    default: &std::path::Path,
    paths: &DefaultPaths,
    environment: &Environment<'_>,
) -> PathBuf {
    match table.get(key) {
        Some(toml::Value::String(value)) => expand_path(value, paths, environment),
        Some(value) => expand_path(&value.to_string(), paths, environment),
        None => default.to_path_buf(),
    }
}

fn http(value: &str, name: &str, key: &str) -> Result<String, ConfigError> {
    if value.starts_with("http://") || value.starts_with("https://") {
        Ok(value.to_owned())
    } else {
        Err(ConfigError::new(format!(
            "[{name}] {key} doit commencer par http:// ou https://"
        )))
    }
}

fn normalize_channel(raw: &str) -> String {
    raw.trim().to_lowercase()
}

fn validate_channel(channel: &str) -> Result<String, ConfigError> {
    if CHANNELS.contains(&channel) {
        return Ok(channel.to_owned());
    }
    let values = CHANNELS
        .iter()
        .map(|item| format!("'{item}'"))
        .collect::<Vec<_>>()
        .join(", ");
    Err(ConfigError::new(format!(
        "[updates] channel doit valoir {values}"
    )))
}

/// Lit le canal, avec `include_prerelease` comme alias historique.
pub fn parse_updates_channel(table: &toml::Table, version: &str) -> Result<String, ConfigError> {
    match table.get("channel") {
        Some(value) => validate_channel(&normalize_channel(
            value.as_str().unwrap_or(&value.to_string()),
        )),
        None => match table.get("include_prerelease") {
            Some(value) => {
                let beta = value.as_bool().unwrap_or(false);
                Ok(if beta { BETA_CHANNEL } else { STABLE_CHANNEL }.to_owned())
            }
            None => Ok(default_channel(version)),
        },
    }
}

fn selector_list(key: &str, raw: Option<&toml::Value>) -> Result<Vec<String>, ConfigError> {
    let values = match raw {
        None => return Ok(Vec::new()),
        Some(toml::Value::String(value)) => vec![value.clone()],
        Some(toml::Value::Array(items)) => items
            .iter()
            .map(|item| item.as_str().unwrap_or_default().to_owned())
            .collect::<Vec<_>>(),
        Some(_) => {
            return Err(ConfigError::new(format!(
                "selecteurs.{key} doit être une liste de selecteurs CSS non vides"
            )));
        }
    };
    if values.is_empty() || values.iter().any(|item| item.trim().is_empty()) {
        return Err(ConfigError::new(format!(
            "selecteurs.{key} doit être une liste de selecteurs CSS non vides"
        )));
    }
    Ok(values
        .into_iter()
        .map(|item| item.trim().to_owned())
        .collect())
}

fn load_selectors(root: &toml::Table) -> Result<Selectors, ConfigError> {
    let mut selectors = Selectors::defaults();
    let raw = table(root, "selectors")?;
    for name in Selectors::NAMES {
        if raw.contains_key(name) {
            let values = selector_list(name, raw.get(name))?;
            selectors.set(name, values);
        }
    }
    Ok(selectors)
}

/// Source du mot de passe du trousseau.
pub type KeyringLookup<'a> = dyn Fn(&str, &str) -> Option<String> + 'a;
/// Source de l'environnement.
pub type Environment<'a> = dyn Fn(&str) -> Option<String> + 'a;

fn env_password(table: &toml::Table, environment: &Environment<'_>) -> String {
    let Some(name) = table.get("password_env").and_then(toml::Value::as_str) else {
        return String::new();
    };
    if name.is_empty() {
        return String::new();
    }
    environment(name).unwrap_or_default()
}

fn resolve_password(
    table: &toml::Table,
    username: &str,
    service: &str,
    require_password: bool,
    environment: &Environment<'_>,
    keyring: &KeyringLookup<'_>,
) -> Result<String, ConfigError> {
    if let Some(value) = table
        .get("password")
        .and_then(toml::Value::as_str)
        .filter(|value| !value.is_empty())
    {
        return Ok(value.to_owned());
    }
    let from_env = env_password(table, environment);
    if !from_env.is_empty() {
        return Ok(from_env);
    }
    if let Some(value) = keyring(service, username).filter(|value| !value.is_empty()) {
        return Ok(value);
    }
    if require_password {
        return Err(ConfigError::new(
            "[cesar] mot de passe introuvable : renseigne password ou \
             password_env, ou lance 'checkmate-watcher set-password'",
        ));
    }
    Ok(String::new())
}

fn load_cesar(
    root: &toml::Table,
    require_password: bool,
    environment: &Environment<'_>,
    keyring: &KeyringLookup<'_>,
) -> Result<CesarConfig, ConfigError> {
    let raw = table(root, "cesar")?;
    let username = require(raw, "username", "cesar")?;
    let service = text(raw, "keyring_service", DEFAULT_SERVICE);
    let base = require(raw, "base_url", "cesar")?
        .trim_end_matches('/')
        .to_owned();
    let password = resolve_password(
        raw,
        &username,
        &service,
        require_password,
        environment,
        keyring,
    )?;
    let base_url = http(&base, "cesar", "base_url")?;
    Ok(CesarConfig {
        base_url,
        username,
        password,
        keyring_service: service,
        login_path: text(raw, "login_path", "/connexion"),
        dashboard_path: text(raw, "dashboard_path", "/"),
    })
}

fn load_watcher(
    root: &toml::Table,
    paths: &DefaultPaths,
    environment: &Environment<'_>,
) -> Result<WatcherConfig, ConfigError> {
    let raw = table(root, "watcher")?;
    let defaults = WatcherConfig {
        poll_interval: 60,
        dedupe_ttl: 3600,
        confirm_timeout: 300,
        prompt_retry: 300,
        transport: "http".to_owned(),
        auto_sign: false,
        auto_sign_delay: 20,
        headless: false,
        visible_on_sign: true,
        executable_path: None,
        profile_dir: paths.profile_dir.clone(),
        state_file: paths.state_file.clone(),
        http_cookies_file: paths.http_cookies_file.clone(),
        history_file: paths.history_file.clone(),
    };
    Ok(WatcherConfig {
        poll_interval: integer(raw, "poll_interval", defaults.poll_interval)?,
        dedupe_ttl: integer(raw, "dedupe_ttl", defaults.dedupe_ttl)?,
        confirm_timeout: integer(raw, "confirm_timeout", defaults.confirm_timeout)?,
        prompt_retry: integer(raw, "prompt_retry", defaults.prompt_retry)?,
        transport: text(raw, "transport", &defaults.transport)
            .trim()
            .to_lowercase(),
        auto_sign: boolean(raw, "auto_sign", defaults.auto_sign)?,
        auto_sign_delay: integer(raw, "auto_sign_delay", defaults.auto_sign_delay)?,
        headless: boolean(raw, "headless", defaults.headless)?,
        visible_on_sign: boolean(raw, "visible_on_sign", defaults.visible_on_sign)?,
        executable_path: optional_text(raw, "executable_path"),
        profile_dir: path(
            raw,
            "profile_dir",
            &defaults.profile_dir,
            paths,
            environment,
        ),
        state_file: path(raw, "state_file", &defaults.state_file, paths, environment),
        http_cookies_file: path(
            raw,
            "http_cookies_file",
            &defaults.http_cookies_file,
            paths,
            environment,
        ),
        history_file: path(
            raw,
            "history_file",
            &defaults.history_file,
            paths,
            environment,
        ),
    })
}

fn load_signature(
    root: &toml::Table,
    paths: &DefaultPaths,
    environment: &Environment<'_>,
) -> Result<SignatureConfig, ConfigError> {
    let raw = table(root, "signature")?;
    Ok(SignatureConfig {
        file: path(raw, "file", &paths.signature_file, paths, environment),
        padding_ratio: float(raw, "padding_ratio", 0.9)?,
    })
}

fn load_notifications(root: &toml::Table) -> Result<NotificationConfig, ConfigError> {
    let raw = table(root, "notifications")?;
    Ok(NotificationConfig {
        app_name: text(raw, "app_name", "CheckMate"),
        icon: text(raw, "icon", "dialog-information"),
        enabled: boolean(raw, "enabled", true)?,
    })
}

fn load_schedule(root: &toml::Table) -> Result<Schedule, ConfigError> {
    let raw = table(root, "schedule")?;
    let enabled = boolean(raw, "enabled", false)?;
    let days = string_list(raw.get("days"), &schedule::DEFAULT_DAYS)?;
    let windows = string_list(raw.get("windows"), &schedule::DEFAULT_WINDOWS)?;
    Ok(Schedule {
        enabled,
        days: schedule::parse_days(&days)?,
        windows: schedule::parse_windows(&windows)?,
    })
}

fn string_list(value: Option<&toml::Value>, default: &[&str]) -> Result<Vec<String>, ConfigError> {
    match value {
        None => Ok(default.iter().map(|item| (*item).to_owned()).collect()),
        Some(toml::Value::String(item)) => Ok(vec![item.clone()]),
        Some(toml::Value::Array(items)) => Ok(items
            .iter()
            .map(|item| item.as_str().unwrap_or_default().to_owned())
            .collect()),
        Some(_) => Err(ConfigError::new(
            "une liste de chaines est attendue".to_owned(),
        )),
    }
}

fn load_veille(root: &toml::Table) -> Result<VeilleConfig, ConfigError> {
    let raw = table(root, "veille")?;
    let time = text(raw, "time", "19:00");
    let parsed_time =
        schedule::parse_time(&time).map_err(|error| ConfigError(format!("[veille] {error}")))?;
    let reference_weeks = integer(
        raw,
        "reference_weeks",
        i64::from(absence::DEFAULT_REFERENCE_WEEKS),
    )?;
    let reference_weeks = u8::try_from(reference_weeks)
        .ok()
        .filter(|value| {
            (absence::MIN_REFERENCE_WEEKS..=absence::MAX_REFERENCE_WEEKS).contains(value)
        })
        .ok_or_else(|| {
            ConfigError(format!(
                "[veille] reference_weeks doit être entre {} et {}",
                absence::MIN_REFERENCE_WEEKS,
                absence::MAX_REFERENCE_WEEKS
            ))
        })?;
    let volume_threshold = integer(raw, "volume_threshold", absence::DEFAULT_VOLUME_THRESHOLD)?;
    if !(0..=5).contains(&volume_threshold) {
        return Err(ConfigError(
            "[veille] volume_threshold doit être entre 0 et 5".to_owned(),
        ));
    }
    let retention_days = integer(raw, "retention_days", absence::DEFAULT_RETENTION_DAYS)?;
    if !(30..=3650).contains(&retention_days) {
        return Err(ConfigError(
            "[veille] retention_days doit être entre 30 et 3650".to_owned(),
        ));
    }
    let default_absences_path = VeilleConfig::default().absences_path;
    let absences_path = text(raw, "absences_path", &default_absences_path)
        .trim()
        .to_owned();
    if !absences_path.starts_with('/') {
        return Err(ConfigError(
            "[veille] absences_path doit commencer par /".to_owned(),
        ));
    }
    let absences_marker = text(raw, "absences_marker", absence::ABSENCES_MARKER)
        .trim()
        .to_owned();
    if absences_marker.is_empty() {
        return Err(ConfigError(
            "[veille] absences_marker ne doit pas être vide".to_owned(),
        ));
    }
    Ok(VeilleConfig {
        enabled: boolean(raw, "enabled", true)?,
        time: schedule::time_text(parsed_time),
        reference_weeks,
        per_course: boolean(raw, "per_course", true)?,
        daily_volume: boolean(raw, "daily_volume", true)?,
        volume_threshold,
        retention_days,
        notify: boolean(raw, "notify", true)?,
        absences_path,
        absences_marker,
    })
}

fn load_updates(root: &toml::Table, version: &str) -> Result<UpdatesConfig, ConfigError> {
    let raw = table(root, "updates")?;
    Ok(UpdatesConfig {
        enabled: boolean(raw, "enabled", true)?,
        channel: parse_updates_channel(raw, version)?,
    })
}

fn load_analytics(root: &toml::Table) -> Result<AnalyticsConfig, ConfigError> {
    let raw = table(root, "analytics")?;
    let enabled = boolean(raw, "enabled", true)?;
    let endpoint = text(raw, "endpoint", DEFAULT_ANALYTICS_ENDPOINT);
    if enabled {
        http(&endpoint, "analytics", "endpoint")?;
    }
    Ok(AnalyticsConfig { enabled, endpoint })
}

fn load_broadcast(root: &toml::Table) -> Result<BroadcastConfig, ConfigError> {
    let raw = table(root, "broadcast")?;
    let enabled = boolean(raw, "enabled", true)?;
    let endpoint = text(raw, "endpoint", DEFAULT_BROADCAST_ENDPOINT);
    if enabled {
        http(&endpoint, "broadcast", "endpoint")?;
    }
    Ok(BroadcastConfig { enabled, endpoint })
}

fn validate_watcher(watcher: &WatcherConfig) -> Result<(), ConfigError> {
    if watcher.transport != "browser" && watcher.transport != "http" {
        return Err(ConfigError::new(
            "[watcher] transport doit valoir 'browser' ou 'http'",
        ));
    }
    if watcher.poll_interval < 10 {
        return Err(ConfigError::new(
            "[watcher] poll_interval doit être >= 10 secondes",
        ));
    }
    if watcher.confirm_timeout < 10 {
        return Err(ConfigError::new(
            "[watcher] confirm_timeout doit être >= 10 secondes",
        ));
    }
    if watcher.prompt_retry < 30 {
        return Err(ConfigError::new(
            "[watcher] prompt_retry doit être >= 30 secondes",
        ));
    }
    Ok(())
}

fn validate_padding(signature: &SignatureConfig) -> Result<(), ConfigError> {
    let ratio = signature.padding_ratio;
    if !(MIN_PADDING_RATIO..=MAX_PADDING_RATIO).contains(&ratio) {
        return Err(ConfigError::new(format!(
            "[signature] padding_ratio doit etre entre {MIN_PADDING_RATIO} et \
             {MAX_PADDING_RATIO}"
        )));
    }
    Ok(())
}

/// Charge une configuration depuis un texte TOML.
pub fn load_config(
    text: &str,
    paths: &DefaultPaths,
    version: &str,
    environment: &Environment<'_>,
    keyring: &KeyringLookup<'_>,
    require_password: bool,
) -> Result<Config, ConfigError> {
    let root = text
        .parse::<toml::Table>()
        .map_err(|error| ConfigError::new(format!("TOML invalide : {error}")))?;
    let config = Config {
        cesar: load_cesar(&root, require_password, environment, keyring)?,
        watcher: load_watcher(&root, paths, environment)?,
        signature: load_signature(&root, paths, environment)?,
        notifications: load_notifications(&root)?,
        selectors: load_selectors(&root)?,
        schedule: load_schedule(&root)?,
        veille: load_veille(&root)?,
        updates: load_updates(&root, version)?,
        analytics: load_analytics(&root)?,
        broadcast: load_broadcast(&root)?,
    };
    validate_watcher(&config.watcher)?;
    validate_padding(&config.signature)?;
    Ok(config)
}

fn days_to_names(days: &[u8]) -> Vec<String> {
    let mut items = days
        .iter()
        .filter_map(|index| schedule::day_name(*index).map(str::to_owned))
        .collect::<Vec<_>>();
    items.sort_by_key(|name| schedule::day_index(name));
    items
}

fn strings_to_array(values: &[String]) -> toml::Value {
    toml::Value::Array(
        values
            .iter()
            .map(|value| toml::Value::String(value.clone()))
            .collect(),
    )
}

fn toml_table(pairs: Vec<(&str, toml::Value)>) -> toml::Value {
    let mut table = toml::Table::new();
    for (key, value) in pairs {
        table.insert(key.to_owned(), value);
    }
    toml::Value::Table(table)
}

/// Convertit la configuration en table TOML, sans secret sauf demande.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn config_to_toml(
    config: &Config,
    password: Option<&str>,
    password_env: Option<&str>,
) -> toml::Value {
    let mut cesar = vec![
        (
            "base_url",
            toml::Value::String(config.cesar.base_url.clone()),
        ),
        (
            "login_path",
            toml::Value::String(config.cesar.login_path.clone()),
        ),
        (
            "dashboard_path",
            toml::Value::String(config.cesar.dashboard_path.clone()),
        ),
        (
            "username",
            toml::Value::String(config.cesar.username.clone()),
        ),
        (
            "keyring_service",
            toml::Value::String(config.cesar.keyring_service.clone()),
        ),
    ];
    if let Some(value) = password {
        cesar.push(("password", toml::Value::String(value.to_owned())));
    } else if let Some(value) = password_env {
        cesar.push(("password_env", toml::Value::String(value.to_owned())));
    }

    let watcher = &config.watcher;
    let mut watcher_pairs = vec![
        ("poll_interval", toml::Value::Integer(watcher.poll_interval)),
        ("dedupe_ttl", toml::Value::Integer(watcher.dedupe_ttl)),
        (
            "confirm_timeout",
            toml::Value::Integer(watcher.confirm_timeout),
        ),
        ("prompt_retry", toml::Value::Integer(watcher.prompt_retry)),
        ("transport", toml::Value::String(watcher.transport.clone())),
        ("auto_sign", toml::Value::Boolean(watcher.auto_sign)),
        (
            "auto_sign_delay",
            toml::Value::Integer(watcher.auto_sign_delay),
        ),
        ("headless", toml::Value::Boolean(watcher.headless)),
        (
            "visible_on_sign",
            toml::Value::Boolean(watcher.visible_on_sign),
        ),
        (
            "profile_dir",
            toml::Value::String(watcher.profile_dir.to_string_lossy().into_owned()),
        ),
        (
            "state_file",
            toml::Value::String(watcher.state_file.to_string_lossy().into_owned()),
        ),
        (
            "http_cookies_file",
            toml::Value::String(watcher.http_cookies_file.to_string_lossy().into_owned()),
        ),
        (
            "history_file",
            toml::Value::String(watcher.history_file.to_string_lossy().into_owned()),
        ),
    ];
    if let Some(value) = &watcher.executable_path {
        watcher_pairs.push(("executable_path", toml::Value::String(value.clone())));
    }

    let schedule_windows = config
        .schedule
        .windows
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>();

    let mut selectors = toml::Table::new();
    for name in Selectors::NAMES {
        let values = config.selectors.get(name).unwrap_or_default();
        selectors.insert(name.to_owned(), strings_to_array(values));
    }

    let mut root = toml::Table::new();
    root.insert("cesar".to_owned(), toml_table(cesar));
    root.insert("watcher".to_owned(), toml_table(watcher_pairs));
    root.insert(
        "signature".to_owned(),
        toml_table(vec![
            (
                "file",
                toml::Value::String(config.signature.file.to_string_lossy().into_owned()),
            ),
            (
                "padding_ratio",
                toml::Value::Float(config.signature.padding_ratio),
            ),
        ]),
    );
    root.insert(
        "notifications".to_owned(),
        toml_table(vec![
            (
                "app_name",
                toml::Value::String(config.notifications.app_name.clone()),
            ),
            (
                "icon",
                toml::Value::String(config.notifications.icon.clone()),
            ),
            (
                "enabled",
                toml::Value::Boolean(config.notifications.enabled),
            ),
        ]),
    );
    root.insert(
        "schedule".to_owned(),
        toml_table(vec![
            ("enabled", toml::Value::Boolean(config.schedule.enabled)),
            (
                "days",
                strings_to_array(&days_to_names(&config.schedule.days)),
            ),
            ("windows", strings_to_array(&schedule_windows)),
        ]),
    );
    root.insert(
        "veille".to_owned(),
        toml_table(vec![
            ("enabled", toml::Value::Boolean(config.veille.enabled)),
            ("time", toml::Value::String(config.veille.time.clone())),
            (
                "reference_weeks",
                toml::Value::Integer(i64::from(config.veille.reference_weeks)),
            ),
            ("per_course", toml::Value::Boolean(config.veille.per_course)),
            (
                "daily_volume",
                toml::Value::Boolean(config.veille.daily_volume),
            ),
            (
                "volume_threshold",
                toml::Value::Integer(config.veille.volume_threshold),
            ),
            (
                "retention_days",
                toml::Value::Integer(config.veille.retention_days),
            ),
            ("notify", toml::Value::Boolean(config.veille.notify)),
            (
                "absences_path",
                toml::Value::String(config.veille.absences_path.clone()),
            ),
            (
                "absences_marker",
                toml::Value::String(config.veille.absences_marker.clone()),
            ),
        ]),
    );
    root.insert(
        "updates".to_owned(),
        toml_table(vec![
            ("enabled", toml::Value::Boolean(config.updates.enabled)),
            (
                "channel",
                toml::Value::String(config.updates.channel.clone()),
            ),
        ]),
    );
    root.insert(
        "analytics".to_owned(),
        toml_table(vec![
            ("enabled", toml::Value::Boolean(config.analytics.enabled)),
            (
                "endpoint",
                toml::Value::String(config.analytics.endpoint.clone()),
            ),
        ]),
    );
    root.insert(
        "broadcast".to_owned(),
        toml_table(vec![
            ("enabled", toml::Value::Boolean(config.broadcast.enabled)),
            (
                "endpoint",
                toml::Value::String(config.broadcast.endpoint.clone()),
            ),
        ]),
    );
    root.insert("selectors".to_owned(), toml::Value::Table(selectors));
    toml::Value::Table(root)
}

/// Serialise la configuration en TOML.
#[must_use]
pub fn config_to_toml_string(
    config: &Config,
    password: Option<&str>,
    password_env: Option<&str>,
) -> String {
    toml::to_string_pretty(&config_to_toml(config, password, password_env)).unwrap_or_default()
}

/// Change le canal dans une table TOML existante, sans toucher aux secrets.
pub fn set_updates_channel(root: &mut toml::Table, channel: &str) -> Result<(), ConfigError> {
    let channel = validate_channel(&normalize_channel(channel))?;
    let value = root
        .entry("updates".to_owned())
        .or_insert_with(|| toml::Value::Table(toml::Table::new()));
    let toml::Value::Table(table) = value else {
        return Err(ConfigError::new("[updates] doit être une table TOML"));
    };
    table.insert("channel".to_owned(), toml::Value::String(channel));
    Ok(())
}

/// Change le canal dans un document TOML existant en preservant commentaires et formatage.
pub fn set_updates_channel_doc(
    doc: &mut toml_edit::DocumentMut,
    channel: &str,
) -> Result<(), ConfigError> {
    let channel = validate_channel(&normalize_channel(channel))?;
    let table = ensure_table(doc, "updates")?;
    set_string(table, "channel", &channel);
    Ok(())
}

fn ensure_table<'a>(
    doc: &'a mut toml_edit::DocumentMut,
    name: &str,
) -> Result<&'a mut toml_edit::Table, ConfigError> {
    if !doc.contains_key(name) {
        doc[name] = toml_edit::Item::Table(toml_edit::Table::new());
    }
    doc[name]
        .as_table_mut()
        .ok_or_else(|| ConfigError::new(format!("[{name}] doit être une table TOML")))
}

fn set_string(table: &mut toml_edit::Table, key: &str, value: &str) {
    set_value(table, key, toml_edit::Value::from(value));
}

fn set_int(table: &mut toml_edit::Table, key: &str, value: i64) {
    set_value(table, key, toml_edit::Value::from(value));
}

fn set_bool(table: &mut toml_edit::Table, key: &str, value: bool) {
    set_value(table, key, toml_edit::Value::from(value));
}

fn set_float(table: &mut toml_edit::Table, key: &str, value: f64) {
    set_value(table, key, toml_edit::Value::from(value));
}

fn set_string_array(table: &mut toml_edit::Table, key: &str, values: &[String]) {
    let mut array = toml_edit::Array::new();
    for value in values {
        array.push(value.as_str());
    }
    set_value(table, key, toml_edit::Value::Array(array));
}

fn set_value(table: &mut toml_edit::Table, key: &str, value: toml_edit::Value) {
    if let Some(item) = table.get_mut(key)
        && let Some(existing) = item.as_value_mut()
    {
        let decor = existing.decor().clone();
        *existing = value;
        *existing.decor_mut() = decor;
        return;
    }
    // Preserve key formatting when absent as value? no, it's a new item.
    table.insert(key, toml_edit::Item::Value(value));
}

fn remove_key(table: &mut toml_edit::Table, key: &str) {
    table.remove(key);
}

/// Met a jour un document TOML existant avec la configuration, en preservant
/// commentaires et formatage des valeurs deja presentes.
pub fn patch_toml_document(
    doc: &mut toml_edit::DocumentMut,
    config: &Config,
    password: Option<&str>,
    password_env: Option<&str>,
) {
    patch_cesar(doc, config, password, password_env);
    patch_watcher(doc, config);
    patch_signature(doc, config);
    patch_notifications(doc, config);
    patch_schedule(doc, config);
    patch_veille(doc, config);
    patch_updates(doc, config);
    patch_analytics(doc, config);
    patch_broadcast(doc, config);
    patch_selectors(doc, config);
}

fn patch_cesar(
    doc: &mut toml_edit::DocumentMut,
    config: &Config,
    password: Option<&str>,
    password_env: Option<&str>,
) {
    let Ok(table) = ensure_table(doc, "cesar") else {
        return;
    };
    set_string(table, "base_url", &config.cesar.base_url);
    set_string(table, "login_path", &config.cesar.login_path);
    set_string(table, "dashboard_path", &config.cesar.dashboard_path);
    set_string(table, "username", &config.cesar.username);
    set_string(table, "keyring_service", &config.cesar.keyring_service);
    if let Some(value) = password {
        set_string(table, "password", value);
        remove_key(table, "password_env");
    } else if let Some(value) = password_env {
        set_string(table, "password_env", value);
        remove_key(table, "password");
    } else {
        remove_key(table, "password");
        remove_key(table, "password_env");
    }
}

fn patch_watcher(doc: &mut toml_edit::DocumentMut, config: &Config) {
    let Ok(table) = ensure_table(doc, "watcher") else {
        return;
    };
    let watcher = &config.watcher;
    set_int(table, "poll_interval", watcher.poll_interval);
    set_int(table, "dedupe_ttl", watcher.dedupe_ttl);
    set_int(table, "confirm_timeout", watcher.confirm_timeout);
    set_int(table, "prompt_retry", watcher.prompt_retry);
    set_string(table, "transport", &watcher.transport);
    set_bool(table, "auto_sign", watcher.auto_sign);
    set_int(table, "auto_sign_delay", watcher.auto_sign_delay);
    set_bool(table, "headless", watcher.headless);
    set_bool(table, "visible_on_sign", watcher.visible_on_sign);
    set_string(table, "profile_dir", &watcher.profile_dir.to_string_lossy());
    set_string(table, "state_file", &watcher.state_file.to_string_lossy());
    set_string(
        table,
        "http_cookies_file",
        &watcher.http_cookies_file.to_string_lossy(),
    );
    set_string(
        table,
        "history_file",
        &watcher.history_file.to_string_lossy(),
    );
    if let Some(value) = &watcher.executable_path {
        set_string(table, "executable_path", value);
    } else {
        remove_key(table, "executable_path");
    }
}

fn patch_signature(doc: &mut toml_edit::DocumentMut, config: &Config) {
    let Ok(table) = ensure_table(doc, "signature") else {
        return;
    };
    set_string(table, "file", &config.signature.file.to_string_lossy());
    set_float(table, "padding_ratio", config.signature.padding_ratio);
}

fn patch_notifications(doc: &mut toml_edit::DocumentMut, config: &Config) {
    let Ok(table) = ensure_table(doc, "notifications") else {
        return;
    };
    set_string(table, "app_name", &config.notifications.app_name);
    set_string(table, "icon", &config.notifications.icon);
    set_bool(table, "enabled", config.notifications.enabled);
}

fn patch_schedule(doc: &mut toml_edit::DocumentMut, config: &Config) {
    let Ok(table) = ensure_table(doc, "schedule") else {
        return;
    };
    set_bool(table, "enabled", config.schedule.enabled);
    set_string_array(table, "days", &days_to_names(&config.schedule.days));
    let windows = config
        .schedule
        .windows
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>();
    set_string_array(table, "windows", &windows);
}

/// Ecrit la section `[veille]` dans un document TOML existant.
pub fn set_veille_doc(doc: &mut toml_edit::DocumentMut, veille: &VeilleConfig) {
    let Ok(table) = ensure_table(doc, "veille") else {
        return;
    };
    set_bool(table, "enabled", veille.enabled);
    set_string(table, "time", &veille.time);
    set_int(table, "reference_weeks", i64::from(veille.reference_weeks));
    set_bool(table, "per_course", veille.per_course);
    set_bool(table, "daily_volume", veille.daily_volume);
    set_int(table, "volume_threshold", veille.volume_threshold);
    set_int(table, "retention_days", veille.retention_days);
    set_bool(table, "notify", veille.notify);
    set_string(table, "absences_path", &veille.absences_path);
    set_string(table, "absences_marker", &veille.absences_marker);
}

fn patch_veille(doc: &mut toml_edit::DocumentMut, config: &Config) {
    set_veille_doc(doc, &config.veille);
}

fn patch_updates(doc: &mut toml_edit::DocumentMut, config: &Config) {
    let Ok(table) = ensure_table(doc, "updates") else {
        return;
    };
    set_bool(table, "enabled", config.updates.enabled);
    set_string(table, "channel", &config.updates.channel);
}

fn patch_analytics(doc: &mut toml_edit::DocumentMut, config: &Config) {
    let Ok(table) = ensure_table(doc, "analytics") else {
        return;
    };
    set_bool(table, "enabled", config.analytics.enabled);
    set_string(table, "endpoint", &config.analytics.endpoint);
}

fn patch_broadcast(doc: &mut toml_edit::DocumentMut, config: &Config) {
    let Ok(table) = ensure_table(doc, "broadcast") else {
        return;
    };
    set_bool(table, "enabled", config.broadcast.enabled);
    set_string(table, "endpoint", &config.broadcast.endpoint);
}

fn patch_selectors(doc: &mut toml_edit::DocumentMut, config: &Config) {
    let Ok(table) = ensure_table(doc, "selectors") else {
        return;
    };
    for name in Selectors::NAMES {
        let values = config.selectors.get(name).unwrap_or_default();
        set_string_array(table, name, values);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load(text: &str) -> Result<Config, ConfigError> {
        let paths = DefaultPaths::placeholder();
        load_config(text, &paths, "1.0.0-beta.4", &|_| None, &|_, _| None, true)
    }

    fn load_with_env(
        text: &str,
        environment: &dyn Fn(&str) -> Option<String>,
    ) -> Result<Config, ConfigError> {
        let paths = DefaultPaths::placeholder();
        load_config(
            text,
            &paths,
            "1.0.0-beta.4",
            environment,
            &|_, _| None,
            true,
        )
    }

    const MINIMAL: &str = "[cesar]\nbase_url = \"https://cesar.example.fr/\"\nusername = \"eleve\"\npassword = \"secret\"\n";

    #[test]
    fn charge_les_valeurs_par_defaut() {
        let config = load(MINIMAL).expect("config");
        assert_eq!(config.cesar.base_url, "https://cesar.example.fr");
        assert_eq!(
            config.cesar.login_url(),
            "https://cesar.example.fr/connexion"
        );
        assert_eq!(config.watcher.poll_interval, 60);
        assert_eq!(config.watcher.transport, "http");
        assert!(!config.watcher.auto_sign);
        assert_eq!(
            config.selectors.attendance_button[0],
            "button.buttonPresent"
        );
        assert_eq!(config.updates.channel, "beta");
        assert!(config.veille.enabled);
        assert_eq!(config.veille.time, "19:00");
        assert_eq!(config.veille.reference_weeks, 8);
        assert_eq!(config.veille.volume_threshold, 1);
        assert_eq!(config.veille.absences_path, "/mes-absences");
        assert_eq!(config.veille.absences_marker, absence::ABSENCES_MARKER);
        assert_eq!(config.watcher.history_file, PathBuf::from("history.json"));
    }

    #[test]
    fn charge_les_reglages_de_la_veille() {
        let text = format!(
            "{MINIMAL}[veille]\nenabled = false\ntime = \"20:30\"\nreference_weeks = 4\nper_course = false\ndaily_volume = true\nvolume_threshold = 2\nretention_days = 180\nnotify = false\nabsences_path = \"/presences\"\nabsences_marker = \"data-test-absences\"\n"
        );
        let config = load(&text).expect("config");
        assert!(!config.veille.enabled);
        assert_eq!(config.veille.time, "20:30");
        assert_eq!(config.veille.reference_weeks, 4);
        assert!(!config.veille.per_course);
        assert!(config.veille.daily_volume);
        assert_eq!(config.veille.volume_threshold, 2);
        assert_eq!(config.veille.retention_days, 180);
        assert!(!config.veille.notify);
        assert_eq!(config.veille.absences_path, "/presences");
        assert_eq!(config.veille.absences_marker, "data-test-absences");
    }

    #[test]
    fn refuse_une_heure_de_veille_invalide() {
        let error =
            load(&format!("{MINIMAL}[veille]\ntime = \"25:00\"")).expect_err("heure invalide");
        assert!(error.0.contains("[veille]"));
    }

    #[test]
    fn refuse_une_reference_de_veille_hors_bornes() {
        assert!(load(&format!("{MINIMAL}[veille]\nreference_weeks = 2")).is_err());
        assert!(load(&format!("{MINIMAL}[veille]\nreference_weeks = 20")).is_err());
    }

    #[test]
    fn refuse_un_seuil_de_volume_negatif() {
        assert!(load(&format!("{MINIMAL}[veille]\nvolume_threshold = -1")).is_err());
    }

    #[test]
    fn developpe_les_variables_d_environnement_des_chemins() {
        let text = "[cesar]\nbase_url = \"https://cesar.example.fr/\"\nusername = \"eleve\"\npassword = \"secret\"\n[watcher]\nprofile_dir = \"$DATA_DIR/profile\"\nstate_file = \"${STATE_DIR}/state.json\"\n";
        let config = load_with_env(text, &|name| match name {
            "DATA_DIR" => Some("/tmp/data".to_owned()),
            "STATE_DIR" => Some("/tmp/state".to_owned()),
            _ => None,
        })
        .expect("config");
        assert_eq!(
            config.watcher.profile_dir,
            std::path::PathBuf::from("/tmp/data/profile")
        );
        assert_eq!(
            config.watcher.state_file,
            std::path::PathBuf::from("/tmp/state/state.json")
        );
    }

    #[test]
    fn conserve_une_variable_inconnue() {
        let text = "[cesar]\nbase_url = \"https://cesar.example.fr/\"\nusername = \"eleve\"\npassword = \"secret\"\n[watcher]\nprofile_dir = \"$UNKNOWN/profile\"\n";
        let config = load_with_env(text, &|_| None).expect("config");
        assert_eq!(
            config.watcher.profile_dir,
            std::path::PathBuf::from("$UNKNOWN/profile")
        );
    }

    #[test]
    fn refuse_un_intervalle_trop_court() {
        assert!(load(&format!("{MINIMAL}[watcher]\npoll_interval = 5")).is_err());
    }

    #[test]
    fn refuse_un_transport_inconnu() {
        let error =
            load(&format!("{MINIMAL}[watcher]\ntransport = \"websocket\"")).expect_err("transport");
        assert!(error.0.contains("transport doit valoir"));
    }

    #[test]
    fn refuse_un_endpoint_invalide() {
        assert!(
            load(&format!(
                "{MINIMAL}[broadcast]\nendpoint = \"ftp://exemple\""
            ))
            .is_err()
        );
    }

    #[test]
    fn gere_le_canal_et_l_alias() {
        let beta = load(&format!("{MINIMAL}[updates]\ninclude_prerelease = true")).expect("beta");
        assert_eq!(beta.updates.channel, "beta");
        let stable = load(&format!(
            "{MINIMAL}[updates]\nchannel = \"stable\"\ninclude_prerelease = true"
        ))
        .expect("stable");
        assert_eq!(stable.updates.channel, "stable");
        assert!(load(&format!("{MINIMAL}[updates]\nchannel = \"nightly\"")).is_err());
    }

    #[test]
    fn le_canal_par_defaut_suit_la_version() {
        assert_eq!(default_channel("0.7.0-beta.1"), "beta");
        assert_eq!(default_channel("1.0.0-rc.1"), "beta");
        assert_eq!(default_channel("1.0.0"), "stable");
    }

    #[test]
    fn refuse_un_mot_de_passe_absent() {
        let env_name = "ABSENTE";
        let text = format!(
            "[cesar]\nbase_url = \"https://cesar.example.fr\"\nusername = \"eleve\"\npassword_env = \"{env_name}\"\n"
        );
        assert!(load(&text).is_err());
    }

    #[test]
    fn save_puis_reload_conserve_toute_la_configuration() {
        let paths = DefaultPaths::placeholder();
        let mut config = default_config(&paths, "1.0.0-beta.4");
        config.cesar.username = "eleve".to_owned();
        config.cesar.password = "secret".to_owned();
        config.watcher.executable_path = Some("/opt/chrome".to_owned());
        config.watcher.transport = "browser".to_owned();
        config.notifications.enabled = false;
        config.updates.channel = "beta".to_owned();
        let text = config_to_toml_string(&config, Some("secret"), None);
        let reloaded = load(&text).expect("reload");
        assert_eq!(reloaded, config);
    }

    #[test]
    fn changer_le_canal_preserve_le_reste() {
        let mut root = MINIMAL.parse::<toml::Table>().expect("toml");
        set_updates_channel(&mut root, "beta").expect("canal");
        assert_eq!(root["updates"]["channel"].as_str(), Some("beta"));
        assert_eq!(root["cesar"]["password"].as_str(), Some("secret"));
        assert!(set_updates_channel(&mut root, "nightly").is_err());
    }

    #[test]
    fn patch_document_preserve_les_commentaires() {
        let text = "# En-tête\n[cesar]\nbase_url = \"https://cesar.example.fr/\"\nusername = \"élève\"\npassword = \"secret\"\n\n# Surveillance\n[watcher]\npoll_interval = 30 # personnalise\n";
        let mut doc = text.parse::<toml_edit::DocumentMut>().expect("toml");
        let mut config = load(text).expect("config");
        config.watcher.poll_interval = 60;
        patch_toml_document(&mut doc, &config, Some("secret"), None);
        let saved = doc.to_string();
        assert!(saved.contains("# En-tête"));
        assert!(saved.contains("# Surveillance"));
        assert!(saved.contains("# personnalise"));
        assert!(saved.contains("poll_interval = 60"));
    }

    #[test]
    fn set_updates_channel_doc_preserve_les_commentaires() {
        let text = "# Config\n[updates]\nchannel = \"stable\" # commentaire\n";
        let mut doc = text.parse::<toml_edit::DocumentMut>().expect("toml");
        set_updates_channel_doc(&mut doc, "beta").expect("canal");
        let saved = doc.to_string();
        assert!(saved.contains("# Config"));
        assert!(saved.contains("# commentaire"));
        assert!(saved.contains("channel = \"beta\""));
    }
}
