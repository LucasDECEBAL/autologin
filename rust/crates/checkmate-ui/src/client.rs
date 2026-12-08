//! Client typé du tableau de bord ecrit par le moteur.
//!
//! Le moteur publie `runtime.json` et l'API locale ; la coquille Rust lit ce
//! fichier, envoie le jeton dans `X-CheckMate-Token` et ne persiste rien. Depuis
//! T6, l'assistant de configuration ne passe plus par un serveur Python : il
//! est porte par `native_setup`.

use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use checkmate_core::actions::{ActionKind, ActionRequest};
use checkmate_core::status::{ActionResult, StatusSnapshot};
use serde::Deserialize;
use serde::de::DeserializeOwned;

/// En-tete d'authentification des deux serveurs locaux.
pub const TOKEN_HEADER: &str = "X-CheckMate-Token";
const STATUS_TIMEOUT: Duration = Duration::from_secs(2);
const ACTION_TIMEOUT: Duration = Duration::from_secs(30);

/// Contenu de `runtime.json`.
#[derive(Debug, Clone, Deserialize)]
pub struct RuntimeFile {
    #[serde(default)]
    pub pid: Option<u32>,
    pub port: u16,
    pub token: String,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub started_at: Option<String>,
}

impl RuntimeFile {
    /// Lit et valide un fichier de runtime.
    pub fn load(path: &Path) -> Result<Self, ApiError> {
        let raw = match std::fs::read_to_string(path) {
            Ok(raw) => raw,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Err(ApiError::RuntimeMissing(path.to_path_buf()));
            }
            Err(error) => {
                return Err(ApiError::RuntimeInvalid(format!(
                    "{} illisible : {error}",
                    path.display()
                )));
            }
        };
        let runtime: Self = serde_json::from_str(&raw).map_err(|error| {
            ApiError::RuntimeInvalid(format!("{} invalide : {error}", path.display()))
        })?;
        runtime.validate(path)?;
        Ok(runtime)
    }

    fn validate(&self, path: &Path) -> Result<(), ApiError> {
        if self.port == 0 || self.token.trim().is_empty() {
            return Err(ApiError::RuntimeInvalid(format!(
                "{} sans port ni jeton",
                path.display()
            )));
        }
        if let Some(pid) = self.pid
            && !checkmate_platform::process_alive(pid)
        {
            return Err(ApiError::RuntimeStale(pid));
        }
        Ok(())
    }

    fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}/api", self.port)
    }
}

/// Erreur d'appel de l'API locale.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApiError {
    /// Aucun service local n'a encore ecrit `runtime.json`.
    RuntimeMissing(PathBuf),
    /// Le fichier existe mais n'est pas exploitable.
    RuntimeInvalid(String),
    /// Le processus indique dans `runtime.json` n'existe plus.
    RuntimeStale(u32),
    /// Le service ne repond pas (arrete, port ferme, delai depasse).
    Unreachable(String),
    /// Jeton refuse par Python.
    Unauthorized,
    /// Action refusee avec un message.
    Rejected { status: u16, message: String },
    /// Reponse illisible.
    Decode(String),
    /// Etape de configuration refusee, avec un message deja lisible.
    Setup(String),
}

impl ApiError {
    /// Vrai si l'utilisateur doit relancer CheckMate.
    pub fn is_stale(&self) -> bool {
        matches!(
            self,
            Self::RuntimeMissing(_) | Self::RuntimeStale(_) | Self::Unreachable(_)
        )
    }

    /// Explication courte destinee a l'ecran.
    pub fn guidance(&self) -> &'static str {
        match self {
            Self::RuntimeMissing(_) | Self::RuntimeStale(_) | Self::Unreachable(_) => {
                "Relance CheckMate depuis le menu Démarrer."
            }
            Self::RuntimeInvalid(_) => "Le fichier d'état local est illisible. Relance CheckMate.",
            Self::Unauthorized => "Le jeton local a été refusé. Relance CheckMate.",
            Self::Rejected { .. } | Self::Decode(_) | Self::Setup(_) => "",
        }
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::RuntimeMissing(path) => {
                write!(formatter, "service arrete : {} absent", path.display())
            }
            Self::RuntimeInvalid(message) | Self::Setup(message) => {
                write!(formatter, "{message}")
            }
            Self::RuntimeStale(pid) => {
                write!(formatter, "service arrete : processus {pid} disparu")
            }
            Self::Unreachable(message) => write!(formatter, "service injoignable : {message}"),
            Self::Unauthorized => write!(formatter, "acces local refuse"),
            Self::Rejected { status, message } => write!(formatter, "{message} ({status})"),
            Self::Decode(message) => write!(formatter, "reponse illisible : {message}"),
        }
    }
}

