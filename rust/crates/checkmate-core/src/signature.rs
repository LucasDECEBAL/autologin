//! Signature enregistree : chargement, validation et mise a l'echelle.
//!
//! Port de `signature.py`. Le fichier reste au format Python (`{x, y, type}`,
//! ou un objet `signatureData`/`points`), pour que les deux implementations
//! lisent le meme `signature.json` jusqu'a T6.

use std::path::Path;

use serde_json::Value;

use crate::setup::{PointKind, SignaturePoint};

/// Etendue minimale d'un trace, comme `MIN_EXTENT`.
pub const MIN_EXTENT: f32 = 2.0;
/// Marge de mise a l'echelle par defaut.
pub const DEFAULT_PADDING: f64 = 0.9;
/// Bornes acceptees pour `signature.padding_ratio`.
pub const MIN_PADDING: f64 = 0.1;
pub const MAX_PADDING: f64 = 1.0;

/// Signature absente, illisible ou invalide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignatureError(pub String);

impl std::fmt::Display for SignatureError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for SignatureError {}

impl From<String> for SignatureError {
    fn from(message: String) -> Self {
        Self(message)
    }
}

/// Charge le fichier de signature.
pub fn load(path: &Path) -> Result<Vec<SignaturePoint>, SignatureError> {
    if !path.is_file() {
        return Err(SignatureError(format!(
            "fichier de signature introuvable : {}",
            path.display()
        )));
    }
    let text = std::fs::read_to_string(path)
        .map_err(|error| SignatureError(format!("signature illisible : {error}")))?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|error| SignatureError(format!("signature JSON invalide : {error}")))?;
    parse(&value)
}

/// Ecrit la signature au format Python, arrondie au centieme.
///
/// Le fichier reste lisible par `signature.py` : une liste de points
/// `{x, y, type}`. L'ecriture passe par un fichier temporaire prive, puis un
/// remplacement atomique, comme `write_private_json`.
pub fn save(path: &Path, points: &[SignaturePoint]) -> Result<(), SignatureError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| SignatureError(format!("dossier de signature : {error}")))?;
    }
    let payload = points
        .iter()
        .map(|point| {
            serde_json::json!({
                "x": round_centiemes(point.x),
                "y": round_centiemes(point.y),
                "type": point.kind,
            })
        })
        .collect::<Vec<_>>();
    let text = serde_json::to_string(&payload)
        .map_err(|error| SignatureError(format!("signature non serialisable : {error}")))?;
    write_private(path, text.as_bytes())
}

fn round_centiemes(value: f32) -> f64 {
    (f64::from(value) * 100.0).round() / 100.0
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), SignatureError> {
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, bytes)
        .map_err(|error| SignatureError(format!("signature non ecrite : {error}")))?;
    restrict_permissions(&temporary);
    replace(&temporary, path)
        .map_err(|error| SignatureError(format!("signature non remplacee : {error}")))?;
    restrict_permissions(path);
    Ok(())
}

fn replace(temporary: &Path, target: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        if target.exists() {
            std::fs::remove_file(target)?;
        }
    }
    std::fs::rename(temporary, target)
}

