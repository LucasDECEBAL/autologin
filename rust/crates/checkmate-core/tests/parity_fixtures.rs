//! Rejoue les fixtures de parite avec l'implementation Rust.
//!
//! Le meme fichier `fixtures/parity/*.json` est execute par
//! `watcher/tests/test_parity_fixtures.py`. Ici on verifie que le cote Rust
//! produit les memes valeurs, pas seulement qu'il sait lire la structure.

#![allow(clippy::map_unwrap_or, clippy::cast_possible_truncation)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use checkmate_core::broadcast;
use checkmate_core::config::{self, Config, DefaultPaths};
use checkmate_core::detection;
use checkmate_core::html;
use checkmate_core::login;
use checkmate_core::policy::update_policy;
use checkmate_core::release_notes;
use checkmate_core::remote_selectors;
use checkmate_core::schedule::{self, Schedule};
use checkmate_core::signal::{self, SignalPayload};
use checkmate_core::state::State;
use checkmate_core::updates::{self, Asset, Release, Version};
use serde_json::{Value, json};
use time::macros::format_description;
use time::{Date, PrimitiveDateTime};

const DOMAINS: [&str; 9] = [
    "config",
    "schedule",
    "login",
    "detection",
    "state",
    "selectors",
    "broadcast",
    "release_notes",
    "updates",
];

fn fixture_path(domain: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/parity")
        .join(format!("{domain}.json"))
}

fn load(domain: &str) -> Value {
    let content = std::fs::read_to_string(fixture_path(domain))
        .unwrap_or_else(|error| panic!("lecture de {domain} impossible : {error}"));
    serde_json::from_str(&content)
        .unwrap_or_else(|error| panic!("JSON de {domain} invalide : {error}"))
}

fn cases(domain: &str) -> Vec<Value> {
    load(domain)["cases"]
        .as_array()
        .unwrap_or_else(|| panic!("{domain} sans tableau cases"))
        .clone()
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|items| {
            items
                .iter()
                .map(|item| item.as_str().unwrap_or_default().to_owned())
                .collect()
        })
        .unwrap_or_default()
}

fn strings_at(value: &Value, key: &str) -> Vec<String> {
    strings(&value[key])
}

fn text(value: &Value, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_owned()
}

fn instant(value: &Value, key: &str) -> PrimitiveDateTime {
    let pattern = format_description!("[year]-[month]-[day]T[hour]:[minute]:[second]");
    PrimitiveDateTime::parse(&text(value, key), &pattern)
        .unwrap_or_else(|error| panic!("instant {key} invalide : {error}"))
}

fn format_instant(value: PrimitiveDateTime) -> String {
    let pattern = format_description!("[year]-[month]-[day]T[hour]:[minute]:[second]");
    value
        .format(&pattern)
        .unwrap_or_else(|error| panic!("format d'instant impossible : {error}"))
}

fn config_value(config: &Config, path: &str) -> Value {
    let parts: Vec<&str> = path.split('.').collect();
    match parts.as_slice() {
        ["cesar", "base_url"] => json!(config.cesar.base_url),
        ["cesar", "login_url"] => json!(config.cesar.login_url()),
        ["cesar", "username"] => json!(config.cesar.username),
        ["watcher", "poll_interval"] => json!(config.watcher.poll_interval),
        ["watcher", "transport"] => json!(config.watcher.transport),
        ["watcher", "auto_sign"] => json!(config.watcher.auto_sign),
        ["watcher", "headless"] => json!(config.watcher.headless),
        ["signature", "padding_ratio"] => json!(config.signature.padding_ratio),
        ["updates", "channel"] => json!(config.updates.channel),
        ["schedule", "enabled"] => json!(config.schedule.enabled),
        ["schedule", "days"] => json!(config.schedule.days),
        ["schedule", "windows"] => json!(
            config
                .schedule
                .windows
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
        ),
        ["selectors", name, index] => {
            let values = config.selectors.get(name).unwrap_or_default();
            let index = index.parse::<usize>().unwrap_or_default();
            json!(values.get(index))
        }
        _ => panic!("chemin de configuration inconnu : {path}"),
    }
}