impl std::error::Error for ApiError {}

/// Tableau de bord : instantane et actions.
///
/// Une implementation de test remplace l'API locale sans ouvrir de socket.
pub trait Backend: Send + Sync + 'static {
    fn status(&self) -> Result<StatusSnapshot, ApiError>;
    fn action(&self, request: &ActionRequest) -> Result<ActionResult, ApiError>;

    /// Fichier d'etat du moteur, surveille pour rafraichir au bon moment.
    fn state_file(&self) -> Option<PathBuf> {
        None
    }

    /// Construit l'archive de support et rend son chemin.
    fn support_bundle(&self) -> Result<PathBuf, ApiError> {
        Err(ApiError::Rejected {
            status: 0,
            message: "archive de support indisponible".to_owned(),
        })
    }

    /// Charge la signature enregistree pour l'apercu du tableau de bord.
    fn signature(&self) -> Result<Vec<checkmate_core::setup::SignaturePoint>, ApiError> {
        Err(ApiError::Rejected {
            status: 0,
            message: "signature indisponible".to_owned(),
        })
    }

    /// Derniere signature reellement envoyee, lue dans les diagnostics.
    fn last_sent_signature(&self) -> Option<(PathBuf, String)> {
        None
    }
}

/// Operations de l'assistant de configuration.
///
/// Porte par `native_setup` depuis T6 : l'assistant ne depend plus d'un serveur
/// Python ni de `setup-runtime.json`.
pub trait SetupBackend: Send + Sync + 'static {
    fn setup_state(&self) -> Result<checkmate_core::setup::SetupState, ApiError>;
    fn test_login(
        &self,
        credentials: &checkmate_core::setup::Credentials,
    ) -> Result<checkmate_core::setup::SetupResult, ApiError>;
    fn save_credentials(
        &self,
        credentials: &checkmate_core::setup::Credentials,
    ) -> Result<checkmate_core::setup::SetupResult, ApiError>;
    fn save_signature(
        &self,
        payload: &checkmate_core::setup::SignaturePayload,
    ) -> Result<checkmate_core::setup::SetupResult, ApiError>;
    fn import_signature(
        &self,
        raw: serde_json::Value,
    ) -> Result<checkmate_core::setup::SetupResult, ApiError>;
    fn save_schedule(
        &self,
        payload: &checkmate_core::setup::SchedulePayload,
    ) -> Result<checkmate_core::setup::SetupResult, ApiError>;
    fn test_notification(&self) -> Result<checkmate_core::setup::SetupResult, ApiError>;
    fn finish_setup(
        &self,
        payload: &checkmate_core::setup::FinishPayload,
    ) -> Result<checkmate_core::setup::SetupResult, ApiError>;
}

/// Client HTTP du tableau de bord.
#[derive(Debug, Clone)]
pub struct LiveBackend {
    runtime_path: PathBuf,
    agent: ureq::Agent,
}

