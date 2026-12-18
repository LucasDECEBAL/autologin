//! Integrations systeme de CheckMate.
//!
//! Tranche T2 : identite de l'application, emplacements des fichiers Python,
//! description de la fenetre, icone de zone de notification, notifications
//! bureau et demarrage automatique. Aucune API reservee a une seule plateforme
//! dans l'interface publique.
//!
//! Les emplacements reproduisent `watcher/src/checkmate_watcher/paths.py`
//! (platformdirs) pour que la coquille Rust lise le `runtime.json` ecrit par
//! Python au meme endroit.

use std::path::PathBuf;

pub mod analytics_io;
pub mod autostart;
pub mod broadcast_io;
pub mod cesar_http;
pub mod config_io;
pub mod cookies;
pub mod credentials;
pub mod history_io;
pub mod http;
pub mod icon;
pub mod instance;
pub mod log;
pub mod logging;
pub mod migration;
pub mod notify;
pub mod paths;
pub mod release_notes_io;
pub mod releases_io;
pub mod runtime;
pub mod selectors_io;
pub mod state_io;
pub mod support_io;
pub mod tray;
pub mod update_io;
pub mod veille;
pub mod watcher_engine;

/// Plateforme de compilation, pour les journaux et le diagnostic.
#[must_use]
pub fn target() -> &'static str {
    std::env::consts::OS
}

/// Nom du dossier de donnees, comme `paths.APP_NAME`.
pub const APP_NAME: &str = "checkmate-watcher";

/// Identifiant de bureau, utilise pour regrouper la fenetre.
pub const APP_ID: &str = "fr.checkmate.CheckMate";

/// Icone de l'application, partagee avec l'installeur Python.
pub const ICON_PNG: &[u8] = include_bytes!("../../../../watcher/assets/checkmate.png");

/// Racine des donnees locales.
pub fn data_dir() -> Option<PathBuf> {
    platform_dirs().map(|dirs| dirs.data)
}

/// Racine de la configuration.
pub fn config_dir() -> Option<PathBuf> {
    platform_dirs().map(|dirs| dirs.config)
}

/// Racine des journaux.
pub fn log_dir() -> Option<PathBuf> {
    platform_dirs().map(|dirs| dirs.log)
}

/// `runtime.json` ecrit par le moteur.
pub fn runtime_path() -> Option<PathBuf> {
    data_dir().map(|dir| dir.join("runtime.json"))
}

/// Binaire de la coquille native, a cote de l'executable courant ou dans `PATH`.
#[must_use]
pub fn ui_binary() -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "checkmate-ui.exe"
    } else {
        "checkmate-ui"
    };
    if let Ok(current) = std::env::current_exe() {
        let sibling = current.with_file_name(name);
        if sibling.is_file() {
            return Some(sibling);
        }
    }
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .map(|directory| directory.join(name))
        .find(|candidate| candidate.is_file())
}

/// Emplacements resolus pour la plateforme courante.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformDirs {
    pub data: PathBuf,
    pub config: PathBuf,
    pub log: PathBuf,
}

/// Description d'une fenetre, sans dependance a GPUI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowSpec {
    pub title: &'static str,
    pub width: u32,
    pub height: u32,
    pub min_width: u32,
    pub min_height: u32,
}

/// Fenetre du tableau de bord, alignee sur `window.py`.
pub const DASHBOARD_WINDOW: WindowSpec = WindowSpec {
    title: "CheckMate",
    width: 1000,
    height: 880,
    min_width: 720,
    min_height: 620,
};

/// Fenetre de l'assistant, un peu plus compacte.
pub const SETUP_WINDOW: WindowSpec = WindowSpec {
    title: "Configuration CheckMate",
    width: 960,
    height: 820,
    min_width: 720,
    min_height: 620,
};

fn platform_dirs() -> Option<PlatformDirs> {
    dirs_for(std::env::var_os("HOME"), std::env::var_os("XDG_DATA_HOME"))
}

fn dirs_for(
    home: Option<std::ffi::OsString>,
    xdg_data: Option<std::ffi::OsString>,
) -> Option<PlatformDirs> {
    dirs_for_os(std::env::consts::OS, home, xdg_data, |name| {
        std::env::var_os(name)
    })
}

