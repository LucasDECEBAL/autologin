//! Notifications bureau et repli sans service.
//!
//! Linux passe par D-Bus (`org.freedesktop.Notifications`), Windows par WinRT.
//! Le titre, le corps et l'urgence reprennent `notifications.py`. Si le service
//! manque, une fenetre de confirmation s'affiche et l'absence est journalisee,
//! sans nouvelle tentative en boucle.

use std::path::PathBuf;

use notify_rust::{Notification, Urgency};

/// Urgence d'une notification.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NoticeUrgency {
    /// Information discrete.
    Low,
    /// Information normale.
    #[default]
    Normal,
    /// Alerte qui doit attirer l'attention.
    Critical,
}

impl NoticeUrgency {
    /// Convertit l'urgence textuelle de la configuration Python.
    #[must_use]
    pub fn parse(value: &str) -> Self {
        match value {
            "low" => Self::Low,
            "critical" => Self::Critical,
            _ => Self::Normal,
        }
    }

    fn to_notify(self) -> Urgency {
        match self {
            Self::Low => Urgency::Low,
            Self::Normal => Urgency::Normal,
            Self::Critical => Urgency::Critical,
        }
    }
}

/// Contenu d'une notification.
#[derive(Debug, Clone)]
pub struct Notice {
    /// Titre.
    pub title: String,
    /// Corps.
    pub body: String,
    /// Urgence.
    pub urgency: NoticeUrgency,
    /// Identifiant de remplacement cote Linux.
    pub replace_id: Option<u32>,
    /// Action proposee, identifiant et libelle.
    pub action: Option<(String, String)>,
    /// Chemin de configuration a transmettre a l'action.
    pub config_path: Option<PathBuf>,
}

impl Notice {
    /// Construit une notification simple.
    #[must_use]
    pub fn new(title: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            body: body.into(),
            urgency: NoticeUrgency::Normal,
            replace_id: None,
            action: None,
            config_path: None,
        }
    }

    /// Change l'urgence.
    #[must_use]
    pub fn with_urgency(mut self, urgency: NoticeUrgency) -> Self {
        self.urgency = urgency;
        self
    }

    /// Remplace la notification portant cet identifiant sous Linux.
    #[must_use]
    pub fn with_replace_id(mut self, id: u32) -> Self {
        self.replace_id = Some(id);
        self
    }

    /// Ajoute une action cliquable.
    #[must_use]
    pub fn with_action(mut self, id: impl Into<String>, label: impl Into<String>) -> Self {
        self.action = Some((id.into(), label.into()));
        self
    }

    /// Associe un chemin de configuration a l'action.
    #[must_use]
    pub fn with_config_path(mut self, config_path: impl Into<PathBuf>) -> Self {
        self.config_path = Some(config_path.into());
        self
    }
}

/// Resultat d'un envoi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotifyOutcome {
    /// Notification affichee par le service du bureau.
    Shown,
    /// Service absent, fenetre de confirmation affichee.
    FallbackShown,
    /// Ni notification ni fenetre possible.
    Unavailable(String),
}

/// Envoie une notification sans attendre un clic.
pub fn send(notice: &Notice) -> NotifyOutcome {
    match build(notice).show() {
        Ok(_handle) => NotifyOutcome::Shown,
        Err(error) => unavailable(notice, &error.to_string()),
    }
}

/// Envoie une notification puis attend l'action ou la fermeture.
///
/// Sans action, rend la main apres l'envoi. Avec une action, bloque jusqu'au
/// clic ou a la fermeture de la notification : l'appelant doit etre hors de la
/// boucle principale (thread detache ou tache de fond).
pub fn send_and_wait(notice: &Notice) -> NotifyOutcome {
    let config_path = notice.config_path.clone();
    match build(notice).show() {
        Ok(handle) => {
            if notice.action.is_some() {
                handle.wait_for_action(move |action| {
                    if action == "__closed" {
                        return;
                    }
                    if action == "open-veille" {
                        let _ = crate::spawn_veille(config_path.as_deref());
                    } else {
                        let _ = crate::spawn_dashboard();
                    }
                });
            }
            NotifyOutcome::Shown
        }
        Err(error) => unavailable(notice, &error.to_string()),
    }
}

