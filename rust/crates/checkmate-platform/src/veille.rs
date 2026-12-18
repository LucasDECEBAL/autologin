//! Service de la veille du soir : lecture CESAR, historique et notification.
//!
//! La detection reste dans `checkmate_core`. Ce module branche le client HTTP,
//! le fichier `history.json` et les notifications du bureau. Il est utilise par
//! la commande `checkmate veille check` et par la boucle de surveillance.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use checkmate_browser::launch::{BrowserSession, LaunchOptions};
use checkmate_browser::session;
use checkmate_core::absence::{self, Detection, Lesson};
use checkmate_core::config::Config;
use serde_json::json;
use time::Date;
use time::macros::format_description;

use crate::cesar_http::CesarHttp;
use crate::history_io::HistoryStore;
use crate::notify::{self, Notice, NoticeUrgency};

/// Resultat d'un controle.
#[derive(Debug, Clone)]
pub struct Outcome {
    /// Date controlee.
    pub date: Date,
    /// Detection.
    pub detection: Detection,
    /// Cours lus dans CESAR.
    pub lessons: Vec<Lesson>,
    /// Instant de la lecture, en ISO local.
    pub fetched_at: String,
}

/// Controle une journee avec une source d'absences injectee.
///
/// La source est appelee une seule fois. En cas d'erreur, l'historique n'est
/// ni modifie ni horodate : le prochain controle pourra reessayer. `today` est
/// le jour reel du controle, distinct de `date` pour les controles retroactifs
/// ou planifies. `persist` a faux calcule la detection sans ecrire l'historique.
pub fn check_with_source<F>(
    config: &Config,
    date: Date,
    today: Date,
    fetched_at: &str,
    source_name: &str,
    persist: bool,
    source: F,
) -> Result<Outcome, String>
where
    F: FnOnce(Date) -> Result<Vec<Lesson>, String>,
{
    let mut store = HistoryStore::open(&config.watcher.history_file);
    let lessons = source(date)?;
    let detection = if persist {
        store
            .update(|history| {
                absence::record_and_detect(
                    history,
                    date,
                    today,
                    lessons.clone(),
                    config.veille.detection(),
                    config.veille.retention_days,
                    fetched_at,
                    source_name,
                )
            })
            .map_err(|error| format!("historique non enregistré : {error}"))?
    } else {
        let mut history = store.history().clone();
        absence::record_and_detect(
            &mut history,
            date,
            today,
            lessons.clone(),
            config.veille.detection(),
            config.veille.retention_days,
            fetched_at,
            source_name,
        )
    };
    Ok(Outcome {
        date,
        detection,
        lessons,
        fetched_at: fetched_at.to_owned(),
    })
}

/// Controle une journee sur CESAR, puis notifie si necessaire.
///
/// La notification part dans un thread detache pour ne pas bloquer le watcher
/// ni l'API. Le CLI utilise `check_blocking` pour l'attendre avant de sortir.
pub fn check(
    config: &Config,
    config_path: &Path,
    date: Date,
    dry_run: bool,
) -> Result<Outcome, String> {
    check_impl(config, config_path, date, dry_run, false)
}

/// Variante bloquante pour le CLI : attend la notification avant de rendre la main.
pub fn check_blocking(
    config: &Config,
    config_path: &Path,
    date: Date,
    dry_run: bool,
) -> Result<Outcome, String> {
    check_impl(config, config_path, date, dry_run, true)
}

fn check_impl(
    config: &Config,
    config_path: &Path,
    date: Date,
    dry_run: bool,
    wait_notification: bool,
) -> Result<Outcome, String> {
    let mut session = CesarHttp::open(config).map_err(|error| error.0)?;
    let fetched_at = now_iso();
    let today = today();
    let outcome = check_with_source(config, date, today, &fetched_at, "cesar", !dry_run, |day| {
        let absences = session.absences(day).map_err(|error| error.0)?;
        let calendar = session.day_lessons(day).map_err(|error| error.0)?;
        Ok(absence::merge_lessons(calendar, absences))
    })?;
    if !dry_run
        && config.veille.notify
        && config.notifications.enabled
        && outcome.detection.unusual()
    {
        if wait_notification {
            notify_detection(&outcome.detection, config_path);
        } else {
            let detection = outcome.detection.clone();
            let config_path = config_path.to_path_buf();
            std::thread::spawn(move || notify_detection(&detection, &config_path));
        }
    }
    Ok(outcome)
}

/// Fichiers produits par une capture de la page d'absences.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptureOutcome {
    /// HTML enregistre.
    pub html: PathBuf,
    /// Metadonnees de la capture.
    pub metadata: PathBuf,
    /// URL de la page au moment de la capture.
    pub url: String,
}

