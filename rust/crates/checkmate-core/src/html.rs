//! Lecture minimale du HTML CESAR.
//!
//! Port de `html.parser` tel qu'il est utilise par `http_session.py` : on ne
//! cherche que des balises ouvrantes et leurs attributs, sans arbre DOM ni
//! script. Ce lecteur remplace deux parseurs Python, celui des formulaires et
//! celui du calendrier, avec les memes tolerances : noms d'attributs en
//! minuscules, entites decodees et dernier attribut gagne.

use std::collections::BTreeMap;

/// Attribut qui marque le calendrier CESAR.
pub const CALENDAR_MARKER: &str = "data-tui-calendar-event-lesson-schedules-value";

/// Balise ouvrante et ses attributs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Element {
    pub tag: String,
    pub attributes: BTreeMap<String, String>,
}

/// Toutes les balises ouvrantes du document, dans l'ordre.
#[must_use]
pub fn elements(html: &str) -> Vec<Element> {
    let bytes = html.as_bytes();
    let mut found = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != b'<' {
            index += 1;
            continue;
        }
        if html[index..].starts_with("<!--") {
            index = match html[index + 4..].find("-->") {
                Some(offset) => index + 4 + offset + 3,
                None => break,
            };
            continue;
        }
        index += 1;
        if index < bytes.len() && matches!(bytes[index], b'!' | b'/' | b'?') {
            index = skip_until(bytes, index, b'>');
            continue;
        }
        let (tag, next) = take_tag_name(html, index);
        index = next;
        if tag.is_empty() {
            continue;
        }
        let (attributes, next) = take_attributes(html, index);
        index = next;
        found.push(Element { tag, attributes });
    }
    found
}

fn skip_until(bytes: &[u8], mut index: usize, stop: u8) -> usize {
    while index < bytes.len() && bytes[index] != stop {
        index += 1;
    }
    (index + 1).min(bytes.len())
}

fn take_tag_name(html: &str, mut index: usize) -> (String, usize) {
    let bytes = html.as_bytes();
    let start = index;
    while index < bytes.len() && is_name_byte(bytes[index]) {
        index += 1;
    }
    (html[start..index].to_ascii_lowercase(), index)
}

fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b':' | b'_')
}

fn take_attributes(html: &str, mut index: usize) -> (BTreeMap<String, String>, usize) {
    let bytes = html.as_bytes();
    let mut attributes = BTreeMap::new();
    loop {
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        if index >= bytes.len() || bytes[index] == b'>' {
            return (attributes, (index + 1).min(bytes.len()));
        }
        if bytes[index] == b'/' {
            index += 1;
            continue;
        }
        let start = index;
        while index < bytes.len()
            && !bytes[index].is_ascii_whitespace()
            && !matches!(bytes[index], b'=' | b'>' | b'/')
        {
            index += 1;
        }
        let name = html[start..index].to_ascii_lowercase();
        index = skip_blanks(bytes, index);
        let mut value = String::new();
        if index < bytes.len() && bytes[index] == b'=' {
            index = skip_blanks(bytes, index + 1);
            let (raw, next) = take_value(html, index);
            value = unescape_entities(raw);
            index = next;
        }
        if !name.is_empty() {
            attributes.insert(name, value);
        }
    }
}

fn skip_blanks(bytes: &[u8], mut index: usize) -> usize {
    while index < bytes.len() && bytes[index].is_ascii_whitespace() {
        index += 1;
    }
    index
}

fn take_value(html: &str, index: usize) -> (&str, usize) {
    let bytes = html.as_bytes();
    if index >= bytes.len() {
        return ("", index);
    }
    let quote = bytes[index];
    if quote != b'"' && quote != b'\'' {
        let start = index;
        let mut end = index;
        while end < bytes.len() && !bytes[end].is_ascii_whitespace() && bytes[end] != b'>' {
            end += 1;
        }
        return (&html[start..end], end);
    }
    let start = index + 1;
    let mut end = start;
    while end < bytes.len() && bytes[end] != quote {
        end += 1;
    }
    (&html[start..end], (end + 1).min(bytes.len()))
}

