//! Regles du paquet de support : redaction et liste blanche de l'archive.
//!
//! Port de `support.py`. L'archive ne contient que trois fichiers nommes et les
//! traces de diagnostic sous `diagnostics/`. Tout mot de passe, cookie ou
//! signature est exclu avant l'ecriture.

/// Nombre maximal de lignes de journal jointes.
pub const MAX_LOG_LINES: usize = 400;
/// Taille maximale des diagnostics joints.
pub const MAX_DIAGNOSTIC_BYTES: u64 = 5_000_000;
/// Resume lisible.
pub const ARCHIVE_SUMMARY: &str = "diagnostic.txt";
/// Configuration sans secrets au format TOML.
pub const ARCHIVE_CONFIG: &str = "config-sans-secrets.toml";
/// Extrait du journal redige.
pub const ARCHIVE_LOGS: &str = "logs.txt";
/// Prefixe des traces de signature.
pub const ARCHIVE_DIAGNOSTICS: &str = "diagnostics/";
/// Marqueur de redaction.
pub const REDACTED: &str = "[ligne masquee]";

/// Vrai si la ligne contient un secret ou une donnee personnelle.
///
/// Le journal `notes` ne contient que des compteurs, mais les anciennes
/// versions ont pu y ecrire des libelles ou des valeurs. Le paquet de support
/// masque donc toute ligne de ce journal par precaution.
#[must_use]
pub fn contains_secret(line: &str) -> bool {
    let lowered = line.to_lowercase();
    ["password", "passwd", "mot de passe", "notes:"]
        .iter()
        .any(|marker| lowered.contains(marker))
}

/// Remplace une ligne sensible par un marqueur.
#[must_use]
pub fn redact_line(line: &str) -> &str {
    if contains_secret(line) {
        REDACTED
    } else {
        line
    }
}

/// Redige un texte ligne par ligne.
#[must_use]
pub fn redact(text: &str) -> String {
    text.lines().map(redact_line).collect::<Vec<_>>().join("\n")
}

/// Garde les dernieres lignes utiles avant redaction.
#[must_use]
pub fn log_tail(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(MAX_LOG_LINES);
    redact(&lines[start..].join("\n"))
}

/// Nom d'archive identique a Python.
#[must_use]
pub fn bundle_name(stamp: &str) -> String {
    format!("checkmate-support-{stamp}.zip")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masque_les_lignes_sensibles() {
        let text = "démarrage\npassword=secret\nmot de passe: autre\nINFO notes: Maths 12/20\nsurveillance";
        let redacted = redact(text);
        assert!(redacted.contains("[ligne masquee]"));
        assert!(!redacted.contains("secret"));
        assert!(!redacted.contains("autre"));
        assert!(!redacted.contains("Maths"));
        assert!(!redacted.contains("12/20"));
        assert!(redacted.contains("surveillance"));
    }

    #[test]
    fn garde_les_dernieres_lignes() {
        let text = (0..500)
            .map(|index| format!("ligne {index}"))
            .collect::<Vec<_>>()
            .join("\n");
        let tail = log_tail(&text);
        assert_eq!(tail.lines().count(), MAX_LOG_LINES);
        assert!(tail.starts_with("ligne 100"));
    }

    #[test]
    fn nom_d_archive_stable() {
        assert_eq!(
            bundle_name("20260101-000000"),
            "checkmate-support-20260101-000000.zip"
        );
    }
}
