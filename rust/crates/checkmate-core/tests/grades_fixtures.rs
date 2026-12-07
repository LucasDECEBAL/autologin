//! Non-regression du parseur de notes sur des pages synthetiques.
//!
//! Les fixtures de `rust/fixtures/grades` ne contiennent aucune donnee reelle.
//! Elles figent les structures CESAR connues (tableaux, cartes, moyennes,
//! message vide) pour detecter une regression de lecture.

use std::path::{Path, PathBuf};

use checkmate_core::grades::parse_grades;

fn fixture(name: &str) -> String {
    let path: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/grades")
        .join(name);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("lecture de {} impossible : {error}", path.display()))
}

#[test]
fn les_cartes_et_moyennes_sont_lues_sans_donnee_reelle() {
    let parsed = parse_grades(&fixture("cartes.html")).expect("cartes");
    assert_eq!(parsed.items.len(), 1);
    assert_eq!(parsed.items[0].label, "UE1 - Communication");
    assert_eq!(parsed.items[0].value, "13.25");
    assert_eq!(parsed.items[0].row, "Moyenne : 13.25");
    assert!(parsed.empty_message.is_none());
}

#[test]
fn les_tableaux_multiples_gardent_leur_caption() {
    let parsed = parse_grades(&fixture("tableau.html")).expect("tableaux");
    let labels = parsed
        .items
        .iter()
        .map(|item| item.label.as_str())
        .collect::<Vec<_>>();
    let values = parsed
        .items
        .iter()
        .map(|item| item.value.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        labels,
        [
            "UE3 - Analyse — Devoir 1",
            "UE3 - Analyse — Devoir 2",
            "UE4 - Projet — Rapport"
        ]
    );
    assert_eq!(values, ["14/20", "16,5/20", "17/20"]);
}

#[test]
fn une_page_vide_rend_le_message_cesar() {
    let parsed = parse_grades(&fixture("vide.html")).expect("page vide");
    assert_eq!(parsed.items.len(), 0);
    assert_eq!(
        parsed.empty_message.as_deref(),
        Some("Aucune note publiee pour cette session.")
    );
}

#[test]
fn les_cles_sont_stables_entre_deux_lectures() {
    let page = fixture("tableau.html");
    let first = parse_grades(&page).expect("premiere lecture");
    let second = parse_grades(&page).expect("seconde lecture");
    let first_keys = first
        .items
        .iter()
        .map(|item| item.key.as_str())
        .collect::<Vec<_>>();
    let second_keys = second
        .items
        .iter()
        .map(|item| item.key.as_str())
        .collect::<Vec<_>>();
    assert_eq!(first_keys, second_keys);
}
