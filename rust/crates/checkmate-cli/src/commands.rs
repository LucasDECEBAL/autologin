//! Commandes de service de la tranche T3.
//!
//! La boucle de surveillance et la signature sont desormais natives Rust. Ces
//! commandes exposent les services dont Rust est desormais proprietaire :
//! config, etat, logs, trousseau, mises a jour, notes, analytics, diffusion,
//! selecteurs et support.

use std::path::PathBuf;

use serde_json::Value;

use checkmate_core::config::{self, Config};
use checkmate_core::policy::{self, UpdatePolicy};
use checkmate_core::updates;
use checkmate_platform::http::Http;
use checkmate_platform::logging::{Level, Logger};
use checkmate_platform::state_io::StateStore;
use checkmate_platform::watcher_engine;
use checkmate_platform::{
    analytics_io, broadcast_io, config_io, credentials, grades_io, paths, release_notes_io,
    releases_io, selectors_io, support_io, update_io,
};

/// Code de sortie quand une mise a jour obligatoire bloque `run --once`.
pub const BLOCKED_EXIT_CODE: i32 = 3;

fn argument(args: &[String], name: &str) -> Option<String> {
    let index = args.iter().position(|item| item == name)?;
    args.get(index + 1).cloned()
}

fn flag(args: &[String], name: &str) -> bool {
    args.iter().any(|item| item == name)
}

fn config_path(args: &[String]) -> PathBuf {
    argument(args, "--path")
        .or_else(|| argument(args, "--config"))
        .map_or_else(paths::default_config_path, PathBuf::from)
}

fn state_path(args: &[String]) -> PathBuf {
    argument(args, "--state").map_or_else(paths::default_state_file, PathBuf::from)
}

fn load_config(args: &[String], require_password: bool) -> Result<Config, String> {
    config_io::load_with(&config_path(args), require_password).map_err(|error| error.0)
}

fn print_config(config: &Config) {
    print!("{}", config::config_to_toml_string(config, None, None));
}

fn print_policy(channel: &str, policy: &UpdatePolicy) {
    match policy.latest.as_ref() {
        Some(latest) if policy.available() => {
            println!("mise a jour disponible : {} (canal {channel})", latest.tag);
            println!("url : {}", latest.url);
            if let Some(teaser) = &latest.teaser {
                println!("resume : {teaser}");
            }
        }
        _ => println!("CheckMate est à jour (canal {channel})"),
    }
    if let Some(required) = &policy.required {
        println!(
            "mise a jour obligatoire : {} ({})",
            required.tag,
            required.required_reason.as_deref().unwrap_or("securite")
        );
    }
    if let Some(migration) = &policy.migration {
        println!(
            "migration à installer avant la cible : {} ({})",
            migration.tag,
            migration.migration_reason.as_deref().unwrap_or("format")
        );
    }
}

fn policy_for(config: &Config, client: &Http) -> Result<UpdatePolicy, String> {
    let releases = releases_io::releases(client, &paths::default_releases_cache_file())
        .map_err(|error| error.0)?;
    Ok(policy::update_policy(
        checkmate_core::VERSION,
        &config.updates.channel,
        &releases,
    ))
}

/// Point d'entree des commandes. Rend le code de sortie du processus.
pub fn run(args: &[String]) -> i32 {
    match args.first().map(String::as_str) {
        Some("config") => config_command(&args[1..]),
        Some("state") => state_command(&args[1..]),
        Some("update") => update_command(&args[1..]),
        Some("run") => run_command(&args[1..]),
        Some("release-channel") => release_channel_command(&args[1..]),
        Some("notes") => notes_command(&args[1..]),
        Some("grades") => grades_command(&args[1..]),
        Some("analytics") => analytics_command(&args[1..]),
        Some("broadcast") => broadcast_command(&args[1..]),
        Some("selectors") => selectors_command(&args[1..]),
        Some("support-bundle") => support_command(&args[1..]),
        Some("credentials") => credentials_command(&args[1..]),
        Some("help" | "--help" | "-h") | None => {
            usage();
            0
        }
        Some(other) => {
            eprintln!("commande inconnue : {other}");
            usage();
            2
        }
    }
}

fn usage() {
    println!("checkmate <commande>");
    println!("  config show|channel|path");
    println!("  state show|mark|meta|window");
    println!("  update check|now");
    println!("  run [--once] [--dry-run] [--auto]");
    println!("  release-channel <tag>");
    println!("  notes [--celebrate|--dismiss <version>]");
    println!("  grades check|list|history");
    println!("  analytics <evenement>");
    println!("  broadcast [--notify]");
    println!("  selectors [fetch]");
    println!("  support-bundle [--output <fichier>]");
    println!("  credentials status|set|delete");
}

