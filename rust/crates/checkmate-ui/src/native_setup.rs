//! Assistant de configuration natif, sans serveur Python.
//!
//! Port de `setup_server.py` : memes routes, memes validations, memes messages.
//! Rust lit et ecrit `config.toml`, range le mot de passe dans le trousseau (ou
//! son repli chiffre), enregistre la signature et installe le demarrage
//! automatique. Aucune dependance a `setup-runtime.json` ni a un interpreteur
//! Python.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use checkmate_core::config::{Config, default_config};
use checkmate_core::schedule::{self, Schedule};
use checkmate_core::setup::{
    Credentials, FinishPayload, SchedulePayload, SetupResult, SetupState, SignaturePayload,
};
use checkmate_core::signature;
use checkmate_platform::autostart::{self as autostart, AutostartSpec};
use checkmate_platform::cesar_http::CesarHttp;
use checkmate_platform::config_io;
use checkmate_platform::credentials::{self, StoreTarget};
use checkmate_platform::notify::{self as notify, Notice, NotifyOutcome};
use checkmate_platform::paths;

use crate::client::{ApiError, SetupBackend};

const MAX_TEXT: usize = 300;
const AUTOSTART_DISABLED: &str =
    "Configuration enregistrée. Le démarrage automatique est désactivé.";
const AUTOSTART_FAILED: &str = "Configuration enregistree, mais le demarrage automatique a echoue. \
     Tu peux lancer CheckMate depuis le menu Demarrer.";
const AUTOSTART_WINDOWS: &str = "Configuration enregistree. Le demarrage automatique prendra effet a la \
     prochaine ouverture de session. Tu peux aussi lancer CheckMate depuis le \
     menu Demarrer.";
const AUTOSTART_INSTALLED: &str = "Configuration enregistrée et service redémarré.";

/// Backend de l'assistant, adosse au fichier de configuration local.
#[derive(Debug, Clone)]
pub struct NativeSetup {
    config_path: PathBuf,
}

impl NativeSetup {
    /// Construit l'assistant sur un fichier de configuration explicite.
    #[must_use]
    pub fn new(config_path: PathBuf) -> Self {
        Self { config_path }
    }

    /// Assistant sur le fichier de configuration par defaut.
    #[must_use]
    pub fn discover() -> Self {
        Self::new(paths::default_config_path())
    }

    fn load(&self) -> Result<Config, ApiError> {
        match config_io::load_with(&self.config_path, false) {
            Ok(config) => Ok(config),
            Err(_) if !self.config_path.exists() => Ok(default_config(
                &paths::config_defaults(),
                checkmate_core::VERSION,
            )),
            Err(error) => Err(ApiError::Setup(error.0)),
        }
    }

    fn persist(&self, config: &Config) -> Result<(), ApiError> {
        config_io::save(&self.config_path, config, None, None)
            .map(|_| ())
            .map_err(|error| ApiError::Setup(error.0))
    }

    fn state(&self) -> Result<SetupState, ApiError> {
        let config = self.load()?;
        Ok(SetupState {
            username: config.cesar.username.clone(),
            base_url: config.cesar.base_url.clone(),
            has_signature: has_signature(&config),
            days: config
                .schedule
                .days
                .iter()
                .filter_map(|index| schedule::day_name(*index).map(str::to_owned))
                .collect(),
            windows: config
                .schedule
                .windows
                .iter()
                .map(ToString::to_string)
                .collect(),
            notifications: config.notifications.enabled,
            keyring: credentials::keyring_available(),
        })
    }

    fn credentials(credentials: &Credentials) -> Result<(String, String, String), ApiError> {
        let base_url = text(&credentials.base_url, "adresse du site")?;
        let base_url = base_url.trim_end_matches('/').to_owned();
        let username = text(&credentials.username, "identifiant")?;
        let password = password(&credentials.password)?;
        Ok((base_url, username, password))
    }

