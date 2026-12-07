//! Telechargement verifie et installation detachee d'une mise a jour.
//!
//! Port de `self_update.py` et de la partie telechargement de `updates.py`. Le
//! binaire ne pouvant pas se remplacer pendant qu'il tourne, l'installation est
//! confiee a un processus detache : installeur Inno sous Windows, script bash
//! sous Linux. La migration est installee avant la cible par la politique.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::Duration;

use checkmate_core::config::Config;
use checkmate_core::policy::update_policy;
use checkmate_core::updates::{self, CHECKSUMS_NAME, Release, USER_AGENT};
use sha2::{Digest, Sha256};

use crate::http::{DOWNLOAD_LIMIT, Http};
use crate::releases_io::releases;

pub use crate::releases_io::UpdateError;

/// Drapeaux silencieux de l'installeur Inno.
pub const WINDOWS_FLAGS: [&str; 4] = [
    "/VERYSILENT",
    "/SUPPRESSMSGBOXES",
    "/NORESTART",
    "/CLOSEAPPLICATIONS",
];

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push(char::from(DIGITS[usize::from(byte >> 4)]));
        output.push(char::from(DIGITS[usize::from(byte & 0x0f)]));
    }
    output
}

/// Telecharge un fichier binaire.
pub fn download(client: &Http, url: &str, destination: &Path) -> Result<PathBuf, UpdateError> {
    let (status, body) = client
        .get_bytes(url, "application/octet-stream", USER_AGENT, DOWNLOAD_LIMIT)
        .map_err(|error| UpdateError(format!("telechargement impossible : {error}")))?;
    if !(200..300).contains(&status) {
        return Err(UpdateError(format!(
            "telechargement refuse (statut {status})"
        )));
    }
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| UpdateError(format!("dossier de téléchargement : {error}")))?;
    }
    let mut file = fs::File::create(destination)
        .map_err(|error| UpdateError(format!("écriture du paquet impossible : {error}")))?;
    file.write_all(&body)
        .map_err(|error| UpdateError(format!("écriture du paquet impossible : {error}")))?;
    Ok(destination.to_path_buf())
}

/// Somme SHA256 d'un fichier.
pub fn sha256_file(path: &Path) -> Result<String, UpdateError> {
    let bytes = fs::read(path)
        .map_err(|error| UpdateError(format!("lecture du paquet impossible : {error}")))?;
    Ok(hex(&Sha256::digest(&bytes)))
}

/// Verifie la somme attendue, en refusant une somme absente.
pub fn verify_checksum(
    path: &Path,
    checksums: &BTreeMap<String, String>,
) -> Result<(), UpdateError> {
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let Some(expected) = checksums.get(&name) else {
        return Err(UpdateError(format!("somme absente pour {name}")));
    };
    if &sha256_file(path)? != expected {
        return Err(UpdateError(
            "somme SHA256 invalide, telechargement corrompu".to_owned(),
        ));
    }
    Ok(())
}

/// Telecharge l'archive et verifie sa somme. Rend le chemin local.
pub fn download_update(
    client: &Http,
    release: &Release,
    directory: &Path,
    platform: &str,
) -> Result<PathBuf, UpdateError> {
    let asset = updates::platform_asset(release, platform)
        .ok_or_else(|| UpdateError("aucun paquet pour cette plateforme".to_owned()))?;
    let checksums_asset = release
        .asset(CHECKSUMS_NAME)
        .ok_or_else(|| UpdateError("sommes de controle absentes de la release".to_owned()))?;
    let checksums_path = directory.join(CHECKSUMS_NAME);
    download(client, &checksums_asset.url, &checksums_path)?;
    let checksums =
        updates::parse_checksums(&fs::read_to_string(&checksums_path).unwrap_or_default());
    let target = directory.join(&asset.name);
    download(client, &asset.url, &target)?;
    verify_checksum(&target, &checksums)?;
    Ok(target)
}

fn quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn linux_script(archive: &Path, cleanup: &Path, unit: &str) -> String {
    format!(
        "#!/usr/bin/env bash\n\
         set -u\n\
         sleep 2\n\
         WORK=\"$(mktemp -d)\"\n\
         trap 'rm -rf \"$WORK\"' EXIT\n\
         if [ -n \"${{CHECKMATE_UPDATE_DETACHED:-}}\" ]; then\n\
             systemctl --user stop {unit} >/dev/null 2>&1 || true\n\
         fi\n\
         status=1\n\
         if tar -xzf {archive} -C \"$WORK\"; then\n\
             cd \"$WORK\"/CheckMate-linux-* && ./install.sh\n\
             status=$?\n\
         fi\n\
         systemctl --user start {unit} >/dev/null 2>&1 || true\n\
         if [ \"$status\" -eq 0 ]; then\n\
             rm -rf {cleanup}\n\
         fi\n\
         exit \"$status\"\n",
        unit = unit,
        archive = quote(&archive.to_string_lossy()),
        cleanup = quote(&cleanup.to_string_lossy()),
    )
}