fn run_config(case: &Value) -> Value {
    if case["file"].as_bool() == Some(false) {
        return json!({"error": "ConfigError", "message": "fichier de configuration introuvable"});
    }
    let toml = text(case, "toml");
    let environment: HashMap<String, String> = case["env"]
        .as_object()
        .map(|values| {
            values
                .iter()
                .map(|(key, value)| (key.clone(), value.as_str().unwrap_or_default().to_owned()))
                .collect()
        })
        .unwrap_or_default();
    let paths = DefaultPaths::placeholder();
    match config::load_config(
        &toml,
        &paths,
        checkmate_core::VERSION,
        &|name| environment.get(name).cloned(),
        &|_, _| None,
        true,
    ) {
        Ok(config) => {
            let mut values = serde_json::Map::new();
            for key in case["expect"]["values"]
                .as_object()
                .map(|items| items.keys().cloned().collect::<Vec<_>>())
                .unwrap_or_default()
            {
                values.insert(key.clone(), config_value(&config, &key));
            }
            json!({"values": Value::Object(values)})
        }
        Err(error) => json!({"error": "ConfigError", "message": error.0}),
    }
}

fn schedule_from(defaults: &Value, input: &Value) -> Schedule {
    let days = strings_at(defaults, "days");
    let windows = strings_at(defaults, "windows");
    Schedule {
        enabled: input["enabled"]
            .as_bool()
            .unwrap_or_else(|| defaults["enabled"].as_bool().unwrap_or(false)),
        days: schedule::parse_days(&days).expect("jours du planning"),
        windows: schedule::parse_windows(&windows).expect("plages du planning"),
    }
}

fn run_schedule(defaults: &Value, case: &Value) -> Value {
    let input = &case["input"];
    match text(case, "op").as_str() {
        "parse_window" => match schedule::parse_window(&text(input, "value")) {
            Ok(window) => json!({
                "start": window.start.format(&format_description!("[hour]:[minute]:[second]")).unwrap_or_default(),
                "end": window.end.format(&format_description!("[hour]:[minute]:[second]")).unwrap_or_default(),
                "text": window.to_string(),
            }),
            Err(error) => json!({"error": "ScheduleError", "message": error.0}),
        },
        "parse_windows" => match schedule::parse_windows(&strings_at(input, "values")) {
            Ok(_) => json!({}),
            Err(error) => json!({"error": "ScheduleError", "message": error.0}),
        },
        "parse_days" => match schedule::parse_days(&strings_at(input, "values")) {
            Ok(days) => json!({"days": days}),
            Err(error) => json!({"error": "ScheduleError", "message": error.0}),
        },
        op => {
            let plan = schedule_from(defaults, input);
            let now = instant(input, "now");
            match op {
                "active_window" => {
                    json!({"window": plan.active_window(now).map(|item| item.to_string())})
                }
                "window_key" => json!({"key": plan.window_key(now)}),
                "next_start" => json!({"at": plan.next_start(now).map(format_instant)}),
                "seconds_until_next" => json!({"seconds": plan.seconds_until_next(now) as i64}),
                "situation" => {
                    let done = strings_at(input, "done");
                    let reasons = input["reasons"].as_object().cloned().unwrap_or_default();
                    let situation = plan.situation(
                        now,
                        |key| done.iter().any(|item| item == key),
                        |key| reasons.get(key).and_then(Value::as_str).map(str::to_owned),
                    );
                    json!({
                        "reason": situation.reason.as_str(),
                        "window": situation.window.map(|window| window.to_string()),
                        "key": situation.key,
                    })
                }
                other => panic!("opération de planning inconnue : {other}"),
            }
        }
    }
}

fn run_login(case: &Value) -> Value {
    let input = &case["input"];
    match text(case, "op").as_str() {
        "csrf" => match html::first_input(&text(input, "html"), login::CSRF_FIELD) {
            Ok(token) => json!({"token": token}),
            Err(_) => json!({"error": "TransportError"}),
        },
        "login_fields" => {
            let fields = login::login_fields(
                &text(input, "username"),
                &text(input, "password"),
                &text(input, "csrf"),
            );
            json!({
                "fields": fields
                    .iter()
                    .map(|(name, value)| json!([name, value]))
                    .collect::<Vec<_>>(),
            })
        }
        "cvec_fields" => {
            let fields = login::cvec_fields(&text(input, "token"));
            json!({
                "fields": fields
                    .iter()
                    .map(|(name, value)| json!([name, value]))
                    .collect::<Vec<_>>(),
            })
        }
        "is_login_path" => json!({
            "value": login::is_login_path(&text(input, "path"), &text(input, "login_path")),
        }),
        "classify" => {
            let status = input["status"].as_u64().unwrap_or_default() as u16;
            match login::classify_response(
                status,
                &text(input, "body"),
                input["retry_after"].as_str(),
            ) {
                Ok(()) => json!({"value": null}),
                Err(message) => json!({"error": "TransportError", "message": message}),
            }
        }
        other => panic!("opération de connexion inconnue : {other}"),
    }
}

