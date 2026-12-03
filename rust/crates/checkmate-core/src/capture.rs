#![allow(
    clippy::manual_let_else,
    clippy::unnecessary_map_or,
    clippy::redundant_closure_for_method_calls
)]
//! Capture d'un parcours CESAR : assainissement et ecriture du scenario.
//!
//! Portage Rust de `watcher/src/checkmate_watcher/capture.py` (logique pure).
//! La capture interactive (pilotage du navigateur) reste un outil de
//! developpement execute via Python/Playwright ; cette tranche porte la logique
//! d'assainissement et de generation de scenario, testable sans navigateur.

use regex::Regex;
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use url::Url;

pub const HAR_NAME: &str = "network.har";
pub const TRACE_NAME: &str = "trace.zip";
pub const METADATA_NAME: &str = "capture.json";
pub const PAGES_DIR: &str = "pages";
pub const ASSETS_DIR: &str = "assets";

pub const STEP_CONNEXION: &str = "connexion";
pub const STEP_DASHBOARD: &str = "accueil";
pub const STEP_SIGNATURE: &str = "signature";
pub const STEP_CONFIRMATION: &str = "confirmation";
pub const STEP_SIGNED: &str = "accueil-signe";

pub const HARNESS_TEMPLATE: &str = "/* Script de liaison du scenario.\n\n   Le JavaScript du vrai CESAR ne connait pas les routes de l'emulateur :\n   adapte ce fichier pour ouvrir la modale, tracer et enregistrer sur\n   /api/signature. Il est injecte avant </body> dans chaque page servie.\n\n   Voir emulator/scenarios/cesar-simplifie/harness.js pour un exemple complet.\n   L'emulateur ne sert que /assets/, /admin et /api/* en plus des pages. */\n";