fn config_command(args: &[String]) -> i32 {
    match args.first().map(String::as_str) {
        Some("show") => match load_config(&args[1..], false) {
            Ok(config) => {
                print_config(&config);
                0
            }
            Err(error) => fail(&error),
        },
        Some("path") => {
            println!("{}", config_path(&args[1..]).display());
            0
        }
        Some("channel") => {
            let Some(channel) = args.get(1) else {
                eprintln!("usage : checkmate config channel <stable|beta>");
                return 2;
            };
            match config_io::save_channel(&config_path(&args[2..]), channel) {
                Ok(config) => {
                    println!("canal : {}", config.updates.channel);
                    0
                }
                Err(error) => fail(&error.0),
            }
        }
        _ => {
            eprintln!("usage : checkmate config show|channel|path");
            2
        }
    }
}

fn state_command(args: &[String]) -> i32 {
    let mut store = StateStore::open(state_path(&args[1..]), 3600);
    match args.first().map(String::as_str) {
        Some("show") => {
            let mut value: Value =
                serde_json::from_str(&store.state().to_json()).unwrap_or(Value::Null);
            redact_grades(&mut value);
            println!(
                "{}",
                serde_json::to_string_pretty(&value).unwrap_or_default()
            );
            0
        }
        Some("mark") => {
            let Some(key) = args.get(1) else {
                return 2;
            };
            match store.mark(key) {
                Ok(()) => 0,
                Err(error) => fail(&error.to_string()),
            }
        }
        Some("meta") => match args.get(1).map(String::as_str) {
            Some("get") => {
                let Some(key) = args.get(2) else {
                    return 2;
                };
                if let Some(value) = store.meta(key) {
                    println!("{value}");
                }
                0
            }
            Some("set") => {
                let (Some(key), Some(value)) = (args.get(2), args.get(3)) else {
                    return 2;
                };
                match store.set_meta(key, value) {
                    Ok(()) => 0,
                    Err(error) => fail(&error.to_string()),
                }
            }
            _ => 2,
        },
        Some("window") => match args.get(1).map(String::as_str) {
            Some("mark") => {
                let (Some(key), Some(reason)) = (args.get(2), args.get(3)) else {
                    return 2;
                };
                match store.mark_window(key, reason) {
                    Ok(()) => 0,
                    Err(error) => fail(&error),
                }
            }
            Some("reason") => {
                let Some(key) = args.get(2) else {
                    return 2;
                };
                if let Some(reason) = store.window_reason(key) {
                    println!("{reason}");
                }
                0
            }
            _ => 2,
        },
        _ => {
            eprintln!("usage : checkmate state show|mark|meta|window");
            2
        }
    }
}

fn redact_grades(value: &mut Value) {
    if let Some(object) = value.as_object_mut()
        && object.contains_key("grades")
    {
        object.insert(
            "grades".to_owned(),
            serde_json::json!({"redacted": "notes masquees"}),
        );
    }
}

fn update_command(args: &[String]) -> i32 {
    let Ok(config) = load_config(&args[1..], false) else {
        return 1;
    };
    let client = Http::default_client();
    match args.first().map(String::as_str) {
        Some("check") => match policy_for(&config, &client) {
            Ok(policy) => {
                print_policy(&config.updates.channel, &policy);
                0
            }
            Err(error) => {
                println!("verification impossible : {error}");
                0
            }
        },
        Some("now") => {
            let Ok(policy) = policy_for(&config, &client) else {
                return fail("vérification de mise à jour impossible");
            };
            let Some(target) = policy.install_target() else {
                println!("CheckMate est déjà à jour");
                return 0;
            };
            if let Some(teaser) = &target.teaser {
                println!("{teaser}");
            }
            if !flag(args, "--yes") {
                println!(
                    "installation de {} annulée : relancer avec --yes",
                    target.version_text()
                );
                return 1;
            }
            match update_io::update_now(&config, &client, &paths::default_releases_cache_file()) {
                Ok(version) => {
                    println!("installation de {version} lancée");
                    0
                }
                Err(error) => fail(&error.0),
            }
        }
        _ => {
            eprintln!("usage : checkmate update check|now [--yes]");
            2
        }
    }
}

fn run_command(args: &[String]) -> i32 {
    let logger = Logger::setup(flag(args, "--verbose"));
    let options = watcher_engine::Options {
        config_path: config_path(args),
        once: flag(args, "--once"),
        dry_run: flag(args, "--dry-run"),
        auto_override: flag(args, "--auto").then_some(true),
    };
    watcher_engine::run(&options, &logger)
}

