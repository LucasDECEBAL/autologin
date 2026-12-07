//! Telechargement de Chrome for Testing, epingle et verifie par empreinte.
//!
//! Le binaire ne depend d'aucun navigateur systeme et d'aucun Playwright. Au
//! premier lancement, l'archive de la version epinglee est telechargee en
//! HTTPS, reprise apres une coupure, verifiee par SHA-256 puis extraite sous
//! `chromium/<version>/`. Une archive corrompue est supprimee, jamais utilisee.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use fs2::FileExt;
use sha2::{Digest, Sha256};

use crate::error::BrowserError;

/// Version epinglee dans le binaire. Toute montee est un commit dedie.
pub const CHROMIUM_VERSION: &str = "158.0.8127.88";

const DOWNLOAD_BASE: &str = "https://storage.googleapis.com/chrome-for-testing-public";

/// Taille minimale libre exigee avant de telecharger, au-dela de l'archive.
const DISK_MARGIN: u64 = 128 * 1024 * 1024;

/// Archive et executable d'une plateforme.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub platform: String,
    pub url: String,
    pub sha256: String,
    pub archive: String,
    pub executable: String,
}

impl Release {
    /// Nom du dossier d'installation, unique par version.
    #[must_use]
    pub fn directory_name(&self) -> String {
        self.version.clone()
    }
}

struct Pinned {
    platform: &'static str,
    sha256: &'static str,
    executable: &'static str,
}

const fn platform() -> Option<Pinned> {
    if cfg!(target_os = "linux") && cfg!(target_arch = "x86_64") {
        Some(Pinned {
            platform: "linux64",
            sha256: "59e3b43f8b3aaa292238fbdcfb36a93127debd53e212510dcdc2cc8812b4b57e",
            executable: "chrome-linux64/chrome",
        })
    } else if cfg!(target_os = "linux") && cfg!(target_arch = "aarch64") {
        Some(Pinned {
            platform: "linux-arm64",
            sha256: "91669b5de79af808d498037dd974e4b09461776a1b5240b3bb656abd17e5d3ab",
            executable: "chrome-linux-arm64/chrome",
        })
    } else if cfg!(target_os = "windows") && cfg!(target_arch = "x86_64") {
        Some(Pinned {
            platform: "win64",
            sha256: "fda73ca9ffc7f02c5c85165cb472152540a76a7cecd8ec11314ea781e4454109",
            executable: "chrome-win64/chrome.exe",
        })
    } else if cfg!(target_os = "macos") && cfg!(target_arch = "aarch64") {
        Some(Pinned {
            platform: "mac-arm64",
            sha256: "6caf16b007aafaf6d4a4db252262be8ebbf0d91a2af005257e388996dbe463d6",
            executable: "chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing",
        })
    } else if cfg!(target_os = "macos") && cfg!(target_arch = "x86_64") {
        Some(Pinned {
            platform: "mac-x64",
            sha256: "4529a2bdbea10cf69f79b8b0ff43a5a23e8dc8b033da85cbe873afb81855579a",
            executable: "chrome-mac-x64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing",
        })
    } else {
        None
    }
}

/// Version epinglee pour la plateforme courante.
pub fn pinned() -> Result<Release, BrowserError> {
    let pinned = platform().ok_or_else(|| {
        BrowserError::new(format!(
            "Chromium {CHROMIUM_VERSION} n'est pas epingle pour {} {} : \
             renseigner [watcher] executable_path.",
            std::env::consts::OS,
            std::env::consts::ARCH
        ))
    })?;
    let archive = format!("chrome-{}.zip", pinned.platform);
    Ok(Release {
        version: CHROMIUM_VERSION.to_owned(),
        platform: pinned.platform.to_owned(),
        url: format!(
            "{DOWNLOAD_BASE}/{CHROMIUM_VERSION}/{}/{archive}",
            pinned.platform
        ),
        sha256: pinned.sha256.to_owned(),
        archive: archive.clone(),
        executable: pinned.executable.to_owned(),
    })
}

/// Installe la version epinglee si besoin et rend le chemin de l'executable.
pub fn ensure(root: &Path) -> Result<PathBuf, BrowserError> {
    ensure_release(root, &pinned()?, &mut |_, _| {})
}

