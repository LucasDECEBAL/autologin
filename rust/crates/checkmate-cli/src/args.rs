//! Ligne de commande `checkmate` analysee par clap.
//!
//! Les commandes de service de la tranche T3 gardent leur implementation
//! existante et passent par `commands::run`. `run`, `status`, `self-test` et
//! `setup` sont decrits ici.
//! embarque, reserve aux mainteneurs.

use std::fs;
use std::path::{Path, PathBuf};

use checkmate_core::absence::{self, Detection, Lesson};
use checkmate_core::config::Config;
use checkmate_platform::history_io::HistoryStore;
use checkmate_platform::state_io::StateStore;
use checkmate_platform::veille;
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use serde_json::json;

use crate::commands;

/// Programme principal.
#[derive(Debug, Parser)]
#[command(
    name = "checkmate",
    version = env!("CARGO_PKG_VERSION"),
    about = "Surveillance et signature des émargements CESAR",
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
    /// Ouvre l'assistant de configuration natif
    Setup(SetupArgs),
    /// Veille du soir : controle et historique des absences
    Veille(VeilleArgs),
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

/// `checkmate veille`.
#[derive(Debug, clap::Args)]
pub struct VeilleArgs {
    #[command(subcommand)]
    pub command: VeilleCommand,
}

/// Sous-commandes de la veille du soir.
#[derive(Debug, clap::Subcommand)]
pub enum VeilleCommand {
    /// Lance le controle du soir
    Check(VeilleCheckArgs),
    /// Affiche l'etat de la veille sans contacter CESAR
    Status(VeilleStatusArgs),
    /// Marque une absence comme prevue
    Expect(VeilleExpectArgs),
    /// Retire une absence prevue
    Unexpect(VeilleUnexpectArgs),
    /// Efface l'historique local
    Reset(VeilleResetArgs),
    /// Active la veille
    On(VeilleToggleArgs),
    /// Desactive la veille
    Off(VeilleToggleArgs),
    /// Capture la page d'absences CESAR pour le spike
    Capture(VeilleCaptureArgs),
    /// Lit un HTML de page d'absences deja capture
    Inspect(VeilleInspectArgs),
}

/// `checkmate veille check`.
#[derive(Debug, clap::Args)]
pub struct VeilleCheckArgs {
    /// Fichier de configuration TOML
    #[arg(long, value_name = "FICHIER")]
    pub config: Option<PathBuf>,
    /// Fichier d'historique JSON
    #[arg(long, value_name = "FICHIER")]
    pub history: Option<PathBuf>,
    /// Date a controler (AAAA-MM-JJ, defaut : aujourd'hui)
    #[arg(long, value_name = "DATE")]
    pub date: Option<String>,
    /// N'envoie aucune notification
    #[arg(long)]
    pub dry_run: bool,
    /// N'envoie aucune notification, meme si la config l'autorise
    #[arg(long)]
    pub no_notify: bool,
    /// Sortie JSON
    #[arg(long)]
    pub json: bool,
}

/// `checkmate veille status`.
#[derive(Debug, clap::Args)]
pub struct VeilleStatusArgs {
    /// Fichier de configuration TOML
    #[arg(long, value_name = "FICHIER")]
    pub config: Option<PathBuf>,
    /// Fichier d'historique JSON
    #[arg(long, value_name = "FICHIER")]
    pub history: Option<PathBuf>,
    /// Date a afficher (AAAA-MM-JJ, defaut : aujourd'hui)
    #[arg(long, value_name = "DATE")]
    pub date: Option<String>,
    /// Sortie JSON
    #[arg(long)]
    pub json: bool,
}

