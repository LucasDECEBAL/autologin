//! Detection et deduplication des notes CESAR.
//!
//! La page `/mes-notes` est rendue par le composant Live
//! `StudentGradeScalesComponent`. Ce module isole ce composant, lit ses
//! tableaux et normalise le texte de chaque ligne. La cle de deduplication
//! derive du contenu de la ligne : une note qui apparait ou dont la valeur
//! change est donc consideree comme nouvelle.
//!
//! Le lecteur ne construit pas de DOM complet. Il reutilise `crate::html` pour
//! les balises ouvrantes et applique les memes tolerances que le reste du
//! projet : balises insensibles a la casse, entites decodees, texte normalise.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::html;

/// Chemin CESAR par defaut de la page des notes.
pub const DEFAULT_PATH: &str = "/mes-notes";
/// Nom du composant Live qui porte les categories de notes.
pub const GRADE_SCALE_COMPONENT: &str = "StudentGradeScalesComponent";
/// Action Live qui change de categorie de notes.
pub const GRADE_SCALE_ACTION: &str = "changeGradeScale";
/// Nombre maximal de notes detaillees dans une notification.
pub const MAX_NOTIFICATION_LINES: usize = 5;
/// Borne haute du nombre de cles conservees dans l'etat.
pub const MAX_SEEN_KEYS: usize = 10_000;
/// Nombre maximal de notes conservees dans l'historique du tableau de bord.
pub const MAX_HISTORY: usize = 50;
/// Taille maximale d'un libelle de note affiche.
pub const MAX_LABEL_CHARS: usize = 160;
/// Taille maximale d'une valeur de note affichee.
pub const MAX_VALUE_CHARS: usize = 40;
/// Taille maximale du texte brut d'une ligne conservee.
pub const MAX_ROW_CHARS: usize = 400;

/// Ligne de note lue sur CESAR.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GradeItem {
    /// Cle stable derivee du tableau et du contenu de la ligne.
    pub key: String,
    /// Libelle affiche, par exemple `Maths — Controle 1`.
    pub label: String,
    /// Valeur de la note, par exemple `12/20`.
    pub value: String,
    /// Texte complet de la ligne, conserve pour les diagnostics.
    pub row: String,
}

impl GradeItem {
    /// Texte court utilise dans une notification.
    #[must_use]
    pub fn display(&self) -> String {
        if self.value.is_empty() {
            return self.row.clone();
        }
        if self.label.is_empty() || self.label == self.value {
            return format!("{} : {}", self.row, self.value);
        }
        format!("{} : {}", self.label, self.value)
    }
}

/// Resultat de la lecture d'une page de notes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedGrades {
    /// Notes publiees.
    pub items: Vec<GradeItem>,
    /// Message CESAR quand aucune note n'est publiee.
    pub empty_message: Option<String>,
    /// Libelle de la categorie active (grade scale), si presente.
    pub category: String,
}

/// Lit la page `/mes-notes`.
///
/// Une page sans composant de notes est une erreur : elle ne permet pas de
/// distinguer une absence de note d'un changement de structure CESAR.
pub fn parse_grades(html: &str) -> Result<ParsedGrades, String> {
    let (start, end) = component_bounds(html)
        .ok_or_else(|| "composant de notes CESAR absent de la reponse".to_owned())?;
    let region = &html[start..end];
    let (mut items, data_rows) = grade_items(region);
    let has_table = region.to_ascii_lowercase().contains("<table");
    if items.is_empty() && data_rows == 0 {
        items = average_items(region);
    }
    let empty_message = if items.is_empty() {
        callout_text(region)
    } else {
        None
    };
    if items.is_empty() && data_rows > 0 && empty_message.is_none() {
        return Err("tableau de notes CESAR non reconnu".to_owned());
    }
    if items.is_empty() && empty_message.is_none() && !has_table {
        return Err("aucune table de notes ni message vide dans la page CESAR".to_owned());
    }
    let category = grade_scale_tabs(html)
        .into_iter()
        .find(|tab| tab.active)
        .map_or_default(|tab| tab.label);
    Ok(ParsedGrades {
        items,
        empty_message,
        category,
    })
}

/// Onglet de categorie de notes (grade scale) rendu par CESAR.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GradeScaleTab {
    /// Libelle affiche, par exemple `2.28 PREPA CPI - PARIS`.
    pub label: String,
    /// Identifiant transmis a l'action `changeGradeScale`.
    pub id: String,
    /// Vrai si l'onglet est celui actuellement affiche.
    pub active: bool,
}

/// Composant de notes et ses categories.
#[derive(Debug, Clone, PartialEq)]
pub struct GradeScaleComponent {
    /// Proprietes Live du composant, necessaires pour changer de categorie.
    pub props: serde_json::Value,
    /// Categories proposees par CESAR.
    pub tabs: Vec<GradeScaleTab>,
}

/// Lit les onglets de categorie et les proprietes du composant de notes.
///
/// Les proprietes contiennent des identifiants de session et des notes : elles
/// restent en memoire et ne doivent jamais etre journalisees.
#[must_use]
pub fn grade_scale_component(html: &str) -> Option<GradeScaleComponent> {
    let props = html::elements(html)
        .into_iter()
        .find(|element| {
            element
                .attributes
                .get("data-live-name-value")
                .is_some_and(|value| value.eq_ignore_ascii_case(GRADE_SCALE_COMPONENT))
        })?
        .attributes
        .get("data-live-props-value")?
        .clone();
    let props = serde_json::from_str(&props).ok()?;
    Some(GradeScaleComponent {
        props,
        tabs: grade_scale_tabs(html),
    })
}

/// Construit la charge utile JSON d'un changement de categorie.
#[must_use]
pub fn grade_scale_payload(props: &serde_json::Value, id: &str) -> Option<String> {
    serde_json::to_string(&serde_json::json!({
        "props": props,
        "updated": {},
        "args": { "id": id },
    }))
    .ok()
}

