use checkmate_core::capture;
use serde_json::json;
use std::collections::HashMap;
use std::fs;
use tempfile::TempDir;

#[test]
fn rewrite_assets_known_urls() {
    let html = r#"<link href="https://cesar.fr/a.css"><img src="https://autre.fr/b.png">"#;
    let mut mapping = HashMap::new();
    mapping.insert(
        "https://cesar.fr/a.css".to_string(),
        "assets/000-a.css".to_string(),
    );
    let result = capture::rewrite_assets(html, &mapping);
    assert!(result.contains(r#"href="/assets/000-a.css""#));
    assert!(result.contains("https://autre.fr/b.png"));
}

#[test]
fn rewrite_assets_relative_paths() {
    let html =
        r#"<link href="/build/assets/app.css"><script src="/build/assets/app.js?v=2"></script>"#;
    let mut mapping = HashMap::new();
    mapping.insert(
        "https://cesar.fr/build/assets/app.css".to_string(),
        "assets/000-app.css".to_string(),
    );
    mapping.insert(
        "https://cesar.fr/build/assets/app.js?v=2".to_string(),
        "assets/001-app.js".to_string(),
    );
    let result = capture::rewrite_assets(html, &mapping);
    assert!(result.contains(r#"href="/assets/000-app.css""#));
    assert!(result.contains(r#"src="/assets/001-app.js""#));
}

#[test]
fn normalize_login_action() {
    let html = r#"<form id="f" action="https://cesar.fr/login/do" method="post"></form>"#;
    let result = capture::normalize_login_action(html);
    assert!(result.contains(r#"action="/connexion""#));
    assert!(!result.contains("cesar.fr"));
}

#[test]
fn rewrite_css_urls() {
    let css =
        "body{background:url('../img/fond.png')} @font-face{src:url(https://cesar.fr/f.woff2)}";
    let mut mapping = HashMap::new();
    mapping.insert(
        "https://cesar.fr/img/fond.png".to_string(),
        "assets/001-fond.png".to_string(),
    );
    mapping.insert(
        "https://cesar.fr/f.woff2".to_string(),
        "assets/002-f.woff2".to_string(),
    );
    let result = capture::rewrite_css_urls(css, "https://cesar.fr/css/app.css", &mapping);
    assert!(result.contains(r#"url("/assets/001-fond.png")"#));
    assert!(result.contains(r#"url("/assets/002-f.woff2")"#));
}

#[test]
fn rewrite_css_urls_unknown() {
    let css = "body{background:url(/img/inconnu.png)}";
    let mapping: HashMap<String, String> = HashMap::new();
    assert_eq!(
        capture::rewrite_css_urls(css, "https://cesar.fr/a.css", &mapping),
        css
    );
}

#[test]
fn strip_har_secrets() {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("network.har");
    let req = json!({
        "url": "https://cesar.fr/api?token=abc",
        "headers": [{"name":"Cookie","value":"session=secret"},{"name":"Accept","value":"*/*"}],
        "cookies": [{"name":"session","value":"secret"}],
        "queryString": [{"name":"token","value":"abc"}],
        "postData": {"mimeType":"application/x-www-form-urlencoded","text":"_username=etudiant&_password=motdepasse"}
    });
    let resp = json!({
        "url": "https://cesar.fr/api/page",
        "headers": [{"name":"Set-Cookie","value":"session=secret"}],
        "content": {"text":"notes privees","size":12}
    });
    let har = json!({"log":{"entries":[{"request":req,"response":resp}]}});
    fs::write(&path, serde_json::to_string(&har).unwrap()).unwrap();
    capture::strip_har_secrets(&path);
    let cleaned: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let entry = &cleaned["log"]["entries"][0];
    assert_eq!(entry["request"]["url"], "https://cesar.fr/api");
    assert_eq!(
        entry["request"]["headers"],
        json!([{"name":"Accept","value":"*/*"}])
    );
    assert!(entry["request"].get("cookies").is_none());
    assert!(entry["request"].get("queryString").is_none());
    assert!(entry["request"].get("postData").is_none());
    assert_eq!(entry["response"]["content"], json!({"size":12}));
    assert_eq!(entry["response"]["headers"], json!([]));
}

#[test]
fn strip_har_secrets_missing() {
    let dir = TempDir::new().unwrap();
    capture::strip_har_secrets(&dir.path().join("absent.har"));
}

#[test]
fn build_pages_states() {
    let mut files = HashMap::new();
    files.insert("connexion".to_string(), "pages/connexion.html".to_string());
    files.insert("accueil".to_string(), "pages/accueil.html".to_string());
    files.insert(
        "accueil-signe".to_string(),
        "pages/accueil-signe.html".to_string(),
    );
    files.insert("signature".to_string(), "pages/signature.html".to_string());
    let pages = capture::build_pages(&files).unwrap();
    assert_eq!(pages["/connexion"], "pages/connexion.html");
    assert_eq!(pages["/"]["open"], "pages/accueil.html");
    assert_eq!(pages["/"]["default"], "pages/accueil-signe.html");
    assert_eq!(pages["/"]["signed"], "pages/accueil-signe.html");
}

#[test]
fn build_pages_fallback() {
    let mut files = HashMap::new();
    files.insert("accueil".to_string(), "pages/accueil.html".to_string());
    let pages = capture::build_pages(&files).unwrap();
    assert_eq!(pages["/"]["open"], "pages/accueil.html");
    assert_eq!(pages["/"]["default"], "pages/accueil.html");
}

#[test]
fn build_pages_empty() {
    let files: HashMap<String, String> = HashMap::new();
    assert!(capture::build_pages(&files).is_err());
}

#[test]
fn asset_name_sanitize() {
    let name = capture::asset_name("https://cesar.fr/static/img/logo%20ecole.png", 3);
    assert_eq!(name, "003-logo-20ecole.png");
}

#[test]
fn strip_sensitive_meta() {
    let html = r#"<meta name="app-user" content='{"username":"etudiant"}'><meta name="csrf-token" content="secret"><meta name="viewport" content="width=device-width">"#;
    let result = capture::strip_sensitive_meta(html);
    assert!(!result.contains("app-user"));
    assert!(!result.contains("csrf-token"));
    assert!(result.contains(r#"name="viewport""#));
}

#[test]
fn strip_sensitive_fields() {
    let html = r#"<input id="username" name="_username" value=""><input type="hidden" name="_csrf_token" value="secret">"#;
    let result = capture::strip_sensitive_fields(html);
    assert!(!result.contains("_csrf_token"));
    assert!(result.contains(r#"name="_username""#));
}

#[test]
fn sanitize_integration() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("pages")).unwrap();
    fs::create_dir_all(root.join("assets")).unwrap();
    fs::write(root.join("pages/connexion.html"),
        r#"<meta name="app-user" content='{"username":"etudiant"}'><form action="https://cesar.fr/login"></form><link rel="stylesheet" href="https://cesar.fr/app.css"><script src="/build/assets/app.js"></script>"#).unwrap();
    fs::write(
        root.join("assets/000-app.css"),
        "body{background:url(https://cesar.fr/fond.png)}",
    )
    .unwrap();
    let mut assets = serde_json::Map::new();
    assets.insert(
        "https://cesar.fr/app.css".to_string(),
        json!("assets/000-app.css"),
    );
    assets.insert(
        "https://cesar.fr/fond.png".to_string(),
        json!("assets/001-fond.png"),
    );
    assets.insert(
        "https://cesar.fr/build/assets/app.js".to_string(),
        json!("assets/002-app.js"),
    );
    let meta = json!({"assets": assets});
    fs::write(
        root.join("capture.json"),
        serde_json::to_string(&meta).unwrap(),
    )
    .unwrap();
    capture::sanitize(root).unwrap();
    let html = fs::read_to_string(root.join("pages/connexion.html")).unwrap();
    let css = fs::read_to_string(root.join("assets/000-app.css")).unwrap();
    assert!(html.contains(r#"href="/assets/000-app.css""#));
    assert!(html.contains(r#"action="/connexion""#));
    assert!(!html.contains("app-user"));
    assert!(html.contains(r#"src="/assets/002-app.js""#));
    assert!(css.contains(r#"url("/assets/001-fond.png")"#));
}

#[test]
fn write_scenario() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("pages")).unwrap();
    fs::write(root.join("pages/connexion.html"), "<html></html>").unwrap();
    capture::write_scenario(root, "demo");
    let manifest: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(root.join("scenario.json")).unwrap()).unwrap();
    assert_eq!(manifest["name"], "demo");
    assert_eq!(manifest["pages"]["/connexion"], "pages/connexion.html");
    assert_eq!(manifest["harness"], "harness.js");
    assert!(root.join("harness.js").is_file());
}

#[test]
fn write_scenario_no_overwrite_harness() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("pages")).unwrap();
    fs::write(root.join("pages/connexion.html"), "<html></html>").unwrap();
    fs::write(root.join("harness.js"), "// écrit à la main").unwrap();
    capture::write_scenario(root, "demo");
    assert_eq!(
        fs::read_to_string(root.join("harness.js")).unwrap(),
        "// écrit à la main"
    );
}

#[test]
fn sanitize_missing_metadata() {
    let dir = TempDir::new().unwrap();
    assert!(capture::sanitize(dir.path()).is_err());
}