/// `checkmate veille expect`.
#[derive(Debug, clap::Args)]
pub struct VeilleExpectArgs {
    /// Fichier de configuration TOML
    #[arg(long, value_name = "FICHIER")]
    pub config: Option<PathBuf>,
    /// Fichier d'historique JSON
    #[arg(long, value_name = "FICHIER")]
    pub history: Option<PathBuf>,
    /// Date de l'absence (AAAA-MM-JJ)
    #[arg(long, value_name = "DATE")]
    pub date: String,
    /// Libelle du cours
    #[arg(long, value_name = "COURS")]
    pub course: String,
    /// Heure de debut (HH:MM)
    #[arg(long, value_name = "HEURE")]
    pub start: String,
    /// Note libre
    #[arg(long, value_name = "NOTE")]
    pub note: Option<String>,
}

/// `checkmate veille unexpect`.
#[derive(Debug, clap::Args)]
pub struct VeilleUnexpectArgs {
    /// Fichier de configuration TOML
    #[arg(long, value_name = "FICHIER")]
    pub config: Option<PathBuf>,
    /// Fichier d'historique JSON
    #[arg(long, value_name = "FICHIER")]
    pub history: Option<PathBuf>,
    /// Date de l'absence (AAAA-MM-JJ)
    #[arg(long, value_name = "DATE")]
    pub date: String,
    /// Libelle du cours
    #[arg(long, value_name = "COURS")]
    pub course: String,
    /// Heure de debut (HH:MM)
    #[arg(long, value_name = "HEURE")]
    pub start: String,
}

/// `checkmate veille reset`.
#[derive(Debug, clap::Args)]
pub struct VeilleResetArgs {
    /// Fichier de configuration TOML
    #[arg(long, value_name = "FICHIER")]
    pub config: Option<PathBuf>,
    /// Fichier d'historique JSON
    #[arg(long, value_name = "FICHIER")]
    pub history: Option<PathBuf>,
    /// Confirme la suppression
    #[arg(long)]
    pub yes: bool,
}

/// `checkmate veille on|off`.
#[derive(Debug, clap::Args)]
pub struct VeilleToggleArgs {
    /// Fichier de configuration TOML
    #[arg(long, value_name = "FICHIER")]
    pub config: Option<PathBuf>,
}

/// `checkmate veille capture`.
#[derive(Debug, clap::Args)]
pub struct VeilleCaptureArgs {
    /// Fichier de configuration TOML
    #[arg(long, value_name = "FICHIER")]
    pub config: Option<PathBuf>,
    /// Dossier de sortie de la capture
    #[arg(long, value_name = "DOSSIER", default_value = "captures/absences")]
    pub output: PathBuf,
}

/// `checkmate veille inspect`.
#[derive(Debug, clap::Args)]
pub struct VeilleInspectArgs {
    /// Fichier de configuration TOML
    #[arg(long, value_name = "FICHIER")]
    pub config: Option<PathBuf>,
    /// HTML de la page d'absences capturee
    #[arg(long, value_name = "FICHIER")]
    pub html: PathBuf,
    /// Date des cours (AAAA-MM-JJ, defaut : aujourd'hui)
    #[arg(long, value_name = "DATE")]
    pub date: Option<String>,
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
        Some(Command::Setup(args)) => setup(&args),
        Some(Command::Veille(args)) => veille_command(&args),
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
                "créneau marqué signé à la main : {}",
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
        eprintln!("checkmate-ui introuvable à cote de l'executable.");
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

fn veille_command(args: &VeilleArgs) -> i32 {
    match &args.command {
        VeilleCommand::Check(args) => veille_check(args),
        VeilleCommand::Status(args) => veille_status(args),
        VeilleCommand::Expect(args) => veille_expect(args),
        VeilleCommand::Unexpect(args) => veille_unexpect(args),
        VeilleCommand::Reset(args) => veille_reset(args),
        VeilleCommand::On(args) => veille_toggle(args, true),
        VeilleCommand::Off(args) => veille_toggle(args, false),
        VeilleCommand::Capture(args) => veille_capture(args),
        VeilleCommand::Inspect(args) => veille_inspect(args),
    }
}

fn veille_date(value: Option<&str>) -> Result<time::Date, String> {
    match value {
        None => Ok(veille::today()),
        Some(text) => absence::parse_date(text)
            .ok_or_else(|| format!("date invalide : {text} (attendu AAAA-MM-JJ)")),
    }
}

fn veille_history_path(history: Option<PathBuf>, config: &Config) -> PathBuf {
    history.unwrap_or_else(|| config.watcher.history_file.clone())
}

fn veille_start(value: &str) -> Result<String, String> {
    checkmate_core::schedule::parse_time(value)
        .map(checkmate_core::schedule::time_text)
        .map_err(|error| error.0)
}

fn veille_check(args: &VeilleCheckArgs) -> i32 {
    let path = config_path(args.config.clone());
    let mut config = match checkmate_platform::config_io::load_with(&path, true) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("configuration : {}", error.0);
            return 1;
        }
    };
    if let Some(history) = &args.history {
        config.watcher.history_file.clone_from(history);
    }
    if args.no_notify {
        config.veille.notify = false;
    }
    let date = match veille_date(args.date.as_deref()) {
        Ok(date) => date,
        Err(error) => {
            eprintln!("{error}");
            return 2;
        }
    };
    match veille::check_blocking(&config, &path, date, args.dry_run) {
        Ok(outcome) => {
            if args.json {
                print_json(&detection_json(&outcome.detection, &outcome.lessons));
            } else {
                print_detection(&outcome.detection);
            }
            0
        }
        Err(error) => {
            eprintln!("veille : {error}");
            1
        }
    }
}