fn grade_scale_tabs(html: &str) -> Vec<GradeScaleTab> {
    let lowered = html.to_ascii_lowercase();
    let mut tabs = Vec::new();
    let mut cursor = 0;
    while let Some(start) = find_tag(&lowered, "button", cursor, false) {
        let Some(open) = opening_end(html, start) else {
            break;
        };
        let Some(element) = html::elements(&html[start..open]).into_iter().next() else {
            cursor = open;
            continue;
        };
        let Some(close) = find_tag(&lowered, "button", open, true) else {
            break;
        };
        let is_tab = element
            .attributes
            .get("data-live-action-param")
            .is_some_and(|value| value == GRADE_SCALE_ACTION);
        if is_tab
            && let Some(id) = element.attributes.get("data-live-id-param")
            && !id.is_empty()
        {
            let label = text_content(&html[open..close]);
            if !label.is_empty() {
                let active = element.attributes.get("class").is_some_and(|classes| {
                    classes.split_whitespace().any(|class| class == "active")
                });
                tabs.push(GradeScaleTab {
                    label,
                    id: id.clone(),
                    active,
                });
            }
        }
        cursor = close + "</button>".len();
    }
    tabs
}
/// Titre de notification adapte au nombre de notes.
#[must_use]
pub fn notification_title(count: usize) -> String {
    if count <= 1 {
        "Nouvelle note CESAR".to_owned()
    } else {
        "Nouvelles notes CESAR".to_owned()
    }
}

/// Corps de notification lisible, plafonne a quelques lignes.
#[must_use]
pub fn notification_body(items: &[GradeItem]) -> String {
    let displays = items.iter().map(GradeItem::display).collect::<Vec<_>>();
    notification_body_lines(&displays)
}

/// Titre de notification pour des notes en attente.
#[must_use]
pub fn notification_title_entries(entries: &[&GradeHistoryEntry]) -> String {
    if entries.len() == 1 {
        let subject = entry_subject(entries[0]);
        if subject != "Note" {
            return format!("Nouvelle note — {}", truncate_chars(subject, 60));
        }
    }
    notification_title(entries.len())
}

/// Corps de notification pour des notes deja presentes dans l'historique.
///
/// Le corps reprend la matiere, la note, la categorie CESAR et la date de
/// detection. Il est plafonne a `MAX_NOTIFICATION_LINES` lignes de notes.
#[must_use]
pub fn notification_body_entries(entries: &[&GradeHistoryEntry]) -> String {
    if entries.is_empty() {
        return String::new();
    }
    let categories = entries
        .iter()
        .map(|entry| entry.category.trim())
        .filter(|category| !category.is_empty())
        .collect::<BTreeSet<_>>();
    let common_category = if categories.len() == 1 {
        categories.iter().next().copied()
    } else {
        None
    };
    let mut lines = Vec::new();
    if entries.len() == 1 {
        let entry = entries[0];
        let subject = entry_subject(entry);
        lines.push(subject.to_owned());
        if !entry.value.trim().is_empty() {
            lines.push(format!("Note : {}", entry.value.trim()));
        }
        if !entry.category.trim().is_empty() && subject != entry.category.trim() {
            lines.push(format!("Catégorie : {}", entry.category.trim()));
        }
    } else {
        if let Some(category) = common_category {
            lines.push(format!("{} nouvelles notes — {category} :", entries.len()));
        } else {
            lines.push(format!("{} nouvelles notes :", entries.len()));
        }
        for entry in entries.iter().take(MAX_NOTIFICATION_LINES) {
            let prefix = if common_category.is_some() || entry.category.trim().is_empty() {
                String::new()
            } else {
                format!("[{}] ", entry.category.trim())
            };
            lines.push(format!(
                "- {prefix}{} : {}",
                entry_subject(entry),
                entry.value.trim()
            ));
        }
        let rest = entries.len().saturating_sub(MAX_NOTIFICATION_LINES);
        if rest == 1 {
            lines.push("- ... et 1 autre".to_owned());
        } else if rest > 1 {
            lines.push(format!("- ... et {rest} autres"));
        }
    }
    if let Some(last) = entries.last() {
        let at = crate::timefmt::date_time(&last.at).replace(" a ", " à ");
        if !at.is_empty() {
            lines.push(format!("Détectée le {at}"));
        }
    }
    lines.push(String::new());
    lines.push("Ouvre CESAR pour voir le détail.".to_owned());
    lines.join("\n")
}

fn entry_subject(entry: &GradeHistoryEntry) -> &str {
    if !entry.label.trim().is_empty() {
        entry.label.trim()
    } else if !entry.category.trim().is_empty() {
        entry.category.trim()
    } else {
        "Note"
    }
}

fn notification_body_lines(displays: &[String]) -> String {
    if displays.is_empty() {
        return String::new();
    }
    if displays.len() == 1 {
        return format!("{}\n\nOuvre CESAR pour voir le detail.", displays[0]);
    }
    let mut lines = displays
        .iter()
        .take(MAX_NOTIFICATION_LINES)
        .map(|line| format!("- {line}"))
        .collect::<Vec<_>>();
    let rest = displays.len().saturating_sub(MAX_NOTIFICATION_LINES);
    if rest == 1 {
        lines.push("- ... et 1 autre".to_owned());
    } else if rest > 1 {
        lines.push(format!("- ... et {rest} autres"));
    }
    format!(
        "{} nouvelles notes :\n{}\n\nOuvre CESAR pour voir le detail.",
        displays.len(),
        lines.join("\n")
    )
}

fn default_notified() -> bool {
    true
}

/// Note conservee dans l'historique du tableau de bord.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GradeHistoryEntry {
    /// Date locale de detection, au format ISO.
    #[serde(default)]
    pub at: String,
    /// Libelle affiche.
    #[serde(default)]
    pub label: String,
    /// Valeur publiee.
    #[serde(default)]
    pub value: String,
    /// Categorie CESAR (grade scale) au moment de la detection.
    #[serde(default)]
    pub category: String,
    /// Vrai si la notification a ete remise au bureau.
    ///
    /// Les entrees ecrites avant l'ajout de ce champ sont considerees comme
    /// notifiees pour ne pas renvoyer tout l'historique au premier demarrage.
    #[serde(default = "default_notified")]
    pub notified: bool,
}

/// Notes deja vues, avec la date de premiere detection et l'historique.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GradeSnapshot {
    seen: BTreeMap<String, f64>,
    initialized: bool,
    history: Vec<GradeHistoryEntry>,
}