fn date_of(value: &Value, key: &str) -> Date {
    let pattern = format_description!("[year]-[month]-[day]");
    Date::parse(&text(value, key), &pattern)
        .unwrap_or_else(|error| panic!("date {key} invalide : {error}"))
}

fn run_detection(case: &Value) -> Value {
    let input = &case["input"];
    match text(case, "op").as_str() {
        "calendar" => {
            match detection::calendar_signal(&text(input, "html"), date_of(input, "today")) {
                Ok(Some(signal)) => json!({"label": signal.label, "key": signal.key}),
                Ok(None) => json!({"signal": null}),
                Err(message) => json!({"error": "TransportError", "message": message}),
            }
        }
        "signal_key" => {
            let payload = &input["payload"];
            let parsed = SignalPayload {
                course_uuid: text(payload, "course_uuid"),
                line_uuid: text(payload, "line_uuid"),
                label: text(payload, "label"),
                row: text(payload, "row"),
                action: text(payload, "action"),
            };
            json!({"key": signal::signal_key(&parsed, date_of(input, "today"))})
        }
        other => panic!("opération de détection inconnue : {other}"),
    }
}

fn number(input: &Value, key: &str) -> f64 {
    input[key].as_f64().unwrap_or_default()
}

fn run_state(defaults: &Value, case: &Value) -> Value {
    let input = &case["input"];
    let serialized = serde_json::to_string(&defaults["state"]).expect("état de fixture");
    let mut state = State::from_json(&serialized).expect("état de fixture");
    let ttl = input["ttl"]
        .as_i64()
        .or_else(|| defaults["ttl"].as_i64())
        .unwrap_or(3600);
    let now = number(input, "now");
    match text(case, "op").as_str() {
        "seen" => json!({"seen": state.seen(&text(input, "key"), now, ttl)}),
        "prune" => {
            state.prune(now, ttl);
            let keys = strings_at(input, "keys");
            let remaining: Vec<&String> = keys
                .iter()
                .filter(|key| state.seen(key, now, ttl))
                .collect();
            json!({"remaining": remaining})
        }
        "window_reason" => json!({"reason": state.window_reason(&text(input, "key"))}),
        "mark_window" => {
            match state.mark_window(&text(input, "key"), now, &text(input, "reason")) {
                Ok(()) => json!({"ok": true, "windows": state.windows().len()}),
                Err(_) => json!({"error": "StateError"}),
            }
        }
        "meta" => json!({"value": state.meta(&text(input, "key"))}),
        "counter" => json!({"value": state.counter(&text(input, "key"))}),
        "increment" => {
            let amount = input["amount"].as_i64().unwrap_or_default();
            state.increment(&text(input, "key"), amount);
            json!({"value": state.counter(&text(input, "key"))})
        }
        "roundtrip" => {
            state.set_meta("last_ok_at", "2026-11-16T10:00:00");
            let text = state.to_json();
            let reparsed = State::from_json(&text).expect("relecture");
            let value: Value = serde_json::from_str(&text).expect("json");
            json!({
                "signals": reparsed.signals().len(),
                "windows": reparsed.windows().len(),
                "extra": value["future"]["version"] == 2,
            })
        }
        "restart" => {
            let reparsed = State::from_json(&state.to_json()).expect("relecture");
            json!({"seen": reparsed.seen(&text(input, "key"), now, ttl)})
        }
        other => panic!("operation d'etat inconnue : {other}"),
    }
}

fn run_selectors(case: &Value) -> Value {
    let input = &case["input"];
    match remote_selectors::validate_payload(&input["payload"], &text(input, "current_version")) {
        Ok(selectors) => json!({"selectors": selectors}),
        Err(message) => json!({"error": message}),
    }
}

fn run_broadcast(case: &Value) -> Value {
    let input = &case["input"];
    let messages = broadcast::parse_messages(&input["payload"]);
    match text(case, "op").as_str() {
        "parse" => json!({
            "messages": messages
                .iter()
                .map(|message| json!({
                    "id": message.id,
                    "title": message.title,
                    "text": message.text,
                }))
                .collect::<Vec<_>>(),
        }),
        "unseen" => {
            let last_id = input["last_id"].as_i64().unwrap_or_default();
            json!({
                "ids": broadcast::unseen(&messages, last_id)
                    .iter()
                    .map(|message| message.id)
                    .collect::<Vec<_>>(),
            })
        }
        "newest_id" => json!({"id": broadcast::newest_id(&messages)}),
        other => panic!("opération de diffusion inconnue : {other}"),
    }
}

