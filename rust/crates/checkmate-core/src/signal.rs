//! Cle stable d'un emargement, identique a `signal_key` de `cesar.py`.
//!
//! La cle dedoublonne un emargement entre deux cycles. Elle derive de l'UUID du
//! cours et de la ligne, ou d'un repli date, action et ligne. Le calcul de la
//! date locale est fourni par l'appelant pour garder le crate pur.

use sha2::{Digest, Sha256};
use time::Date;
use time::macros::format_description;

/// Champs lus pour construire la cle.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SignalPayload {
    pub course_uuid: String,
    pub line_uuid: String,
    pub label: String,
    pub row: String,
    pub action: String,
}

impl SignalPayload {
    /// Champs normalises : espaces multiples reduits, bords retires.
    #[must_use]
    pub fn normalized(&self) -> Self {
        Self {
            course_uuid: normalize(&self.course_uuid),
            line_uuid: normalize(&self.line_uuid),
            label: normalize(&self.label),
            row: normalize(&self.row),
            action: normalize(&self.action),
        }
    }
}

fn normalize(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn digest(basis: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let hash = Sha256::digest(basis.as_bytes());
    let mut text = String::with_capacity(64);
    for byte in hash {
        text.push(char::from(HEX[usize::from(byte >> 4)]));
        text.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    text.truncate(16);
    text
}

/// Cle du signal a une date donnee, comme `signal_key`.
#[must_use]
pub fn signal_key(payload: &SignalPayload, today: Date) -> String {
    let payload = payload.normalized();
    if !payload.course_uuid.is_empty() && !payload.line_uuid.is_empty() {
        return digest(&format!("{}|{}", payload.course_uuid, payload.line_uuid));
    }
    fallback_key(&payload, today)
}

fn fallback_key(payload: &SignalPayload, today: Date) -> String {
    let pattern = format_description!("[year]-[month]-[day]");
    let date = today.format(&pattern).unwrap_or_default();
    let action = if payload.action.is_empty() {
        &payload.label
    } else {
        &payload.action
    };
    digest(&format!("{date}|{action}|{}", payload.row))
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    #[test]
    fn prefere_les_uuid() {
        let payload = SignalPayload {
            course_uuid: "cours".to_owned(),
            line_uuid: "ligne".to_owned(),
            label: "peu importe".to_owned(),
            ..SignalPayload::default()
        };
        let key = signal_key(&payload, date!(2026 - 11 - 16));
        assert_eq!(key.len(), 16);
        assert!(key.chars().all(|character| character.is_ascii_hexdigit()));
        // Deux espaces n'y changent rien.
        let spaced = SignalPayload {
            course_uuid: "  cours ".to_owned(),
            line_uuid: "ligne  ".to_owned(),
            ..payload
        };
        assert_eq!(signal_key(&spaced, date!(2026 - 11 - 16)), key);
    }

    #[test]
    fn replie_sur_date_action_et_ligne() {
        let payload = SignalPayload {
            label: "Emargement".to_owned(),
            row: "42".to_owned(),
            ..SignalPayload::default()
        };
        let first = signal_key(&payload, date!(2026 - 11 - 16));
        let second = signal_key(&payload, date!(2026 - 11 - 17));
        assert_ne!(first, second);
        let action = SignalPayload {
            action: "action".to_owned(),
            ..payload
        };
        assert_ne!(signal_key(&action, date!(2026 - 11 - 16)), first);
    }
}