impl GradeSnapshot {
    /// Relit l'instantane stocke dans `state.json`.
    #[must_use]
    pub fn from_value(value: Option<&Value>) -> Self {
        let mut seen = BTreeMap::new();
        if let Some(Value::Object(items)) = value.and_then(|value| value.get("seen")) {
            for (key, item) in items {
                if let Some(timestamp) = item.as_f64() {
                    seen.insert(key.clone(), timestamp);
                }
            }
        }
        let initialized = value
            .and_then(|value| value.get("initialized"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut history: Vec<GradeHistoryEntry> = value
            .and_then(|value| value.get("history"))
            .cloned()
            .and_then(|value| serde_json::from_value(value).ok())
            .unwrap_or_default();
        if history.len() > MAX_HISTORY {
            let excess = history.len() - MAX_HISTORY;
            history.drain(0..excess);
        }
        Self {
            seen,
            initialized,
            history,
        }
    }

    /// Serialise l'instantane pour `state.json`.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let seen = self
            .seen
            .iter()
            .map(|(key, timestamp)| (key.clone(), Value::from(*timestamp)))
            .collect::<Map<String, Value>>();
        let mut root = Map::new();
        root.insert("seen".to_owned(), Value::Object(seen));
        root.insert("initialized".to_owned(), Value::Bool(self.initialized));
        root.insert(
            "history".to_owned(),
            serde_json::to_value(&self.history).unwrap_or_else(|_| Value::Array(Vec::new())),
        );
        Value::Object(root)
    }

    /// Notes presentes sur CESAR mais jamais vues.
    #[must_use]
    pub fn unseen<'a>(&self, items: &'a [GradeItem]) -> Vec<&'a GradeItem> {
        items
            .iter()
            .filter(|item| !self.seen.contains_key(&item.key))
            .collect()
    }

    /// Enregistre les notes lues. Une note supprimee de CESAR reste dans
    /// l'instantane pour ne pas etre renotifiee si elle reapparait.
    pub fn record(&mut self, items: &[GradeItem], now: f64) {
        self.initialized = true;
        for item in items {
            self.seen.insert(item.key.clone(), now);
        }
        if self.seen.len() > MAX_SEEN_KEYS {
            let mut oldest = self
                .seen
                .iter()
                .map(|(key, timestamp)| (key.clone(), *timestamp))
                .collect::<Vec<_>>();
            oldest.sort_by(|left, right| left.1.total_cmp(&right.1));
            let excess = self.seen.len() - MAX_SEEN_KEYS;
            for (key, _) in oldest.into_iter().take(excess) {
                self.seen.remove(&key);
            }
        }
    }

    /// Ajoute des notes a l'historique du tableau de bord.
    ///
    /// Les entrees restent en attente de notification tant qu'un envoi n'a pas
    /// reussi.
    pub fn remember(&mut self, items: &[GradeItem], at: &str, category: &str) {
        for item in items {
            self.history.push(GradeHistoryEntry {
                at: at.to_owned(),
                label: item.label.clone(),
                value: item.value.clone(),
                category: category.to_owned(),
                notified: false,
            });
        }
        if self.history.len() > MAX_HISTORY {
            let excess = self.history.len() - MAX_HISTORY;
            self.history.drain(0..excess);
        }
    }

    /// Notes dont la notification n'a pas encore ete remise.
    #[must_use]
    pub fn pending(&self) -> Vec<&GradeHistoryEntry> {
        self.history
            .iter()
            .filter(|entry| !entry.notified)
            .collect()
    }

    /// Marque toutes les notes comme notifiees.
    pub fn mark_notified(&mut self) {
        for entry in &mut self.history {
            entry.notified = true;
        }
    }

    /// Historique, du plus ancien au plus recent.
    #[must_use]
    pub fn history(&self) -> &[GradeHistoryEntry] {
        &self.history
    }

    /// Vrai si un premier passage a deja initialise l'instantane.
    #[must_use]
    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    /// Vrai si aucune note n'a encore ete enregistree.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.seen.is_empty()
    }

    /// Nombre de notes connues.
    #[must_use]
    pub fn len(&self) -> usize {
        self.seen.len()
    }
}

fn component_bounds(html: &str) -> Option<(usize, usize)> {
    let lowered = html.to_ascii_lowercase();
    let mut cursor = 0;
    while let Some(offset) = lowered[cursor..].find("data-live-name-value") {
        let at = cursor + offset;
        let tag_start = html[..at].rfind('<')?;
        if html[tag_start..at].contains('>') {
            cursor = at + "data-live-name-value".len();
            continue;
        }
        let open_end = opening_end(html, tag_start)?;
        let element = html::elements(&html[tag_start..open_end])
            .into_iter()
            .next()?;
        let matches = element
            .attributes
            .get("data-live-name-value")
            .is_some_and(|value| value.to_ascii_lowercase().contains("gradescales"));
        if !matches {
            cursor = at + "data-live-name-value".len();
            continue;
        }
        let close = matching_close(&lowered, &element.tag, open_end)?;
        return Some((open_end, close));
    }
    None
}

fn grade_items(region: &str) -> (Vec<GradeItem>, usize) {
    let lowered = region.to_ascii_lowercase();
    let mut items = Vec::new();
    let mut data_rows = 0;
    let mut table_cursor = 0;
    while let Some(table_start) = find_tag(&lowered, "table", table_cursor, false) {
        let Some(table_open) = opening_end(region, table_start) else {
            break;
        };
        let Some(table_close) = find_tag(&lowered, "table", table_open, true) else {
            break;
        };
        let table = &region[table_open..table_close];
        let table_lowered = &lowered[table_open..table_close];
        let caption = first_element_text(table, "caption").unwrap_or_default();
        let context = if caption.is_empty() {
            let heading = nearest_heading(region, &lowered, table_start);
            let accordion = nearest_class_text(region, &lowered, "accordion-header", table_start);
            match (heading, accordion) {
                (Some((heading_pos, heading)), Some((accordion_pos, accordion))) => {
                    if accordion_pos > heading_pos {
                        accordion
                    } else {
                        heading
                    }
                }
                (Some((_, heading)), None) => heading,
                (None, Some((_, accordion))) => accordion,
                (None, None) => String::new(),
            }
        } else {
            caption
        };
        let head_end = element_close(table, table_lowered, "thead").unwrap_or(0);
        collect_rows(
            table,
            table_lowered,
            &context,
            head_end,
            &mut items,
            &mut data_rows,
        );
        table_cursor = table_close + "</table>".len();
    }
    let mut keys = BTreeSet::new();
    items.retain(|item| keys.insert(item.key.clone()));
    (items, data_rows)
}

