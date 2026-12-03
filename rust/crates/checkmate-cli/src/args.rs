//! Ligne de commande `checkmate` analysee par clap.
//!
//! Les commandes de service de la tranche T3 gardent leur implementation
//! existante et passent par `commands::run`. `run`, `status`, `self-test` et
//! `setup` sont decrits ici ; `capture` delegue encore a l'outil Python
//! embarque, reserve aux mainteneurs.

use std::path::{Path, PathBuf};

use checkmate_core::config::Config;
use checkmate_platform::state_io::StateStore;
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};

use crate::commands;

/// Programme principal.
#[derive(Debug, Parser)]
#[command(
    name = "checkmate",
    version = env!("CARGO_PKG_VERSION"),
    about = "Surveillance et signature des emargements CESAR",
    after_help = "Commandes de service : config, state, update, release-channel, notes, analytics, broadcast, selectors, support-bundle, credentials.",
    allow_external_subcommands = true,
    disable_help_subcommand = true,
    disable_help_flag = true,
    disable_version_flag = true,
    propagate_version = true,
    help_template = "{about-with-newline}\nUtilisation : {usage}\n\nCommandes :\n{subcommands}\n\nOptions :\n{options}"
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,
    /// Affiche l'aide
    #[arg(short = 'h', long = "help", action = clap::ArgAction::Help, global = true)]
    pub help: Option<bool>,
    /// Affiche la version
    #[arg(short = 'V', long = "version", action = clap::ArgAction::Version, global = true)]
    pub version: Option<bool>,
}

/// Sous-commandes explicites.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Lance la boucle de surveillance
    Run(RunArgs),
    /// Affiche l'etat courant sans ouvrir de fenetre
    Status(StatusArgs),
    /// Verifie la configuration, la signature et la session CESAR
    SelfTest(SelfTestArgs),
    /// Marque le creneau courant comme signe a la main sur CESAR
    MarkSigned(MarkSignedArgs),
    /// Sauvegarde les fichiers 0.7.x ou restaure la derniere sauvegarde
    Migrate(MigrateArgs),
    /// Capture un parcours CESAR avec l'outil Python embarque
    Capture {
        /// Arguments transmis a la capture Python
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Ouvre l'assistant de configuration natif
    Setup(SetupArgs),
    /// Commande de service heritee de la tranche T3
    #[command(external_subcommand)]
    External(Vec<String>),
}

/// `checkmate run`.
#[derive(Debug, clap::Args)]
#[allow(clippy::struct_excessive_bools)]
pub struct RunArgs {
    /// Fichier de configuration TOML
    #[arg(long, value_name = "FICHIER")]
    pub config: Option<PathBuf>,
    /// Un seul cycle puis sortie
    #[arg(long)]
    pub once: bool,
    /// Detecte sans notifier ni signer
    #[arg(long)]
    pub dry_run: bool,
    /// Signe sans confirmation
    #[arg(long)]
    pub auto: bool,
    /// Journal detaille
    #[arg(long, short)]
    pub verbose: bool,
}

/// `checkmate mark-signed`.
#[derive(Debug, clap::Args)]
pub struct MarkSignedArgs {
    /// Fichier de configuration TOML
    #[arg(long, value_name = "FICHIER")]
    pub config: Option<PathBuf>,
}

/// `checkmate status`.
#[derive(Debug, clap::Args)]
pub struct StatusArgs {
    /// Fichier de configuration TOML
    #[arg(long, value_name = "FICHIER")]
    pub config: Option<PathBuf>,
    /// Fichier d'etat JSON
    #[arg(long, value_name = "FICHIER")]
    pub state: Option<PathBuf>,
}

/// `checkmate setup`.
#[derive(Debug, clap::Args)]
pub struct SetupArgs {
    /// Fichier de configuration TOML
    #[arg(long, value_name = "FICHIER")]
    pub config: Option<PathBuf>,
    /// Accepte pour compatibilite : la fenetre native n'ouvre pas de navigateur
    #[arg(long, hide = true)]
    pub no_browser: bool,
}

/// `checkmate migrate`.
#[derive(Debug, clap::Args)]
pub struct MigrateArgs {
    /// Fichier de configuration TOML
    #[arg(long, value_name = "FICHIER")]
    pub config: Option<PathBuf>,
    /// Fichier d'etat JSON
    #[arg(long, value_name = "FICHIER")]
    pub state: Option<PathBuf>,
    /// Restaure la derniere sauvegarde
    #[arg(long)]
    pub rollback: bool,
    /// Supprime les sauvegardes *.bak-* de migration
    #[arg(long)]
    pub purge: bool,
}

/// `checkmate self-test`.
#[derive(Debug, clap::Args)]
pub struct SelfTestArgs {
    /// Fichier de configuration TOML
    #[arg(long, value_name = "FICHIER")]
    pub config: Option<PathBuf>,
    /// Envoie aussi une notification reelle
    #[arg(long)]
    pub notify: bool,
    /// Ne contacte pas CESAR
    #[arg(long)]
    pub offline: bool,
}

