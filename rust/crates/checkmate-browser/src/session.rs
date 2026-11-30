//! Connexion CDP et navigation.
//!
//! Port de `_goto_dashboard`, `_find_with_wait`, `_wait_for_selector` et
//! `_first_visible`. Le delai de chargement reste celui de Playwright : 45 s
//! pour la navigation, 6 s pour l'element qui rend la page utilisable. Les
//! selecteurs viennent de la configuration, donc du cache distant fusionne.

use std::time::{Duration, Instant};

use chromiumoxide::cdp::browser_protocol::network::CookieParam;
use chromiumoxide::cdp::browser_protocol::page::NavigateParams;
use chromiumoxide::cdp::js_protocol::runtime::CallArgument;
use chromiumoxide::page::Page;
use serde_json::{Value, json};

use crate::error::BrowserError;

/// Delai de navigation de `cesar.py`.
pub const NAVIGATION_TIMEOUT: Duration = Duration::from_secs(45);
/// Delai d'attente d'un selecteur executable.
pub const FIND_TIMEOUT: Duration = Duration::from_secs(15);
/// Intervalle de sondage des selecteurs.
pub const POLL_INTERVAL: Duration = Duration::from_millis(200);

const VISIBLE_JS: &str = "function(selector) {
  const element = document.querySelector(selector);
  if (!element) return false;
  const rect = element.getBoundingClientRect();
  if (rect.width <= 0 || rect.height <= 0) return false;
  const style = getComputedStyle(element);
  return style.visibility !== 'hidden' && style.display !== 'none';
}";

const READY_STATE_JS: &str = "function() { return document.readyState; }";

/// Execute une fonction JavaScript avec des arguments JSON.
pub async fn evaluate(
    page: &Page,
    function: &str,
    arguments: Vec<Value>,
) -> Result<Value, BrowserError> {
    let params = chromiumoxide::cdp::js_protocol::runtime::CallFunctionOnParams::builder()
        .function_declaration(function)
        .arguments(
            arguments
                .into_iter()
                .map(|value| CallArgument {
                    value: Some(value),
                    ..CallArgument::default()
                })
                .collect::<Vec<_>>(),
        )
        .return_by_value(true)
        .await_promise(true)
        .build()
        .map_err(|error| BrowserError::new(format!("appel JavaScript invalide : {error}")))?;
    let result = page
        .evaluate_function(params)
        .await
        .map_err(|error| BrowserError::new(error.to_string()))?;
    result
        .into_value::<Value>()
        .map_err(|error| BrowserError::new(format!("reponse JavaScript illisible : {error}")))
}

/// Vrai si le selecteur designe un element visible.
pub async fn is_visible(page: &Page, selector: &str) -> Result<bool, BrowserError> {
    let value = evaluate(page, VISIBLE_JS, vec![json!(selector)]).await?;
    Ok(value.as_bool().unwrap_or(false))
}

/// Premier selecteur visible, dans l'ordre de la configuration.
pub async fn first_visible(
    page: &Page,
    selectors: &[String],
) -> Result<Option<String>, BrowserError> {
    for selector in selectors {
        if is_visible(page, selector).await? {
            return Ok(Some(selector.clone()));
        }
    }
    Ok(None)
}

/// Attend le premier selecteur visible.
pub async fn wait_visible(
    page: &Page,
    selectors: &[String],
    timeout: Duration,
) -> Result<String, BrowserError> {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(selector) = first_visible(page, selectors).await? {
            return Ok(selector);
        }
        if Instant::now() >= deadline {
            let url = current_url(page).await;
            return Err(BrowserError::new(format!(
                "element introuvable apres {} ms sur {url} : {}",
                timeout.as_millis(),
                selectors.join(" | ")
            )));
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

/// Attend qu'aucun selecteur ne soit plus visible.
pub async fn wait_hidden(
    page: &Page,
    selectors: &[String],
    timeout: Duration,
) -> Result<bool, BrowserError> {
    let deadline = Instant::now() + timeout;
    loop {
        if first_visible(page, selectors).await?.is_none() {
            return Ok(true);
        }
        if Instant::now() >= deadline {
            return Ok(false);
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// Navigue et attend l'etat `interactive`, comme `domcontentloaded`.
pub async fn navigate(page: &Page, url: &str) -> Result<(), BrowserError> {
    let params = NavigateParams::new(url);
    let result = tokio::time::timeout(NAVIGATION_TIMEOUT, page.execute(params))
        .await
        .map_err(|_| BrowserError::new(format!("navigation vers {url} expiree apres 45 s")))?
        .map_err(|error| {
            BrowserError::new(format!("navigation vers {url} impossible : {error}"))
        })?;
    if let Some(error) = result.result.error_text {
        return Err(BrowserError::new(format!(
            "navigation vers {url} refusee : {error}"
        )));
    }
    wait_interactive(page, NAVIGATION_TIMEOUT).await
}

async fn wait_interactive(page: &Page, timeout: Duration) -> Result<(), BrowserError> {
    let deadline = Instant::now() + timeout;
    loop {
        let state = evaluate(page, READY_STATE_JS, Vec::new()).await?;
        if state.as_str() != Some("loading") {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(BrowserError::new(
                "page CESAR toujours en chargement apres 45 s",
            ));
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

/// Nom du cookie de session CESAR.
pub const SESSION_COOKIE: &str = "PHPSESSID";

/// Pose le cookie de session avant toute navigation.
///
/// La valeur vient du cookie jar HTTP et n'apparait jamais dans une erreur :
/// seule sa presence est journalisee par l'appelant.
pub async fn set_session_cookie(
    page: &Page,
    base_url: &str,
    value: &str,
) -> Result<(), BrowserError> {
    let cookie = CookieParam::builder()
        .name(SESSION_COOKIE)
        .value(value)
        .url(base_url)
        .path("/")
        .http_only(true)
        .secure(base_url.starts_with("https://"))
        .build()
        .map_err(|error| BrowserError::new(format!("cookie de session invalide : {error}")))?;
    page.set_cookie(cookie).await.map_err(|error| {
        BrowserError::new(format!("injection du cookie de session refusee : {error}"))
    })?;
    Ok(())
}

/// URL courante, sans erreur bloquante pour les messages.
pub async fn current_url(page: &Page) -> String {
    page.url()
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| "inconnue".to_owned())
}

/// Attend que l'URL ne contienne plus le chemin de connexion.
pub async fn wait_url_not(
    page: &Page,
    fragment: &str,
    timeout: Duration,
) -> Result<(), BrowserError> {
    let deadline = Instant::now() + timeout;
    loop {
        if !current_url(page).await.contains(fragment) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(BrowserError::new(format!(
                "la connexion CESAR n'a pas quitte {fragment} apres {} s",
                timeout.as_secs()
            )));
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expose_les_delais_de_playwright() {
        assert_eq!(NAVIGATION_TIMEOUT, Duration::from_secs(45));
        assert_eq!(FIND_TIMEOUT, Duration::from_secs(15));
        assert_eq!(POLL_INTERVAL, Duration::from_millis(200));
    }
}