fn average_items(region: &str) -> Vec<GradeItem> {
    let lowered = region.to_ascii_lowercase();
    let mut items = Vec::new();
    let mut cursor = 0;
    while let Some(offset) = lowered[cursor..].find("moyenne") {
        let at = cursor + offset;
        let advance = at + "moyenne".len();
        let Some(span_start) = region[..at].rfind("<span") else {
            cursor = advance;
            continue;
        };
        let Some(span_open) = opening_end(region, span_start) else {
            cursor = advance;
            continue;
        };
        let Some(span_close) = matching_close(&lowered, "span", span_open) else {
            cursor = advance;
            continue;
        };
        cursor = (span_close + "</span>".len()).max(advance);
        let text = text_content(&region[span_open..span_close]);
        let lower = text.to_ascii_lowercase();
        if !lower.starts_with("moyenne") || lower.starts_with("moyenne du groupe") {
            continue;
        }
        let Some((_, raw_value)) = text.split_once(':') else {
            continue;
        };
        let value = raw_value.trim();
        if value.is_empty() || !value.chars().any(|character| character.is_ascii_digit()) {
            continue;
        }
        let Some((_, label)) = nearest_heading(region, &lowered, span_start) else {
            continue;
        };
        if label.trim().is_empty() {
            continue;
        }
        let key = digest(&normalize_key(&format!("{label}|Moyenne|{value}")));
        items.push(GradeItem {
            key,
            label: truncate_chars(&label, MAX_LABEL_CHARS),
            value: truncate_chars(value, MAX_VALUE_CHARS),
            row: truncate_chars(&format!("Moyenne : {value}"), MAX_ROW_CHARS),
        });
    }
    let mut keys = BTreeSet::new();
    items.retain(|item| keys.insert(item.key.clone()));
    items
}

fn nearest_heading(region: &str, lowered: &str, before: usize) -> Option<(usize, String)> {
    let mut best: Option<(usize, String)> = None;
    for tag in ["h1", "h2", "h3", "h4", "h5", "h6"] {
        let mut cursor = 0;
        while let Some(start) = find_tag(lowered, tag, cursor, false) {
            if start >= before {
                break;
            }
            let Some(open) = opening_end(region, start) else {
                break;
            };
            let Some(close) = find_tag(lowered, tag, open, true) else {
                break;
            };
            let text = text_content(&region[open..close]);
            if !text.is_empty() && best.as_ref().is_none_or(|(position, _)| start > *position) {
                best = Some((start, text));
            }
            cursor = close + tag.len() + 3;
        }
    }
    best
}

fn nearest_class_text(
    region: &str,
    lowered: &str,
    class: &str,
    before: usize,
) -> Option<(usize, String)> {
    let mut best: Option<(usize, String)> = None;
    let mut cursor = 0;
    while let Some(offset) = lowered[cursor..].find(class) {
        let at = cursor + offset;
        if at >= before {
            break;
        }
        let Some(tag_start) = region[..at].rfind('<') else {
            break;
        };
        if region[tag_start..at].contains('>') {
            cursor = at + class.len();
            continue;
        }
        let Some(open_end) = opening_end(region, tag_start) else {
            break;
        };
        let element = html::elements(&region[tag_start..open_end])
            .into_iter()
            .next();
        let matches = element
            .as_ref()
            .and_then(|element| element.attributes.get("class"))
            .is_some_and(|value| value.split_whitespace().any(|item| item == class));
        if !matches {
            cursor = at + class.len();
            continue;
        }
        let name = element?.tag;
        let close = matching_close(lowered, &name, open_end)?;
        let text = text_content(&region[open_end..close]);
        if !text.is_empty() && best.as_ref().is_none_or(|(position, _)| at > *position) {
            best = Some((at, text));
        }
        cursor = close + name.len() + 3;
    }
    best
}

fn grade_column(table: &str, lowered: &str) -> Option<usize> {
    let mut cursor = 0;
    while let Some(row_start) = find_tag(lowered, "tr", cursor, false) {
        let row_open = opening_end(table, row_start)?;
        let row_close = find_tag(lowered, "tr", row_open, true)?;
        let cells = row_cells(&table[row_open..row_close]);
        if cells.is_empty() {
            cursor = row_close + "</tr>".len();
            continue;
        }
        if cells.iter().all(|cell| cell.header) {
            let mut fallback = None;
            for (index, cell) in cells.iter().enumerate() {
                let lower = cell.text.to_ascii_lowercase();
                if lower.contains("note") {
                    return Some(index);
                }
                if fallback.is_none()
                    && (lower.contains("moyenne")
                        || lower.contains("resultat")
                        || lower.contains("résultat"))
                {
                    fallback = Some(index);
                }
            }
            return fallback;
        }
        if cells.iter().any(|cell| !cell.header) {
            return None;
        }
        cursor = row_close + "</tr>".len();
    }
    None
}