fn dirs_for_os(
    os: &str,
    home: Option<std::ffi::OsString>,
    xdg_data: Option<std::ffi::OsString>,
    env: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> Option<PlatformDirs> {
    match os {
        "windows" => windows_dirs(&env),
        "macos" => macos_dirs(home),
        _ => unix_dirs(home, xdg_data, &env),
    }
}

fn windows_dirs(env: &impl Fn(&str) -> Option<std::ffi::OsString>) -> Option<PlatformDirs> {
    let local = env("LOCALAPPDATA")?;
    let root = PathBuf::from(local).join(APP_NAME);
    Some(PlatformDirs {
        data: root.clone(),
        config: root.clone(),
        log: root.join("Logs"),
    })
}

fn macos_dirs(home: Option<std::ffi::OsString>) -> Option<PlatformDirs> {
    let home = PathBuf::from(home?);
    let support = home
        .join("Library")
        .join("Application Support")
        .join(APP_NAME);
    Some(PlatformDirs {
        data: support.clone(),
        config: support,
        log: home.join("Library").join("Logs").join(APP_NAME),
    })
}

fn unix_dirs(
    home: Option<std::ffi::OsString>,
    xdg_data: Option<std::ffi::OsString>,
    env: &impl Fn(&str) -> Option<std::ffi::OsString>,
) -> Option<PlatformDirs> {
    let home = PathBuf::from(home?);
    let data_root = xdg_data
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| home.join(".local").join("share"));
    let config_root = absolute(env("XDG_CONFIG_HOME")).unwrap_or_else(|| home.join(".config"));
    let state_root =
        absolute(env("XDG_STATE_HOME")).unwrap_or_else(|| home.join(".local").join("state"));
    Some(PlatformDirs {
        data: data_root.join(APP_NAME),
        config: config_root.join(APP_NAME),
        log: state_root.join(APP_NAME).join("log"),
    })
}

fn absolute(value: Option<std::ffi::OsString>) -> Option<PathBuf> {
    value.map(PathBuf::from).filter(|path| path.is_absolute())
}

/// Vrai si le processus existe encore.
///
/// Sous Linux, `/proc/<pid>` est la source fiable sans appel systeme. Ailleurs,
/// l'absence de reponse HTTP reste le signal d'expiration.
pub fn process_alive(pid: u32) -> bool {
    if cfg!(target_os = "linux") {
        return std::path::Path::new("/proc").join(pid.to_string()).exists();
    }
    true
}

/// Complete l'environnement graphique manquant depuis le gestionnaire utilisateur.
///
/// Un service lance par systemd peut ne pas heriter de `DISPLAY` ni de
/// `WAYLAND_DISPLAY`. On les recupere alors depuis `systemctl --user`, sans
/// ecraser une valeur deja presente.
/// Variables graphiques manquantes, recuperees depuis `systemctl --user`.
///
/// Ne modifie pas l'environnement du processus courant (la crate interdit
/// `unsafe`). Les valeurs sont a appliquer explicitement au processus enfant.
pub fn graphical_environment() -> Vec<(String, String)> {
    if std::env::var_os("DISPLAY").is_some() && std::env::var_os("WAYLAND_DISPLAY").is_some() {
        return Vec::new();
    }
    let Ok(output) = std::process::Command::new("systemctl")
        .args(["--user", "show-environment"])
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let mut result = Vec::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if !matches!(
            key,
            "DISPLAY"
                | "WAYLAND_DISPLAY"
                | "XDG_CURRENT_DESKTOP"
                | "DBUS_SESSION_BUS_ADDRESS"
                | "XDG_RUNTIME_DIR"
        ) {
            continue;
        }
        if std::env::var_os(key).is_some() {
            continue;
        }
        result.push((key.to_owned(), value.to_owned()));
    }
    result
}

/// Vrai si l'environnement graphique est disponible, y compris via systemctl.
fn has_graphical_environment() -> bool {
    if std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some() {
        return true;
    }
    !graphical_environment().is_empty()
        && graphical_environment()
            .iter()
            .any(|(key, _)| key == "DISPLAY" || key == "WAYLAND_DISPLAY")
}

/// Ouvre le tableau de bord dans un nouveau processus `checkmate-ui`.
///
/// Utilise par l'icone et par les notifications pour reactiver l'interface
/// sans lier la crate a GPUI.
pub fn spawn_dashboard() -> bool {
    let Ok(executable) = std::env::current_exe() else {
        return false;
    };
    let mut command = std::process::Command::new(executable);
    for (key, value) in graphical_environment() {
        command.env(key, value);
    }
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    match command.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            true
        }
        Err(error) => {
            log::warn(&format!(
                "ouverture du tableau de bord impossible : {error}"
            ));
            false
        }
    }
}