/// Champs de formulaire par nom, dans l'ordre du document.
#[must_use]
pub fn inputs(html: &str) -> BTreeMap<String, Vec<String>> {
    let mut values: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for element in elements(html) {
        if element.tag != "input" {
            continue;
        }
        if let Some(name) = element.attributes.get("name") {
            let value = element.attributes.get("value").cloned().unwrap_or_default();
            values.entry(name.clone()).or_default().push(value);
        }
    }
    values
}

/// Premier champ non vide, comme `_first_input`.
pub fn first_input(html: &str, name: &str) -> Result<String, String> {
    inputs(html)
        .get(name)
        .and_then(|values| values.first())
        .filter(|value| !value.is_empty())
        .cloned()
        .ok_or_else(|| format!("champ de formulaire absent : {name}"))
}

/// Attributs du premier element qui porte l'attribut de calendrier.
#[must_use]
pub fn calendar_attributes(html: &str) -> Option<BTreeMap<String, String>> {
    elements(html)
        .into_iter()
        .find(|element| element.attributes.contains_key(CALENDAR_MARKER))
        .map(|element| element.attributes)
}

/// Decode les entites HTML courantes, comme `convert_charrefs=True`.
#[must_use]
pub fn unescape_entities(value: &str) -> String {
    let mut decoded = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(index) = rest.find('&') {
        decoded.push_str(&rest[..index]);
        let tail = &rest[index + 1..];
        let Some(end) = tail.find(';') else {
            decoded.push('&');
            rest = tail;
            continue;
        };
        if let Some(character) = entity_char(&tail[..end]) {
            decoded.push(character);
            rest = &tail[end + 1..];
        } else {
            decoded.push('&');
            rest = tail;
        }
    }
    decoded.push_str(rest);
    decoded
}

fn entity_char(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some('\u{a0}'),
        other => numeric_char(other),
    }
}

fn numeric_char(name: &str) -> Option<char> {
    let digits = name.strip_prefix('#')?;
    let code = match digits.strip_prefix(['x', 'X']) {
        Some(hexadecimal) => u32::from_str_radix(hexadecimal, 16).ok()?,
        None => digits.parse::<u32>().ok()?,
    };
    char::from_u32(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lit_les_champs_de_formulaire() {
        let page = r#"<html><body>
            <input name="_csrf_token" value="abc&amp;def">
            <input name="_username" value="">
            <input name="_username" value="second">
            <input type="hidden" name="autre" value='simple'>
        </body></html>"#;
        let values = inputs(page);
        assert_eq!(values["_csrf_token"], vec!["abc&def"]);
        assert_eq!(values["_username"], vec!["", "second"]);
        assert_eq!(first_input(page, "_csrf_token").as_deref(), Ok("abc&def"));
        assert!(first_input(page, "_username").is_err());
        assert!(first_input(page, "absent").is_err());
    }

    #[test]
    fn trouve_le_calendrier() {
        let page = r#"<div class="x"
            data-tui-calendar-event-lesson-schedules-value="[{&quot;uuid&quot;:&quot;a&quot;}]"
            data-tui-calendar-student-registration-value="{&quot;uuid&quot;:&quot;s&quot;}"
            data-tui-calendar-max-time-attendance-value="60"
            data-tui-calendar-time-server-value="1700000000"></div>"#;
        let attributes = calendar_attributes(page).expect("calendrier");
        assert_eq!(attributes[CALENDAR_MARKER], r#"[{"uuid":"a"}]"#);
        assert_eq!(
            attributes["data-tui-calendar-time-server-value"],
            "1700000000"
        );
    }

    #[test]
    fn ignore_commentaires_et_balises_fermantes() {
        // Le commentaire contient un faux champ, il ne doit pas etre lu.
        let page = "<!-- <input name=\"faux\" value=\"1\"> --><input name='vrai' value=ok>";
        let values = inputs(page);
        assert_eq!(values["vrai"], vec!["ok"]);
        assert!(!values.contains_key("faux"));
    }

    #[test]
    fn decode_les_entites() {
        assert_eq!(
            unescape_entities("a&amp;b&quot;c&#39;d&#x2F;e"),
            "a&b\"c'd/e"
        );
        assert_eq!(unescape_entities("sans entite"), "sans entite");
        assert_eq!(
            unescape_entities("inconnue &wat; garde"),
            "inconnue &wat; garde"
        );
    }
}
