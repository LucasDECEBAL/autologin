//! Signature CDP apres detection HTTP, sans seconde connexion.
//!
//! Verifie que la session `PHPSESSID` obtenue par `CesarHttp` est reutilisee
//! par le navigateur : le formulaire de connexion ne doit pas etre rejoue.
//! `CHECKMATE_CHROMIUM_TEST=1` active le test.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use checkmate_browser::sign::{self, SignOptions};
use checkmate_core::config::{self, Config, DefaultPaths};
use checkmate_platform::cesar_http::CesarHttp;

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
    let mut child = Command::new("python3")
        .args([
            "../../../emulator/server.py",
            "--port",
            "0",
            "--variant",
            "cesar-http",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("emulateur");
    let stdout = child.stdout.take().expect("sortie");
    let mut line = String::new();
    BufReader::new(stdout)
        .read_line(&mut line)
        .expect("demarrage");
    let base = line.trim().rsplit(' ').next().expect("adresse").to_owned();
    Emulator { child, base }
}

fn config(base: &str, directory: &Path, executable: &Path) -> Config {
    let mut config = config::default_config(&DefaultPaths::placeholder(), checkmate_core::VERSION);
    base.clone_into(&mut config.cesar.base_url);
    "demo".clone_into(&mut config.cesar.username);
    "demo".clone_into(&mut config.cesar.password);
    config.watcher.profile_dir = directory.join("profile");
    config.watcher.headless = true;
    config.watcher.executable_path = Some(executable.display().to_string());
    config.watcher.http_cookies_file = directory.join("http-cookies.json");
    config.signature.file = directory.join("signature.json");
    config
}

fn write_signature(path: &Path) {
    let points = serde_json::json!([
        {"x": 0, "y": 0, "type": "start"},
        {"x": 90, "y": 45, "type": "move"},
        {"x": 180, "y": 130, "type": "move"},
        {"x": 260, "y": 70, "type": "end"}
    ]);
    std::fs::write(path, serde_json::to_vec(&points).expect("json")).expect("signature");
}

#[tokio::test]
async fn reutilise_la_session_http_pour_signer() {
    let Some(executable) = executable() else {
        return;
    };
    let emulator = start_emulator();
    let agent: ureq::Agent = ureq::Agent::config_builder().build().into();
    agent
        .post(&format!("{}/api/attendance/open", emulator.base))
        .send_empty()
        .expect("ouverture");
    let directory = std::env::temp_dir().join(format!("checkmate-cookie-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("dossier");
    let config = config(&emulator.base, &directory, &executable);
    write_signature(&config.signature.file);
    let http = CesarHttp::open(&config).expect("session HTTP");
    let cookie = http.session_cookie().expect("cookie PHPSESSID");
    let options = SignOptions {
        config,
        chromium_root: directory.join("chromium"),
        diagnostics_dir: directory.join("diagnostics"),
        session_cookie: Some(cookie),
    };
    let outcome = sign::sign(&options).await.expect("signature");
    assert!(outcome.signed(), "resultat : {outcome:?}");
    let _ = std::fs::remove_dir_all(&directory);
}