fn notes_payload() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .join("watcher/src/checkmate_watcher/release_notes.json");
    let text = std::fs::read_to_string(path).expect("release_notes.json");
    serde_json::from_str(&text).expect("resumes")
}

fn run_release_notes(case: &Value) -> Value {
    let input = &case["input"];
    match text(case, "op").as_str() {
        "significant" => json!({
            "significant": release_notes::is_significant_update(
                &text(input, "previous"),
                &text(input, "current"),
            )
        }),
        "note" => match release_notes::release_note(&notes_payload(), &text(input, "version")) {
            None => json!({"note": null}),
            Some(note) => json!({
                "version": note["version"],
                "metrics": note["metrics"].as_array().unwrap_or(&Vec::new()).iter().map(|item| item["value"].clone()).collect::<Vec<_>>(),
                "features": note["features"].as_array().map(Vec::len).unwrap_or_default(),
                "last_feature": note["features"].as_array().and_then(|items| items.last()).map(|item| item["title"].clone()).unwrap_or(Value::Null),
                "performance_before": note["performance"]["items"][0]["before"],
                "performance_after": note["performance"]["items"][0]["after"],
            }),
        },
        "celebration" => {
            let mut state = State::default();
            if let Some(version) = input["last_version"].as_str() {
                state.set_meta(release_notes::LAST_VERSION_KEY, version);
            }
            if let Some(version) = input["celebrated_version"].as_str() {
                state.set_meta(release_notes::CELEBRATED_VERSION_KEY, version);
            }
            let note = release_notes::prepare_release_celebration(
                &mut state,
                &notes_payload(),
                &text(input, "current"),
            );
            json!({
                "note_version": note.map(|value| value["version"].clone()).unwrap_or(Value::Null),
                "last_version": state.meta(release_notes::LAST_VERSION_KEY),
            })
        }
        other => panic!("opération de notes inconnue : {other}"),
    }
}