fn veille_status(args: &VeilleStatusArgs) -> i32 {
    let path = config_path(args.config.clone());
    let config = match load(&path) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("configuration : {error}");
            return 1;
        }
    };
    let history_path = veille_history_path(args.history.clone(), &config);
    let store = HistoryStore::open(history_path);
    let date = match veille_date(args.date.as_deref()) {
        Ok(date) => date,
        Err(error) => {
            eprintln!("{error}");
            return 2;
        }
    };
    let detection = absence::detect(store.history(), date, config.veille.detection());
    let lessons = store
        .history()
        .day(date)
        .map_or_else(Vec::new, |day| day.lessons.clone());
    if args.json {
        print_json(&detection_json(&detection, &lessons));
    } else {
        print_detection(&detection);
    }
    0
}

fn veille_expect(args: &VeilleExpectArgs) -> i32 {
    let path = config_path(args.config.clone());
    let config = match load(&path) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("configuration : {error}");
            return 1;
        }
    };
    let date = match veille_date(Some(&args.date)) {
        Ok(date) => date,
        Err(error) => {
            eprintln!("{error}");
            return 2;
        }
    };
    let start = match veille_start(&args.start) {
        Ok(start) => start,
        Err(error) => {
            eprintln!("{error}");
            return 2;
        }
    };
    let history_path = veille_history_path(args.history.clone(), &config);
    let mut store = HistoryStore::open(history_path);
    match store.expect(
        date,
        &args.course,
        &start,
        args.note.as_deref(),
        Some(&veille::now_iso()),
    ) {
        Ok(true) => {
            println!(
                "absence prevue ajoutee : {} {} le {}",
                args.course,
                start,
                absence::date_key(date)
            );
            0
        }
        Ok(false) => {
            println!(
                "absence deja prevue : {} {} le {}",
                args.course,
                start,
                absence::date_key(date)
            );
            0
        }
        Err(error) => {
            eprintln!("historique non enregistre : {error}");
            1
        }
    }
}

fn veille_unexpect(args: &VeilleUnexpectArgs) -> i32 {
    let path = config_path(args.config.clone());
    let config = match load(&path) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("configuration : {error}");
            return 1;
        }
    };
    let date = match veille_date(Some(&args.date)) {
        Ok(date) => date,
        Err(error) => {
            eprintln!("{error}");
            return 2;
        }
    };
    let start = match veille_start(&args.start) {
        Ok(start) => start,
        Err(error) => {
            eprintln!("{error}");
            return 2;
        }
    };
    let history_path = veille_history_path(args.history.clone(), &config);
    let mut store = HistoryStore::open(history_path);
    match store.remove_expected(date, &args.course, &start) {
        Ok(true) => {
            println!(
                "absence prevue retiree : {} {} le {}",
                args.course,
                start,
                absence::date_key(date)
            );
            0
        }
        Ok(false) => {
            println!(
                "aucune absence prevue pour {} {} le {}",
                args.course,
                start,
                absence::date_key(date)
            );
            0
        }
        Err(error) => {
            eprintln!("historique non enregistre : {error}");
            1
        }
    }
}