/// Chemin de la version epinglee si elle est deja installee, sans telecharger.
pub fn installed(root: &Path) -> Result<Option<PathBuf>, BrowserError> {
    let release = pinned()?;
    let executable = root
        .join(release.directory_name())
        .join(&release.executable);
    Ok(executable_ready(&executable).then_some(executable))
}

/// Installe une release donnee, avec progression optionnelle.
pub fn ensure_release(
    root: &Path,
    release: &Release,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<PathBuf, BrowserError> {
    let install = root.join(release.directory_name());
    let executable = install.join(&release.executable);
    if executable_ready(&executable) {
        return Ok(executable);
    }
    fs::create_dir_all(root).map_err(|error| clean_error(release, root, &error))?;
    let _lock = install_lock(root, release)?;
    if executable_ready(&executable) {
        return Ok(executable);
    }
    let archive = root.join(format!("{}.part", release.archive));
    download(
        &release.url,
        &archive,
        &release.sha256,
        release,
        root,
        progress,
    )?;
    for _ in 0..2 {
        extract(&archive, &install, release, root)?;
        if executable_ready(&executable) {
            remove_quietly(&archive);
            return Ok(executable);
        }
        remove_dir_quietly(&install);
    }
    Err(BrowserError::new(format!(
        "archive Chromium {} extraite mais {} reste absent. L'archive verifiee est conservee \
         dans {} pour un nouvel essai ; verifier l'espace disque puis relancer.",
        release.version,
        executable.display(),
        archive.display()
    )))
}

fn executable_ready(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|metadata| metadata.is_file() && metadata.len() > 0)
}

fn install_lock(root: &Path, release: &Release) -> Result<File, BrowserError> {
    let path = root.join(".install.lock");
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(&path)
        .map_err(|error| clean_error(release, root, &error))?;
    file.lock_exclusive()
        .map_err(|error| clean_error(release, root, &error))?;
    Ok(file)
}

fn clean_error(release: &Release, root: &Path, error: &io::Error) -> BrowserError {
    BrowserError::new(format!(
        "Chromium {} introuvable et installation impossible : {error}. \
         Verifier la connexion, liberer de l'espace dans {}, puis relancer. \
         Une version locale peut etre indiquee par [watcher] executable_path.",
        release.version,
        root.display()
    ))
}

fn download(
    url: &str,
    target: &Path,
    expected: &str,
    release: &Release,
    root: &Path,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<(), BrowserError> {
    let existing = target.metadata().map_or(0, |metadata| metadata.len());
    if existing == 0 {
        remove_quietly(target);
    }
    stream(url, target, existing, release, root, progress)?;
    let actual = hash_file(target).map_err(|error| clean_error(release, root, &error))?;
    if actual != expected {
        remove_quietly(target);
        return Err(BrowserError::new(format!(
            "archive Chromium {} corrompue (SHA-256 {actual} au lieu de {expected}) : \
             telechargement supprime, relancer pour reprendre.",
            release.version
        )));
    }
    Ok(())
}

fn stream(
    url: &str,
    target: &Path,
    offset: u64,
    release: &Release,
    root: &Path,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<(), BrowserError> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(120)))
        .build()
        .into();
    let mut request = agent.get(url).header("User-Agent", "CheckMate");
    if offset > 0 {
        request = request.header("Range", &format!("bytes={offset}-"));
    }
    let mut response = request
        .call()
        .map_err(|error| network_error(release, root, &error.to_string()))?;
    let status = response.status().as_u16();
    let mut written = if status == 206 { offset } else { 0 };
    if status == 200 {
        written = 0;
    } else if status != 206 && !(status == 416 && offset > 0) {
        return Err(BrowserError::new(format!(
            "téléchargement Chromium {} refusé (HTTP {status}). Réessayer plus tard.",
            release.version
        )));
    }
    let total = content_length(&response, written);
    if status != 416 {
        let mut file = open_append(target, written)?;
        check_space(root, written, total, release)?;
        copy_body(&mut response, &mut file, written, total, progress)?;
    }
    Ok(())
}

fn content_length(response: &ureq::http::Response<ureq::Body>, offset: u64) -> Option<u64> {
    let value = response.headers().get("content-range")?;
    let text = value.to_str().ok()?;
    let total = text.rsplit('/').next()?.trim();
    total.parse::<u64>().ok().or(Some(offset))
}

fn open_append(target: &Path, offset: u64) -> Result<File, BrowserError> {
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(offset == 0)
        .open(target)
        .map_err(|error| BrowserError::new(format!("ecriture impossible : {error}")))?;
    file.seek(SeekFrom::Start(offset))
        .map_err(|error| BrowserError::new(format!("reprise impossible : {error}")))?;
    Ok(file)
}

