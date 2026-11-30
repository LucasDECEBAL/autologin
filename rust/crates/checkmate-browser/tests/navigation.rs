//! Navigation reelle, reservee aux machines de test.
//!
//! `CHECKMATE_CHROMIUM_TEST=1` active le test ; le binaire vient de
//! `CHECKMATE_CHROMIUM_PATH` ou du `PATH`.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::time::Duration;

use checkmate_browser::launch::{BrowserSession, LaunchOptions};
use checkmate_browser::session::{navigate, wait_visible};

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

fn serve(html: &'static str) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("ecoute");
    let port = listener.local_addr().expect("adresse").port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut buffer = [0_u8; 1024];
            let _ = stream.read(&mut buffer);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n{html}",
                html.len()
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });
    port
}

#[tokio::test]
async fn navigue_et_attend_un_selecteur() {
    let Some(executable) = executable() else {
        return;
    };
    let port = serve(
        "<!doctype html><html><body><button class=\"buttonPresent\">Signer</button></body></html>",
    );
    let directory = std::env::temp_dir().join(format!("checkmate-nav-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    let session = BrowserSession::open(&LaunchOptions {
        executable,
        profile_dir: directory.join("profile"),
        headless: true,
    })
    .await
    .expect("lancement");
    navigate(&session.page, &format!("http://127.0.0.1:{port}/"))
        .await
        .expect("navigation");
    let found = wait_visible(
        &session.page,
        &[
            "button.absent".to_owned(),
            "button.buttonPresent".to_owned(),
        ],
        Duration::from_secs(5),
    )
    .await
    .expect("selecteur");
    assert_eq!(found, "button.buttonPresent");
    let error = wait_visible(
        &session.page,
        &["#introuvable".to_owned()],
        Duration::from_millis(300),
    )
    .await
    .expect_err("selecteur absent");
    assert!(error.0.contains("element introuvable"));
    session.close().await;
    let _ = std::fs::remove_dir_all(&directory);
}
