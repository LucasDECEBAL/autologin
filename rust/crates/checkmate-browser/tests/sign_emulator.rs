//! Signature complete contre l'emulateur CESAR, sans Python pour le site.
//!
//! `CHECKMATE_CHROMIUM_TEST=1` active le test ; `CHECKMATE_CHROMIUM_PATH`
//! impose le binaire, sinon `chromium` du `PATH`. L'emulateur reste un outil de
//! test Python, jamais un composant du produit.

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};

use checkmate_browser::sign::{self, SignOptions};
use checkmate_core::config::{self, Config, DefaultPaths};

struct Emulator {
    child: Child,
    base: String,
}

impl Drop for Emulator {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn executable() -> Option<PathBuf> {
    if std::env::var("CHECKMATE_CHROMIUM_TEST").as_deref() != Ok("1") {
        return None;
    }
    if let Ok(path) = std::env::var("CHECKMATE_CHROMIUM_PATH") {
        return Some(PathBuf::from(path));
    }
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .map(|directory| directory.join("chromium"))
        .find(|path| path.is_file())
}

fn start_emulator() -> Emulator {
    start_emulator_with(None)
}

fn start_emulator_with(variant: Option<&str>) -> Emulator {
    let mut command = Command::new("python3");
    command.args(["../../../emulator/server.py", "--port", "0"]);
    if let Some(variant) = variant {
        command.args(["--variant", variant]);
    }
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("emulateur");
    let stdout = child.stdout.take().expect("sortie");
    let mut reader = BufReader::new(stdout);
    let mut line = String::new();
    reader.read_line(&mut line).expect("demarrage");
    let base = line.trim().rsplit(' ').next().expect("adresse").to_owned();
    Emulator { child, base }
}

fn config(base: &str, directory: &std::path::Path, executable: &std::path::Path) -> Config {
    let mut config = config::default_config(&DefaultPaths::placeholder(), checkmate_core::VERSION);
    base.clone_into(&mut config.cesar.base_url);
    "demo".clone_into(&mut config.cesar.username);
    "demo".clone_into(&mut config.cesar.password);
    config.watcher.profile_dir = directory.join("profile");
    config.watcher.headless = true;
    config.watcher.executable_path = Some(executable.display().to_string());
    config.signature.file = directory.join("signature.json");
    config
}

fn write_signature(path: &std::path::Path) {
    let points = serde_json::json!([
        {"x": 0, "y": 0, "type": "start"},
        {"x": 80, "y": 40, "type": "move"},
        {"x": 160, "y": 120, "type": "move"},
        {"x": 240, "y": 60, "type": "end"}
    ]);
    std::fs::write(path, serde_json::to_vec(&points).expect("json")).expect("signature");
}

fn check_diagnostics(directory: &std::path::Path) {
    let attempt = std::fs::read_dir(directory)
        .expect("diagnostics")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| path.is_dir())
        .expect("tentative");
    for name in ["diagnostic.json", "canvas.png", "page.png"] {
        let path = attempt.join(name);
        assert!(path.is_file(), "fichier absent : {name}");
        let size = std::fs::metadata(&path).expect("taille").len();
        assert!(size <= checkmate_browser::diagnostics::MAX_FILE_BYTES);
    }
    let text = std::fs::read_to_string(attempt.join("diagnostic.json")).expect("json");
    assert!(!text.contains("demo"));
    assert!(!text.contains("PHPSESSID"));
    assert!(!text.contains("inputValue"));
}

fn open_attendance(base: &str) {
    let agent: ureq::Agent = ureq::Agent::config_builder().build().into();
    agent
        .post(&format!("{base}/api/attendance/open"))
        .send_empty()
        .expect("ouverture");
}

fn state(base: &str) -> serde_json::Value {
    let agent: ureq::Agent = ureq::Agent::config_builder().build().into();
    let mut response = agent
        .get(&format!("{base}/api/state"))
        .call()
        .expect("etat");
    response.body_mut().read_json().expect("json etat")
}

async fn sign_variant(variant: Option<&str>) -> checkmate_browser::sign::Outcome {
    let emulator = start_emulator_with(variant);
    open_attendance(&emulator.base);
    let directory = std::env::temp_dir().join(format!(
        "checkmate-sign-{}-{}",
        variant.unwrap_or("default"),
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("dossier");
    let executable = executable().expect("binaire");
    let config = config(&emulator.base, &directory, &executable);
    write_signature(&config.signature.file);
    let options = SignOptions {
        config,
        chromium_root: directory.join("chromium"),
        diagnostics_dir: directory.join("diagnostics"),
        session_cookie: None,
    };
    let outcome = sign::sign(&options).await.unwrap_or_else(|error| {
        panic!("{} : {error:?}", variant.unwrap_or("default"));
    });
    let _ = std::fs::remove_dir_all(&directory);
    outcome
}

#[tokio::test]
async fn signe_sur_canvas_anime_et_souris_seule() {
    if executable().is_none() {
        return;
    }
    for variant in ["slow-animation", "mouse-events-only"] {
        let outcome = sign_variant(Some(variant)).await;
        assert!(outcome.signed(), "{variant} : {outcome:?}");
    }
}

#[tokio::test]
async fn signe_un_emargement_ouvert() {
    let Some(executable) = executable() else {
        return;
    };
    let emulator = start_emulator();
    open_attendance(&emulator.base);
    let directory = std::env::temp_dir().join(format!("checkmate-sign-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("dossier");
    let config = config(&emulator.base, &directory, &executable);
    write_signature(&config.signature.file);
    let options = SignOptions {
        config,
        chromium_root: directory.join("chromium"),
        diagnostics_dir: directory.join("diagnostics"),
        session_cookie: None,
    };
    let outcome = sign::sign(&options).await.expect("signature");
    assert!(outcome.signed(), "resultat : {outcome:?}");
    assert!(outcome.confirmation.is_some());
    let snapshot = state(&emulator.base);
    assert_eq!(snapshot["signed"], true);
    assert_eq!(snapshot["attendance_open"], true);
    check_diagnostics(&options.diagnostics_dir);

    // Une seconde tentative ne doit rien resigner : le bouton a disparu.
    let again = sign::sign(&options).await.expect("seconde tentative");
    assert!(again.no_signal(), "resultat : {again:?}");
    let snapshot = state(&emulator.base);
    assert_eq!(snapshot["signed"], true);
    let _ = std::fs::remove_dir_all(&directory);
}
