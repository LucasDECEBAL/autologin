//! Binaire de la coquille GPUI.
//!
//! Sans argument, il ouvre la fenetre. `--tray` lance l'icone native sans
//! fenetre, `notify` et `autostart` sont les commandes internes appelees par
//! Python. `--headless` ou `CHECKMATE_HEADLESS=1` interdit toute fenetre :
//! le binaire lit l'API locale et affiche un resume. `--check` fait la meme
//! chose et sort en erreur si le service est absent.

// Une fenetre GPUI ne doit pas ouvrir de console sous Windows. Les commandes
// internes (notify, autostart) sont lancees par le moteur et l'installeur, pas
// par l'utilisateur.
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use checkmate_ui::app::{
    headless_summary, run, run_setup, run_setup_at, run_signature, run_veille,
};
use checkmate_ui::native_backend::NativeBackend;

fn config_argument(args: &[String]) -> Option<std::path::PathBuf> {
    let position = args.iter().position(|argument| argument == "--config")?;
    args.get(position + 1).map(std::path::PathBuf::from)
}

fn native_backend(args: &[String]) -> NativeBackend {
    config_argument(args).map_or_else(NativeBackend::discover, NativeBackend::new)
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().is_some_and(|argument| argument == "--confirm") {
        std::process::exit(checkmate_ui::confirm::run_from_args(&args[1..]));
    }
    if args
        .iter()
        .any(|argument| argument == "--help" || argument == "-h")
    {
        println!(
            "checkmate-ui : coquille native de CheckMate\n\n\
             --setup      ouvre directement l'assistant\n\
             --veille     ouvre directement la veille du soir\n\
             --confirm    demande une confirmation d'emargement\n\
             --tray       lance l'icone de zone de notification\n\
             --config     chemin du fichier de configuration\n\
             --headless   ne cree aucune fenetre, affiche l'etat\n\
             --check      comme --headless, code 1 si le service est absent\n\
             --version    affiche la version\n\n\
             Commandes internes :\n\
             notify       envoie une notification bureau\n\
             autostart    installe, retire ou interroge le demarrage automatique"
        );
        return;
    }
    if args
        .iter()
        .any(|argument| argument == "--version" || argument == "-V")
    {
        println!("checkmate-ui {}", checkmate_core::VERSION);
        return;
    }
    if args.first().is_some_and(|argument| argument == "--tray") {
        std::process::exit(checkmate_cli::tray_runner::run(config_argument(&args)));
    }
    if args.first().is_some_and(|argument| argument == "notify") {
        std::process::exit(checkmate_cli::integrations::notify(&args[1..]));
    }
    if args.first().is_some_and(|argument| argument == "autostart") {
        std::process::exit(checkmate_cli::integrations::autostart_command(&args[1..]));
    }
    let headless = args
        .iter()
        .any(|argument| argument == "--headless" || argument == "--check")
        || checkmate_platform::headless_by_environment();
    if !headless
        && args
            .first()
            .is_some_and(|argument| argument == "--signature")
    {
        run_signature(config_argument(&args));
        return;
    }
    if !headless && args.iter().any(|argument| argument == "--veille") {
        run_veille(config_argument(&args));
        return;
    }
    if !headless {
        if args.iter().any(|argument| argument == "--setup") {
            match config_argument(&args) {
                Some(path) => run_setup_at(path),
                None => run_setup(),
            }
        } else {
            run();
        }
        return;
    }
    let backend = native_backend(&args);
    match headless_summary(&backend) {
        Ok(summary) => println!("{summary}"),
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}
