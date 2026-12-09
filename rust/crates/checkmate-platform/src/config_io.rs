//! Lecture et ecriture de `config.toml`, avec verrou et remplacement atomique.
//!
//! Pendant T3, Rust est proprietaire du fichier. Python le relit au demarrage,
//! donc toute ecriture doit rester lisible par `tomllib`. Le verrou evite deux
//! ecritures concurrentes ; le remplacement passe par un fichier temporaire en
//! 0600 pour ne jamais exposer un mot de passe.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::Duration;

use checkmate_core::config::{self, Config, ConfigError, DefaultPaths};
use fs2::FileExt;

use crate::credentials;

const TEMP_ATTEMPTS: u32 = 4;
const TEMP_DELAY: Duration = Duration::from_millis(150);

/// Charge la configuration depuis un fichier.
pub fn load(path: &Path) -> Result<Config, ConfigError> {
    load_with(path, true)
}

/// Charge la configuration, avec ou sans mot de passe obligatoire.
pub fn load_with(path: &Path, require_password: bool) -> Result<Config, ConfigError> {
    let text = fs::read_to_string(path).map_err(|error| {
        ConfigError(format!(
            "fichier de configuration introuvable : {} ({error})",
            path.display()
        ))
    })?;
    load_text(&text, require_password)
}

/// Charge la configuration depuis un texte deja lu.
pub fn load_text(text: &str, require_password: bool) -> Result<Config, ConfigError> {
    let defaults = crate::paths::config_defaults();
    config::load_config(
        text,
        &defaults,
        checkmate_core::VERSION,
        &|name| std::env::var(name).ok(),
        &|service, username| credentials::get_password(service, username),
        require_password,
    )
}

/// Ecrit la configuration, secret inclus si demande.
///
/// Si le fichier existe deja, ses commentaires et son formatage sont preserves.
pub fn save(
    path: &Path,
    config: &Config,
    password: Option<&str>,
    password_env: Option<&str>,
) -> Result<PathBuf, ConfigError> {
    let guard = Lock::acquire(path)?;
    let mut doc = match fs::read_to_string(path) {
        Ok(current) => current
            .parse::<toml_edit::DocumentMut>()
            .map_err(|error| ConfigError(format!("TOML invalide : {error}")))?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => toml_edit::DocumentMut::new(),
        Err(error) => {
            return Err(ConfigError(format!(
                "fichier de configuration introuvable : {} ({error})",
                path.display()
            )));
        }
    };
    config::patch_toml_document(&mut doc, config, password, password_env);
    write_atomic(path, &doc.to_string()).map_err(io_error)?;
    drop(guard);
    Ok(path.to_path_buf())
}

/// Change les reglages de la veille sans toucher aux secrets ni aux cles inconnues.
pub fn save_veille(
    path: &Path,
    veille: &checkmate_core::config::VeilleConfig,
) -> Result<Config, ConfigError> {
    let guard = Lock::acquire(path)?;
    let current = fs::read_to_string(path).map_err(|error| {
        ConfigError(format!(
            "fichier de configuration introuvable : {} ({error})",
            path.display()
        ))
    })?;
    let mut doc = current
        .parse::<toml_edit::DocumentMut>()
        .map_err(|error| ConfigError(format!("TOML invalide : {error}")))?;
    config::set_veille_doc(&mut doc, veille);
    write_atomic(path, &doc.to_string()).map_err(io_error)?;
    drop(guard);
    load_with(path, false)
}

/// Active ou desactive la veille en conservant le reste des reglages.
pub fn save_veille_enabled(path: &Path, enabled: bool) -> Result<Config, ConfigError> {
    let mut veille = load_with(path, false)?.veille;
    veille.enabled = enabled;
    save_veille(path, &veille)
}

/// Change le canal de mise a jour sans toucher aux secrets ni aux cles inconnues.
pub fn save_channel(path: &Path, channel: &str) -> Result<Config, ConfigError> {
    let guard = Lock::acquire(path)?;
    let current = fs::read_to_string(path).map_err(|error| {
        ConfigError(format!(
            "fichier de configuration introuvable : {} ({error})",
            path.display()
        ))
    })?;
    let mut doc = current
        .parse::<toml_edit::DocumentMut>()
        .map_err(|error| ConfigError(format!("TOML invalide : {error}")))?;
    config::set_updates_channel_doc(&mut doc, channel)?;
    write_atomic(path, &doc.to_string()).map_err(io_error)?;
    drop(guard);
    load_with(path, false)
}

#[allow(clippy::needless_pass_by_value)]
fn io_error(error: std::io::Error) -> ConfigError {
    ConfigError(format!("écriture de la configuration impossible : {error}"))
}

/// Verrou exclusif sur `<config>.lock`, relache a la destruction.
struct Lock {
    file: fs::File,
}

impl Lock {
    fn acquire(path: &Path) -> Result<Self, ConfigError> {
        let lock_path = path.with_extension("lock");
        if let Some(parent) = lock_path.parent() {
            fs::create_dir_all(parent).map_err(io_error)?;
        }
        let file = fs::OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(io_error)?;
        file.lock_exclusive().map_err(io_error)?;
        Ok(Self { file })
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = FileExt::unlock(&self.file);
    }
}

fn write_atomic(path: &Path, payload: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let temporary = temporary_path(path);
    let result =
        write_temporary(&temporary, payload).and_then(|()| replace_with_retries(&temporary, path));
    let _ = fs::remove_file(&temporary);
    result
}

fn temporary_path(path: &Path) -> PathBuf {
    let name = path.file_name().map_or_else(
        || "config.toml".to_owned(),
        |name| name.to_string_lossy().into_owned(),
    );
    path.with_file_name(format!(".{name}.{}.tmp", std::process::id()))
}