fn write_script(archive: &Path, cleanup: &Path) -> Result<PathBuf, UpdateError> {
    let path = std::env::temp_dir().join(format!("checkmate-update-{}.sh", std::process::id()));
    fs::write(
        &path,
        linux_script(archive, cleanup, crate::autostart::UNIT_NAME),
    )
    .map_err(|error| UpdateError(format!("écriture du script impossible : {error}")))?;
    restrict_mode(&path, 0o700);
    Ok(path)
}

fn restrict_mode(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(metadata) = fs::metadata(path) {
            let mut permissions = metadata.permissions();
            permissions.set_mode(mode);
            let _ = fs::set_permissions(path, permissions);
        }
    }
    #[cfg(not(unix))]
    {
        let _ = (path, mode);
    }
}

fn detached(command: &mut Command) -> std::io::Result<std::process::Child> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
}

fn unit_state(unit: &str) -> Option<String> {
    let output = Command::new("systemctl")
        .args(["--user", "show", "--property=ActiveState", "--value", unit])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn unit_active(unit: &str) -> bool {
    for attempt in 0..5 {
        match unit_state(unit) {
            None => return false,
            Some(state) if state == "active" || state == "activating" => return true,
            Some(state) if (state == "inactive" || state == "failed") && attempt >= 1 => {
                return false;
            }
            Some(_) => sleep(Duration::from_millis(200)),
        }
    }
    false
}

fn spawn_systemd(script: &Path) -> bool {
    if which("systemd-run").is_none() {
        return false;
    }
    let unit = format!("checkmate-update-{}", std::process::id());
    let mut command = Command::new("systemd-run");
    command.args([
        "--user",
        "--collect",
        "--quiet",
        &format!("--unit={unit}"),
        "--description=Installation d'une mise à jour CheckMate",
        "--setenv=CHECKMATE_UPDATE_DETACHED=1",
        "/bin/bash",
        &script.to_string_lossy(),
    ]);
    if detached(&mut command).is_err() {
        return false;
    }
    unit_active(&unit)
}

fn spawn_detached_session(script: &Path) -> Result<(), UpdateError> {
    if let Some(setsid) = which("setsid") {
        let mut command = Command::new(setsid);
        command.args(["/bin/bash", &script.to_string_lossy()]);
        detached(&mut command)
            .map(|_| ())
            .map_err(|error| UpdateError(format!("lancement detache impossible : {error}")))
    } else {
        let mut command = Command::new("/bin/bash");
        command.arg(script);
        detached(&mut command)
            .map(|_| ())
            .map_err(|error| UpdateError(format!("lancement detache impossible : {error}")))
    }
}

fn which(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|directory| directory.join(name))
        .find(|candidate| candidate.is_file())
}

#[cfg(target_os = "windows")]
fn install_windows(archive: &Path) -> Result<(), UpdateError> {
    use std::os::windows::process::CommandExt;
    let mut command = Command::new(archive);
    command.args(WINDOWS_FLAGS);
    command.creation_flags(0x0000_0008 | 0x0000_0200);
    detached(&mut command)
        .map(|_| ())
        .map_err(|error| UpdateError(format!("lancement de l'installeur impossible : {error}")))
}

#[cfg(not(target_os = "windows"))]
fn install_windows(_archive: &Path) -> Result<(), UpdateError> {
    Err(UpdateError(
        "mise à jour automatique indisponible sur ce système".to_owned(),
    ))
}

/// Lance l'installation en arriere-plan puis rend la main.
pub fn install(archive: &Path, cleanup: Option<&Path>) -> Result<(), UpdateError> {
    if !archive.is_file() {
        return Err(UpdateError("paquet de mise à jour introuvable".to_owned()));
    }
    if cfg!(target_os = "windows") {
        return install_windows(archive);
    }
    if !cfg!(target_os = "linux") {
        return Err(UpdateError(
            "mise à jour automatique indisponible sur ce système".to_owned(),
        ));
    }
    let cleanup = cleanup.unwrap_or(archive.parent().unwrap_or(archive));
    let script = write_script(archive, cleanup)?;
    if spawn_systemd(&script) {
        return Ok(());
    }
    spawn_detached_session(&script)
}