fn build(notice: &Notice) -> Notification {
    let mut notification = Notification::new();
    notification
        .summary(&notice.title)
        .body(&notice.body)
        .appname(checkmate_core::NAME)
        .icon("dialog-information")
        .urgency(notice.urgency.to_notify());
    if let Some(id) = notice.replace_id {
        notification.id(id);
    }
    if let Some((id, label)) = &notice.action {
        notification.action(id, label);
    }
    #[cfg(target_os = "windows")]
    notification.app_id(crate::APP_ID);
    notification
}

fn unavailable(notice: &Notice, reason: &str) -> NotifyOutcome {
    crate::log::warn(&format!(
        "service de notification indisponible ({reason}), repli sur une fenêtre"
    ));
    if show_dialog(&notice.title, &notice.body) {
        return NotifyOutcome::FallbackShown;
    }
    NotifyOutcome::Unavailable(reason.to_owned())
}

/// Reponse choisie dans la fenetre de confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptAnswer {
    Present,
    Absent,
    ManualSigned,
}

/// Resultat d'une demande de confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptOutcome {
    Answered(PromptAnswer),
    NoAnswer,
}

/// Demande une confirmation a l'utilisateur.
///
/// La fenetre native `checkmate-ui --confirm` porte la reponse. Sans fenetre
/// disponible, le moteur considere qu'aucune reponse n'a ete donnee.
#[must_use]
pub fn ask(app_name: &str, label: &str, timeout_seconds: i64) -> PromptOutcome {
    let timeout = timeout_seconds.max(1);
    play_sound();
    match native_ask(app_name, label, timeout) {
        Ok(outcome) => outcome,
        Err(error) => {
            crate::log::warn(&format!(
                "fenêtre de confirmation indisponible ({error}), repli sur la boîte système"
            ));
            fallback_ask(app_name, label, timeout)
        }
    }
}

fn native_ask(app_name: &str, label: &str, timeout_seconds: i64) -> Result<PromptOutcome, String> {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let binary = crate::ui_binary().ok_or_else(|| "binaire checkmate-ui introuvable".to_owned())?;
    let timeout = timeout_seconds.max(1);
    let mut command = Command::new(binary);
    command.args([
        "--confirm",
        "--app-name",
        app_name,
        "--label",
        label,
        "--timeout",
        &timeout.to_string(),
    ]);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    crate::hide_console(&mut command);
    let mut child = command
        .spawn()
        .map_err(|error| format!("lancement impossible : {error}"))?;
    let deadline = Instant::now() + Duration::from_secs(timeout.cast_unsigned().saturating_add(5));
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return prompt_outcome(status.code()),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    crate::log::warn(
                        "la fenêtre de confirmation n'a pas rendu la main, arrêt forcé",
                    );
                    return Ok(PromptOutcome::NoAnswer);
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(error) => return Err(format!("attente impossible : {error}")),
        }
    }
}

fn prompt_outcome(code: Option<i32>) -> Result<PromptOutcome, String> {
    match code {
        Some(10) => Ok(PromptOutcome::Answered(PromptAnswer::Present)),
        Some(2) => Ok(PromptOutcome::Answered(PromptAnswer::Absent)),
        Some(3) => Ok(PromptOutcome::Answered(PromptAnswer::ManualSigned)),
        Some(4) => Ok(PromptOutcome::NoAnswer),
        Some(0) => Err("interface de confirmation trop ancienne (code 0)".to_owned()),
        Some(1) => Err("la fenêtre a signalé une erreur".to_owned()),
        Some(other) => Err(format!("code de sortie inattendu : {other}")),
        None => Err("fenêtre terminée sans code de sortie".to_owned()),
    }
}

