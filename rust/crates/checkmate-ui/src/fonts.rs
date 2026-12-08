//! Polices Geist embarquées dans le binaire.
//!
//! Geist couvre le texte et les titres, Geist Mono les chiffres et les données
//! techniques. Les fichiers sont compilés dans le binaire pour que le rendu ne
//! dépende ni des polices installées, ni du réseau.

use std::borrow::Cow;

use gpui::{App, Result};

const GEIST_REGULAR: &[u8] = include_bytes!("../assets/fonts/Geist-Regular.ttf");
const GEIST_MEDIUM: &[u8] = include_bytes!("../assets/fonts/Geist-Medium.ttf");
const GEIST_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Geist-SemiBold.ttf");
const GEIST_MONO_REGULAR: &[u8] = include_bytes!("../assets/fonts/GeistMono-Regular.ttf");
const GEIST_MONO_MEDIUM: &[u8] = include_bytes!("../assets/fonts/GeistMono-Medium.ttf");

/// Enregistre les graisses utiles de Geist et Geist Mono.
///
/// # Errors
///
/// Renvoie l'erreur de DirectWrite ou de font-kit si une fonte ne peut pas être
/// chargée. L'appelant peut continuer : GPUI retombe alors sur sa pile système.
pub fn register(cx: &mut App) -> Result<()> {
    cx.text_system().add_fonts(vec![
        Cow::Borrowed(GEIST_REGULAR),
        Cow::Borrowed(GEIST_MEDIUM),
        Cow::Borrowed(GEIST_SEMIBOLD),
        Cow::Borrowed(GEIST_MONO_REGULAR),
        Cow::Borrowed(GEIST_MONO_MEDIUM),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_fontes_sont_embarquees() {
        for font in [
            GEIST_REGULAR,
            GEIST_MEDIUM,
            GEIST_SEMIBOLD,
            GEIST_MONO_REGULAR,
            GEIST_MONO_MEDIUM,
        ] {
            assert_ne!(font.len(), 0);
        }
    }
}
