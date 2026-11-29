//! Appel de la signature Python comme helper.
//!
//! Jusqu'a T5, la signature navigateur reste en Python. La boucle Rust lance
//! `python -m checkmate_watcher.sign_helper`, lit une ligne JSON et ne partage
//! aucun secret par la ligne de commande.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use serde_json::Value;

/// Resultat rendu par le helper.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub status: String,
    pub confirmation: Option<String>,
    pub message: Option<String>,
    pub label: Option<String>,
}

impl Outcome {
    /// Le presence a ete enregistree.
    #[must_use]
    pub fn signed(&self) -> bool {
        self.status == "signed"
    }

    /// Aucun emargement n'etait visible dans le navigateur.
    #[must_use]
    pub fn no_signal(&self) -> bool {
        self.status == "no_signal"
    }
}

fn interpreter() -> String {
    resolve_interpreter().unwrap_or_else(|| {
        if cfg!(windows) {
            "python".to_owned()
        } else {
            "python3".to_owned()
        }
    })
}

/// Interpretes candidats, du plus specifique au plus general.
fn candidates() -> Vec<String> {
    let mut found = Vec::new();
    if let Ok(value) = std::env::var("CHECKMATE_PYTHON") {
        found.push(value);
    }
    let name = if cfg!(windows) {
        "python.exe"
    } else {
        "python3"
    };
    if let Ok(executable) = std::env::current_exe()
        && let Some(directory) = executable.parent()
    {
        found.push(directory.join(name).display().to_string());
        found.push(directory.join("_internal").join(name).display().to_string());
    }
    if cfg!(windows) {
        found.push("python".to_owned());
        found.push("python3".to_owned());
    } else {
        found.push("python3".to_owned());
        found.push("python".to_owned());
    }
    found
}

fn probe(candidate: &str) -> bool {
    std::process::Command::new(candidate)
        .args(["-c", "import checkmate_watcher.sign_helper"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Premier interpreteur qui importe le helper, une seule fois par processus.
#[must_use]
pub fn resolve_interpreter() -> Option<String> {
    static RESOLVED: OnceLock<Option<String>> = OnceLock::new();
    RESOLVED
        .get_or_init(|| candidates().into_iter().find(|candidate| probe(candidate)))
        .clone()
}

/// Chemin du binaire courant, pour les diagnostics.
#[must_use]
pub fn executable_directory() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
}

/// Lance le helper et attend sa reponse.
pub fn run(
    config_path: &Path,
    dry_run: bool,
    timeout: Duration,
    credentials: Option<(&str, &str)>,
) -> Result<Outcome, String> {
    let mut command = Command::new(interpreter());
    command
        .arg("-m")
        .arg("checkmate_watcher.sign_helper")
        .arg("--config")
        .arg(config_path)
        .arg("--timeout")
        .arg(format!("{:.0}", timeout.as_secs_f64()))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if dry_run {
        command.arg("--dry-run");
    }
    if let Some((username, password)) = credentials {
        // Le helper lit la configuration puis remplace le mot de passe. Le
        // secret passe par l'environnement, jamais par la ligne de commande.
        command.env("CHECKMATE_USERNAME", username);
        command.env("CHECKMATE_PASSWORD", password);
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("helper de signature introuvable : {error}"))?;
    let deadline = Instant::now() + timeout + Duration::from_secs(30);
    let exit_code = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code().unwrap_or(1),
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(100));
            }
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("helper de signature expire".to_owned());
            }
            Err(error) => return Err(format!("helper de signature illisible : {error}")),
        }
    };
    let mut output = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        stdout
            .read_to_string(&mut output)
            .map_err(|error| format!("sortie du helper illisible : {error}"))?;
    }
    parse(&output).map_err(|error| {
        if output.trim().is_empty() {
            format!("{error} (code {exit_code})")
        } else {
            error
        }
    })
}

fn parse(output: &str) -> Result<Outcome, String> {
    let line = output
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .ok_or_else(|| "helper de signature sans sortie".to_owned())?;
    let value: Value = serde_json::from_str(line)
        .map_err(|_| "reponse du helper de signature invalide".to_owned())?;
    let status = value["status"]
        .as_str()
        .ok_or_else(|| "reponse du helper de signature incomplete".to_owned())?;
    Ok(Outcome {
        status: status.to_owned(),
        confirmation: value["confirmation"].as_str().map(str::to_owned),
        message: value["message"].as_str().map(str::to_owned),
        label: value["label"].as_str().map(str::to_owned),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lit_une_reponse_valide() {
        let outcome =
            parse("bruit\n{\"status\":\"signed\",\"confirmation\":\"ok\"}\n").expect("reponse");
        assert!(outcome.signed());
        assert_eq!(outcome.confirmation.as_deref(), Some("ok"));
    }

    #[test]
    fn refuse_une_reponse_illisible() {
        assert!(parse("").is_err());
        assert!(parse("pas du json").is_err());
        assert!(parse("{\"confirmation\":\"ok\"}").is_err());
    }
}
