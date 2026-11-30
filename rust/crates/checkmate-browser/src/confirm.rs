//! Confirmation de signature : texte, succes et disparition du bouton.
//!
//! Port de `is_success_confirmation`, `_confirmation_text`,
//! `_wait_for_confirmation` et `_wait_for_hidden`. Un message qui ne contient
//! aucun mot de succes est un echec, meme si la page a change.

use std::time::{Duration, Instant};

use chromiumoxide::page::Page;

use crate::error::BrowserError;
use crate::session;

/// Mots qui signalent une presence enregistree.
pub const SUCCESS_KEYWORDS: [&str; 5] = [
    "presence",
    "prise en compte",
    "present",
    "signe",
    "enregistr",
];

/// Intervalle de lecture de la confirmation.
pub const CONFIRM_POLL: Duration = Duration::from_millis(300);

/// Retire les accents et met en minuscules, comme `unicodedata.normalize`.
#[must_use]
pub fn normalize_text(value: &str) -> String {
    value
        .chars()
        .flat_map(|character| {
            let folded = match character {
                'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
                'ç' => 'c',
                'è' | 'é' | 'ê' | 'ë' => 'e',
                'ì' | 'í' | 'î' | 'ï' => 'i',
                'ñ' => 'n',
                'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'œ' => 'o',
                'ù' | 'ú' | 'û' | 'ü' => 'u',
                'ý' | 'ÿ' => 'y',
                other => other,
            };
            folded.to_lowercase()
        })
        .collect()
}

/// Vrai si le texte confirme la prise en compte.
#[must_use]
pub fn is_success(text: &str) -> bool {
    let normalized = normalize_text(text);
    SUCCESS_KEYWORDS
        .iter()
        .any(|keyword| normalized.contains(keyword))
}

/// Texte de la premiere confirmation visible.
pub async fn confirmation_text(page: &Page, selectors: &[String]) -> Result<String, BrowserError> {
    let Some(selector) = session::first_visible(page, selectors).await? else {
        return Ok(String::new());
    };
    let element = page
        .find_element(&selector)
        .await
        .map_err(|error| BrowserError::new(error.to_string()))?;
    let text = element
        .inner_text()
        .await
        .map_err(|error| BrowserError::new(error.to_string()))?
        .unwrap_or_default();
    Ok(text.trim().to_owned())
}

/// Attend un texte different du precedent, non vide.
pub async fn wait_confirmation(
    page: &Page,
    selectors: &[String],
    previous: &str,
    timeout: Duration,
) -> Result<String, BrowserError> {
    let deadline = Instant::now() + timeout;
    loop {
        tokio::time::sleep(CONFIRM_POLL).await;
        let current = confirmation_text(page, selectors).await?;
        if !current.is_empty() && current != previous {
            return Ok(current);
        }
        if Instant::now() >= deadline {
            return Err(BrowserError::new(
                "aucune confirmation affichee apres la signature",
            ));
        }
    }
}

/// Attend que le bouton d'emargement disparaisse.
pub async fn wait_button_gone(
    page: &Page,
    selectors: &[String],
    timeout: Duration,
) -> Result<bool, BrowserError> {
    session::wait_hidden(page, selectors, timeout).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconnait_les_messages_accentues() {
        assert!(is_success("Votre présence a bien été prise en compte."));
        assert!(is_success("Presence signee"));
        assert!(is_success("Emargement enregistre"));
        assert!(!is_success("Une erreur est survenue"));
        assert_eq!(normalize_text("Présence"), "presence");
    }
}