/// Ouvre un navigateur visible, laisse le mainteneur se connecter et capturer
/// la page d'absences. La capture reste locale : elle peut contenir des donnees
/// personnelles et ne doit jamais etre committee.
pub fn capture_page(config: &Config, output: &Path) -> Result<CaptureOutcome, String> {
    fs::create_dir_all(output).map_err(|error| {
        format!(
            "dossier de capture inutilisable ({}) : {error}",
            output.display()
        )
    })?;
    let executable = if let Some(configured) = &config.watcher.executable_path {
        let path = PathBuf::from(configured);
        if !path.is_file() {
            return Err(format!("executable_path introuvable : {}", path.display()));
        }
        path
    } else {
        checkmate_browser::download::ensure(&crate::paths::default_chromium_dir())
            .map_err(|error| error.0)?
    };
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|error| format!("moteur asynchrone indisponible : {error}"))?;
    runtime.block_on(async {
        let browser = BrowserSession::open(&LaunchOptions {
            executable,
            profile_dir: config.watcher.profile_dir.clone(),
            headless: false,
        })
        .await
        .map_err(|error| error.0)?;
        let page = &browser.page;
        session::navigate(page, &config.cesar.login_url())
            .await
            .map_err(|error| error.0)?;
        println!(
            "Connecte-toi à CESAR, ouvre la page « Mes Absences », puis appuie sur Entrée ici."
        );
        println!("La capture peut contenir des données personnelles : ne la commite jamais.");
        io::stdout().flush().ok();
        tokio::task::spawn_blocking(|| {
            let mut line = String::new();
            io::stdin().read_line(&mut line).map(|_| ())
        })
        .await
        .map_err(|error| format!("attente du terminal interrompue : {error}"))?
        .map_err(|error| format!("lecture du terminal impossible : {error}"))?;
        let value = session::evaluate(
            page,
            "function() { return document.documentElement.outerHTML; }",
            Vec::new(),
        )
        .await
        .map_err(|error| error.0)?;
        let html = value
            .as_str()
            .ok_or_else(|| "page CESAR vide, rien n'a été capturé".to_owned())?;
        let url = session::current_url(page).await;
        let html_path = output.join("absences.html");
        let metadata_path = output.join("capture.json");
        write_private(&html_path, html).map_err(|error| {
            format!(
                "écriture de la capture impossible ({}) : {error}",
                html_path.display()
            )
        })?;
        let metadata = json!({
            "url": url,
            "captured_at": now_iso(),
            "marker": config.veille.absences_marker,
        });
        write_private(
            &metadata_path,
            &serde_json::to_string_pretty(&metadata).unwrap_or_default(),
        )
        .map_err(|error| {
            format!(
                "écriture des métadonnées impossible ({}) : {error}",
                metadata_path.display()
            )
        })?;
        browser.close().await;
        Ok(CaptureOutcome {
            html: html_path,
            metadata: metadata_path,
            url,
        })
    })
}

/// Envoie la notification de resume avec l'action d'ouverture de la veille.
///
/// Bloquant : attend l'action ou la fermeture de la notification. Les appelants
/// qui doivent rester disponibles lancent cet appel dans un thread.
pub fn notify_detection(detection: &Detection, config_path: &Path) {
    let count = detection.findings.len();
    let title = match count {
        1 => "1 absence inhabituelle".to_owned(),
        count => format!("{count} absences inhabituelles"),
    };
    let mut items = detection
        .findings
        .iter()
        .map(|finding| format!("{} à {}", finding.course, finding.start))
        .collect::<Vec<_>>();
    if items.len() > 4 {
        items.truncate(4);
        items.push(format!("et {} autres", count.saturating_sub(4)));
    }
    let body = format!(
        "{}. Ouvre la veille pour confirmer ou marquer ces absences comme prévues.",
        items.join(", ")
    );
    let notice = Notice::new(title, body)
        .with_urgency(NoticeUrgency::Normal)
        .with_action("open-veille", "Ouvrir la veille")
        .with_config_path(config_path);
    let _ = notify::send_and_wait(&notice);
}

/// Instant local ISO, sans dependance a l'horloge de `checkmate-core`.
#[must_use]
pub fn now_iso() -> String {
    let moment =
        time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
    moment
        .format(&format_description!(
            "[year]-[month]-[day]T[hour]:[minute]:[second]"
        ))
        .unwrap_or_default()
}

/// Date locale du jour.
#[must_use]
pub fn today() -> Date {
    time::OffsetDateTime::now_local()
        .unwrap_or_else(|_| time::OffsetDateTime::now_utc())
        .date()
}

/// Chemin de l'historique pour une configuration.
#[must_use]
pub fn history_path(config: &Config) -> &Path {
    &config.watcher.history_file
}

fn write_private(path: &Path, content: &str) -> io::Result<()> {
    fs::write(path, content)?;
    restrict_permissions(path)
}