fn check_space(
    root: &Path,
    written: u64,
    total: Option<u64>,
    release: &Release,
) -> Result<(), BrowserError> {
    let remaining = total.map_or(0, |total| total.saturating_sub(written));
    let needed = remaining + DISK_MARGIN;
    let free = fs2::available_space(root).unwrap_or(u64::MAX);
    if free < needed {
        return Err(BrowserError::new(format!(
            "espace insuffisant pour Chromium {} : {needed} octets requis, {free} libres dans {}.",
            release.version,
            root.display()
        )));
    }
    Ok(())
}

fn copy_body(
    response: &mut ureq::http::Response<ureq::Body>,
    file: &mut File,
    written: u64,
    total: Option<u64>,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<(), BrowserError> {
    let mut reader = response.body_mut().as_reader();
    let mut buffer = vec![0_u8; 64 * 1024];
    let mut done = written;
    loop {
        let read = reader
            .read(&mut buffer)
            .map_err(|error| BrowserError::new(format!("telechargement interrompu : {error}")))?;
        if read == 0 {
            return Ok(());
        }
        file.write_all(&buffer[..read])
            .map_err(|error| BrowserError::new(format!("ecriture impossible : {error}")))?;
        done += read as u64;
        progress(done, total);
    }
}

fn network_error(release: &Release, root: &Path, detail: &str) -> BrowserError {
    BrowserError::new(format!(
        "telechargement Chromium {} impossible : {detail}. \
         La reprise garde l'archive dans {} ; relancer quand le reseau revient.",
        release.version,
        root.display()
    ))
}

fn hash_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(to_hex(hasher.finalize()))
}

fn to_hex(bytes: impl AsRef<[u8]>) -> String {
    use std::fmt::Write as _;
    let mut text = String::with_capacity(bytes.as_ref().len() * 2);
    for byte in bytes.as_ref() {
        let _ = write!(text, "{byte:02x}");
    }
    text
}

fn extract(
    archive: &Path,
    install: &Path,
    release: &Release,
    root: &Path,
) -> Result<(), BrowserError> {
    let staging = root.join(format!("{}.extract", release.directory_name()));
    remove_dir_quietly(&staging);
    fs::create_dir_all(&staging).map_err(|error| clean_error(release, root, &error))?;
    unzip(archive, &staging).map_err(|error| clean_error(release, root, &error))?;
    remove_dir_quietly(install);
    fs::rename(&staging, install).map_err(|error| clean_error(release, root, &error))?;
    Ok(())
}

fn unzip(archive: &Path, destination: &Path) -> io::Result<()> {
    let file = File::open(archive)?;
    let mut zip = zip::ZipArchive::new(file)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    for index in 0..zip.len() {
        let mut entry = zip
            .by_index(index)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        let Some(relative) = entry.enclosed_name() else {
            continue;
        };
        let target = destination.join(relative);
        if entry.is_dir() {
            fs::create_dir_all(&target)?;
        } else {
            write_entry(&mut entry, &target)?;
        }
        apply_mode(&target, entry.unix_mode());
    }
    Ok(())
}

fn write_entry<R: Read + ?Sized>(
    entry: &mut zip::read::ZipFile<'_, R>,
    target: &Path,
) -> io::Result<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = File::create(target)?;
    io::copy(entry, &mut file)?;
    Ok(())
}

#[cfg(unix)]
fn apply_mode(path: &Path, mode: Option<u32>) {
    use std::os::unix::fs::PermissionsExt;
    if let Some(mode) = mode {
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
    }
}

#[cfg(not(unix))]
fn apply_mode(_path: &Path, _mode: Option<u32>) {}

fn remove_quietly(path: &Path) {
    let _ = fs::remove_file(path);
}