fn restrict_permissions(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(metadata) = std::fs::metadata(path) {
            let mut permissions = metadata.permissions();
            permissions.set_mode(0o600);
            let _ = std::fs::set_permissions(path, permissions);
        }
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

/// Accepte la liste brute ou un objet exporte (`signatureData`/`points`).
pub fn parse(value: &Value) -> Result<Vec<SignaturePoint>, SignatureError> {
    let list = value
        .get("signatureData")
        .or_else(|| value.get("points"))
        .unwrap_or(value)
        .as_array()
        .ok_or_else(|| SignatureError("la signature doit etre une liste de points".to_owned()))?;
    let points = list
        .iter()
        .map(parse_point)
        .collect::<Result<Vec<_>, _>>()?;
    require_extent(&points)?;
    Ok(points)
}

fn parse_point(value: &Value) -> Result<SignaturePoint, SignatureError> {
    let x = coordinate(value, "x")?;
    let y = coordinate(value, "y")?;
    Ok(SignaturePoint {
        x,
        y,
        kind: point_kind(value),
    })
}

fn coordinate(value: &Value, name: &str) -> Result<f32, SignatureError> {
    let raw = value
        .get(name)
        .and_then(Value::as_f64)
        .ok_or_else(|| SignatureError("point sans coordonnees x/y numeriques".to_owned()))?;
    if !raw.is_finite() {
        return Err(SignatureError(
            "coordonnees non finies dans la signature".to_owned(),
        ));
    }
    #[allow(clippy::cast_possible_truncation)]
    Ok(raw as f32)
}

fn point_kind(value: &Value) -> PointKind {
    let raw = value
        .get("type")
        .or_else(|| value.get("kind"))
        .and_then(Value::as_str)
        .unwrap_or("move")
        .to_lowercase();
    match raw.as_str() {
        "start" => PointKind::Start,
        "end" => PointKind::End,
        _ => PointKind::Move,
    }
}

fn require_extent(points: &[SignaturePoint]) -> Result<(), SignatureError> {
    if points.len() < 2 {
        return Err(SignatureError(
            "la signature doit contenir au moins deux points".to_owned(),
        ));
    }
    let (width, height) = extent(points);
    if width.max(height) < MIN_EXTENT {
        return Err(SignatureError(
            "la signature est un point : redessine-la en deplacant la souris".to_owned(),
        ));
    }
    Ok(())
}

/// Largeur et hauteur de la boite englobante.
#[must_use]
pub fn extent(points: &[SignaturePoint]) -> (f32, f32) {
    let bounds = bounds(points);
    (bounds.1 - bounds.0, bounds.3 - bounds.2)
}

/// `min_x`, `max_x`, `min_y`, `max_y`.
#[must_use]
pub fn bounds(points: &[SignaturePoint]) -> (f32, f32, f32, f32) {
    let mut min_x = f32::MAX;
    let mut max_x = f32::MIN;
    let mut min_y = f32::MAX;
    let mut max_y = f32::MIN;
    for point in points {
        min_x = min_x.min(point.x);
        max_x = max_x.max(point.x);
        min_y = min_y.min(point.y);
        max_y = max_y.max(point.y);
    }
    (min_x, max_x, min_y, max_y)
}

/// Centre et met a l'echelle la signature dans le canvas CSS.
#[must_use]
pub fn fit(points: &[SignaturePoint], width: f64, height: f64, padding: f64) -> Vec<(f64, f64)> {
    if points.is_empty() || width <= 0.0 || height <= 0.0 {
        return Vec::new();
    }
    let padding = padding.clamp(MIN_PADDING, MAX_PADDING);
    let (min_x, max_x, min_y, max_y) = bounds(points);
    let (min_x, max_x, min_y, max_y) = (
        f64::from(min_x),
        f64::from(max_x),
        f64::from(min_y),
        f64::from(max_y),
    );
    let box_width = (max_x - min_x).max(1.0);
    let box_height = (max_y - min_y).max(1.0);
    let scale = ((width * padding) / box_width).min((height * padding) / box_height);
    let offset_x = (width - box_width * scale) / 2.0;
    let offset_y = (height - box_height * scale) / 2.0;
    points
        .iter()
        .map(|point| {
            let x = offset_x + (f64::from(point.x) - min_x) * scale;
            let y = offset_y + (f64::from(point.y) - min_y) * scale;
            (x.clamp(0.0, width), y.clamp(0.0, height))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn lit_une_liste_brute() {
        let points = parse(&json!([
            {"x": 0, "y": 0, "type": "start"},
            {"x": 40, "y": 20, "type": "move"},
            {"x": 80, "y": 40, "type": "end"}
        ]))
        .expect("points");
        assert_eq!(points.len(), 3);
        assert_eq!(points[0].kind, PointKind::Start);
        assert_eq!(points[2].kind, PointKind::End);
    }

    #[test]
    fn lit_un_objet_exporte() {
        let points = parse(&json!({"signatureData": [
            {"x": 0, "y": 0}, {"x": 10, "y": 10}
        ]}))
        .expect("points");
        assert_eq!(points.len(), 2);
    }

    #[test]
    fn refuse_un_point_unique() {
        let error = parse(&json!([{"x": 1, "y": 1}])).expect_err("point");
        assert!(error.0.contains("au moins deux points"));
        let error = parse(&json!([{"x": 1, "y": 1}, {"x": 1.5, "y": 1.2}])).expect_err("etendue");
        assert!(error.0.contains("un point"));
    }

    #[test]
    fn enregistre_et_relit_au_format_python() {
        let directory =
            std::env::temp_dir().join(format!("checkmate-signature-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("dossier");
        let path = directory.join("signature.json");
        let points = vec![
            SignaturePoint {
                x: 1.234,
                y: 2.0,
                kind: PointKind::Start,
            },
            SignaturePoint {
                x: 40.0,
                y: 20.5,
                kind: PointKind::End,
            },
        ];
        save(&path, &points).expect("ecriture");
        let text = std::fs::read_to_string(&path).expect("lecture");
        assert!(text.contains(r#""x":1.23"#));
        assert!(text.contains(r#""type":"end""#));
        let reloaded = load(&path).expect("chargement");
        assert_eq!(reloaded.len(), 2);
        assert_eq!(reloaded[0].kind, PointKind::Start);
        assert_eq!(reloaded[1].kind, PointKind::End);
        assert!((reloaded[0].x - 1.23).abs() < 0.001);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn centre_et_borne_le_trace() {
        let points = vec![
            SignaturePoint {
                x: 0.0,
                y: 0.0,
                kind: PointKind::Start,
            },
            SignaturePoint {
                x: 100.0,
                y: 50.0,
                kind: PointKind::End,
            },
        ];
        let fitted = fit(&points, 320.0, 150.0, DEFAULT_PADDING);
        assert_eq!(fitted.len(), 2);
        for (x, y) in fitted {
            assert!((0.0..=320.0).contains(&x));
            assert!((0.0..=150.0).contains(&y));
        }
    }
}