fn collect_rows(
    table: &str,
    lowered: &str,
    caption: &str,
    head_end: usize,
    items: &mut Vec<GradeItem>,
    data_rows: &mut usize,
) {
    let grade_column = grade_column(table, lowered);
    let mut row_cursor = 0;
    while let Some(row_start) = find_tag(lowered, "tr", row_cursor, false) {
        let Some(row_open) = opening_end(table, row_start) else {
            break;
        };
        let Some(row_close) = find_tag(lowered, "tr", row_open, true) else {
            break;
        };
        row_cursor = row_close + "</tr>".len();
        if row_start < head_end {
            continue;
        }
        let row = &table[row_open..row_close];
        let cells = row_cells(row);
        if cells.is_empty() || cells.iter().all(|cell| cell.header) {
            continue;
        }
        let texts = cells
            .iter()
            .map(|cell| cell.text.trim())
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>();
        if texts.len() < 2 {
            continue;
        }
        *data_rows += 1;
        let value = grade_column
            .and_then(|index| cells.get(index))
            .map(|cell| cell.text.trim())
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
            .or_else(|| pick_value(&texts));
        let Some(value) = value else {
            continue;
        };
        let row_text = texts.join(" · ");
        let first = texts[0];
        let label = if caption.is_empty() {
            first.to_owned()
        } else if first == caption {
            caption.to_owned()
        } else {
            format!("{caption} — {first}")
        };
        let key = digest(&normalize_key(&format!("{caption}|{row_text}")));
        items.push(GradeItem {
            key,
            label: truncate_chars(&label, MAX_LABEL_CHARS),
            value: truncate_chars(&value, MAX_VALUE_CHARS),
            row: truncate_chars(&row_text, MAX_ROW_CHARS),
        });
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Cell {
    text: String,
    header: bool,
}

fn row_cells(row: &str) -> Vec<Cell> {
    let lowered = row.to_ascii_lowercase();
    let mut cells = Vec::new();
    let mut cursor = 0;
    while let Some((_, tag, open_end)) = next_cell(&lowered, cursor) {
        let close = find_tag(&lowered, tag, open_end, true).unwrap_or(row.len());
        cells.push(Cell {
            text: text_content(&row[open_end..close]),
            header: tag == "th",
        });
        cursor = (close + "</th>".len()).min(row.len());
    }
    cells
}

fn next_cell(lowered: &str, from: usize) -> Option<(usize, &'static str, usize)> {
    let td = find_tag(lowered, "td", from, false);
    let th = find_tag(lowered, "th", from, false);
    let (start, tag) = match (td, th) {
        (Some(td), Some(th)) if td < th => (td, "td"),
        (Some(_) | None, Some(th)) => (th, "th"),
        (Some(td), None) => (td, "td"),
        (None, None) => return None,
    };
    let open_end = opening_end(lowered, start)?;
    Some((start, tag, open_end))
}

fn pick_value(texts: &[&str]) -> Option<String> {
    texts
        .iter()
        .skip(1)
        .find(|text| is_explicit_grade(text))
        .or_else(|| texts.iter().skip(1).find(|text| looks_like_grade(text)))
        .map(|text| (*text).to_owned())
}

fn is_explicit_grade(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    for marker in ["absent", "abs", "dispens", "non evalue", "non évalué"] {
        if lower == marker || lower.starts_with(&format!("{marker} ")) {
            return true;
        }
    }
    let mut digits = false;
    let mut separator = false;
    for character in trimmed.chars() {
        if character.is_ascii_digit() {
            digits = true;
        }
        if matches!(character, '/' | '%' | ',' | '.') {
            separator = true;
        }
    }
    digits && separator
}

fn looks_like_grade(text: &str) -> bool {
    if is_explicit_grade(text) {
        return true;
    }
    let trimmed = text.trim();
    if trimmed.is_empty() || !trimmed.chars().any(|character| character.is_ascii_digit()) {
        return false;
    }
    trimmed
        .trim_start_matches(['-', '+', ' '])
        .parse::<f64>()
        .is_ok()
}

fn first_element_text(html: &str, tag: &str) -> Option<String> {
    let lowered = html.to_ascii_lowercase();
    let start = find_tag(&lowered, tag, 0, false)?;
    let open_end = opening_end(html, start)?;
    let close = find_tag(&lowered, tag, open_end, true)?;
    let text = text_content(&html[open_end..close]);
    (!text.is_empty()).then_some(text)
}

fn element_close(html: &str, lowered: &str, tag: &str) -> Option<usize> {
    let start = find_tag(lowered, tag, 0, false)?;
    let open_end = opening_end(html, start)?;
    find_tag(lowered, tag, open_end, true)
}

fn callout_text(region: &str) -> Option<String> {
    for class in ["bd-callout", "alert"] {
        if let Some(text) = class_element_text(region, class) {
            return Some(text);
        }
    }
    None
}

fn class_element_text(region: &str, class: &str) -> Option<String> {
    let lowered = region.to_ascii_lowercase();
    let mut cursor = 0;
    while let Some(offset) = lowered[cursor..].find(class) {
        let at = cursor + offset;
        let tag_start = region[..at].rfind('<')?;
        if region[tag_start..at].contains('>') {
            cursor = at + class.len();
            continue;
        }
        let open_end = opening_end(region, tag_start)?;
        let element = html::elements(&region[tag_start..open_end])
            .into_iter()
            .next();
        let matches = element
            .as_ref()
            .and_then(|element| element.attributes.get("class"))
            .is_some_and(|value| value.split_whitespace().any(|item| item == class));
        if !matches {
            cursor = at + class.len();
            continue;
        }
        let name = element?.tag;
        let close = matching_close(&lowered, &name, open_end)?;
        let text = text_content(&region[open_end..close]);
        if !text.is_empty() {
            return Some(text);
        }
        cursor = close + name.len() + 3;
    }
    None
}

fn text_content(html: &str) -> String {
    let without_scripts = remove_element(html, "script");
    let without_styles = remove_element(&without_scripts, "style");
    let mut output = String::with_capacity(without_styles.len());
    let mut rest = without_styles.as_str();
    while !rest.is_empty() {
        if let Some(comment) = rest.strip_prefix("<!--") {
            let Some(end) = comment.find("-->") else {
                break;
            };
            rest = &comment[end + 3..];
            continue;
        }
        if let Some(tag) = rest.strip_prefix('<') {
            let Some(end) = tag.find('>') else {
                break;
            };
            rest = &tag[end + 1..];
            output.push(' ');
            continue;
        }
        let next = rest.find('<').unwrap_or(rest.len());
        output.push_str(&rest[..next]);
        rest = &rest[next..];
    }
    clean_text(&html::unescape_entities(&output))
}

fn remove_element(html: &str, tag: &str) -> String {
    let lowered = html.to_ascii_lowercase();
    let mut output = String::with_capacity(html.len());
    let mut cursor = 0;
    while let Some(start) = find_tag(&lowered, tag, cursor, false) {
        output.push_str(&html[cursor..start]);
        let Some(open_end) = opening_end(html, start) else {
            return output;
        };
        let close = find_tag(&lowered, tag, open_end, true).unwrap_or(html.len());
        cursor = (close + tag.len() + 3).min(html.len());
    }
    output.push_str(&html[cursor..]);
    output
}

fn clean_text(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn normalize_key(value: &str) -> String {
    value.split_whitespace().collect()
}

fn truncate_chars(value: &str, max: usize) -> String {
    let mut characters = value.chars();
    let mut truncated = characters.by_ref().take(max).collect::<String>();
    if characters.next().is_some() {
        truncated.push('…');
    }
    truncated
}

fn find_tag(lowered: &str, tag: &str, from: usize, closing: bool) -> Option<usize> {
    let prefix = if closing { "</" } else { "<" };
    let needle = format!("{prefix}{tag}");
    let mut cursor = from;
    while let Some(offset) = lowered[cursor..].find(&needle) {
        let at = cursor + offset;
        let after = lowered.as_bytes().get(at + needle.len()).copied();
        if after.is_none_or(|byte| byte.is_ascii_whitespace() || byte == b'>' || byte == b'/') {
            return Some(at);
        }
        cursor = at + needle.len();
    }
    None
}

fn matching_close(lowered: &str, tag: &str, from: usize) -> Option<usize> {
    let mut depth = 1usize;
    let mut cursor = from;
    while cursor < lowered.len() {
        let open = find_tag(lowered, tag, cursor, false);
        let close = find_tag(lowered, tag, cursor, true);
        match (open, close) {
            (Some(open), Some(close)) if open < close => {
                depth += 1;
                cursor = open + tag.len() + 1;
            }
            (Some(_) | None, Some(close)) => {
                depth -= 1;
                if depth == 0 {
                    return Some(close);
                }
                cursor = close + tag.len() + 2;
            }
            (Some(open), None) => {
                depth += 1;
                cursor = open + tag.len() + 1;
            }
            (None, None) => return None,
        }
    }
    None
}

fn opening_end(html: &str, start: usize) -> Option<usize> {
    let mut quote = None;
    for (offset, character) in html[start..].char_indices() {
        match (quote, character) {
            (None, '"' | '\'') => quote = Some(character),
            (Some(expected), found) if found == expected => quote = None,
            (None, '>') => return Some(start + offset + 1),
            _ => {}
        }
    }
    None
}

fn digest(basis: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let hash = Sha256::digest(basis.as_bytes());
    let mut text = String::with_capacity(16);
    for byte in hash {
        text.push(char::from(HEX[usize::from(byte >> 4)]));
        text.push(char::from(HEX[usize::from(byte & 0x0f)]));
        if text.len() == 16 {
            break;
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(content: &str) -> String {
        format!(
            r#"<html><body><div data-live-name-value="StudentGradeScalesComponent">{content}</div></body></html>"#
        )
    }

    #[test]
    fn lit_les_notes_et_ignore_les_entetes_et_moyennes() {
        let html = page(
            r#"<div class="average">Moyenne 13,75/20</div>
            <table>
              <caption>Mathématiques</caption>
              <thead><tr><th>Évaluation</th><th>Note</th></tr></thead>
              <tbody>
                <tr><td>Contrôle 1</td><td>12/20</td></tr>
                <tr><td>Contrôle 2</td><td>15,5/20</td></tr>
                <tr><td>Contrôle 3</td><td>16/20</td><td>2</td></tr>
              </tbody>
            </table>"#,
        );
        let parsed = parse_grades(&html).expect("notes");
        assert_eq!(parsed.items.len(), 3);
        assert_eq!(
            parsed.items[0].label,
            "Mathématiques — Contrôle 1".to_owned()
        );
        assert_eq!(parsed.items[0].value, "12/20");
        assert!(parsed.items[0].display().contains("12/20"));
        assert_eq!(parsed.items[2].value, "16/20");
        assert!(parsed.empty_message.is_none());
    }

    #[test]
    fn prefere_la_colonne_note_au_coefficient() {
        let html = page(
            r"<table>
                <thead><tr><th>Évaluation</th><th>Note</th><th>Coefficient</th></tr></thead>
                <tbody><tr><td>Contrôle</td><td>14</td><td>2.5</td></tr></tbody>
            </table>",
        );
        let parsed = parse_grades(&html).expect("notes");
        assert_eq!(parsed.items.len(), 1);
        assert_eq!(parsed.items[0].value, "14");
    }

    #[test]
    fn distingue_les_tables_sans_caption_par_le_titre() {
        let html = page(
            r"<h3>Maths</h3>
            <table><tbody><tr><td>Oral</td><td>10/20</td></tr></tbody></table>
            <h3>Français</h3>
            <table><tbody><tr><td>Oral</td><td>10/20</td></tr></tbody></table>",
        );
        let parsed = parse_grades(&html).expect("notes");
        assert_eq!(parsed.items.len(), 2);
        assert_ne!(parsed.items[0].key, parsed.items[1].key);
        assert_eq!(parsed.items[0].label, "Maths — Oral");
        assert_eq!(parsed.items[1].label, "Français — Oral");
    }

    #[test]
    fn prefere_l_accordion_au_titre_de_page() {
        let html = page(
            r#"<h1>Mes notes</h1>
            <div class="accordion-header"><button>Maths</button></div>
            <table><tbody><tr><td>Oral</td><td>10/20</td></tr></tbody></table>
            <div class="accordion-header"><button>Français</button></div>
            <table><tbody><tr><td>Oral</td><td>10/20</td></tr></tbody></table>"#,
        );
        let parsed = parse_grades(&html).expect("notes");
        assert_eq!(parsed.items.len(), 2);
        assert_eq!(parsed.items[0].label, "Maths — Oral");
        assert_eq!(parsed.items[1].label, "Français — Oral");
    }

    #[test]
    fn prefere_la_colonne_note_a_la_moyenne() {
        let html = page(
            r"<table>
                <thead><tr><th>Moyenne</th><th>Note</th></tr></thead>
                <tbody><tr><td>13.5</td><td>14</td></tr></tbody>
            </table>",
        );
        let parsed = parse_grades(&html).expect("notes");
        assert_eq!(parsed.items.len(), 1);
        assert_eq!(parsed.items[0].value, "14");
    }

    #[test]
    fn lit_un_titre_d_accordion_sans_caption() {
        let html = page(
            r#"<div class="accordion-header"><button>Histoire</button></div>
            <table><tbody><tr><td>Oral</td><td>10/20</td></tr></tbody></table>"#,
        );
        let parsed = parse_grades(&html).expect("notes");
        assert_eq!(parsed.items.len(), 1);
        assert_eq!(parsed.items[0].label, "Histoire — Oral");
    }

    #[test]
    fn lit_les_moyennes_des_cartes() {
        let html = page(
            r"<div>
                <h5>UV1 - TRONC COMMUN</h5>
                <div><span>Moyenne : <strong>15.42</strong></span></div>
                <div><span>Coefficient : 3</span></div>
                <div><span>Moyenne du groupe : 14.07</span></div>
            </div>
            <div>
                <h5>UV2 - VIDE</h5>
                <div><span>Moyenne :</span></div>
            </div>",
        );
        let parsed = parse_grades(&html).expect("moyennes");
        assert_eq!(parsed.items.len(), 1);
        assert_eq!(parsed.items[0].label, "UV1 - TRONC COMMUN");
        assert_eq!(parsed.items[0].value, "15.42");
        assert!(parsed.items[0].row.contains("Moyenne"));
    }

    #[test]
    fn ignore_une_moyenne_hors_span_sans_boucler() {
        let html = page(
            r"<p>Moyenne générale</p>
            <h5>UV1</h5>
            <span>Moyenne : 15.42</span>",
        );
        let parsed = parse_grades(&html).expect("moyennes");
        assert_eq!(parsed.items.len(), 1);
        assert_eq!(parsed.items[0].value, "15.42");
    }

    #[test]
    fn une_moyenne_qui_change_change_la_cle() {
        let before = page(r"<h5>UV1</h5><div><span>Moyenne : 15.42</span></div>");
        let after = page(r"<h5>UV1</h5><div><span>Moyenne : 16.10</span></div>");
        let before = parse_grades(&before).expect("avant");
        let after = parse_grades(&after).expect("apres");
        assert_ne!(before.items[0].key, after.items[0].key);
    }

    #[test]
    fn une_note_qui_change_ou_apparait_change_la_cle() {
        let before = page(
            r"<table><caption>Français</caption><tbody>
                <tr><td>Oral</td><td>10/20</td></tr>
            </tbody></table>",
        );
        let after = page(
            r"<table><caption>Français</caption><tbody>
                <tr><td>Oral</td><td>14/20</td></tr>
                <tr><td>Écrit</td><td>Absent</td></tr>
            </tbody></table>",
        );
        let before = parse_grades(&before).expect("avant");
        let after = parse_grades(&after).expect("apres");
        assert_ne!(before.items[0].key, after.items[0].key);
        assert_eq!(after.items.len(), 2);
        let mut snapshot = GradeSnapshot::default();
        snapshot.record(&before.items, 1.0);
        let unseen = snapshot.unseen(&after.items);
        assert_eq!(unseen.len(), 2);
        snapshot.record(&after.items, 2.0);
        assert_eq!(snapshot.unseen(&after.items).len(), 0);
    }

    #[test]
    fn les_espaces_ne_changent_pas_la_cle() {
        let compact = page(
            r"<table><caption>Maths</caption><tbody><tr><td>Contrôle</td><td>12/20</td></tr></tbody></table>",
        );
        let spaced = page(
            r"<table><caption> Maths </caption><tbody>
                <tr><td>  Contrôle  </td><td> 12 / 20 </td></tr>
            </tbody></table>",
        );
        let compact = parse_grades(&compact).expect("compact");
        let spaced = parse_grades(&spaced).expect("espace");
        assert_eq!(compact.items[0].key, spaced.items[0].key);
    }

    #[test]
    fn lit_le_message_vide() {
        let html = page(r#"<div class="bd-callout">Aucune note publiée pour cette session.</div>"#);
        let parsed = parse_grades(&html).expect("page vide");
        assert_eq!(parsed.items.len(), 0);
        assert_eq!(
            parsed.empty_message.as_deref(),
            Some("Aucune note publiée pour cette session.")
        );
    }

    #[test]
    fn refuse_une_page_sans_composant_ou_sans_structure() {
        assert_eq!(
            parse_grades("<html></html>"),
            Err("composant de notes CESAR absent de la reponse".to_owned())
        );
        let empty = page("<p>rien</p>");
        assert_eq!(
            parse_grades(&empty),
            Err("aucune table de notes ni message vide dans la page CESAR".to_owned())
        );
        let unrecognized = page(
            r"<table><tbody>
                <tr><td>Évaluation</td><td>valeur illisible</td></tr>
            </tbody></table>",
        );
        assert_eq!(
            parse_grades(&unrecognized),
            Err("tableau de notes CESAR non reconnu".to_owned())
        );
        let headers_only =
            page(r"<table><thead><tr><th>Évaluation</th><th>Note</th></tr></thead></table>");
        assert_eq!(
            parse_grades(&headers_only)
                .expect("tableau vide")
                .items
                .len(),
            0
        );
    }

    #[test]
    fn la_notification_detaille_matiere_note_categorie_et_date() {
        let entry = GradeHistoryEntry {
            at: "2026-12-07T15:30:00".to_owned(),
            label: "UV1 - TRONC COMMUN / INFORMATIQUE".to_owned(),
            value: "15.42".to_owned(),
            category: "2.28 PREPA CPI - PARIS".to_owned(),
            notified: false,
        };
        let refs = [&entry];
        let title = notification_title_entries(&refs);
        assert!(title.contains("UV1 - TRONC COMMUN / INFORMATIQUE"));
        let body = notification_body_entries(&refs);
        assert!(body.contains("UV1 - TRONC COMMUN / INFORMATIQUE"));
        assert!(body.contains("Note : 15.42"));
        assert!(body.contains("Catégorie : 2.28 PREPA CPI - PARIS"));
        assert!(body.contains("Détectée le 07/12/2026"));
    }

    #[test]
    fn formatte_la_notification() {
        let item = GradeItem {
            key: "a".to_owned(),
            label: "Maths — Contrôle 1".to_owned(),
            value: "12/20".to_owned(),
            row: "Contrôle 1 · 12/20".to_owned(),
        };
        assert_eq!(notification_title(1), "Nouvelle note CESAR");
        assert!(notification_body(std::slice::from_ref(&item)).contains("12/20"));
        assert_eq!(notification_title(2), "Nouvelles notes CESAR");
        let mut many = Vec::new();
        for index in 0..7 {
            many.push(GradeItem {
                key: index.to_string(),
                label: format!("Cours {index}"),
                value: "10/20".to_owned(),
                row: "10/20".to_owned(),
            });
        }
        let body = notification_body(&many);
        assert!(body.contains("7 nouvelles notes"));
        assert!(body.contains("... et 2 autres"));
    }

    #[test]
    fn borne_les_textes_affiches() {
        let long = "x".repeat(MAX_ROW_CHARS + 20);
        let html = page(&format!(
            "<table><caption>{long}</caption><tbody><tr><td>{long}</td><td>12/20</td></tr></tbody></table>"
        ));
        let parsed = parse_grades(&html).expect("notes");
        let item = &parsed.items[0];
        assert!(item.label.chars().count() <= MAX_LABEL_CHARS + 1);
        assert!(item.label.ends_with('…'));
        assert!(item.row.chars().count() <= MAX_ROW_CHARS + 1);
        assert!(item.row.ends_with('…'));
    }

    #[test]
    fn instantane_aller_retour() {
        let item = GradeItem {
            key: "cle".to_owned(),
            label: "Maths".to_owned(),
            value: "12/20".to_owned(),
            row: "12/20".to_owned(),
        };
        let mut snapshot = GradeSnapshot::default();
        assert!(!snapshot.is_initialized());
        snapshot.record(std::slice::from_ref(&item), 123.0);
        snapshot.remember(std::slice::from_ref(&item), "2026-12-03T19:00:00", "");
        let value = snapshot.to_value();
        let reloaded = GradeSnapshot::from_value(Some(&value));
        assert_eq!(snapshot, reloaded);
        assert!(reloaded.is_initialized());
        assert_eq!(reloaded.unseen(std::slice::from_ref(&item)).len(), 0);
        assert!(!reloaded.is_empty());
        assert_eq!(reloaded.len(), 1);
        assert_eq!(reloaded.history().len(), 1);
        assert_eq!(reloaded.history()[0].label, "Maths");
        assert_eq!(reloaded.history()[0].value, "12/20");
        assert_eq!(reloaded.history()[0].at, "2026-12-03T19:00:00");
    }

    #[test]
    fn une_page_vide_initialise_quand_meme_l_instantane() {
        let mut snapshot = GradeSnapshot::default();
        snapshot.record(&[], 1.0);
        assert!(snapshot.is_initialized());
        let reloaded = GradeSnapshot::from_value(Some(&snapshot.to_value()));
        assert!(reloaded.is_initialized());
        assert_eq!(reloaded.len(), 0);
    }

    #[test]
    fn l_historique_est_borne() {
        let mut snapshot = GradeSnapshot::default();
        let mut items = Vec::new();
        for index in 0..MAX_HISTORY + 7 {
            items.push(GradeItem {
                key: index.to_string(),
                label: format!("Cours {index}"),
                value: "10/20".to_owned(),
                row: "10/20".to_owned(),
            });
        }
        snapshot.remember(&items, "2026-12-03T19:00:00", "");
        assert_eq!(snapshot.history().len(), MAX_HISTORY);
        assert_eq!(snapshot.history()[0].label, "Cours 7");
        assert_eq!(
            snapshot.history().last().map(|entry| entry.label.as_str()),
            Some("Cours 56")
        );
    }

    #[test]
    fn une_note_reste_en_attente_jusqu_au_marquage() {
        let mut snapshot = GradeSnapshot::default();
        let items = vec![GradeItem {
            key: "maths-1".to_owned(),
            label: "Maths".to_owned(),
            value: "12/20".to_owned(),
            row: "Maths 12/20".to_owned(),
        }];
        snapshot.remember(&items, "2026-12-03T19:00:00", "");
        assert_eq!(snapshot.pending().len(), 1);
        snapshot.mark_notified();
        assert_eq!(snapshot.pending().len(), 0);
        let reloaded = GradeSnapshot::from_value(Some(&snapshot.to_value()));
        assert_eq!(reloaded.pending().len(), 0);
    }

    #[test]
    fn les_anciennes_entrees_ne_sont_pas_renvoyees() {
        let value = serde_json::json!({
            "seen": {"ancienne": 1.0},
            "initialized": true,
            "history": [{
                "at": "2026-12-03T19:00:00",
                "label": "Maths",
                "value": "12/20"
            }]
        });
        let snapshot = GradeSnapshot::from_value(Some(&value));
        assert_eq!(snapshot.pending().len(), 0);
    }

    #[test]
    fn lit_les_categories_de_notes_et_la_categorie_active() {
        let html = r#"<div class="nav">
            <button type="button" class="nav-link active" data-action="live#action"
                data-live-action-param="changeGradeScale" data-live-id-param="id-cpi">
                2.28 PREPA CPI
            </button>
            <button type="button" class="nav-link" data-action="live#action"
                data-live-action-param="changeGradeScale" data-live-id-param="id-paris">
                2.28 PREPA CPI - PARIS
            </button>
        </div>
        <div data-live-name-value="StudentGradeScalesComponent"
            data-live-props-value="{&quot;@checksum&quot;:&quot;abc&quot;,&quot;gradeScales&quot;:[&quot;id-cpi&quot;,&quot;id-paris&quot;]}">
        </div>"#;
        let component = grade_scale_component(html).expect("composant");
        assert_eq!(component.tabs.len(), 2);
        assert_eq!(component.tabs[0].label, "2.28 PREPA CPI");
        assert!(component.tabs[0].active);
        assert_eq!(component.tabs[1].label, "2.28 PREPA CPI - PARIS");
        assert!(!component.tabs[1].active);
        assert_eq!(component.tabs[1].id, "id-paris");
        let payload = grade_scale_payload(&component.props, "id-paris").expect("payload");
        assert!(payload.contains("\"id\":\"id-paris\""));
        assert!(payload.contains("\"@checksum\":\"abc\""));
    }

    #[test]
    fn refuse_une_categorie_absente_du_composant() {
        let html = r#"<div data-live-name-value="StudentGradeScalesComponent"
            data-live-props-value="{&quot;@checksum&quot;:&quot;abc&quot;}"></div>"#;
        let component = grade_scale_component(html).expect("composant");
        assert_eq!(component.tabs.len(), 0);
    }

    #[test]
    fn le_corps_de_rattrapage_reprend_l_historique() {
        let entries = [
            GradeHistoryEntry {
                at: "2026-12-03T19:00:00".to_owned(),
                label: "Maths".to_owned(),
                value: "12/20".to_owned(),
                category: "2.28 PREPA CPI - PARIS".to_owned(),
                notified: false,
            },
            GradeHistoryEntry {
                at: "2026-12-03T19:01:00".to_owned(),
                label: String::new(),
                value: "15/20".to_owned(),
                category: "2.28 PREPA CPI - PARIS".to_owned(),
                notified: false,
            },
        ];
        let refs = entries.iter().collect::<Vec<_>>();
        let body = notification_body_entries(&refs);
        assert!(body.contains("2 nouvelles notes — 2.28 PREPA CPI - PARIS"));
        assert!(body.contains("Maths : 12/20"));
        assert!(body.contains("Détectée le 03/12/2026"));
        let single = entries[0..1].iter().collect::<Vec<_>>();
        let title = notification_title_entries(&single);
        assert!(title.contains("Maths"));
        assert!(body.contains("15/20"));
    }
}