impl LiveBackend {
    /// Construit le client a partir du chemin de `runtime.json`.
    pub fn new(runtime_path: PathBuf) -> Self {
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(ACTION_TIMEOUT))
            .build();
        Self {
            runtime_path,
            agent: config.into(),
        }
    }

    /// Client avec les chemins par defaut de la plateforme.
    pub fn discover() -> Self {
        Self::new(
            checkmate_platform::runtime_path().unwrap_or_else(|| PathBuf::from("runtime.json")),
        )
    }

    fn status_runtime(&self) -> Result<RuntimeFile, ApiError> {
        RuntimeFile::load(&self.runtime_path)
    }

    fn get<T: DeserializeOwned>(&self, runtime: &RuntimeFile, path: &str) -> Result<T, ApiError> {
        let response = self
            .agent
            .get(&format!("{}{path}", runtime.base_url()))
            .header(TOKEN_HEADER, &runtime.token)
            .config()
            .timeout_global(Some(STATUS_TIMEOUT))
            .build()
            .call()
            .map_err(transport)?;
        decode(response)
    }

    fn post<T: DeserializeOwned, B: serde::Serialize>(
        &self,
        runtime: &RuntimeFile,
        path: &str,
        body: &B,
    ) -> Result<T, ApiError> {
        let response = self
            .agent
            .post(&format!("{}{path}", runtime.base_url()))
            .header(TOKEN_HEADER, &runtime.token)
            .send_json(body)
            .map_err(transport)?;
        decode(response)
    }

    fn dashboard_action(&self, request: &ActionRequest) -> Result<ActionResult, ApiError> {
        let runtime = self.status_runtime()?;
        self.post(&runtime, "/action", request)
    }
}

fn transport(error: ureq::Error) -> ApiError {
    match error {
        ureq::Error::StatusCode(403) => ApiError::Unauthorized,
        ureq::Error::StatusCode(status) => ApiError::Rejected {
            status,
            message: "action refusee".to_owned(),
        },
        ureq::Error::Io(error) => ApiError::Unreachable(error.to_string()),
        ureq::Error::Timeout(_) => ApiError::Unreachable("delai depasse".to_owned()),
        other => ApiError::Unreachable(other.to_string()),
    }
}

fn decode<T: DeserializeOwned>(
    mut response: ureq::http::Response<ureq::Body>,
) -> Result<T, ApiError> {
    let status = response.status().as_u16();
    if status == 403 {
        return Err(ApiError::Unauthorized);
    }
    if !(200..300).contains(&status) {
        return Err(ApiError::Rejected {
            status,
            message: read_error(response.body_mut()),
        });
    }
    response
        .body_mut()
        .read_json::<T>()
        .map_err(|error| ApiError::Decode(error.to_string()))
}

#[derive(Deserialize)]
struct ErrorEnvelope {
    #[serde(default)]
    error: String,
}

fn read_error(body: &mut ureq::Body) -> String {
    let mut raw = String::new();
    if body
        .as_reader()
        .take(4096)
        .read_to_string(&mut raw)
        .is_err()
    {
        return "action refusee".to_owned();
    }
    serde_json::from_str::<ErrorEnvelope>(&raw)
        .ok()
        .map(|envelope| envelope.error)
        .filter(|message| !message.is_empty())
        .unwrap_or_else(|| "action refusee".to_owned())
}

impl Backend for LiveBackend {
    fn status(&self) -> Result<StatusSnapshot, ApiError> {
        let runtime = self.status_runtime()?;
        self.get(&runtime, "/status")
    }

    fn action(&self, request: &ActionRequest) -> Result<ActionResult, ApiError> {
        self.dashboard_action(request)
    }
}

/// Raccourci pour partager un backend entre l'UI et les taches de fond.
pub fn shared(backend: LiveBackend) -> Arc<dyn Backend> {
    Arc::new(backend)
}

/// Envoie une action simple depuis un backend partage.
pub fn dispatch(backend: &Arc<dyn Backend>, kind: ActionKind) -> Result<ActionResult, ApiError> {
    backend.action(&ActionRequest::new(kind))
}

#[cfg(test)]
mod tests {
    use super::{ApiError, Backend, RuntimeFile, TOKEN_HEADER};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::path::PathBuf;

    /// Lit la requete complete, corps compris. Sans cela, Windows
    /// interrompt la connexion (10053) quand le client a encore un corps
    /// a envoyer.
    fn read_request(stream: &mut std::net::TcpStream) -> String {
        let mut data = Vec::new();
        let mut buffer = [0_u8; 1024];
        loop {
            let read = stream.read(&mut buffer).unwrap();
            if read == 0 {
                break;
            }
            data.extend_from_slice(&buffer[..read]);
            if let Some(position) = headers_end(&data) {
                let headers = String::from_utf8_lossy(&data[..position]);
                let length = headers
                    .lines()
                    .find_map(|line| {
                        line.to_lowercase()
                            .strip_prefix("content-length:")
                            .and_then(|value| value.trim().parse::<usize>().ok())
                    })
                    .unwrap_or(0);
                if data.len() >= position + 4 + length {
                    break;
                }
            }
        }
        String::from_utf8_lossy(&data).into_owned()
    }

