//! Regles pures de la connexion CESAR en HTTP.
//!
//! Port de `HttpCesarSession` dans `http_session.py` : champs du formulaire,
//! en-tetes d'impersonation Chrome, refus des reponses suspectes et detection
//! des pages de connexion ou de l'etape CVEC. Les entrees/sorties reseau
//! restent dans `checkmate-platform`.

/// Champ CSRF du formulaire de connexion.
pub const CSRF_FIELD: &str = "_csrf_token";
/// Champ jeton de l'etape CVEC.
pub const CVEC_FIELD: &str = "cvec_file[_token]";
/// Suffixe du chemin de l'etape CVEC.
pub const CVEC_PATH: &str = "/upload/cvec";

/// Marqueurs d'un challenge anti-bot dans une reponse.
pub const CHALLENGE_MARKERS: [&str; 5] = [
    "cf-challenge",
    "just a moment",
    "attention required",
    "g-recaptcha",
    "h-captcha",
];

/// En-tete d'impersonation Chrome, commun a toutes les requetes.
pub const LANGUAGE_HEADER: &str = "fr-FR,fr;q=0.9,en-US;q=0.8,en;q=0.7";

/// Corps du formulaire de connexion, dans l'ordre de Python.
#[must_use]
pub fn login_fields(username: &str, password: &str, csrf: &str) -> Vec<(String, String)> {
    vec![
        ("_username".to_owned(), username.trim().to_owned()),
        ("_password".to_owned(), password.to_owned()),
        (CSRF_FIELD.to_owned(), csrf.to_owned()),
        ("_referer".to_owned(), String::new()),
    ]
}

/// Corps du formulaire qui saute l'etape CVEC.
#[must_use]
pub fn cvec_fields(token: &str) -> Vec<(String, String)> {
    vec![
        ("cvec_file[skip]".to_owned(), "skip".to_owned()),
        (CVEC_FIELD.to_owned(), token.to_owned()),
    ]
}

/// En-tetes de la requete de connexion.
#[must_use]
pub fn login_headers(base_url: &str, login_url: &str) -> Vec<(String, String)> {
    vec![
        ("Accept-Language".to_owned(), LANGUAGE_HEADER.to_owned()),
        ("Origin".to_owned(), base_url.to_owned()),
        ("Referer".to_owned(), login_url.to_owned()),
    ]
}

/// Le chemin appartient au formulaire de connexion.
#[must_use]
pub fn is_login_path(path: &str, login_path: &str) -> bool {
    let base = login_path.trim_end_matches('/');
    path == base || path.starts_with(&format!("{base}/"))
}

/// Le chemin est l'etape CVEC.
#[must_use]
pub fn is_cvec_path(path: &str) -> bool {
    path.contains(CVEC_PATH)
}

/// Refuse une reponse qui empeche une detection fiable.
///
/// Rend le message d'erreur de transport, identique a `_raise_for_status`.
pub fn classify_response(status: u16, body: &str, retry_after: Option<&str>) -> Result<(), String> {
    if matches!(status, 403 | 429) || status >= 500 {
        return Err(status_error(status, retry_after));
    }
    if status >= 400 {
        return Err(format!("CESAR HTTP {status}"));
    }
    let lowered = body.to_lowercase();
    if CHALLENGE_MARKERS
        .iter()
        .any(|marker| lowered.contains(marker))
    {
        return Err("challenge CESAR detecte, detection HTTP interrompue".to_owned());
    }
    Ok(())
}

fn status_error(status: u16, retry_after: Option<&str>) -> String {
    match (status, retry_after) {
        (429, Some(value)) if !value.is_empty() => {
            format!("CESAR HTTP {status}, Retry-After={value}")
        }
        _ => format!("CESAR HTTP {status}"),
    }
}

/// Message quand CESAR renvoie encore le formulaire apres le POST.
pub const REFUSED_LOGIN: &str = "identifiants CESAR refuses par le transport HTTP";
/// Message quand l'etape CVEC ne se termine pas.
pub const BLOCKED_CVEC: &str = "impossible de terminer l'étape CVEC";
/// Message quand le tableau de bord renvoie encore la connexion.
pub const EXPIRED_SESSION: &str = "session HTTP CESAR expiree";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forme_le_formulaire_de_connexion() {
        let fields = login_fields("  demo ", "secret", "csrf");
        assert_eq!(fields[0], ("_username".to_owned(), "demo".to_owned()));
        assert_eq!(fields[1].1, "secret");
        assert_eq!(fields[2].1, "csrf");
        assert_eq!(fields[3].1, "");
        assert_eq!(
            cvec_fields("jeton"),
            vec![
                ("cvec_file[skip]".to_owned(), "skip".to_owned()),
                (CVEC_FIELD.to_owned(), "jeton".to_owned())
            ]
        );
    }

    #[test]
    fn reconnait_les_chemins() {
        assert!(is_login_path("/connexion", "/connexion"));
        assert!(is_login_path("/connexion/x", "/connexion/"));
        assert!(!is_login_path("/connexions", "/connexion"));
        assert!(is_cvec_path("/upload/cvec?step=1"));
        assert!(!is_cvec_path("/"));
    }

    #[test]
    fn classe_les_reponses() {
        assert!(classify_response(200, "<html>ok</html>", None).is_ok());
        assert_eq!(
            classify_response(500, "", None).unwrap_err(),
            "CESAR HTTP 500"
        );
        assert_eq!(
            classify_response(429, "", Some("30")).unwrap_err(),
            "CESAR HTTP 429, Retry-After=30"
        );
        assert_eq!(
            classify_response(404, "", None).unwrap_err(),
            "CESAR HTTP 404"
        );
        assert!(classify_response(200, "<div class=\"g-recaptcha\">", None).is_err());
        assert!(classify_response(200, "Just a moment", None).is_err());
    }
}
