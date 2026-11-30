//! Lancement durci de Chrome for Testing.
//!
//! Meme profil persistant et memes arguments que Playwright dans `cesar.py`,
//! pour conserver la session CESAR et le comportement du site. Le processus est
//! tue a la fermeture : aucune fenetre ne survit a une signature.

use std::path::PathBuf;
use std::time::Duration;

use chromiumoxide::browser::BrowserConfig;
use chromiumoxide::{Browser, Page};
use futures::StreamExt;
use tokio::task::JoinHandle;

use crate::error::BrowserError;

/// Arguments passés à Chromium, alignes sur `PERFORMANCE_BROWSER_ARGS`.
pub const BROWSER_ARGS: [&str; 8] = [
    "--no-first-run",
    "--no-default-browser-check",
    "--disable-gpu",
    "--disable-dev-shm-usage",
    "--mute-audio",
    "--disable-background-networking",
    "--disable-features=Translate,BackForwardCache",
    "--window-size=1366,900",
];

/// Taille de fenetre de Playwright dans `cesar.py`.
pub const WINDOW_SIZE: (u32, u32) = (1366, 900);

/// Reglages de lancement fournis par le moteur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchOptions {
    pub executable: PathBuf,
    pub profile_dir: PathBuf,
    pub headless: bool,
}

/// Navigateur lance, page initiale et tache de lecture des evenements CDP.
pub struct BrowserSession {
    pub browser: Browser,
    pub page: Page,
    handler: JoinHandle<()>,
}

impl BrowserSession {
    /// Lance le navigateur et ouvre une page vide.
    pub async fn open(options: &LaunchOptions) -> Result<Self, BrowserError> {
        std::fs::create_dir_all(&options.profile_dir).map_err(|error| {
            BrowserError::new(format!(
                "profil du navigateur inutilisable ({}) : {error}",
                options.profile_dir.display()
            ))
        })?;
        let config = browser_config(options)?;
        let (browser, handler) = Browser::launch(config).await.map_err(|error| {
            BrowserError::new(format!("lancement de Chromium impossible : {error}"))
        })?;
        let handler = tokio::spawn(drain(handler));
        let page = browser
            .new_page("about:blank")
            .await
            .map_err(|error| BrowserError::new(format!("page Chromium indisponible : {error}")))?;
        Ok(Self {
            browser,
            page,
            handler,
        })
    }

    /// Ferme le navigateur, attend le processus puis la tache de lecture.
    pub async fn close(mut self) {
        let _ = tokio::time::timeout(Duration::from_secs(5), self.browser.close()).await;
        let _ = tokio::time::timeout(Duration::from_secs(5), self.browser.wait()).await;
        self.handler.abort();
        let _ = self.handler.await;
    }
}

async fn drain(mut handler: chromiumoxide::Handler) {
    while let Some(event) = handler.next().await {
        if event.is_err() {
            break;
        }
    }
}

fn browser_config(options: &LaunchOptions) -> Result<BrowserConfig, BrowserError> {
    let builder = BrowserConfig::builder()
        .chrome_executable(&options.executable)
        .user_data_dir(&options.profile_dir)
        .window_size(WINDOW_SIZE.0, WINDOW_SIZE.1)
        .no_sandbox()
        .args(BROWSER_ARGS);
    let builder = if options.headless {
        builder
    } else {
        builder.with_head()
    };
    builder
        .build()
        .map_err(|error| BrowserError::new(format!("configuration Chromium invalide : {error}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(headless: bool) -> LaunchOptions {
        LaunchOptions {
            executable: PathBuf::from("/tmp/chrome"),
            profile_dir: PathBuf::from("/tmp/profile"),
            headless,
        }
    }

    #[test]
    fn conserve_les_arguments_de_playwright() {
        assert_eq!(BROWSER_ARGS.len(), 8);
        assert!(BROWSER_ARGS.contains(&"--disable-dev-shm-usage"));
        assert!(BROWSER_ARGS.contains(&"--disable-features=Translate,BackForwardCache"));
        assert!(BROWSER_ARGS.contains(&"--window-size=1366,900"));
    }

    #[test]
    fn construit_une_configuration_headless_et_visible() {
        assert!(browser_config(&options(true)).is_ok());
        assert!(browser_config(&options(false)).is_ok());
    }
}
