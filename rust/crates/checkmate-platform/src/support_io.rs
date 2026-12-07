//! Paquet de support sans secrets, dans le meme format que Python.
//!
//! L'archive ne contient que `diagnostic.txt`, `config-sans-secrets.toml`,
//! `logs.txt` et les fichiers de `diagnostics/`. Aucun mot de passe, cookie ni
//! signature n'est ecrit. Le nom reste `checkmate-support-<horodatage>.zip`.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use checkmate_core::config::{Config, config_to_toml_string};
use checkmate_core::support::{
    ARCHIVE_CONFIG, ARCHIVE_DIAGNOSTICS, ARCHIVE_LOGS, ARCHIVE_SUMMARY, MAX_DIAGNOSTIC_BYTES,
    bundle_name, log_tail,
};
use time::OffsetDateTime;
use time::macros::format_description;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

/// Construit l'archive et rend son chemin.
pub fn build_support_bundle(
    config: &Config,
    config_path: &Path,
    output: Option<&Path>,
    diagnostics_dir: Option<&Path>,
) -> Result<PathBuf, String> {
    let target = resolve_target(output)?;
    let summary = diagnostics(config, config_path);
    let config_text = config_to_toml_string(config, None, None);
    let log_text = log_tail(&read_log());
    let folder =
        diagnostics_dir.map_or_else(crate::paths::default_diagnostics_dir, Path::to_path_buf);
    write_archive(&target, &summary, &config_text, &log_text, &folder)?;
    Ok(target)
}

fn resolve_target(output: Option<&Path>) -> Result<PathBuf, String> {
    let now = OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc());
    let stamp = now
        .format(&format_description!(
            "[year][month][day]-[hour][minute][second]"
        ))
        .unwrap_or_default();
    let target = output.map_or_else(
        || crate::paths::default_support_dir().join(bundle_name(&stamp)),
        Path::to_path_buf,
    );
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)
            .map_err(|error| format!("dossier de support impossible : {error}"))?;
    }
    Ok(target)
}

fn read_log() -> String {
    let path = crate::paths::default_log_file();
    match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(_) => format!("[aucun log dans {}]", path.display()),
    }
}

fn diagnostics(config: &Config, config_path: &Path) -> String {
    let password = if config.cesar.password.is_empty() {
        "absent"
    } else {
        "present"
    };
    [
        format!("version: {} (build rust)", checkmate_core::VERSION),
        format!("os: {} {}", std::env::consts::OS, std::env::consts::ARCH),
        format!("runtime: rust {}", env!("CARGO_PKG_VERSION")),
        format!("config: {}", config_path.display()),
        format!("mot de passe: {password}"),
        "signature: exclue du paquet".to_owned(),
        format!("trousseau: {}", crate::credentials::keyring_available()),
        format!("demarrage auto: {}", crate::autostart::is_enabled()),
        format!("profil: {}", config.watcher.profile_dir.display()),
        format!("logs: {}", crate::paths::default_log_file().display()),
        format!(
            "diagnostics: {}",
            crate::paths::default_diagnostics_dir().display()
        ),
    ]
    .join("\n")
}

fn write_archive(
    target: &Path,
    summary: &str,
    config_text: &str,
    log_text: &str,
    diagnostics_dir: &Path,
) -> Result<(), String> {
    let file = fs::File::create(target)
        .map_err(|error| format!("creation de l'archive impossible : {error}"))?;
    let mut archive = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let entries = [
        (ARCHIVE_SUMMARY, format!("{summary}\n")),
        (ARCHIVE_CONFIG, config_text.to_owned()),
        (ARCHIVE_LOGS, format!("{log_text}\n")),
    ];
    for (name, content) in entries {
        archive
            .start_file(name, options)
            .map_err(|error| format!("entree d'archive impossible : {error}"))?;
        archive
            .write_all(content.as_bytes())
            .map_err(|error| format!("ecriture d'archive impossible : {error}"))?;
    }
    add_diagnostics(&mut archive, options, diagnostics_dir)?;
    archive
        .finish()
        .map_err(|error| format!("finalisation de l'archive impossible : {error}"))?;
    Ok(())
}

fn add_diagnostics(
    archive: &mut ZipWriter<fs::File>,
    options: SimpleFileOptions,
    directory: &Path,
) -> Result<(), String> {
    if !directory.is_dir() {
        return Ok(());
    }
    let mut total = 0_u64;
    let mut paths: Vec<PathBuf> = walk(directory);
    paths.sort();
    for path in paths {
        let Ok(relative) = path.strip_prefix(directory) else {
            continue;
        };
        let Ok(metadata) = path.metadata() else {
            continue;
        };
        if !metadata.is_file() {
            continue;
        }
        if total + metadata.len() > MAX_DIAGNOSTIC_BYTES {
            break;
        }
        let name = format!(
            "{ARCHIVE_DIAGNOSTICS}{}",
            relative.to_string_lossy().replace('\\', "/")
        );
        archive
            .start_file(name, options)
            .map_err(|error| format!("entrée de diagnostic impossible : {error}"))?;
        let bytes = fs::read(&path)
            .map_err(|error| format!("lecture de diagnostic impossible : {error}"))?;
        archive
            .write_all(&bytes)
            .map_err(|error| format!("écriture de diagnostic impossible : {error}"))?;
        total += metadata.len();
    }
    Ok(())
}

fn walk(directory: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let Ok(entries) = fs::read_dir(directory) else {
        return paths;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            paths.extend(walk(&path));
        } else {
            paths.push(path);
        }
    }
    paths
}

#[cfg(test)]
mod tests {
    use super::*;
    use checkmate_core::config::{DefaultPaths, default_config};
    use std::io::Read;

    #[test]
    fn archive_sans_secret_et_liste_blanche() {
        let directory =
            std::env::temp_dir().join(format!("checkmate-support-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).expect("dossier");
        let mut config = default_config(&DefaultPaths::placeholder(), "1.0.0-beta.4");
        config.cesar.password = "secret-du-compte".to_owned();
        let bundle = directory.join("bundle.zip");
        let path = build_support_bundle(
            &config,
            &directory.join("config.toml"),
            Some(&bundle),
            Some(&directory.join("absent")),
        )
        .expect("archive");
        let file = fs::File::open(path).expect("ouverture");
        let mut archive = zip::ZipArchive::new(file).expect("zip");
        let names: Vec<String> = (0..archive.len())
            .filter_map(|index| {
                archive
                    .by_index(index)
                    .ok()
                    .and_then(|entry| entry.name().ok().map(|name| name.to_string()))
            })
            .collect();
        assert!(names.contains(&"diagnostic.txt".to_owned()));
        assert!(names.contains(&"config-sans-secrets.toml".to_owned()));
        assert!(names.contains(&"logs.txt".to_owned()));
        let mut content = String::new();
        for name in &names {
            let mut entry = archive.by_name(name).expect("entree");
            let mut text = String::new();
            entry.read_to_string(&mut text).expect("lecture");
            content.push_str(&text);
        }
        assert!(!content.contains("secret-du-compte"));
        assert!(content.contains("version:"));
        assert!(names.iter().all(|name| {
            matches!(
                name.as_str(),
                "diagnostic.txt" | "config-sans-secrets.toml" | "logs.txt"
            ) || name.starts_with("diagnostics/")
        }));
        let _ = fs::remove_dir_all(&directory);
    }
}