fn veille_reset(args: &VeilleResetArgs) -> i32 {
    if !args.yes {
        println!("effacement de l'historique annule : relancer avec --yes");
        return 1;
    }
    let path = config_path(args.config.clone());
    let config = match load(&path) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("configuration : {error}");
            return 1;
        }
    };
    let history_path = veille_history_path(args.history.clone(), &config);
    let mut store = HistoryStore::open(history_path);
    match store.reset() {
        Ok(()) => {
            println!("historique de la veille efface");
            0
        }
        Err(error) => {
            eprintln!("historique non enregistre : {error}");
            1
        }
    }
}

fn veille_toggle(args: &VeilleToggleArgs, enabled: bool) -> i32 {
    let path = config_path(args.config.clone());
    match checkmate_platform::config_io::save_veille_enabled(&path, enabled) {
        Ok(config) => {
            println!(
                "veille {} (controle a {})",
                if config.veille.enabled {
                    "activee"
                } else {
                    "desactivee"
                },
                config.veille.time
            );
            0
        }
        Err(error) => {
            eprintln!("configuration : {}", error.0);
            1
        }
    }
}

fn veille_capture(args: &VeilleCaptureArgs) -> i32 {
    let path = config_path(args.config.clone());
    let config = match load(&path) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("configuration : {error}");
            return 1;
        }
    };
    match veille::capture_page(&config, &args.output) {
        Ok(outcome) => {
            println!("capture : {}", outcome.html.display());
            println!("metadonnees : {}", outcome.metadata.display());
            println!("url : {}", outcome.url);
            println!(
                "Ne commite jamais cette capture : elle peut contenir des donnees personnelles."
            );
            println!(
                "Verifie la lecture avec : checkmate veille inspect --html {}",
                outcome.html.display()
            );
            0
        }
        Err(error) => {
            eprintln!("capture impossible : {error}");
            1
        }
    }
}

fn veille_inspect(args: &VeilleInspectArgs) -> i32 {
    let path = config_path(args.config.clone());
    let config = match load(&path) {
        Ok(config) => config,
        Err(error) => {
            eprintln!("configuration : {error}");
            return 1;
        }
    };
    let day = match veille_date(args.date.as_deref()) {
        Ok(day) => day,
        Err(error) => {
            eprintln!("{error}");
            return 2;
        }
    };
    let html = match fs::read_to_string(&args.html) {
        Ok(html) => html,
        Err(error) => {
            eprintln!("lecture impossible ({}): {error}", args.html.display());
            return 1;
        }
    };
    match absence::parse_absences(&html, day, &config.veille.absences_marker) {
        Ok(lessons) => {
            println!(
                "{} cours lus le {} (marqueur {} ou tableau Mes Absences)",
                lessons.len(),
                absence::date_key(day),
                config.veille.absences_marker
            );
            for lesson in lessons {
                println!(
                    "  {} - {}  {}  {}  [{}]",
                    lesson.start,
                    lesson.end,
                    lesson.course,
                    lesson.room.as_deref().unwrap_or(""),
                    lesson.status.as_str()
                );
            }
            0
        }
        Err(error) => {
            eprintln!("lecture impossible : {error}");
            eprintln!(
                "La page ne correspond ni au marqueur [veille] absences_marker = {} ni au tableau Mes Absences.",
                config.veille.absences_marker
            );
            eprintln!("Garde le HTML hors du depot et transmets-le pour adapter le lecteur.");
            1
        }
    }
}