/// Joue un court son d'alerte si possible (best effort, silencieux en cas d'echec).
pub fn play_sound() {
    #[cfg(target_os = "linux")]
    {
        let candidates = [
            "/usr/share/sounds/freedesktop/stereo/message.oga",
            "/usr/share/sounds/freedesktop/stereo/bell.oga",
            "/usr/share/sounds/gnome/default/alerts/glass.ogg",
        ];
        for path in candidates {
            if std::path::Path::new(path).exists() {
                let ok = std::process::Command::new("paplay")
                    .arg(path)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success());
                if ok {
                    return;
                }
                // repli aplay
                let _ = std::process::Command::new("aplay")
                    .arg("-q")
                    .arg(path)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status();
                return;
            }
        }
        // repli : cloche terminale
        let _ = std::io::Write::write_all(&mut std::io::stdout(), b"\x07");
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("afplay")
            .arg("/System/Library/Sounds/Glass.aiff")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
    #[cfg(target_os = "windows")]
    {
        use std::process::{Command, Stdio};

        let mut command = Command::new("powershell");
        command
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "[System.Media.SystemSounds]::Exclamation.Play(); Start-Sleep -Milliseconds 250",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        crate::hide_console(&mut command);
        if let Ok(mut child) = command.spawn() {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
    }
}

fn fallback_ask(app_name: &str, label: &str, timeout_seconds: i64) -> PromptOutcome {
    let body = format!("{label}\n\nEs-tu présent en cours ?");
    match ask_dialog(app_name, &body, timeout_seconds) {
        Some(true) => PromptOutcome::Answered(PromptAnswer::Present),
        Some(false) => PromptOutcome::Answered(PromptAnswer::Absent),
        None => PromptOutcome::NoAnswer,
    }
}

#[cfg(target_os = "linux")]
fn ask_dialog(title: &str, body: &str, timeout_seconds: i64) -> Option<bool> {
    use std::process::{Command, Stdio};

    if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return None;
    }
    let timeout = timeout_seconds.max(0).to_string();
    let zenity = Command::new("zenity")
        .args([
            "--question",
            "--title",
            title,
            "--text",
            body,
            "--timeout",
            &timeout,
            "--ok-label",
            "Je suis présent",
            "--cancel-label",
            "Je suis absent",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    if let Ok(status) = zenity {
        return answer_from_status(status.code());
    }
    let kdialog = Command::new("kdialog")
        .args(["--title", title, "--yesno", body, "--timeout", &timeout])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    kdialog
        .ok()
        .and_then(|status| answer_from_status(status.code()))
}

#[cfg(target_os = "linux")]
fn answer_from_status(code: Option<i32>) -> Option<bool> {
    match code {
        Some(0) => Some(true),
        Some(1) => Some(false),
        _ => None,
    }
}

#[cfg(target_os = "windows")]
fn ask_dialog(title: &str, body: &str, _timeout_seconds: i64) -> Option<bool> {
    use std::process::{Command, Stdio};

    let script = format!(
        "Add-Type -AssemblyName PresentationFramework; \
         $r = [System.Windows.MessageBox]::Show('{}', '{}', 'YesNo', 'Question'); \
         Write-Output $r",
        body.replace('\'', "''"),
        title.replace('\'', "''")
    );
    let output = {
        let mut command = Command::new("powershell");
        command
            .args(["-NoProfile", "-Command", &script])
            .stdin(Stdio::null())
            .stderr(Stdio::null());
        crate::hide_console(&mut command);
        command.output().ok()?
    };
    match String::from_utf8_lossy(&output.stdout).trim() {
        "Yes" => Some(true),
        "No" => Some(false),
        _ => None,
    }
}

#[cfg(target_os = "macos")]
fn ask_dialog(title: &str, body: &str, timeout_seconds: i64) -> Option<bool> {
    use std::process::{Command, Stdio};

    let script = format!(
        "display dialog {} with title {} buttons {{\"Je suis absent\", \"Je suis présent\"}} \
         default button \"Je suis présent\" giving up after {}",
        applescript(body),
        applescript(title),
        timeout_seconds.max(0)
    );
    let output = Command::new("osascript")
        .args(["-e", &script])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    if text.contains("gave up:true") {
        return None;
    }
    text.contains("button returned:Je suis présent")
        .then_some(true)
        .or_else(|| {
            text.contains("button returned:Je suis absent")
                .then_some(false)
        })
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
fn ask_dialog(_title: &str, _body: &str, _timeout_seconds: i64) -> Option<bool> {
    None
}

#[cfg(target_os = "linux")]
fn show_dialog(title: &str, body: &str) -> bool {
    use std::process::{Command, Stdio};

    if std::env::var_os("DISPLAY").is_none() && std::env::var_os("WAYLAND_DISPLAY").is_none() {
        crate::log::warn("aucun affichage disponible pour la fenêtre de confirmation");
        return false;
    }
    let attempts: [(&str, Vec<&str>); 3] = [
        ("zenity", vec!["--info", "--title", title, "--text", body]),
        ("kdialog", vec!["--title", title, "--msgbox", body]),
        ("xmessage", vec!["-center", body]),
    ];
    for (binary, arguments) in attempts {
        let Ok(child) = Command::new(binary)
            .args(&arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
        else {
            continue;
        };
        if child.success() {
            return true;
        }
    }
    false
}

#[cfg(target_os = "windows")]
fn show_dialog(title: &str, body: &str) -> bool {
    use std::process::{Command, Stdio};

    const SCRIPT: &str = "Add-Type -AssemblyName PresentationFramework;\
        [System.Windows.MessageBox]::Show($env:CHECKMATE_DIALOG_BODY, \
        $env:CHECKMATE_DIALOG_TITLE) | Out-Null";
    for binary in ["powershell", "pwsh"] {
        let mut command = Command::new(binary);
        command
            .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
            .env("CHECKMATE_DIALOG_TITLE", title)
            .env("CHECKMATE_DIALOG_BODY", body)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        crate::hide_console(&mut command);
        let Ok(status) = command.status() else {
            continue;
        };
        if status.success() {
            return true;
        }
    }
    false
}

#[cfg(target_os = "macos")]
fn show_dialog(title: &str, body: &str) -> bool {
    use std::process::{Command, Stdio};

    let script = format!(
        "display dialog {} with title {}",
        applescript(body),
        applescript(title)
    );
    Command::new("osascript")
        .args(["-e", &script])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(target_os = "macos")]
fn applescript(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
fn show_dialog(_title: &str, _body: &str) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::{
        Notice, NoticeUrgency, NotifyOutcome, PromptAnswer, PromptOutcome, prompt_outcome,
    };

    #[test]
    fn l_urgence_python_est_reconnue() {
        assert_eq!(NoticeUrgency::parse("critical"), NoticeUrgency::Critical);
        assert_eq!(NoticeUrgency::parse("normal"), NoticeUrgency::Normal);
        assert_eq!(NoticeUrgency::parse("low"), NoticeUrgency::Low);
        assert_eq!(NoticeUrgency::parse("inconnu"), NoticeUrgency::Normal);
    }

    #[test]
    fn le_contenu_reprend_titre_corps_et_action() {
        let notice = Notice::new("CheckMate", "Test")
            .with_urgency(NoticeUrgency::Critical)
            .with_replace_id(7)
            .with_action("open", "Ouvrir")
            .with_config_path("/tmp/config.toml");
        assert_eq!(notice.title, "CheckMate");
        assert_eq!(notice.body, "Test");
        assert_eq!(notice.replace_id, Some(7));
        assert_eq!(
            notice.action,
            Some(("open".to_owned(), "Ouvrir".to_owned()))
        );
        assert_eq!(
            notice.config_path.as_deref(),
            Some(std::path::Path::new("/tmp/config.toml"))
        );
        assert_ne!(NotifyOutcome::Shown, NotifyOutcome::FallbackShown);
    }

    #[test]
    fn les_codes_de_sortie_de_la_confirmation_sont_reconnus() {
        assert_eq!(
            prompt_outcome(Some(10)),
            Ok(PromptOutcome::Answered(PromptAnswer::Present))
        );
        assert!(prompt_outcome(Some(0)).is_err());
        assert_eq!(
            prompt_outcome(Some(2)),
            Ok(PromptOutcome::Answered(PromptAnswer::Absent))
        );
        assert_eq!(
            prompt_outcome(Some(3)),
            Ok(PromptOutcome::Answered(PromptAnswer::ManualSigned))
        );
        assert_eq!(prompt_outcome(Some(4)), Ok(PromptOutcome::NoAnswer));
        assert!(prompt_outcome(Some(1)).is_err());
        assert!(prompt_outcome(Some(5)).is_err());
        assert!(prompt_outcome(None).is_err());
    }
}