fn release_channel_command(args: &[String]) -> i32 {
    let Some(tag) = args.first() else {
        eprintln!("usage : checkmate release-channel watcher-vX.Y.Z");
        return 2;
    };
    match updates::channel_for_tag(tag) {
        Ok(channel) => {
            println!("channel={}", channel.name);
            println!("branch={}", channel.expected_branch);
            println!("version={}", channel.version);
            println!(
                "prerelease={}",
                if channel.prerelease { "true" } else { "false" }
            );
            println!("family={}", channel.family);
            0
        }
        Err(error) => {
            eprintln!("erreur : {error}");
            1
        }
    }
}

fn notes_command(args: &[String]) -> i32 {
    let mut store = StateStore::open(state_path(args), 3600);
    if let Some(version) = argument(args, "--dismiss") {
        release_notes_io::dismiss(store.state_mut(), &version);
        return match store.save() {
            Ok(()) => 0,
            Err(error) => fail(&error.to_string()),
        };
    }
    let note = release_notes_io::prepare_celebration(store.state_mut(), checkmate_core::VERSION);
    match store.save() {
        Ok(()) => {
            match note {
                Some(value) => println!(
                    "{}",
                    serde_json::to_string_pretty(&value).unwrap_or_default()
                ),
                None => println!("aucune nouveaute a afficher"),
            }
            0
        }
        Err(error) => fail(&error.to_string()),
    }
}

fn grades_arguments(args: &[String]) -> (&str, &[String]) {
    (
        args.first().map_or("check", String::as_str),
        args.get(1..).unwrap_or(&[]),
    )
}

fn grades_command(args: &[String]) -> i32 {
    let (action, rest) = grades_arguments(args);
    let require_password = action != "history";
    let config = match load_config(rest, require_password) {
        Ok(config) => config,
        Err(error) => return fail(&error),
    };
    let mut session = None;
    match action {
        "list" => match grades_io::fetch_page(&config, &mut session) {
            Ok(page) => match checkmate_core::grades::parse_grades(&page) {
                Ok(parsed) => {
                    if parsed.items.is_empty() {
                        match parsed.empty_message {
                            Some(message) => println!("aucune note publiee : {message}"),
                            None => println!("aucune note publiee"),
                        }
                    } else {
                        println!("{} note(s) :", parsed.items.len());
                        for item in parsed.items {
                            println!("{}", item.display());
                        }
                    }
                    0
                }
                Err(error) => fail(&error),
            },
            Err(error) => fail(&error),
        },
        "check" => {
            let state_file = argument(rest, "--state")
                .map_or_else(|| config.watcher.state_file.clone(), PathBuf::from);
            let mut store = StateStore::open(state_file, config.watcher.dedupe_ttl);
            let logger = Logger::console_only(Level::Info);
            match grades_io::check(&config, &mut store, &mut session, &logger) {
                Ok(count) => {
                    println!("{count} nouvelle(s) note(s)");
                    0
                }
                Err(error) => fail(&error),
            }
        }
        "history" => {
            let state_file = argument(rest, "--state")
                .map_or_else(|| config.watcher.state_file.clone(), PathBuf::from);
            let store = StateStore::open(state_file, config.watcher.dedupe_ttl);
            print_grade_history(store.extra("grades"));
            0
        }
        _ => {
            eprintln!("usage : checkmate grades check|list|history");
            2
        }
    }
}

fn print_grade_history(grades: Option<&Value>) {
    let entries = grades
        .and_then(|value| value.get("history"))
        .and_then(Value::as_array)
        .filter(|entries| !entries.is_empty());
    let Some(entries) = entries else {
        println!("aucun historique de notes");
        return;
    };
    for entry in entries.iter().rev() {
        let at = entry.get("at").and_then(Value::as_str).unwrap_or("");
        let label = entry.get("label").and_then(Value::as_str).unwrap_or("");
        let category = entry.get("category").and_then(Value::as_str).unwrap_or("");
        let value = entry.get("value").and_then(Value::as_str).unwrap_or("");
        let subject = match (category.is_empty(), label.is_empty()) {
            (false, false) => format!("{category} - {label}"),
            (false, true) => category.to_owned(),
            (true, false) => label.to_owned(),
            (true, true) => String::new(),
        };
        println!(
            "{} - {} : {}",
            checkmate_core::timefmt::date_time(at),
            subject,
            value
        );
    }
}

