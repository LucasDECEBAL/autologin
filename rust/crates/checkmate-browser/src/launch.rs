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

/// Version majeure minimale acceptee. Chrome for Testing est epingle plus haut ;
/// ce plancher protege un `executable_path` qui pointerait un navigateur trop
/// ancien, dont le protocole CDP ne gere pas les evenements attendus.
pub const MIN_CHROMIUM_MAJOR: u32 = 120;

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
        let (mut browser, handler) = Browser::launch(config).await.map_err(|error| {
            BrowserError::new(format!("lancement de Chromium impossible : {error}"))
        })?;
        let handler = tokio::spawn(drain(handler));
        let product = browser
            .version()
            .await
            .map_or_else(|_| String::new(), |version| version.product);
        if let Err(error) = check_version(&product) {
            let _ = tokio::time::timeout(Duration::from_secs(5), browser.close()).await;
            let _ = tokio::time::timeout(Duration::from_secs(5), browser.wait()).await;
            handler.abort();
            let _ = handler.await;
            return Err(error);
        }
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

fn parse_major(product: &str) -> Option<u32> {
    let version = product.split('/').nth(1)?;
    version.split('.').next()?.parse().ok()
}

/// Refuse explicitement une version trop ancienne, avec le produit en clair.
pub fn check_version(product: &str) -> Result<(), BrowserError> {
    let Some(major) = parse_major(product) else {
        return Ok(());
    };
    if major < MIN_CHROMIUM_MAJOR {
        return Err(BrowserError::new(format!(
            "{product} est trop ancien : CheckMate exige Chromium {MIN_CHROMIUM_MAJOR} \
             ou plus recent. Mettre a jour le navigateur ou retirer [watcher] executable_path."
        )));
    }
    Ok(())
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

    #[test]
    fn refuse_une_version_trop_ancienne() {
        assert!(check_version("Chrome/158.0.8127.88").is_ok());
        assert!(check_version("HeadlessChrome/120.0.0.0").is_ok());
        let error = check_version("Chrome/96.0.4664.110").expect_err("ancien");
        assert!(error.0.contains("trop ancien"));
        assert!(error.0.contains("96"));
    }
}