    fn save_credentials(&self, credentials: &Credentials) -> Result<SetupResult, ApiError> {
        let (base_url, username, password) = Self::credentials(credentials)?;
        let mut config = self.load()?;
        let target =
            credentials::store_password(&config.cesar.keyring_service, &username, &password)
                .ok_or_else(|| ApiError::Setup("identifiants non enregistres".to_owned()))?;
        config.cesar.base_url = base_url;
        config.cesar.username = username;
        config.cesar.password = String::new();
        self.persist(&config)?;
        Ok(result(match target {
            StoreTarget::Keyring => "Identifiants enregistres dans le trousseau du système.",
            StoreTarget::Fallback => "Identifiants enregistres dans un fichier prive.",
        }))
    }

    fn test_login(&self, credentials: &Credentials) -> Result<SetupResult, ApiError> {
        let (base_url, username, password) = Self::credentials(credentials)?;
        let mut candidate = self.load()?;
        candidate.cesar.base_url = base_url;
        candidate.cesar.username = username;
        candidate.cesar.password = password;
        let cookies = scratch_cookie_path();
        candidate.watcher.http_cookies_file.clone_from(&cookies);
        let attempt = CesarHttp::open(&candidate);
        let _ = std::fs::remove_file(&cookies);
        attempt.map_err(|error| {
            let message = error.0.lines().next().unwrap_or("erreur inconnue");
            ApiError::Setup(format!("connexion echouee : {message}"))
        })?;
        Ok(result("Connexion reussie."))
    }

    fn save_signature(&self, payload: &SignaturePayload) -> Result<SetupResult, ApiError> {
        let value = serde_json::to_value(payload)
            .map_err(|error| ApiError::Setup(format!("signature invalide : {error}")))?;
        let points = parse_points(&value)?;
        self.store_signature(&points, "enregistrée")
    }

    #[allow(clippy::needless_pass_by_value)]
    fn import_signature(&self, raw: serde_json::Value) -> Result<SetupResult, ApiError> {
        let points = parse_points(&raw)?;
        self.store_signature(&points, "importee")
    }

    fn store_signature(
        &self,
        points: &[checkmate_core::setup::SignaturePoint],
        adjective: &str,
    ) -> Result<SetupResult, ApiError> {
        let config = self.load()?;
        signature::save(&config.signature.file, points)
            .map_err(|error| ApiError::Setup(error.0))?;
        Ok(result(format!(
            "Signature {adjective} ({} points).",
            points.len()
        )))
    }

    fn save_schedule(&self, payload: &SchedulePayload) -> Result<SetupResult, ApiError> {
        let mut config = self.load()?;
        require_credentials(&config)?;
        config.schedule = Schedule {
            enabled: true,
            days: schedule::parse_days(&payload.days).map_err(|error| ApiError::Setup(error.0))?,
            windows: schedule::parse_windows(&payload.windows)
                .map_err(|error| ApiError::Setup(error.0))?,
        };
        self.persist(&config)?;
        Ok(result("Planning enregistre."))
    }

    fn test_notification(&self) -> Result<SetupResult, ApiError> {
        self.load()?;
        let notice = Notice::new(
            "CheckMate",
            "Si tu vois cette notification, tout fonctionne.",
        );
        match notify::send(&notice) {
            NotifyOutcome::Shown | NotifyOutcome::FallbackShown => {
                Ok(result("Notification envoyee."))
            }
            NotifyOutcome::Unavailable(_) => Err(ApiError::Setup(
                "notification impossible sur ce système".to_owned(),
            )),
        }
    }

    fn finish(&self, payload: &FinishPayload) -> Result<SetupResult, ApiError> {
        let config = self.load()?;
        require_credentials(&config)?;
        if !config.signature.file.is_file() {
            return Err(ApiError::Setup(
                "enregistre d'abord la signature".to_owned(),
            ));
        }
        self.persist(&config)?;
        let (message, state) = autostart_outcome(payload.autostart, &self.config_path);
        let mut result = result(message);
        result.username = Some(config.cesar.username.clone());
        result.windows = Some(
            config
                .schedule
                .windows
                .iter()
                .map(ToString::to_string)
                .collect(),
        );
        result.autostart = Some(state.to_owned());
        Ok(result)
    }
}

impl SetupBackend for NativeSetup {
    fn setup_state(&self) -> Result<SetupState, ApiError> {
        self.state()
    }

