//! Lanceur du moteur de surveillance, sans console sous Windows.
//!
//! Le demarrage automatique passe par la cle Run : lance depuis l'explorateur,
//! `checkmate.exe` ouvrirait une fenetre noire a chaque ouverture de session.
//! Ce binaire reprend les memes arguments avec le sous-systeme graphique.

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    std::process::exit(checkmate_cli::args::run(arguments));
}