fn release_from(spec: &Value) -> Release {
    let tag = text(spec, "tag");
    let version = updates::parse_version(&tag).expect("version de fixture");
    Release {
        tag,
        version,
        url: "https://example.com/release".to_owned(),
        name: text(spec, "tag"),
        prerelease: spec["prerelease"].as_bool().unwrap_or(false),
        downloads: 0,
        assets: spec["assets"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .map(|asset| Asset {
                        name: text(asset, "name"),
                        url: text(asset, "browser_download_url"),
                        size: asset["size"].as_u64().unwrap_or_default(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        migration_reason: spec["migration"].as_str().map(str::to_owned),
        required_reason: spec["required"].as_str().map(str::to_owned),
        markers_declared: spec["markers_declared"].as_bool().unwrap_or(false),
        teaser: None,
    }
}

fn release(spec: &Value) -> Value {
    let parsed = updates::parse_release(spec);
    match parsed {
        None => json!({"release": null}),
        Some(release) => json!({
            "release": release.tag,
            "markers_declared": release.markers_declared,
            "migration_reason": release.migration_reason,
            "required_reason": release.required_reason,
            "teaser": release.teaser,
            "downloads": release.downloads,
            "assets": release.assets.len(),
            "setup_size": release.find_asset("CheckMate-Setup-", ".exe").map(|asset| asset.size),
        }),
    }
}

fn run_updates(case: &Value) -> Value {
    let input = &case["input"];
    match text(case, "op").as_str() {
        "parse_version" => json!({
            "version": updates::parse_version(&text(input, "tag")).map(|version| version.to_string()),
        }),
        "parse_release" => release(&input["payload"]),
        op => {
            let releases: Vec<Release> = input["releases"]
                .as_array()
                .map(|items| items.iter().map(release_from).collect())
                .unwrap_or_default();
            let channel = input["channel"].as_str().unwrap_or("stable");
            match op {
                "select_latest" => json!({
                    "tag": updates::select_latest(&releases, channel).map(|release| release.tag.clone()),
                }),
                "check_for_update" => json!({
                    "tag": checkmate_core::policy::check_for_update(&text(input, "current"), channel, &releases).map(|release| release.tag),
                }),
                "platform_asset" => {
                    let tag = text(input, "tag");
                    let version = updates::parse_version(&tag).expect("version");
                    let item = Release {
                        tag,
                        version,
                        url: String::new(),
                        name: String::new(),
                        prerelease: false,
                        downloads: 0,
                        assets: input["assets"]
                            .as_array()
                            .map(|items| {
                                items
                                    .iter()
                                    .map(|asset| Asset {
                                        name: text(asset, "name"),
                                        url: text(asset, "browser_download_url"),
                                        size: 0,
                                    })
                                    .collect()
                            })
                            .unwrap_or_default(),
                        migration_reason: None,
                        required_reason: None,
                        markers_declared: false,
                        teaser: None,
                    };
                    json!({"name": updates::platform_asset(&item, &text(input, "platform")).map(|asset| asset.name.clone())})
                }
                "parse_checksums" => json!({
                    "map": updates::parse_checksums(&text(input, "text")),
                }),
                "update_policy" => {
                    let policy = update_policy(&text(input, "current"), channel, &releases);
                    json!({
                        "available": policy.available(),
                        "migration_tag": policy.migration.as_ref().map(|release| release.tag.clone()),
                        "required_tag": policy.required.as_ref().map(|release| release.tag.clone()),
                        "install_target_tag": policy.install_target().map(|release| release.tag.clone()),
                    })
                }
                other => panic!("opération de mises à jour inconnue : {other}"),
            }
        }
    }
}

fn run_case(domain: &str, defaults: &Value, case: &Value) -> Value {
    match domain {
        "config" => run_config(case),
        "schedule" => run_schedule(defaults, case),
        "login" => run_login(case),
        "detection" => run_detection(case),
        "state" => run_state(defaults, case),
        "selectors" => run_selectors(case),
        "broadcast" => run_broadcast(case),
        "release_notes" => run_release_notes(case),
        "updates" => run_updates(case),
        other => panic!("domaine inconnu : {other}"),
    }
}

#[test]
fn les_fixtures_existent() {
    for domain in DOMAINS {
        assert!(fixture_path(domain).is_file(), "{domain}.json absent");
    }
}

#[test]
fn chaque_cas_a_un_nom_unique() {
    for domain in DOMAINS {
        let names: Vec<String> = cases(domain)
            .iter()
            .map(|case| case["name"].as_str().unwrap_or_default().to_owned())
            .collect();
        let unique: std::collections::HashSet<&String> = names.iter().collect();
        assert!(!names.is_empty(), "{domain} sans cas");
        assert_eq!(names.len(), unique.len(), "{domain} a des noms doubles");
    }
}

#[test]
fn chaque_cas_porte_une_attente() {
    for domain in DOMAINS {
        for case in cases(domain) {
            assert!(
                case["expect"].is_object(),
                "{domain} : {} sans attente",
                case["name"]
            );
        }
    }
}

#[test]
fn rejoue_les_fixtures_avec_rust() {
    for domain in DOMAINS {
        let payload = load(domain);
        let defaults = payload.get("defaults").cloned().unwrap_or(Value::Null);
        for case in cases(domain) {
            let name = case["name"].as_str().unwrap_or_default();
            let actual = run_case(domain, &defaults, &case);
            let expected = &case["expect"];
            if let Some(error) = expected.get("error").and_then(Value::as_str) {
                assert_eq!(
                    actual["error"].as_str(),
                    Some(error),
                    "{domain}:{name} : {actual}"
                );
                if let Some(fragment) = expected.get("match").and_then(Value::as_str) {
                    let message = actual["message"].as_str().unwrap_or_default();
                    assert!(
                        message.contains(fragment),
                        "{domain}:{name} : {message:?} ne contient pas {fragment:?}"
                    );
                }
                continue;
            }
            for (key, value) in expected.as_object().into_iter().flatten() {
                assert_eq!(&actual[key], value, "{domain}:{name} : {key}");
            }
        }
    }
}

#[test]
fn les_cas_de_config_ont_une_entree() {
    for case in cases("config") {
        let has_error = case["expect"]["error"].is_string();
        let has_values = case["expect"]["values"].is_object();
        assert!(has_error ^ has_values, "config : attente ambigue");
        let has_toml = case["toml"].is_string();
        let missing_file = case["file"].as_bool() == Some(false);
        assert!(has_toml || missing_file, "config : entree absente");
    }
}

#[test]
fn la_version_du_workspace_reste_lisible() {
    assert!(
        Version {
            major: 1,
            minor: 0,
            patch: 0,
            stage: 0,
            number: 4,
        }
        .is_beta()
    );
}
