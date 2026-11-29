//! Ligne de commande `checkmate` analysee par clap.
//!
//! Les commandes de service de la tranche T3 gardent leur implementation
//! existante et passent par `commands::run`. `run`, `status` et `self-test`
//! sont decrits ici ; `capture` et `setup` deleguent encore a l'outil Python
//! embarque jusqu'a la tranche T6.

use std::path::{Path, PathBuf};

use checkmate_core::config::Config;
use checkmate_platform::state_io::StateStore;
use clap::{Parser, Subcommand};

use crate::commands;

/// Programme principal.
#[derive(Debug, Parser)]
#[command(
    name = "checkmate",
    version = env!("CARGO_PKG_VERSION"),
    about = "Surveillance et signature des emargements CESAR",
    after_help = "Commandes de service : config, state, update, release-channel, notes, analytics, broadcast, selectors, support-bundle, credentials.",
    allow_external_subcommands = true
)]
pub struct Cli {
    #[command(subcommand)]
    pub command: Option<Command>,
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
    /// Sauvegarde les fichiers 0.7.x ou restaure la derniere sauvegarde
    Migrate(MigrateArgs),
    /// Capture un parcours CESAR avec l'outil Python embarque
    Capture {
        /// Arguments transmis a la capture Python
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Ouvre l'assistant de configuration Python
    Setup {
        /// Arguments transmis a l'assistant Python
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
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
pub fn run(arguments: Vec<String>) -> i32 {
    let cli = Cli::parse_from(arguments);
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
        Some(Command::Migrate(args)) => migrate(&args),
        Some(Command::Capture { args }) => delegate("capture", &args),
        Some(Command::Setup { args }) => delegate("setup", &args),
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
    let result = checkmate_platform::migration::migrate(&path, &state);
    println!("{}", checkmate_platform::migration::describe(&result));
    match result {
        Ok(_) => 0,
        Err(_) => 1,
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

fn local_date() -> time::Date {
    time::OffsetDateTime::now_local()
        .unwrap_or_else(|_| time::OffsetDateTime::now_utc())
        .date()
}