fn write_temporary(temporary: &Path, payload: &str) -> std::io::Result<()> {
    let mut file = fs::File::create(temporary)?;
    file.write_all(payload.as_bytes())?;
    file.sync_all()?;
    restrict_permissions(temporary);
    Ok(())
}

fn replace_with_retries(temporary: &Path, target: &Path) -> std::io::Result<()> {
    let mut last_error = None;
    for attempt in 0..TEMP_ATTEMPTS {
        match replace_once(temporary, target) {
            Ok(()) => return Ok(()),
            Err(error) => {
                last_error = Some(error);
                sleep(TEMP_DELAY * (attempt + 1));
            }
        }
    }
    Err(last_error
        .unwrap_or_else(|| std::io::Error::other("remplacement de la configuration impossible")))
}

fn replace_once(temporary: &Path, target: &Path) -> std::io::Result<()> {
    if !target.exists() {
        return fs::rename(temporary, target);
    }
    make_writable(target);
    #[cfg(windows)]
    {
        // Windows refuse de renommer sur un fichier existant et verrouille.
        // La suppression puis le renommage gardent un etat coherent, avec les
        // memes tentatives que Python.
        fs::remove_file(target)?;
        fs::rename(temporary, target)
    }
    #[cfg(not(windows))]
    {
        fs::rename(temporary, target)
    }
}

fn make_writable(path: &Path) {
    if let Ok(metadata) = fs::metadata(path) {
        let mut permissions = metadata.permissions();
        if permissions.readonly() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                permissions.set_mode(0o600);
            }
            #[cfg(not(unix))]
            {
                #[allow(clippy::permissions_set_readonly_false)]
                permissions.set_readonly(false);
            }
            let _ = fs::set_permissions(path, permissions);
        }
    }
}

fn restrict_permissions(path: &Path) {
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

/// Chemins par defaut, exposes pour l'assistant et la CLI.
#[must_use]
pub fn defaults() -> DefaultPaths {
    crate::paths::config_defaults()
}

#[cfg(test)]
mod tests {
    use super::*;
    use checkmate_core::config::default_config;

    fn directory(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("checkmate-config-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("dossier");
        path
    }

    #[test]
    fn save_puis_load_conserve_la_configuration() {
        let dir = directory("roundtrip");
        let path = dir.join("config.toml");
        let mut source = default_config(&defaults(), "1.0.0-beta.4");
        source.cesar.username = "eleve".to_owned();
        source.cesar.password = "secret".to_owned();
        save(&path, &source, Some("secret"), None).expect("ecriture");
        let loaded = load(&path).expect("lecture");
        assert_eq!(loaded, source);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn changer_le_canal_preserve_le_mot_de_passe() {
        let dir = directory("channel");
        let path = dir.join("config.toml");
        let env_name = "CHECKMATE_PASSWORD";
        let text = format!(
            "[cesar]\nbase_url = \"https://cesar.example.fr\"\nusername = \"eleve\"\npassword_env = \"{env_name}\"\n"
        );
        fs::write(&path, text).expect("ecriture");
        let config = save_channel(&path, "beta").expect("canal");
        assert_eq!(config.updates.channel, "beta");
        let text = fs::read_to_string(&path).expect("lecture");
        assert!(text.contains("password_env"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn refuse_un_canal_inconnu_sans_toucher_au_fichier() {
        let dir = directory("bad-channel");
        let path = dir.join("config.toml");
        let text = "[cesar]\nbase_url = \"https://cesar.example.fr\"\nusername = \"eleve\"\npassword = \"secret\"\n";
        fs::write(&path, text).expect("ecriture");
        assert!(save_channel(&path, "nightly").is_err());
        assert_eq!(fs::read_to_string(&path).expect("lecture"), text);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_channel_preserve_les_commentaires() {
        let dir = directory("channel-comments");
        let path = dir.join("config.toml");
        let text = "# Configuration CheckMate\n[cesar]\nbase_url = \"https://cesar.example.fr\"\nusername = \"élève\"\npassword = \"secret\"\n\n# Reglages de surveillance\n[watcher]\npoll_interval = 30 # intervalle court\n\n[updates]\nchannel = \"stable\" # canal par défaut\n";
        fs::write(&path, text).expect("ecriture");
        let config = save_channel(&path, "beta").expect("canal");
        assert_eq!(config.updates.channel, "beta");
        let saved = fs::read_to_string(&path).expect("lecture");
        assert!(saved.contains("# Configuration CheckMate"));
        assert!(saved.contains("# Reglages de surveillance"));
        assert!(saved.contains("# intervalle court"));
        assert!(saved.contains("# canal par défaut"));
        assert!(saved.contains("channel = \"beta\""));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_preserve_les_commentaires() {
        let dir = directory("save-comments");
        let path = dir.join("config.toml");
        let text = "# Mon commentaire en tête\n[cesar]\nbase_url = \"https://cesar.example.fr\"\nusername = \"élève\"\npassword = \"secret\"\n\n# Frequence de surveillance\n[watcher]\npoll_interval = 30 # rapide\n";
        fs::write(&path, text).expect("ecriture");
        let mut config = load_with(&path, false).expect("lecture");
        config.watcher.poll_interval = 60;
        save(&path, &config, Some("secret"), None).expect("ecriture");
        let saved = fs::read_to_string(&path).expect("lecture");
        assert!(saved.contains("# Mon commentaire en tête"));
        assert!(saved.contains("# Frequence de surveillance"));
        assert!(saved.contains("# rapide"));
        assert!(saved.contains("poll_interval = 60"));
        let _ = fs::remove_dir_all(&dir);
    }
}