    fn test_login(&self, credentials: &Credentials) -> Result<SetupResult, ApiError> {
        self.test_login(credentials)
    }

    fn save_credentials(&self, credentials: &Credentials) -> Result<SetupResult, ApiError> {
        self.save_credentials(credentials)
    }

    fn save_signature(&self, payload: &SignaturePayload) -> Result<SetupResult, ApiError> {
        self.save_signature(payload)
    }

    fn import_signature(&self, raw: serde_json::Value) -> Result<SetupResult, ApiError> {
        self.import_signature(raw)
    }

    fn save_schedule(&self, payload: &SchedulePayload) -> Result<SetupResult, ApiError> {
        self.save_schedule(payload)
    }

    fn test_notification(&self) -> Result<SetupResult, ApiError> {
        self.test_notification()
    }

    fn finish_setup(&self, payload: &FinishPayload) -> Result<SetupResult, ApiError> {
        self.finish(payload)
    }
}

fn has_signature(config: &Config) -> bool {
    signature::load(&config.signature.file).is_ok_and(|points| !points.is_empty())
}

fn require_credentials(config: &Config) -> Result<(), ApiError> {
    if config.cesar.password.is_empty() {
        return Err(ApiError::Setup(
            "enregistre d'abord les identifiants".to_owned(),
        ));
    }
    Ok(())
}

fn text(value: &str, label: &str) -> Result<String, ApiError> {
    let value = value.trim();
    if value.is_empty() {
        return Err(ApiError::Setup(format!("{label} obligatoire")));
    }
    if value.contains(['\n', '\r']) {
        return Err(ApiError::Setup(format!("{label} invalide")));
    }
    if value.chars().count() > MAX_TEXT {
        return Err(ApiError::Setup(format!("{label} trop long")));
    }
    Ok(value.to_owned())
}

fn password(value: &str) -> Result<String, ApiError> {
    if value.is_empty() {
        return Err(ApiError::Setup("mot de passe obligatoire".to_owned()));
    }
    if value.contains(['\n', '\r']) {
        return Err(ApiError::Setup("mot de passe invalide".to_owned()));
    }
    Ok(value.to_owned())
}

fn parse_points(
    value: &serde_json::Value,
) -> Result<Vec<checkmate_core::setup::SignaturePoint>, ApiError> {
    signature::parse(value).map_err(|error| ApiError::Setup(error.0))
}

fn result(message: impl Into<String>) -> SetupResult {
    SetupResult {
        ok: true,
        message: message.into(),
        ..SetupResult::default()
    }
}

fn scratch_cookie_path() -> PathBuf {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    std::env::temp_dir().join(format!(
        "checkmate-login-{}-{stamp}.json",
        std::process::id()
    ))
}

fn watcher_executable() -> PathBuf {
    let current = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("checkmate"));
    // Le lanceur sans console n'existe que sur Windows : ailleurs, le binaire
    // `checkmate` reste la reference du service.
    let names: &[&str] = if cfg!(windows) {
        &["checkmate-watcher.exe", "checkmate.exe"]
    } else {
        &["checkmate"]
    };
    names
        .iter()
        .map(|name| current.with_file_name(name))
        .find(|path| path.is_file())
        .unwrap_or(current)
}

fn autostart_outcome(requested: bool, config_path: &Path) -> (&'static str, &'static str) {
    if !requested {
        return (AUTOSTART_DISABLED, "disabled");
    }
    let spec = AutostartSpec::new(watcher_executable(), config_path);
    if autostart::enable(&spec).is_err() {
        return (AUTOSTART_FAILED, "failed");
    }
    let _ = autostart::restart();
    if cfg!(windows) {
        (AUTOSTART_WINDOWS, "installed")
    } else {
        (AUTOSTART_INSTALLED, "installed")
    }
}

#[cfg(test)]
mod tests {
    use super::{NativeSetup, text};
    use crate::client::SetupBackend;
    use checkmate_core::setup::{
        Credentials, FinishPayload, SchedulePayload, SignaturePayload, SignaturePoint,
    };