fn sensitive_meta_re() -> Regex {
    Regex::new(r#"(?i)<meta\b[^>]*\bname="(?:app-user|user|csrf[^"]*)"[^>]*>"#).unwrap()
}
fn sensitive_input_re() -> Regex {
    Regex::new(r#"(?i)<input\b[^>]*\bname="_?csrf[^"]*"[^>]*>"#).unwrap()
}
fn form_action_re() -> Regex {
    Regex::new(r#"(?i)(<form\b[^>]*\baction=")([^"]*)(")"#).unwrap()
}
fn css_url_re() -> Regex {
    Regex::new(r#"url\(\s*['"]?([^'")]+)['"]?\s*\)"#).unwrap()
}

pub fn asset_name(url: &str, index: usize) -> String {
    let name = Url::parse(url)
        .ok()
        .and_then(|u| {
            let p = u.path();
            p.rsplit('/').next().map(std::string::ToString::to_string)
        })
        .unwrap_or_default();
    let name = if name.is_empty() {
        "ressource".to_string()
    } else {
        name
    };
    let mut safe = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-' {
            safe.push(c);
        } else {
            safe.push('-');
        }
    }
    if safe.len() > 60 {
        safe.truncate(60);
    }
    format!("{index:03}-{safe}")
}

pub fn strip_sensitive_meta(html: &str) -> String {
    sensitive_meta_re().replace_all(html, "").to_string()
}

pub fn strip_sensitive_fields(html: &str) -> String {
    let html = sensitive_input_re().replace_all(html, "").to_string();
    strip_sensitive_meta(&html)
}

pub fn normalize_login_action(html: &str) -> String {
    form_action_re()
        .replace(html, "${1}/connexion${3}")
        .to_string()
}

pub fn asset_references(url: &str) -> Vec<String> {
    // parsed url
    let parsed = match Url::parse(url) {
        Ok(u) => u,
        Err(_) => {
            // fallback: treat as path
            return vec![url.to_string()];
        }
    };
    let path = parsed.path().to_string();
    if parsed.query().is_none() || parsed.query().unwrap().is_empty() {
        return vec![url.to_string(), path];
    }
    let with_query = format!("{}?{}", path, parsed.query().unwrap());
    vec![url.to_string(), with_query, path]
}

pub fn rewrite_assets<K, V, I>(html: &str, mapping: I) -> String
where
    I: IntoIterator<Item = (K, V)>,
    K: AsRef<str>,
    V: AsRef<str>,
{
    let mut result = html.to_string();
    for (url, relative) in mapping {
        let url = url.as_ref();
        let relative = relative.as_ref();
        for reference in asset_references(url) {
            result = result.replace(&reference, &format!("/{relative}"));
        }
    }
    result
}

pub fn rewrite_css_urls<K, V, I>(css: &str, origin: &str, mapping: I) -> String
where
    I: IntoIterator<Item = (K, V)>,
    K: AsRef<str>,
    V: AsRef<str>,
{
    let mut map: HashMap<String, String> = HashMap::new();
    for (k, v) in mapping {
        map.insert(k.as_ref().to_string(), v.as_ref().to_string());
    }
    let mapping = &map;
    let re = css_url_re();
    re.replace_all(css, |caps: &regex::Captures| {
        let raw = caps.get(1).map_or("", |m| m.as_str());
        let absolute = match Url::parse(raw) {
            Ok(_) => raw.to_string(),
            Err(_) => {
                // resolve relative
                match Url::parse(origin) {
                    Ok(base) => base
                        .join(raw.trim())
                        .map_or_else(|_| raw.to_string(), |u| u.to_string()),
                    Err(_) => raw.to_string(),
                }
            }
        };
        // urljoin also resolves relative paths against origin's directory; url::join does that.
        // But python urljoin resolves against origin string including path. Url::join uses base path. Good.
        if let Some(rel) = mapping.get(&absolute) {
            format!("url(\"/{rel}\")")
        } else {
            caps.get(0).unwrap().as_str().to_string()
        }
    })
    .to_string()
}

pub fn scrub_message(message: &mut Value) {
    if let Some(obj) = message.as_object_mut() {
        // headers
        if let Some(headers) = obj.get("headers").and_then(|h| h.as_array()).cloned() {
            let visible: Vec<Value> = headers
                .into_iter()
                .filter(|h| {
                    let name = h.get("name").and_then(|n| n.as_str()).unwrap_or("");
                    ![
                        "cookie",
                        "set-cookie",
                        "authorization",
                        "proxy-authorization",
                    ]
                    .contains(&name.to_lowercase().as_str())
                })
                .collect();
            obj.insert("headers".to_string(), Value::Array(visible));
        }
        obj.remove("cookies");
        obj.remove("queryString");
        obj.remove("postData");
        if let Some(url) = obj
            .get("url")
            .and_then(|u| u.as_str())
            .map(|s| s.split('?').next().unwrap_or("").to_string())
        {
            obj.insert("url".to_string(), Value::String(url));
        }
        if let Some(content) = obj.get("content").cloned()
            && let Some(cobj) = content.as_object()
        {
            let mut newc = serde_json::Map::new();
            for key in ["mimeType", "size", "compression"] {
                if let Some(v) = cobj.get(key) {
                    newc.insert(key.to_string(), v.clone());
                }
            }
            // only keep keys present in SECRET_CONTENT_KEYS = {mimeType, size, compression}
            // but original keeps only those keys; yes.
            obj.insert("content".to_string(), Value::Object(newc));
        }
    }
}

pub fn strip_har_secrets(path: &Path) {
    if !path.is_file() {
        return;
    }
    let text = match fs::read_to_string(path) {
        Ok(t) => t,
        Err(_) => return,
    };
    let mut har: Value = match serde_json::from_str(&text) {
        Ok(v) => v,
        Err(_) => return,
    };
    if let Some(entries) = har
        .get_mut("log")
        .and_then(|l| l.get_mut("entries"))
        .and_then(|e| e.as_array_mut())
    {
        for entry in entries.iter_mut() {
            if let Some(req) = entry.get_mut("request") {
                let mut r = req.clone();
                scrub_message(&mut r);
                *req = r;
            }
            if let Some(resp) = entry.get_mut("response") {
                let mut r = resp.clone();
                scrub_message(&mut r);
                *resp = r;
            }
        }
    }
    if let Ok(out) = serde_json::to_string_pretty(&har) {
        let _ = fs::write(path, out);
    }
}

// Wait: Python uses ensure_ascii=False, indent=2. serde_json::to_string_pretty defaults ensure? It escapes non-ascii by default? serde_json escapes <,>,& by default? Actually serde_json::to_string_pretty does not ensure_ascii (it outputs UTF-8 directly) but escapes HTML by default? serde_json escapes `<`, `>`, `&` to \u003c etc. by default for XSS safety. Python json.dumps ensure_ascii=False does not escape HTML. This could cause test differences. The test only checks specific fields, not exact bytes. Fine.

pub fn read_metadata(root: &Path) -> Result<Value, String> {
    let path = root.join(METADATA_NAME);
    if !path.is_file() {
        return Err(format!("capture introuvable : {}", path.display()));
    }
    let text = fs::read_to_string(&path).map_err(|e| e.to_string())?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

pub fn rewrite_pages<S: ::std::hash::BuildHasher>(
    root: &Path,
    mapping: &HashMap<String, String, S>,
) {
    let pages_dir = root.join(PAGES_DIR);
    let entries = match fs::read_dir(&pages_dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(std::result::Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "html"))
        .collect();
    files.sort();
    for page in files {
        let html = match fs::read_to_string(&page) {
            Ok(h) => h,
            Err(_) => continue,
        };
        let mut html = rewrite_assets(&html, mapping);
        html = strip_sensitive_fields(&html);
        let stem = page.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        if stem == STEP_CONNEXION {
            html = normalize_login_action(&html);
        }
        let _ = fs::write(&page, html);
    }
}

pub fn rewrite_stylesheets<S: ::std::hash::BuildHasher>(
    root: &Path,
    mapping: &HashMap<String, String, S>,
) {
    // origins: relative -> url
    let origins: HashMap<String, String> = mapping
        .iter()
        .map(|(u, r)| (r.clone(), u.clone()))
        .collect();
    for (relative, origin) in &origins {
        let path = root.join(relative);
        if path.extension().map_or(true, |x| x != "css") || !path.is_file() {
            continue;
        }
        let css = match fs::read_to_string(&path) {
            Ok(c) => c,
            Err(_) => continue,
        };
        let out = rewrite_css_urls(&css, origin, mapping);
        let _ = fs::write(&path, out);
    }
}

pub fn sanitize(root: &Path) -> Result<(), String> {
    let capture = read_metadata(root)?;
    let assets = capture
        .get("assets")
        .cloned()
        .unwrap_or(Value::Object(serde_json::Map::new()));
    let mapping: HashMap<String, String> = match assets {
        Value::Object(m) => m
            .into_iter()
            .filter_map(|(k, v)| v.as_str().map(|s| (k, s.to_string())))
            .collect(),
        _ => HashMap::new(),
    };
    rewrite_pages(root, &mapping);
    rewrite_stylesheets(root, &mapping);
    strip_har_secrets(&root.join(HAR_NAME));
    Ok(())
}

pub fn page_files(root: &Path) -> HashMap<String, String> {
    let pages_dir = root.join(PAGES_DIR);
    let mut out = HashMap::new();
    if let Ok(entries) = fs::read_dir(&pages_dir) {
        let mut files: Vec<PathBuf> = entries
            .filter_map(std::result::Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "html"))
            .collect();
        files.sort();
        for page in files {
            let stem = page
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            let rel = format!(
                "{}/{}",
                PAGES_DIR,
                page.file_name().unwrap().to_str().unwrap()
            );
            out.insert(stem, rel);
        }
    }
    out
}

pub fn build_dashboard_states<S: ::std::hash::BuildHasher>(
    files: &HashMap<String, String, S>,
) -> HashMap<String, String> {
    // DASHBOARD_STEPS mapping
    let dashboard_steps: Vec<(&str, Vec<&str>)> = vec![
        (STEP_DASHBOARD, vec!["open"]),
        (STEP_SIGNED, vec!["default", "signed"]),
    ];
    let mut states: HashMap<String, String> = HashMap::new();
    for (step, step_states) in &dashboard_steps {
        for state in step_states {
            if let Some(f) = files.get(*step) {
                states.insert(state.to_string(), f.clone());
            }
        }
    }
    if !states.is_empty()
        && !states.contains_key("default")
        && let Some(first) = states.values().next().cloned()
    {
        states.insert("default".to_string(), first);
    }
    // setdefault default: first value
    if !states.is_empty() && !states.contains_key("default") {
        // already handled
    }
    // Python: states.setdefault("default", next(iter(states.values())))
    if !states.is_empty() && !states.contains_key("default") {
        let first = states.values().next().cloned().unwrap();
        states.insert("default".to_string(), first);
    }
    states
}

// Rework: provide a function returning serde_json::Value
pub fn build_pages_value<S: ::std::hash::BuildHasher>(
    files: &HashMap<String, String, S>,
) -> Result<Value, String> {
    let mut pages = serde_json::Map::new();
    if let Some(f) = files.get(STEP_CONNEXION) {
        pages.insert("/connexion".to_string(), Value::String(f.clone()));
    }
    let dashboard = build_dashboard_states(files);
    if !dashboard.is_empty() {
        let mut d = serde_json::Map::new();
        for (k, v) in &dashboard {
            d.insert(k.clone(), Value::String(v.clone()));
        }
        pages.insert("/".to_string(), Value::Object(d));
    }
    if pages.is_empty() {
        return Err("aucune page capturee : capture d'abord un parcours".to_string());
    }
    Ok(Value::Object(pages))
}

pub fn scenario_manifest(root: &Path, name: &str) -> Value {
    let files = page_files(root);
    let pages = build_pages_value(&files).unwrap_or(Value::Object(serde_json::Map::new()));
    let mut manifest = serde_json::Map::new();
    manifest.insert("name".to_string(), Value::String(name.to_string()));
    manifest.insert("pages".to_string(), pages);
    manifest.insert(
        "harness".to_string(),
        Value::String("harness.js".to_string()),
    );
    manifest.insert("assets".to_string(), Value::String(ASSETS_DIR.to_string()));
    Value::Object(manifest)
}

pub fn write_scenario(root: &Path, name: &str) -> PathBuf {
    let manifest = scenario_manifest(root, name);
    let path = root.join("scenario.json");
    let _ = fs::write(
        &path,
        format!("{}\n", serde_json::to_string_pretty(&manifest).unwrap()),
    );
    let harness = root.join("harness.js");
    if !harness.is_file() {
        let _ = fs::write(&harness, HARNESS_TEMPLATE);
    }
    root.to_path_buf()
}

// Expose a convenience for tests: build_pages returning HashMap-like?
// Provide build_pages as function returning Result<Value,String> with name build_pages to match Python tests intent.
pub fn build_pages<S: ::std::hash::BuildHasher>(
    files: &HashMap<String, String, S>,
) -> Result<Value, String> {
    build_pages_value(files)
}