fn analytics_command(args: &[String]) -> i32 {
    let Some(event) = args.first() else {
        eprintln!("usage : checkmate analytics <install|signature>");
        return 2;
    };
    let Ok(config) = load_config(&args[1..], false) else {
        return 1;
    };
    let mut store = StateStore::open(state_path(args), 3600);
    if event == "install" {
        analytics_io::record_startup(&config, &mut store);
    } else {
        analytics_io::record_signature(&config, &mut store);
    }
    0
}

fn broadcast_command(args: &[String]) -> i32 {
    let Ok(config) = load_config(&args[1..], false) else {
        return 1;
    };
    let mut store = StateStore::open(state_path(args), 3600);
    let client = Http::default_client();
    let notify = flag(args, "--notify");
    let messages = broadcast_io::check_broadcast(&client, &config, &mut store, notify);
    for message in &messages {
        println!("[{}] {} : {}", message.id, message.title, message.text);
    }
    if notify && !messages.is_empty() {
        println!("{} message(s) a notifier", messages.len());
    }
    0
}

fn selectors_command(args: &[String]) -> i32 {
    let client = Http::new(std::time::Duration::from_secs(2));
    let selectors = selectors_io::load_remote_selectors(
        &client,
        checkmate_core::VERSION,
        &selectors_io::default_cache_path(),
        checkmate_core::remote_selectors::REMOTE_SELECTORS_URL,
        std::time::Duration::from_secs(2),
    );
    if flag(args, "--json") {
        println!(
            "{}",
            serde_json::to_string_pretty(&selectors).unwrap_or_default()
        );
    } else {
        println!("{} selecteur(s) distant(s)", selectors.len());
        for name in selectors.keys() {
            println!("{name}");
        }
    }
    0
}

fn support_command(args: &[String]) -> i32 {
    let Ok(config) = load_config(&args[1..], false) else {
        return 1;
    };
    let output = argument(args, "--output").map(PathBuf::from);
    match support_io::build_support_bundle(
        &config,
        &config_path(&args[1..]),
        output.as_deref(),
        None,
    ) {
        Ok(path) => {
            println!("{}", path.display());
            0
        }
        Err(error) => fail(&error),
    }
}

fn credentials_command(args: &[String]) -> i32 {
    let service =
        argument(args, "--service").unwrap_or_else(|| credentials::DEFAULT_SERVICE.to_owned());
    let username = argument(args, "--username").unwrap_or_default();
    match args.first().map(String::as_str) {
        Some("status") => {
            println!("trousseau: {}", credentials::keyring_available());
            0
        }
        Some("set") => {
            let password = std::env::var("CHECKMATE_PASSWORD").unwrap_or_default();
            if username.is_empty() || password.is_empty() {
                eprintln!("CHECKMATE_PASSWORD et --username sont obligatoires");
                return 2;
            }
            if credentials::set_password(&service, &username, &password) {
                0
            } else {
                fail("écriture du mot de passe impossible")
            }
        }
        Some("delete") => {
            if credentials::delete_password(&service, &username) {
                0
            } else {
                fail("suppression du mot de passe impossible")
            }
        }
        _ => {
            eprintln!("usage : checkmate credentials status|set|delete");
            2
        }
    }
}

fn fail(message: &str) -> i32 {
    eprintln!("erreur : {message}");
    1
}

#[cfg(test)]
mod tests {
    use super::{config_path, grades_arguments, redact_grades};

    #[test]
    fn le_chemin_de_config_accepte_path_et_config() {
        assert_eq!(
            config_path(&["--path".to_owned(), "a.toml".to_owned()]),
            std::path::PathBuf::from("a.toml")
        );
        assert_eq!(
            config_path(&["--config".to_owned(), "b.toml".to_owned()]),
            std::path::PathBuf::from("b.toml")
        );
    }

    #[test]
    fn grades_sans_argument_ne_panique_pas() {
        let (action, rest) = grades_arguments(&[]);
        assert_eq!(action, "check");
        assert_eq!(rest.len(), 0);
    }

    #[test]
    fn state_show_masque_les_notes() {
        let mut value = serde_json::json!({
            "meta": {"last_grade_at": "2026-12-03T19:00:00"},
            "grades": {
                "seen": {"cle": 1.0},
                "history": [{"label": "Maths", "value": "12/20"}]
            }
        });
        redact_grades(&mut value);
        assert_eq!(value["grades"]["redacted"], "notes masquees");
        assert!(value["grades"].get("history").is_none());
        assert!(value["grades"].get("seen").is_none());
        assert_eq!(value["meta"]["last_grade_at"], "2026-12-03T19:00:00");
    }
}