fn remove_dir_quietly(path: &Path) {
    let _ = fs::remove_dir_all(path);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn archive(executable: &str, content: &[u8]) -> Vec<u8> {
        let mut buffer = std::io::Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut buffer);
            let options = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
            writer.start_file(executable, options).expect("entree");
            writer.write_all(content).expect("contenu");
            writer.finish().expect("archive");
        }
        buffer.into_inner()
    }

    fn serve(payload: Vec<u8>, range: bool) -> (u16, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("ecoute");
        let port = listener.local_addr().expect("adresse").port();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("connexion");
            let mut head = [0_u8; 2048];
            let read = stream.read(&mut head).unwrap_or(0);
            let text = String::from_utf8_lossy(&head[..read]).to_string();
            let start = text
                .lines()
                .find_map(|line| {
                    line.to_ascii_lowercase()
                        .strip_prefix("range: bytes=")
                        .and_then(|rest| rest.split('-').next())
                        .and_then(|value| value.parse::<usize>().ok())
                })
                .unwrap_or(0);
            let start = if range { start } else { 0 };
            let body = &payload[start..];
            let mut response = if start > 0 {
                format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\n\
                     Content-Range: bytes {start}-{}/{}\r\nConnection: close\r\n\r\n",
                    body.len(),
                    payload.len() - 1,
                    payload.len()
                )
            } else {
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
            }
            .into_bytes();
            response.extend_from_slice(body);
            let _ = stream.write_all(&response);
        });
        (port, handle)
    }

    fn release(port: u16, sha256: String, executable: &str) -> Release {
        Release {
            version: "1.2.3".to_owned(),
            platform: "test".to_owned(),
            url: format!("http://127.0.0.1:{port}/chrome-test.zip"),
            sha256,
            archive: "chrome-test.zip".to_owned(),
            executable: executable.to_owned(),
        }
    }

    fn digest(payload: &[u8]) -> String {
        to_hex(Sha256::digest(payload))
    }

    #[test]
    fn epingle_la_plateforme_courante() {
        if cfg!(any(
            target_os = "linux",
            target_os = "windows",
            target_os = "macos"
        )) {
            let release = pinned().expect("version epinglee");
            assert_eq!(release.version, CHROMIUM_VERSION);
            assert_eq!(release.sha256.len(), 64);
            assert!(release.url.starts_with("https://"));
        }
    }

    #[test]
    fn epingle_le_bon_sous_dossier_linux() {
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        assert_eq!(
            pinned().expect("version").executable,
            "chrome-linux64/chrome"
        );
        #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
        assert_eq!(
            pinned().expect("version").executable,
            "chrome-linux-arm64/chrome"
        );
    }

    #[test]
    fn installe_et_verifie_une_archive() {
        let payload = archive("chrome", b"#!/bin/sh\necho ok\n");
        let (port, server) = serve(payload.clone(), false);
        let dir = std::env::temp_dir().join(format!("checkmate-dl-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let release = release(port, digest(&payload), "chrome");
        let executable = ensure_release(&dir, &release, &mut |_, _| {}).expect("installation");
        assert_eq!(
            fs::read(&executable).expect("contenu"),
            b"#!/bin/sh\necho ok\n"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&executable)
                .expect("mode")
                .permissions()
                .mode();
            assert_eq!(mode & 0o111, 0o111);
        }
        assert!(!dir.join("chrome-test.zip.part").exists());
        server.join().expect("serveur");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reprend_une_archive_partielle() {
        let payload = archive("chrome", b"contenu complet");
        let (port, server) = serve(payload.clone(), true);
        let dir = std::env::temp_dir().join(format!("checkmate-dlr-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("dossier");
        fs::write(dir.join("chrome-test.zip.part"), &payload[..10]).expect("partiel");
        let release = release(port, digest(&payload), "chrome");
        ensure_release(&dir, &release, &mut |_, _| {}).expect("reprise");
        server.join().expect("serveur");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn conserve_l_archive_si_l_executable_manque() {
        let payload = archive("autre", b"x");
        let (port, server) = serve(payload.clone(), false);
        let dir = std::env::temp_dir().join(format!("checkmate-dlm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let release = release(port, digest(&payload), "chrome");
        let error = ensure_release(&dir, &release, &mut |_, _| {}).expect_err("executable");
        assert!(error.0.contains("reste absent"));
        assert!(dir.join("chrome-test.zip.part").is_file());
        server.join().expect("serveur");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn refuse_une_empreinte_incorrecte() {
        let payload = archive("chrome", b"x");
        let (port, server) = serve(payload, false);
        let dir = std::env::temp_dir().join(format!("checkmate-dlh-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let release = release(port, "0".repeat(64), "chrome");
        let error = ensure_release(&dir, &release, &mut |_, _| {}).expect_err("empreinte");
        assert!(error.0.contains("corrompue"));
        server.join().expect("serveur");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
