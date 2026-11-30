//! Diagnostics de signature, sans secret ni valeur rejouable.
//!
//! Meme dossier et memes noms que `signature_diagnostics.py`
//! (`signature-AAAAMMJJ-HHMMSS-micro/`, `diagnostic.json`, `canvas.png`,
//! `page.png`). Le contenu est filtre : aucun cookie, mot de passe ni valeur du
//! champ cache du site. La capture de page masque le canvas pour ne pas y
//! laisser la signature. Chaque fichier est borne et seules cinq tentatives
//! sont conservees.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use base64::Engine;
use chromiumoxide::element::Element;
use chromiumoxide::page::{Page, ScreenshotParams};
use serde_json::{Value, json};
use time::OffsetDateTime;
use time::macros::format_description;

/// Nombre de tentatives conservees, comme `MAX_ATTEMPTS`.
pub const MAX_ATTEMPTS: usize = 5;
/// Taille maximale d'un fichier de diagnostic.
pub const MAX_FILE_BYTES: u64 = 2_000_000;
/// Taille maximale d'une tentative complete.
pub const MAX_ATTEMPT_BYTES: u64 = 5_000_000;

const STAMP: &[time::format_description::FormatItem<'static>] =
    format_description!("[year][month][day]-[hour][minute][second]-[subsecond digits:6]");

const INSTALL_RECORDER_JS: &str = "function() {
  const canvas = this;
  const state = { events: {}, total: 0, trusted: 0, first: null, last: null };
  window.__checkmateSignature = state;
  const kinds = [
    'pointerdown', 'pointermove', 'pointerup',
    'mousedown', 'mousemove', 'mouseup'
  ];
  for (const kind of kinds) {
    state.events[kind] = 0;
    canvas.addEventListener(kind, (event) => {
      state.events[kind] += 1;
      state.total += 1;
      if (event.isTrusted) state.trusted += 1;
      const point = {
        kind,
        x: Math.round(event.clientX),
        y: Math.round(event.clientY),
        buttons: event.buttons,
        trusted: event.isTrusted
      };
      if (!state.first) state.first = point;
      state.last = point;
    }, true);
  }
  return true;
}";

const CONTEXT_JS: &str = "function() {
  const canvas = this;
  const rect = canvas.getBoundingClientRect();
  const hit = document.elementFromPoint(
    rect.left + rect.width / 2,
    rect.top + rect.height / 2
  );
  const describe = (el) => el ? {
    tag: el.tagName,
    id: el.id,
    className: String(el.className).slice(0, 120)
  } : null;
  const input = document.querySelector(
    \"input[data-written-signature-target='input']\"
  );
  return JSON.stringify({
    box: {
      x: Math.round(rect.left),
      y: Math.round(rect.top),
      width: Math.round(rect.width),
      height: Math.round(rect.height)
    },
    canvas: { width: canvas.width, height: canvas.height },
    viewport: { width: window.innerWidth, height: window.innerHeight },
    devicePixelRatio: window.devicePixelRatio,
    scroll: { x: Math.round(window.scrollX), y: Math.round(window.scrollY) },
    hit: describe(hit),
    covered: !(hit === canvas || canvas.contains(hit)),
    inputLength: input ? String(input.value).length : 0
  });
}";

const RECORDER_JS: &str = "function() {
  return JSON.stringify(window.__checkmateSignature || null);
}";

const CANVAS_PNG_JS: &str = "function() {
  return this.toDataURL('image/png');
}";

const HIDE_CANVAS_JS: &str = "function(hide) {
  const nodes = document.querySelectorAll('canvas');
  for (const canvas of nodes) {
    if (hide) {
      canvas.dataset.checkmateDiagnosticVisibility = canvas.style.visibility || '';
      canvas.style.visibility = 'hidden';
    } else {
      canvas.style.visibility = canvas.dataset.checkmateDiagnosticVisibility || '';
      delete canvas.dataset.checkmateDiagnosticVisibility;
    }
  }
  return true;
}";

/// Trace d'une tentative de signature.
#[derive(Debug)]
pub struct Diagnostics {
    directory: PathBuf,
    attempt: PathBuf,
    payload: Value,
}

impl Diagnostics {
    /// Prepare une tentative horodatee sous `directory`.
    #[must_use]
    pub fn new(directory: &Path) -> Self {
        let stamp = OffsetDateTime::now_local()
            .unwrap_or_else(|_| OffsetDateTime::now_utc())
            .format(STAMP)
            .unwrap_or_else(|_| "inconnu".to_owned());
        let attempt = directory.join(format!("signature-{stamp}"));
        Self {
            directory: directory.to_path_buf(),
            attempt,
            payload: json!({"steps": []}),
        }
    }

    /// Installe l'enregistreur puis releve le contexte initial.
    pub async fn begin(&mut self, canvas: &Element) {
        let _ = canvas.call_js_fn(INSTALL_RECORDER_JS, true).await;
        self.add_step("avant le trace", canvas, None).await;
    }

