//! Lancement reel du navigateur, reserve aux machines de test.
//!
//! `CHECKMATE_CHROMIUM_TEST=1` active le test. Le binaire est celui de
//! `CHECKMATE_CHROMIUM_PATH` ou `chromium` du `PATH`. La CI T5.9 l'active avec
//! Chrome for Testing telecharge.

use std::path::PathBuf;

use checkmate_browser::launch::{BrowserSession, LaunchOptions};

fn executable() -> Option<PathBuf> {
    if std::env::var("CHECKMATE_CHROMIUM_TEST").as_deref() != Ok("1") {
        return None;
    }
    if let Ok(path) = std::env::var("CHECKMATE_CHROMIUM_PATH") {
        return Some(PathBuf::from(path));
    }
    let mut candidate = which("chromium")?;
    if !candidate.is_file() {
        candidate = which("chrome")?;
    }
    Some(candidate)
}

fn which(name: &str) -> Option<PathBuf> {
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|directory| directory.join(name))
            .find(|path| path.is_file())
    })
}

#[tokio::test]
async fn lance_et_ferme_le_navigateur() {
    let Some(executable) = executable() else {
        return;
    };
    let directory = std::env::temp_dir().join(format!("checkmate-launch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    let options = LaunchOptions {
        executable,
        profile_dir: directory.join("profile"),
        headless: true,
    };
    let session = BrowserSession::open(&options).await.expect("lancement");
    let version = session.browser.version().await.expect("version");
    assert_ne!(version.product, "");
    session.close().await;
    let _ = std::fs::remove_dir_all(&directory);
}