#[cfg(unix)]
fn restrict_permissions(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let mut permissions = fs::metadata(path)?.permissions();
    permissions.set_mode(0o600);
    fs::set_permissions(path, permissions)
}

#[cfg(not(unix))]
#[allow(clippy::unnecessary_wraps)]
fn restrict_permissions(_path: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::path::PathBuf;

    use checkmate_core::absence::{DayRecord, LessonStatus};
    use checkmate_core::config::{DefaultPaths, default_config};
    use time::macros::date;

    use super::*;

    fn directory(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("checkmate-veille-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("dossier");
        path
    }

    fn config_with_history(dir: &Path) -> Config {
        let mut paths = DefaultPaths::placeholder();
        paths.history_file = dir.join("history.json");
        let mut config = default_config(&paths, "1.0.0-rc.7");
        config.watcher.history_file = paths.history_file;
        config
    }

    fn lesson(course: &str, start: &str, status: LessonStatus) -> Lesson {
        Lesson {
            start: start.to_owned(),
            end: "11:00".to_owned(),
            course: course.to_owned(),
            room: None,
            status,
        }
    }

    #[test]
    fn enregistre_et_detecte_une_journee() {
        let dir = directory("check");
        let config = config_with_history(&dir);
        let mut history = HistoryStore::open(&config.watcher.history_file);
        for weeks in 1..=8 {
            let day = date!(2026 - 12 - 09) - time::Duration::weeks(weeks);
            history
                .record_day(
                    day,
                    DayRecord {
                        lessons: vec![lesson("Anglais", "10:00", LessonStatus::Present)],
                        source: "test".to_owned(),
                        fetched_at: None,
                    },
                    None,
                )
                .expect("reference");
        }
        let outcome = check_with_source(
            &config,
            date!(2026 - 12 - 09),
            date!(2026 - 12 - 09),
            "2026-12-09T19:00:00",
            "test",
            true,
            |_| Ok(vec![lesson("Anglais", "10:00", LessonStatus::Absent)]),
        )
        .expect("controle");
        assert!(outcome.detection.unusual());
        assert_eq!(outcome.detection.findings.len(), 1);
        let reloaded = HistoryStore::open(&config.watcher.history_file);
        assert_eq!(reloaded.last_check_date(), Some(date!(2026 - 12 - 09)));
        assert_eq!(
            reloaded
                .history()
                .day(date!(2026 - 12 - 09))
                .expect("journee")
                .source,
            "test"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn une_source_en_erreur_ne_touche_pas_l_historique() {
        let dir = directory("source-error");
        let config = config_with_history(&dir);
        let error = check_with_source(
            &config,
            date!(2026 - 12 - 09),
            date!(2026 - 12 - 10),
            "2026-12-09T19:00:00",
            "test",
            true,
            |_| Err("CESAR indisponible".to_owned()),
        )
        .expect_err("erreur");
        assert!(error.contains("CESAR"));
        assert!(!config.watcher.history_file.exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn un_controle_retroactif_ne_deplace_pas_le_dernier_controle() {
        let dir = directory("retroactive");
        let config = config_with_history(&dir);
        let mut history = HistoryStore::open(&config.watcher.history_file);
        history
            .record_day(
                date!(2026 - 12 - 09),
                DayRecord {
                    lessons: vec![lesson("Anglais", "10:00", LessonStatus::Present)],
                    source: "test".to_owned(),
                    fetched_at: None,
                },
                None,
            )
            .expect("journee recente");
        let outcome = check_with_source(
            &config,
            date!(2024 - 01 - 01),
            date!(2026 - 12 - 10),
            "2026-12-10T19:00:00",
            "test",
            true,
            |_| Ok(vec![lesson("Anglais", "10:00", LessonStatus::Absent)]),
        )
        .expect("controle retroactif");
        assert_eq!(outcome.date, date!(2024 - 01 - 01));
        let reloaded = HistoryStore::open(&config.watcher.history_file);
        assert_eq!(reloaded.last_check_date(), Some(date!(2026 - 12 - 10)));
        assert!(reloaded.history().day(date!(2026 - 12 - 09)).is_some());

        check_with_source(
            &config,
            date!(2026 - 12 - 20),
            date!(2026 - 12 - 10),
            "2026-12-10T19:05:00",
            "test",
            true,
            |_| Ok(vec![lesson("Anglais", "10:00", LessonStatus::Present)]),
        )
        .expect("controle futur");
        let reloaded = HistoryStore::open(&config.watcher.history_file);
        assert_eq!(reloaded.last_check_date(), Some(date!(2026 - 12 - 10)));
        assert!(reloaded.history().day(date!(2026 - 12 - 20)).is_some());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn un_dry_run_ne_modifie_pas_l_historique() {
        let dir = directory("dry-run");
        let config = config_with_history(&dir);
        let mut store = HistoryStore::open(&config.watcher.history_file);
        store
            .set_last_check(date!(2026 - 12 - 08), "2026-12-08T19:00:00")
            .expect("controle precedent");
        let before = store.history().clone();
        let outcome = check_with_source(
            &config,
            date!(2026 - 12 - 09),
            date!(2026 - 12 - 10),
            "2026-12-10T19:00:00",
            "test",
            false,
            |_| Ok(vec![lesson("Anglais", "10:00", LessonStatus::Absent)]),
        )
        .expect("dry-run");
        assert_eq!(outcome.lessons.len(), 1);
        let reloaded = HistoryStore::open(&config.watcher.history_file);
        assert_eq!(reloaded.history(), &before);
        let _ = fs::remove_dir_all(&dir);
    }

    fn respond(stream: &mut std::net::TcpStream, status: u16, extra: &str, body: &str) {
        let response = format!(
            "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\r\n{body}",
            body.len()
        );
        let _ = stream.write_all(response.as_bytes());
    }

    fn read_request(stream: &mut std::net::TcpStream) -> (String, String, String) {
        let mut buffer = Vec::new();
        let mut chunk = [0_u8; 1024];
        while let Ok(read) = stream.read(&mut chunk) {
            if read == 0 {
                break;
            }
            buffer.extend_from_slice(&chunk[..read]);
            let text = String::from_utf8_lossy(&buffer);
            if let Some(header_end) = text.find("\r\n\r\n") {
                let length = text[..header_end]
                    .lines()
                    .find_map(|line| {
                        line.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|value| value.trim().parse::<usize>().unwrap_or(0))
                    })
                    .unwrap_or(0);
                if buffer.len() >= header_end + 4 + length {
                    break;
                }
            }
        }
        let text = String::from_utf8_lossy(&buffer).into_owned();
        let (head, body) = text.split_once("\r\n\r\n").unwrap_or((text.as_str(), ""));
        let request_line = head.lines().next().unwrap_or_default().to_owned();
        let headers = head.lines().skip(1).collect::<Vec<_>>().join("\n");
        (request_line, headers, body.to_owned())
    }

    fn config_for_server(port: u16, dir: &Path) -> Config {
        let mut config = config_with_history(dir);
        config.cesar.base_url = format!("http://127.0.0.1:{port}");
        config.cesar.username = "eleve".to_owned();
        config.cesar.password = "secret".to_owned();
        config.watcher.http_cookies_file = dir.join("http-cookies.json");
        config.veille.notify = false;
        config
    }

    #[cfg(unix)]
    #[test]
    fn la_capture_est_ecrite_en_0600() {
        use std::os::unix::fs::PermissionsExt;

        let dir = directory("capture-private");
        let path = dir.join("absences.html");
        write_private(&path, "<html></html>").expect("ecriture");
        let mode = fs::metadata(&path).expect("metadata").permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn un_echec_du_calendrier_ne_marque_pas_la_journee() {
        let dir = directory("calendar-error");
        let listener = TcpListener::bind("127.0.0.1:0").expect("ecoute");
        let port = listener.local_addr().expect("adresse").port();
        let server = std::thread::spawn(move || {
            for _ in 0..5 {
                let (mut stream, _) = listener.accept().expect("connexion");
                let (line, _headers, _body) = read_request(&mut stream);
                if line.starts_with("GET /connexion") {
                    respond(
                        &mut stream,
                        200,
                        "",
                        r#"<form><input name="_csrf_token" value="tok"></form>"#,
                    );
                } else if line.starts_with("POST /connexion") {
                    respond(
                        &mut stream,
                        303,
                        "Location: /\r\nSet-Cookie: PHPSESSID=abc; Path=/; HttpOnly; SameSite=Lax\r\n",
                        "",
                    );
                } else if line.starts_with("GET /mes-absences") {
                    respond(
                        &mut stream,
                        200,
                        "",
                        r#"<div data-checkmate-absences-value="[{&quot;start&quot;:&quot;10:00&quot;,&quot;end&quot;:&quot;11:00&quot;,&quot;course&quot;:&quot;Anglais&quot;,&quot;status&quot;:&quot;absent&quot;}]"></div>"#,
                    );
                } else {
                    respond(&mut stream, 200, "", "<html>accueil</html>");
                }
            }
        });
        let config = config_for_server(port, &dir);
        let config_path = dir.join("config.toml");
        let error = check(&config, &config_path, date!(2026 - 12 - 09), true)
            .expect_err("calendrier illisible");
        assert!(error.contains("calendrier"), "erreur inattendue : {error}");
        assert!(!config.watcher.history_file.exists());
        server.join().expect("serveur");
        let _ = fs::remove_dir_all(&dir);
    }
}