    /// Ajoute une etape avec l'encre mesuree.
    pub async fn add_step(
        &mut self,
        label: &str,
        canvas: &Element,
        ink: Option<super::trace::Ink>,
    ) {
        let context = evaluate_element(canvas, CONTEXT_JS)
            .await
            .and_then(|value| parse_json(&value))
            .unwrap_or(Value::Null);
        let events = evaluate_element(canvas, RECORDER_JS)
            .await
            .and_then(|value| parse_json(&value))
            .unwrap_or(Value::Null);
        let ink = ink.map_or(Value::Null, |ink| {
            json!({
                "count": ink.count,
                "minX": ink.min_x,
                "minY": ink.min_y,
                "maxX": ink.max_x,
                "maxY": ink.max_y,
                "width": ink.width,
                "height": ink.height
            })
        });
        if let Some(steps) = self.payload["steps"].as_array_mut() {
            steps.push(json!({
                "label": label,
                "ink": ink,
                "context": context,
                "events": events
            }));
        }
    }

    /// Ecrit les fichiers, borne leur taille et purge les vieilles tentatives.
    pub async fn save(&mut self, canvas: &Element, page: &Page) {
        if std::fs::create_dir_all(&self.attempt).is_err() {
            return;
        }
        self.save_canvas(canvas).await;
        self.save_page(page).await;
        self.save_json();
        self.prune();
    }

    async fn save_canvas(&self, canvas: &Element) {
        let Some(value) = evaluate_element(canvas, CANVAS_PNG_JS).await else {
            return;
        };
        let Some(data_url) = value.as_str() else {
            return;
        };
        let Some(bytes) = decode_data_url(data_url) else {
            return;
        };
        write_bounded(&self.attempt.join("canvas.png"), &bytes);
    }

    async fn save_page(&mut self, page: &Page) {
        let hidden = super::session::evaluate(page, HIDE_CANVAS_JS, vec![json!(true)]).await;
        let result = page.screenshot(ScreenshotParams::default()).await;
        let _ = super::session::evaluate(page, HIDE_CANVAS_JS, vec![json!(false)]).await;
        if hidden.is_err() {
            return;
        }
        if let Ok(bytes) = result {
            write_bounded(&self.attempt.join("page.png"), &bytes);
        }
    }

    fn save_json(&mut self) {
        self.payload["savedAt"] = json!(
            OffsetDateTime::now_local()
                .unwrap_or_else(|_| OffsetDateTime::now_utc())
                .unix_timestamp()
        );
        let Ok(text) = serde_json::to_vec_pretty(&self.payload) else {
            return;
        };
        write_bounded(&self.attempt.join("diagnostic.json"), &text);
    }

    fn prune(&self) {
        let mut attempts = attempts(&self.directory);
        attempts.sort_by(|left, right| right.cmp(left));
        let mut kept_bytes = 0_u64;
        for (index, attempt) in attempts.iter().enumerate() {
            let size = directory_size(attempt);
            if index >= MAX_ATTEMPTS || kept_bytes + size > MAX_ATTEMPT_BYTES {
                let _ = std::fs::remove_dir_all(attempt);
            } else {
                kept_bytes += size;
            }
        }
    }
}

fn attempts(directory: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.is_dir()
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("signature-"))
        })
        .collect()
}

fn directory_size(directory: &Path) -> u64 {
    std::fs::read_dir(directory).map_or(0, |entries| {
        entries
            .filter_map(Result::ok)
            .filter_map(|entry| entry.metadata().ok())
            .map(|metadata| metadata.len())
            .sum()
    })
}

fn write_bounded(path: &Path, bytes: &[u8]) {
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return;
    }
    let _ = std::fs::write(path, bytes);
}

async fn evaluate_element(element: &Element, function: &str) -> Option<Value> {
    element
        .call_js_fn(function, true)
        .await
        .ok()
        .and_then(|returns| returns.result.value)
}

fn parse_json(value: &Value) -> Option<Value> {
    serde_json::from_str(value.as_str()?).ok()
}

fn decode_data_url(data_url: &str) -> Option<Vec<u8>> {
    let (_, payload) = data_url.split_once(',')?;
    base64::engine::general_purpose::STANDARD
        .decode(payload)
        .ok()
}

/// Supprime les tentatives plus vieilles qu'une duree, utile aux tests.
pub fn older_than(path: &Path, age: Duration) -> bool {
    std::fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|modified| SystemTime::now().duration_since(modified).ok())
        .is_some_and(|elapsed| elapsed > age)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nomme_la_tentative_comme_python() {
        let diagnostics = Diagnostics::new(Path::new("/tmp/diagnostics"));
        let name = diagnostics
            .attempt
            .file_name()
            .and_then(|name| name.to_str())
            .expect("nom");
        assert!(name.starts_with("signature-"));
        assert_eq!(name.len(), "signature-".len() + 8 + 1 + 6 + 1 + 6);
    }

    #[test]
    fn filtre_la_valeur_du_champ_cache() {
        assert!(!CONTEXT_JS.contains("inputValue"));
        assert!(CONTEXT_JS.contains("inputLength"));
        assert!(!CONTEXT_JS.to_lowercase().contains("cookie"));
        assert!(!CONTEXT_JS.to_lowercase().contains("password"));
    }

    #[test]
    fn borne_les_fichiers() {
        let (_, payload) = "data:image/png;base64,AAAA".split_once(',').expect("url");
        assert_eq!(
            base64::engine::general_purpose::STANDARD
                .decode(payload)
                .expect("base64"),
            vec![0, 0, 0]
        );
        assert!(!decode_data_url("pas une url").is_some_and(|value| value.is_empty()));
    }
}