/// Analyse les arguments et rend le code de sortie.
const HELP_TEMPLATE: &str = "{about-with-newline}\nUtilisation : {usage}\n\nCommandes :\n{subcommands}\n\nOptions :\n{options}";

fn localize(mut command: clap::Command) -> clap::Command {
    command = command.help_template(HELP_TEMPLATE);
    let subcommands: Vec<String> = command
        .get_subcommands()
        .map(|sub| sub.get_name().to_owned())
        .collect();
    for name in subcommands {
        command = command.mut_subcommand(name, localize);
    }
    let arguments: Vec<String> = command
        .get_arguments()
        .map(|argument| argument.get_id().to_string())
        .collect();
    for id in arguments {
        match id.as_str() {
            "help" => command = command.mut_arg("help", |arg| arg.help("Affiche l'aide")),
            "version" => {
                command = command.mut_arg("version", |arg| arg.help("Affiche la version"));
            }
            _ => {}
        }
    }
    command
}

pub fn run(arguments: Vec<String>) -> i32 {
    let matches = localize(Cli::command()).get_matches_from(arguments);
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|error| error.exit());
    match cli.command {
        None => {
            println!(
                "{} {} [{}]",
                checkmate_core::NAME,
                checkmate_core::VERSION,
                checkmate_platform::target()
            );
            0
        }
        Some(Command::Run(args)) => {
            let logger = checkmate_platform::logging::Logger::setup(args.verbose);
            let options = checkmate_platform::watcher_engine::Options {
                config_path: config_path(args.config),
                once: args.once,
                dry_run: args.dry_run,
                auto_override: args.auto.then_some(true),
            };
            checkmate_platform::watcher_engine::run(&options, &logger)
        }
        Some(Command::Status(args)) => status(&args),
        Some(Command::SelfTest(args)) => self_test(&args),
        Some(Command::MarkSigned(args)) => mark_signed(&args),
        Some(Command::Migrate(args)) => migrate(&args),
        Some(Command::Capture { args }) => delegate("capture", &args),
        Some(Command::Setup(args)) => setup(&args),
        Some(Command::External(args)) => commands::run(&args),
    }
}

fn config_path(path: Option<PathBuf>) -> PathBuf {
    path.unwrap_or_else(checkmate_platform::paths::default_config_path)
}

fn load(path: &Path) -> Result<Config, String> {
    checkmate_platform::config_io::load_with(path, false).map_err(|error| error.0)
}

fn status(args: &StatusArgs) -> i32 {
    let path = config_path(args.config.clone());
    let config = match load(&path) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("erreur : {error}");
            return 1;
        }
    };
    let state_file = args
        .state
        .clone()
        .unwrap_or_else(|| config.watcher.state_file.clone());
    let store = StateStore::open(state_file, config.watcher.dedupe_ttl);
    println!(
        "{} {} [{}]",
        checkmate_core::NAME,
        checkmate_core::VERSION,
        checkmate_platform::target()
    );
    println!("canal : {}", config.updates.channel);
    println!("planning : {}", config.schedule.describe());
    println!(
        "compteurs : starts={} detections={} signed={} errors={}",
        store.counter("stats.starts"),
        store.counter("stats.detections"),
        store.counter("stats.signed"),
        store.counter("stats.errors"),
    );
    if let Some(value) = store.meta("last_signed_at") {
        println!("derniere signature : {value}");
    }
    if let Some(value) = store.meta("last_error_message") {
        println!("derniere erreur : {value}");
    }
    0
}

fn self_test(args: &SelfTestArgs) -> i32 {
    let path = config_path(args.config.clone());
    let config = match load(&path) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("configuration : {error}");
            return 1;
        }
    };
    println!("configuration : ok ({})", path.display());
    match checkmate_platform::watcher_engine::signature_engine_status(&config) {
        Ok(status) => println!("moteur de signature : {status}"),
        Err(error) => {
            eprintln!("moteur de signature : {error}");
            return 1;
        }
    }
    let signature = &config.signature.file;
    if signature.is_file() {
        println!("signature : {}", signature.display());
    } else {
        eprintln!("signature absente : {}", signature.display());
        return 1;
    }
    if !args.offline && config.watcher.transport == "http" {
        match checkmate_platform::cesar_http::CesarHttp::open(&config) {
            Ok(mut session) => match session.check(local_date()) {
                Ok(Some(signal)) => println!("emargement ouvert : {}", signal.label),
                Ok(None) => println!("session CESAR : ok, rien a signer"),
                Err(error) => {
                    eprintln!("detection : {error}");
                    return 1;
                }
            },
            Err(error) => {
                eprintln!("connexion CESAR : {error}");
                return 1;
            }
        }
    }
    if args.notify {
        let notice = checkmate_platform::notify::Notice::new("CheckMate", "Auto-test reussi.");
        let _ = checkmate_platform::notify::send(&notice);
    }
    println!("auto-test : ok");
    0
}