fn print_detection(detection: &Detection) {
    println!("veille : {}", absence::date_key(detection.date));
    println!(
        "cours lus : {}, absences : {}, prevues : {}, annulees : {}, non ouvertes : {}",
        detection.lessons,
        detection.daily.absences,
        detection.expected,
        detection.cancelled,
        detection.not_open
    );
    println!(
        "reference : {} jour(s), volume : {} absence(s), mediane {}, seuil +{}",
        detection.reference_days,
        detection.daily.absences,
        detection.daily.median,
        detection.daily.threshold
    );
    if detection.unusual() {
        println!("resultat : {}", detection.summary());
        for finding in &detection.findings {
            println!(
                "  - {} {} ({}, reference {}/{})",
                finding.course,
                finding.start,
                finding.reason.label(),
                finding.reference_present,
                finding.reference_seen
            );
        }
    } else {
        println!("resultat : journee normale, aucune notification");
    }
}

fn detection_json(detection: &Detection, lessons: &[Lesson]) -> serde_json::Value {
    json!({
        "date": absence::date_key(detection.date),
        "lessons": lessons.iter().map(|lesson| json!({
            "start": lesson.start,
            "end": lesson.end,
            "course": lesson.course,
            "room": lesson.room,
            "status": lesson.status,
        })).collect::<Vec<_>>(),
        "lessons_count": detection.lessons,
        "expected": detection.expected,
        "cancelled": detection.cancelled,
        "not_open": detection.not_open,
        "reference_days": detection.reference_days,
        "daily": {
            "absences": detection.daily.absences,
            "median": detection.daily.median,
            "threshold": detection.daily.threshold,
            "reference_days": detection.daily.reference_days,
            "unusual": detection.daily.unusual,
        },
        "findings": detection.findings.iter().map(|finding| json!({
            "course": finding.course,
            "start": finding.start,
            "end": finding.end,
            "reason": match finding.reason {
                absence::FindingReason::UsualPresence => "usual_presence",
                absence::FindingReason::DailyVolume => "daily_volume",
            },
            "reference_seen": finding.reference_seen,
            "reference_present": finding.reference_present,
        })).collect::<Vec<_>>(),
        "unusual": detection.unusual(),
        "summary": detection.summary(),
    })
}

fn print_json(value: &serde_json::Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(value).unwrap_or_default()
    );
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
    fn analyse_la_veille() {
        let cli = Cli::parse_from([
            "checkmate",
            "veille",
            "check",
            "--date",
            "2026-12-09",
            "--dry-run",
        ]);
        match cli.command {
            Some(Command::Veille(args)) => match args.command {
                VeilleCommand::Check(check) => {
                    assert_eq!(check.date.as_deref(), Some("2026-12-09"));
                    assert!(check.dry_run);
                }
                other => panic!("commande de veille inattendue : {other:?}"),
            },
            other => panic!("commande inattendue : {other:?}"),
        }
    }

    #[test]
    fn analyse_une_absence_prevue() {
        let cli = Cli::parse_from([
            "checkmate",
            "veille",
            "expect",
            "--date",
            "2026-12-10",
            "--course",
            "Histoire",
            "--start",
            "14:00",
        ]);
        match cli.command {
            Some(Command::Veille(args)) => match args.command {
                VeilleCommand::Expect(expect) => {
                    assert_eq!(expect.date, "2026-12-10");
                    assert_eq!(expect.course, "Histoire");
                    assert_eq!(expect.start, "14:00");
                }
                other => panic!("commande de veille inattendue : {other:?}"),
            },
            other => panic!("commande inattendue : {other:?}"),
        }
    }

    #[test]
    fn analyse_la_capture_de_la_veille() {
        let cli = Cli::parse_from([
            "checkmate",
            "veille",
            "capture",
            "--output",
            "captures/absences",
        ]);
        match cli.command {
            Some(Command::Veille(args)) => match args.command {
                VeilleCommand::Capture(capture) => {
                    assert_eq!(capture.output, PathBuf::from("captures/absences"));
                }
                other => panic!("commande de veille inattendue : {other:?}"),
            },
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