/// Prepare la migration prioritaire ou la derniere version.
pub fn prepare(
    config: &Config,
    client: &Http,
    cache_path: &Path,
) -> Result<(Release, PathBuf), UpdateError> {
    let releases = releases(client, cache_path)?;
    let policy = update_policy(checkmate_core::VERSION, &config.updates.channel, &releases);
    let release = policy.install_target().cloned().ok_or_else(|| {
        UpdateError(format!(
            "CheckMate {} est déjà à jour",
            checkmate_core::VERSION
        ))
    })?;
    let directory = crate::paths::default_update_dir().join(release.version_text());
    let archive = download_update(client, &release, &directory, std::env::consts::OS)?;
    Ok((release, archive))
}

/// Prepare puis installe, en rendant la version cible.
pub fn update_now(
    config: &Config,
    client: &Http,
    cache_path: &Path,
) -> Result<String, UpdateError> {
    let (release, archive) = prepare(config, client, cache_path)?;
    install(&archive, None)?;
    Ok(release.version_text())
}

#[cfg(test)]
mod tests {
    use super::*;
    use checkmate_core::updates::{Asset, Release, parse_version};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn temp_dir(name: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!(
            "checkmate-update-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos())
        ));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("dossier");
        directory
    }

    fn release(tag: &str, prerelease: bool) -> Release {
        Release {
            tag: tag.to_owned(),
            version: parse_version(tag).expect("version"),
            url: format!("https://example.com/{tag}"),
            name: tag.to_owned(),
            prerelease,
            downloads: 0,
            assets: Vec::new(),
            migration_reason: None,
            required_reason: None,
            markers_declared: false,
            teaser: None,
        }
    }

    fn serve_routes(routes: Vec<(String, Vec<u8>)>) -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("ecoute locale");
        let address = listener.local_addr().expect("adresse locale");
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_thread = Arc::clone(&hits);
        std::thread::spawn(move || {
            for _ in 0..routes.len() {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut request = [0_u8; 4096];
                let size = stream.read(&mut request).unwrap_or(0);
                let request_text = String::from_utf8_lossy(&request[..size]);
                let path = request_text
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("/");
                let payload = routes
                    .iter()
                    .find(|(route, _)| route == path)
                    .map_or_else(|| b"missing".to_vec(), |(_, body)| body.clone());
                let status = if routes.iter().any(|(route, _)| route == path) {
                    "200 OK"
                } else {
                    "404 Not Found"
                };
                let header = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    payload.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&payload);
                hits_thread.fetch_add(1, Ordering::SeqCst);
            }
        });
        (format!("http://{address}"), hits)
    }

    #[test]
    fn verifie_les_sommes() {
        let directory = temp_dir("sha");
        let path = directory.join("paquet.bin");
        fs::write(&path, b"contenu").expect("ecriture");
        let digest = hex(&Sha256::digest(b"contenu"));
        let mut checksums = BTreeMap::new();
        checksums.insert("paquet.bin".to_owned(), digest);
        verify_checksum(&path, &checksums).expect("somme");
        checksums.insert("paquet.bin".to_owned(), "0".repeat(64));
        assert!(verify_checksum(&path, &checksums).is_err());
        checksums.clear();
        assert!(verify_checksum(&path, &checksums).is_err());
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn script_linux_echappe_les_chemins() {
        let script = linux_script(
            Path::new("/tmp/a b/archive.tar.gz"),
            Path::new("/tmp/a b"),
            "checkmate-watcher.service",
        );
        assert!(script.contains("'/tmp/a b/archive.tar.gz'"));
        assert!(script.contains("systemctl --user start checkmate-watcher.service"));
    }

    #[test]
    fn telecharge_et_verifie_le_sha256() {
        let directory = temp_dir("dl");
        let archive_name = "CheckMate-linux-1.0.0.tar.gz";
        let archive_body = b"archive-test".to_vec();
        let digest = hex(&Sha256::digest(&archive_body));
        let checksums = format!("{digest}  {archive_name}\n");
        let (base, _hits) = serve_routes(vec![
            (format!("/{CHECKSUMS_NAME}"), checksums.into_bytes()),
            (format!("/{archive_name}"), archive_body.clone()),
        ]);
        let mut item = release("watcher-v1.0.0", false);
        item.assets = vec![
            Asset {
                name: archive_name.to_owned(),
                url: format!("{base}/{archive_name}"),
                size: archive_body.len() as u64,
            },
            Asset {
                name: CHECKSUMS_NAME.to_owned(),
                url: format!("{base}/{CHECKSUMS_NAME}"),
                size: 0,
            },
        ];
        let path = download_update(&Http::default_client(), &item, &directory, "linux")
            .expect("telechargement");
        assert_eq!(fs::read(&path).expect("lecture"), archive_body);
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn refuse_un_sha256_invalide() {
        let directory = temp_dir("badsha");
        let archive_name = "CheckMate-linux-1.0.0.tar.gz";
        let archive_body = b"archive-test".to_vec();
        let checksums = format!("{}  {archive_name}\n", "0".repeat(64));
        let (base, _hits) = serve_routes(vec![
            (format!("/{CHECKSUMS_NAME}"), checksums.into_bytes()),
            (format!("/{archive_name}"), archive_body),
        ]);
        let mut item = release("watcher-v1.0.0", false);
        item.assets = vec![
            Asset {
                name: archive_name.to_owned(),
                url: format!("{base}/{archive_name}"),
                size: 0,
            },
            Asset {
                name: CHECKSUMS_NAME.to_owned(),
                url: format!("{base}/{CHECKSUMS_NAME}"),
                size: 0,
            },
        ];
        let error = download_update(&Http::default_client(), &item, &directory, "linux")
            .expect_err("somme invalide");
        assert!(error.0.contains("SHA256 invalide"));
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn refuse_une_somme_absente() {
        let directory = temp_dir("nosum");
        let archive_name = "CheckMate-linux-1.0.0.tar.gz";
        let (base, _hits) = serve_routes(vec![
            (format!("/{CHECKSUMS_NAME}"), b"".to_vec()),
            (format!("/{archive_name}"), b"archive-test".to_vec()),
        ]);
        let mut item = release("watcher-v1.0.0", false);
        item.assets = vec![
            Asset {
                name: archive_name.to_owned(),
                url: format!("{base}/{archive_name}"),
                size: 0,
            },
            Asset {
                name: CHECKSUMS_NAME.to_owned(),
                url: format!("{base}/{CHECKSUMS_NAME}"),
                size: 0,
            },
        ];
        let error = download_update(&Http::default_client(), &item, &directory, "linux")
            .expect_err("somme absente");
        assert!(error.0.contains("somme absente"));
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn echec_reseau_retourne_une_erreur_sans_paniquer() {
        let directory = temp_dir("netfail");
        let mut item = release("watcher-v1.0.0", false);
        item.assets = vec![
            Asset {
                name: "CheckMate-linux-1.0.0.tar.gz".to_owned(),
                url: "http://127.0.0.1:9/absent.tar.gz".to_owned(),
                size: 0,
            },
            Asset {
                name: CHECKSUMS_NAME.to_owned(),
                url: "http://127.0.0.1:9/SHA256SUMS.txt".to_owned(),
                size: 0,
            },
        ];
        let error = download_update(&Http::default_client(), &item, &directory, "linux")
            .expect_err("reseau indisponible");
        assert_ne!(error.0, "");
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn telecharge_une_beta_avec_sha256() {
        let directory = temp_dir("beta");
        let archive_name = "CheckMate-linux-1.0.0-beta.14.tar.gz";
        let archive_body = b"beta-archive".to_vec();
        let digest = hex(&Sha256::digest(&archive_body));
        let checksums = format!("{digest}  {archive_name}\n");
        let (base, _hits) = serve_routes(vec![
            (format!("/{CHECKSUMS_NAME}"), checksums.into_bytes()),
            (format!("/{archive_name}"), archive_body.clone()),
        ]);
        let mut item = release("watcher-v1.0.0-beta.14", true);
        item.assets = vec![
            Asset {
                name: archive_name.to_owned(),
                url: format!("{base}/{archive_name}"),
                size: archive_body.len() as u64,
            },
            Asset {
                name: CHECKSUMS_NAME.to_owned(),
                url: format!("{base}/{CHECKSUMS_NAME}"),
                size: 0,
            },
        ];
        let path = download_update(&Http::default_client(), &item, &directory, "linux")
            .expect("telechargement beta");
        assert_eq!(fs::read(&path).expect("lecture"), archive_body);
        let _ = fs::remove_dir_all(&directory);
    }
}