    fn directory(name: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "checkmate-native-setup-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("dossier");
        path
    }

    fn setup(name: &str) -> (NativeSetup, std::path::PathBuf) {
        let root = directory(name);
        let config = root.join("config.toml");
        std::fs::write(&config, config_text(&root, None)).expect("configuration");
        (NativeSetup::new(config), root)
    }

    fn config_text(root: &std::path::Path, password: Option<&str>) -> String {
        use std::fmt::Write as _;

        let signature = toml_path(&root.join("signature.json"));
        let state = toml_path(&root.join("state.json"));
        let mut text = format!(
            "[cesar]\nbase_url = \"https://cesar.example.fr\"\nusername = \"eleve\"\n\
             keyring_service = \"checkmate-test-{}-{}\"\n",
            std::process::id(),
            root.file_name().unwrap_or_default().to_string_lossy()
        );
        if let Some(password) = password {
            let _ = writeln!(text, "password = \"{password}\"");
        }
        let _ = write!(
            text,
            "\n[signature]\nfile = \"{signature}\"\n\n[watcher]\nstate_file = \"{state}\"\n"
        );
        text
    }

    fn toml_path(path: &std::path::Path) -> String {
        path.display().to_string().replace('\\', "\\\\")
    }

    fn points() -> SignaturePayload {
        SignaturePayload {
            points: vec![
                SignaturePoint {
                    x: 0.0,
                    y: 0.0,
                    kind: checkmate_core::setup::PointKind::Start,
                },
                SignaturePoint {
                    x: 40.0,
                    y: 20.0,
                    kind: checkmate_core::setup::PointKind::End,
                },
            ],
        }
    }

    #[test]
    fn etat_initial_lit_la_configuration() {
        let (backend, root) = setup("etat");
        let state = backend.setup_state().expect("etat");
        assert!(!state.has_signature);
        assert_eq!(state.days, ["mon", "tue", "wed", "thu", "fri"]);
        assert_eq!(state.windows, ["09:00-12:00", "13:30-16:30"]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn enregistre_la_signature_au_format_python() {
        let (backend, root) = setup("signature");
        let message = backend.save_signature(&points()).expect("signature");
        assert!(message.message.contains("Signature enregistrée (2 points)"));
        let state = backend.setup_state().expect("etat");
        assert!(state.has_signature);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn refuse_une_signature_reduite_a_un_point() {
        let (backend, root) = setup("point");
        let mut payload = points();
        payload.points.truncate(1);
        let error = backend.save_signature(&payload).expect_err("refus");
        assert!(error.to_string().contains("au moins deux points"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn refuse_le_planning_sans_identifiants() {
        let (backend, root) = setup("planning");
        let payload = SchedulePayload {
            days: vec!["mon".to_owned()],
            windows: vec!["09:00-12:00".to_owned()],
        };
        let error = backend.save_schedule(&payload).expect_err("refus");
        assert!(error.to_string().contains("identifiants"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn valide_les_champs_texte() {
        assert_eq!(text(" demo ", "identifiant").unwrap(), "demo");
        assert!(
            text("", "identifiant")
                .unwrap_err()
                .to_string()
                .contains("obligatoire")
        );
        assert!(
            text("a\nb", "identifiant")
                .unwrap_err()
                .to_string()
                .contains("invalide")
        );
    }

    #[test]
    fn termine_sans_autostart() {
        let (backend, root) = setup("fin");
        std::fs::write(root.join("config.toml"), config_text(&root, Some("secret")))
            .expect("configuration");
        backend.save_signature(&points()).expect("signature");
        let result = backend
            .finish_setup(&FinishPayload { autostart: false })
            .expect("fin");
        assert_eq!(result.autostart.as_deref(), Some("disabled"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn refuse_des_identifiants_vides() {
        let (backend, root) = setup("identifiants");
        let credentials = Credentials {
            base_url: " ".to_owned(),
            username: String::new(),
            password: String::new(),
        };
        let error = backend.save_credentials(&credentials).expect_err("refus");
        assert!(error.to_string().contains("adresse du site obligatoire"));
        let _ = std::fs::remove_dir_all(root);
    }
}