fn mark_signed(args: &MarkSignedArgs) -> i32 {
    let path = config_path(args.config.clone());
    let config = match load(&path) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("configuration : {error}");
            return 1;
        }
    };
    let window = config.schedule.window_key(local_now());
    let mut store = StateStore::open(&config.watcher.state_file, config.watcher.dedupe_ttl);
    match store.mark_manual_signed(window.as_deref(), &now_iso()) {
        Ok(()) => {
            println!(
                "creneau marque signe a la main : {}",
                window.as_deref().unwrap_or("aucun creneau")
            );
            0
        }
        Err(error) => {
            eprintln!("etat non enregistre : {error}");
            1
        }
    }
}

fn migrate(args: &MigrateArgs) -> i32 {
    let path = config_path(args.config.clone());
    let config = match load(&path) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("erreur : {error}");
            return 1;
        }
    };
    let state = args
        .state
        .clone()
        .unwrap_or_else(|| config.watcher.state_file.clone());
    if args.rollback {
        return match checkmate_platform::migration::rollback(&path, &state) {
            Ok(restored) => {
                println!("{} fichier(s) restaure(s)", restored.len());
                0
            }
            Err(error) => {
                eprintln!("erreur : {error}");
                1
            }
        };
    }
    if args.purge {
        return match checkmate_platform::migration::purge(&path, &state) {
            Ok(removed) => {
                println!("{} sauvegarde(s) supprimee(s)", removed.len());
                0
            }
            Err(error) => {
                eprintln!("erreur : {error}");
                1
            }
        };
    }
    let result = checkmate_platform::migration::migrate(&path, &state);
    println!("{}", checkmate_platform::migration::describe(&result));
    match result {
        Ok(_) => 0,
        Err(_) => 1,
    }
}

fn setup(args: &SetupArgs) -> i32 {
    let Some(binary) = checkmate_platform::ui_binary() else {
        eprintln!("checkmate-ui introuvable a cote de l'executable.");
        return 1;
    };
    let mut command = std::process::Command::new(binary);
    command.arg("--setup");
    if let Some(config) = &args.config {
        command.arg("--config").arg(config);
    }
    match command.status() {
        Ok(status) => status.code().unwrap_or(1),
        Err(error) => {
            eprintln!("assistant natif indisponible : {error}");
            1
        }
    }
}

fn delegate(command: &str, arguments: &[String]) -> i32 {
    let python = std::env::var("CHECKMATE_PYTHON").unwrap_or_else(|_| {
        if cfg!(windows) {
            "python".to_owned()
        } else {
            "python3".to_owned()
        }
    });
    let status = std::process::Command::new(python)
        .arg("-m")
        .arg("checkmate_watcher")
        .arg(command)
        .args(arguments)
        .status();
    match status {
        Ok(status) => status.code().unwrap_or(1),
        Err(error) => {
            eprintln!("outil Python indisponible : {error}");
            1
        }
    }
}

fn local_now() -> time::PrimitiveDateTime {
    let moment =
        time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
    time::PrimitiveDateTime::new(moment.date(), moment.time())
}

fn now_iso() -> String {
    local_now()
        .format(&time::macros::format_description!(
            "[year]-[month]-[day]T[hour]:[minute]:[second]"
        ))
        .unwrap_or_default()
}

fn local_date() -> time::Date {
    time::OffsetDateTime::now_local()
        .unwrap_or_else(|_| time::OffsetDateTime::now_utc())
        .date()
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn analyse_run_et_ses_drapeaux() {
        let cli = Cli::parse_from([
            "checkmate",
            "run",
            "--config",
            "/tmp/config.toml",
            "--once",
            "--dry-run",
            "--auto",
        ]);
        match cli.command {
            Some(Command::Run(args)) => {
                assert!(args.once);
                assert!(args.dry_run);
                assert!(args.auto);
            }
            other => panic!("commande inattendue : {other:?}"),
        }
    }

    #[test]
    fn analyse_les_commandes_de_service() {
        let cli = Cli::parse_from(["checkmate", "config", "show"]);
        match cli.command {
            Some(Command::External(args)) => assert_eq!(args, ["config", "show"]),
            other => panic!("commande inattendue : {other:?}"),
        }
    }

    #[test]
    fn analyse_setup_et_sa_configuration() {
        let cli = Cli::parse_from(["checkmate", "setup", "--config", "/tmp/config.toml"]);
        match cli.command {
            Some(Command::Setup(args)) => {
                assert_eq!(args.config, Some(PathBuf::from("/tmp/config.toml")));
            }
            other => panic!("commande inattendue : {other:?}"),
        }
    }

    #[test]
    fn refuse_une_option_inconnue() {
        assert!(Cli::try_parse_from(["checkmate", "run", "--inconnue"]).is_err());
    }

    #[test]
    fn l_aide_est_en_francais() {
        let help = localize(Cli::command()).render_help().to_string();
        assert!(help.contains("Utilisation"));
        assert!(help.contains("Commandes"));
        assert!(help.contains("Affiche l'aide"));
    }
}