/// Ouvre l'ecran de la veille dans un nouveau processus `checkmate-ui`.
///
/// Utilise par l'action de la notification. Contrairement a `spawn_dashboard`,
/// le binaire est resolu explicitement : le processus appelant est le moteur,
/// pas l'interface.
pub fn spawn_veille(config_path: Option<&std::path::Path>) -> bool {
    let Some(executable) = ui_binary() else {
        log::warn("checkmate-ui introuvable pour ouvrir la veille");
        return false;
    };
    let mut command = std::process::Command::new(executable);
    command.arg("--veille");
    if let Some(path) = config_path {
        command.arg("--config").arg(path);
    }
    for (key, value) in graphical_environment() {
        command.env(key, value);
    }
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    match command.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            true
        }
        Err(error) => {
            log::warn(&format!("ouverture de la veille impossible : {error}"));
            false
        }
    }
}

/// Empeche une commande systeme d'ouvrir une console sous Windows.
///
/// `reg.exe`, `schtasks.exe`, PowerShell et le binaire `checkmate` sont des
/// executables console : lances depuis l'interface graphique, ils ouvrent une
/// fenetre noire le temps de leur execution. Sans effet sur les autres
/// systemes.
pub fn hide_console(command: &mut std::process::Command) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = command;
    }
}

/// Vrai si l'environnement interdit d'ouvrir une fenetre.
/// `CHECKMATE_HEADLESS=1` force le mode sans fenetre. Sous Linux sans
/// `DISPLAY` ni `WAYLAND_DISPLAY`, une fenetre ne peut pas s'ouvrir.
pub fn headless_by_environment() -> bool {
    if std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some() {
        return headless_from(std::env::consts::OS, |name| std::env::var_os(name));
    }
    if has_graphical_environment() {
        return false;
    }
    headless_from(std::env::consts::OS, |name| std::env::var_os(name))
}

fn headless_from(os: &str, env: impl Fn(&str) -> Option<std::ffi::OsString>) -> bool {
    if env("CHECKMATE_HEADLESS").is_some_and(|value| value == "1") {
        return true;
    }
    if os != "linux" && os != "freebsd" {
        return false;
    }
    env("DISPLAY").is_none() && env("WAYLAND_DISPLAY").is_none()
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use super::PlatformDirs;
    use super::{dirs_for_os, headless_from};
    use std::collections::HashMap;
    use std::ffi::OsString;
    use std::path::PathBuf;

    fn env(values: &[(&str, &str)]) -> impl Fn(&str) -> Option<OsString> {
        let map: HashMap<String, OsString> = values
            .iter()
            .map(|(key, value)| ((*key).to_owned(), OsString::from(value)))
            .collect();
        move |key| map.get(key).cloned()
    }

    #[cfg(unix)]
    #[test]
    fn linux_suit_le_xdg() {
        let dirs = dirs_for_os(
            "linux",
            Some(OsString::from("/home/test")),
            Some(OsString::from("/data")),
            env(&[("XDG_CONFIG_HOME", "/config"), ("XDG_STATE_HOME", "/state")]),
        )
        .unwrap();
        assert_eq!(
            dirs,
            PlatformDirs {
                data: PathBuf::from("/data").join("checkmate-watcher"),
                config: PathBuf::from("/config").join("checkmate-watcher"),
                log: PathBuf::from("/state")
                    .join("checkmate-watcher")
                    .join("log"),
            }
        );
    }

    #[cfg(unix)]
    #[test]
    fn linux_replie_sur_le_dossier_personnel() {
        let dirs =
            dirs_for_os("linux", Some(OsString::from("/home/test")), None, env(&[])).unwrap();
        assert_eq!(
            dirs.data,
            PathBuf::from("/home/test/.local/share/checkmate-watcher")
        );
        assert_eq!(
            dirs.config,
            PathBuf::from("/home/test/.config/checkmate-watcher")
        );
        assert_eq!(
            dirs.log,
            PathBuf::from("/home/test/.local/state/checkmate-watcher/log")
        );
    }

    #[test]
    fn windows_utilise_localappdata() {
        let dirs = dirs_for_os(
            "windows",
            None,
            None,
            env(&[("LOCALAPPDATA", r"C:\Users\test\AppData\Local")]),
        )
        .unwrap();
        assert_eq!(
            dirs.data,
            PathBuf::from(r"C:\Users\test\AppData\Local").join("checkmate-watcher")
        );
        assert!(dirs.log.ends_with("Logs"));
    }

    #[test]
    fn headless_sur_linux_sans_affichage() {
        assert!(headless_from("linux", env(&[])));
        assert!(!headless_from(
            "linux",
            env(&[("WAYLAND_DISPLAY", "wayland-0")])
        ));
        assert!(!headless_from("windows", env(&[])));
        assert!(headless_from("linux", env(&[("CHECKMATE_HEADLESS", "1")])));
    }
}