    fn headers_end(data: &[u8]) -> Option<usize> {
        data.windows(4).position(|window| window == b"\r\n\r\n")
    }

    fn write_runtime(dir: &std::path::Path, name: &str, port: u16) -> PathBuf {
        let path = dir.join(name);
        let payload = format!(
            r#"{{"pid":{},"port":{port},"token":"jeton-test"}}"#,
            std::process::id()
        );
        std::fs::write(&path, payload).unwrap();
        path
    }

    #[test]
    fn signale_un_runtime_absent() {
        let error = RuntimeFile::load(&PathBuf::from("/tmp/checkmate-absent.json")).unwrap_err();
        assert!(matches!(error, ApiError::RuntimeMissing(_)));
        assert!(error.is_stale());
    }

    #[test]
    fn refuse_un_runtime_incomplet() {
        let dir = std::env::temp_dir().join("checkmate-runtime-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("invalide.json");
        std::fs::write(&path, r#"{"port":0,"token":""}"#).unwrap();
        let error = RuntimeFile::load(&path).unwrap_err();
        assert!(matches!(error, ApiError::RuntimeInvalid(_)));
        assert!(!error.is_stale());
    }

    #[cfg(unix)]
    #[test]
    fn signale_un_processus_disparu() {
        let dir = std::env::temp_dir().join("checkmate-runtime-test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("mort.json");
        std::fs::write(&path, r#"{"pid":4294967295,"port":8080,"token":"x"}"#).unwrap();
        let error = RuntimeFile::load(&path).unwrap_err();
        assert!(matches!(error, ApiError::RuntimeStale(_)));
    }

    #[test]
    fn lit_le_status_envoye_par_le_serveur_local() {
        let dir = std::env::temp_dir().join("checkmate-http-test");
        std::fs::create_dir_all(&dir).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let runtime = write_runtime(&dir, "runtime.json", port);
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let request = read_request(&mut stream);
            assert!(
                request
                    .to_lowercase()
                    .contains(&format!("{}: jeton-test", TOKEN_HEADER.to_lowercase()))
            );
            let body = include_str!("../../../fixtures/api/status.json");
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).unwrap();
        });

        let backend = super::LiveBackend::new(runtime);
        let status = backend.status().unwrap();
        assert_eq!(status.mode, "signed");
        assert_eq!(status.counters.signed, 12);
        worker.join().unwrap();
    }

    #[test]
    fn lit_le_message_d_erreur_de_python() {
        let dir = std::env::temp_dir().join("checkmate-http-test-error");
        std::fs::create_dir_all(&dir).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let runtime = write_runtime(&dir, "runtime.json", port);
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = read_request(&mut stream);
            let body = r#"{"error":"notification impossible sur ce système"}"#;
            let response = format!(
                "HTTP/1.1 409 Conflict\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).unwrap();
        });

        let backend = super::LiveBackend::new(runtime);
        let error = backend
            .action(&checkmate_core::actions::ActionRequest::new(
                checkmate_core::actions::ActionKind::TestNotification,
            ))
            .unwrap_err();
        assert_eq!(
            error,
            ApiError::Rejected {
                status: 409,
                message: "notification impossible sur ce système".to_owned()
            }
        );
        worker.join().unwrap();
    }

    #[test]
    fn refuse_un_jeton_invalide() {
        let dir = std::env::temp_dir().join("checkmate-http-test-token");
        std::fs::create_dir_all(&dir).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let runtime = write_runtime(&dir, "runtime.json", port);
        let worker = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = read_request(&mut stream);
            stream
                .write_all(
                    b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .unwrap();
        });

        let backend = super::LiveBackend::new(runtime);
        assert_eq!(backend.status().unwrap_err(), ApiError::Unauthorized);
        worker.join().unwrap();
    }
}
