//! Connexion HTTP contre l'emulateur CESAR local.
//!
//! Ignore par defaut pour garder `cargo test` rapide et autonome. Lancer :
//! `CHECKMATE_E2E=1 cargo test -p checkmate-platform --test cesar_http_emulator`.

use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use checkmate_core::absence::{self, FindingReason};
use checkmate_core::config::{self, Config, DefaultPaths};
use checkmate_core::detection;
use checkmate_platform::cesar_http::{CesarHttp, SESSION_COOKIE};
use checkmate_platform::cookies::CookieJar;
use checkmate_platform::veille;
use time::{Date, Month};

struct Server {
    child: Child,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("port libre");
    listener.local_addr().expect("adresse").port()
}

// Le garde `Server` termine l'enfant dans tous les cas, y compris au panic.
#[allow(clippy::zombie_processes)]
fn emulator(root: &Path, port: u16) -> Server {
    let script = root.join("emulator/server.py");
    assert!(
        script.is_file(),
        "emulateur introuvable : {}",
        script.display()
    );
    let child = Command::new("python3")
        .arg(script)
        .arg("--port")
        .arg(port.to_string())
        .arg("--variant")
        .arg("cesar-http")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("démarrage de l'emulateur");
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return Server { child };
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("emulateur injoignable sur le port {port}");
}

fn config_for(port: u16, directory: &Path) -> Config {
    let mut config = config::default_config(&DefaultPaths::placeholder(), checkmate_core::VERSION);
    config.cesar.base_url = format!("http://127.0.0.1:{port}");
    "demo".clone_into(&mut config.cesar.username);
    "demo".clone_into(&mut config.cesar.password);
    config.watcher.http_cookies_file = directory.join("http-cookies.json");
    config
}

#[test]
fn se_connecte_a_l_emulateur_et_garde_le_cookie() {
    if std::env::var("CHECKMATE_E2E").as_deref() != Ok("1") {
        eprintln!("CHECKMATE_E2E absent, test emulateur ignore");
        return;
    }
    let root: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let directory =
        std::env::temp_dir().join(format!("checkmate-emulator-http-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("dossier");
    let port = free_port();
    let _server = emulator(&root, port);
    let config = config_for(port, &directory);

    let mut session = CesarHttp::open(&config).expect("connexion");
    assert!(session.has_session());
    let dashboard = session.dashboard().expect("tableau de bord");
    assert!(
        dashboard
            .body
            .contains("data-tui-calendar-event-lesson-schedules-value"),
        "calendrier absent du tableau de bord"
    );
    let saved = CookieJar::load(&config.watcher.http_cookies_file, "127.0.0.1");
    assert!(
        saved.get("127.0.0.1", SESSION_COOKIE).is_some(),
        "cookie PHPSESSID non enregistre"
    );
    let today = Date::from_calendar_date(2026, Month::November, 16).expect("date");
    let signal = detection::calendar_signal(&dashboard.body, today)
        .expect("calendrier")
        .expect("emargement ouvert");
    assert_eq!(signal.label, "Mathematiques");

    let _ = std::fs::remove_dir_all(&directory);
}

#[test]
fn controle_la_veille_complete_sur_l_emulateur() {
    if std::env::var("CHECKMATE_E2E").as_deref() != Ok("1") {
        eprintln!("CHECKMATE_E2E absent, test emulateur ignore");
        return;
    }
    let root: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let directory =
        std::env::temp_dir().join(format!("checkmate-emulator-veille-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).expect("dossier");
    let port = free_port();
    let _server = emulator(&root, port);
    let mut config = config_for(port, &directory);
    config.watcher.history_file = directory.join("history.json");
    config.veille.notify = false;
    config.veille.enabled = true;

    let today = veille::today();
    let mut session = CesarHttp::open(&config).expect("connexion");
    for weeks in 1..=8 {
        let date = today - time::Duration::weeks(weeks);
        let stamp = format!("{}T19:00:00", absence::date_key(date));
        let outcome =
            veille::check_with_source(&config, date, today, &stamp, "emulateur", true, |day| {
                session.absences(day).map_err(|error| error.0)
            })
            .expect("reference");
        assert!(
            !outcome.detection.unusual(),
            "une journee de reference ne doit rien signaler"
        );
    }

    ureq::post(&format!("http://127.0.0.1:{port}/api/absences/scenario"))
        .send_json(serde_json::json!({"name": "alert"}))
        .expect("scenario d'absences");
    let stamp = format!("{}T19:00:00", absence::date_key(today));
    let outcome =
        veille::check_with_source(&config, today, today, &stamp, "emulateur", true, |day| {
            session.absences(day).map_err(|error| error.0)
        })
        .expect("controle du soir");
    assert!(outcome.detection.unusual());
    assert_eq!(outcome.detection.findings.len(), 2);
    assert_eq!(
        outcome.detection.findings[0].reason,
        FindingReason::UsualPresence
    );
    assert_eq!(outcome.detection.findings[0].course, "Anglais");
    assert_eq!(outcome.detection.daily.absences, 2);

    let _ = std::fs::remove_dir_all(&directory);
}
