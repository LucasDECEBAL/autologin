//! Trace du canvas : evenements pointeur puis verification de l'encre.
//!
//! Port de `EVENT_DRAW_JS`, `INK_SNAPSHOT_JS`, `INK_DIFF_JS` et
//! `CANVAS_HITTABLE_JS`. Le trace est d'abord envoye en une passe DOM
//! instantanee (pointer + souris), puis mesure. Si la librairie du site ignore
//! ces evenements, un vrai curseur CDP rejoue les points.

use std::time::{Duration, Instant};

use chromiumoxide::cdp::browser_protocol::input::{
    DispatchMouseEventParams, DispatchMouseEventType, MouseButton,
};
use chromiumoxide::element::Element;
use chromiumoxide::page::Page;
use serde_json::{Value, json};

use crate::error::BrowserError;

/// Seuil d'encre sous lequel le trace est un point ou une ligne.
pub const MIN_INK_RATIO: f64 = 0.05;

const SNAPSHOT_JS: &str = "function() {
  const canvas = this;
  const context = canvas.getContext('2d');
  if (!context) return false;
  const width = canvas.width;
  const height = canvas.height;
  if (!width || !height) return false;
  try {
    const data = context.getImageData(0, 0, width, height).data;
    window.__checkmateInk = {
      data: new Uint8ClampedArray(data),
      width,
      height
    };
    return true;
  } catch (error) {
    return false;
  }
}";

const DIFF_JS: &str = "function() {
  const canvas = this;
  const snapshot = window.__checkmateInk;
  const context = canvas.getContext('2d');
  if (!snapshot || !context) return null;
  if (canvas.width !== snapshot.width || canvas.height !== snapshot.height) {
    return null;
  }
  let data;
  try {
    data = context.getImageData(0, 0, snapshot.width, snapshot.height).data;
  } catch (error) {
    return null;
  }
  let minX = snapshot.width;
  let minY = snapshot.height;
  let maxX = -1;
  let maxY = -1;
  let count = 0;
  const step = 2;
  for (let y = 0; y < snapshot.height; y += step) {
    for (let x = 0; x < snapshot.width; x += step) {
      const index = (y * snapshot.width + x) * 4;
      if (
        data[index] !== snapshot.data[index] ||
        data[index + 1] !== snapshot.data[index + 1] ||
        data[index + 2] !== snapshot.data[index + 2] ||
        data[index + 3] !== snapshot.data[index + 3]
      ) {
        count += 1;
        if (x < minX) minX = x;
        if (x > maxX) maxX = x;
        if (y < minY) minY = y;
        if (y > maxY) maxY = y;
      }
    }
  }
  return JSON.stringify({
    count, minX, minY, maxX, maxY,
    width: snapshot.width, height: snapshot.height
  });
}";

const HITTABLE_JS: &str = "function() {
  const canvas = this;
  const rect = canvas.getBoundingClientRect();
  const hit = document.elementFromPoint(
    rect.left + rect.width / 2,
    rect.top + rect.height / 2
  );
  return hit !== null && (hit === canvas || canvas.contains(hit));
}";

const DRAW_JS: &str = "async function() {
  const canvas = this;
  const coordinates = __COORDINATES__;
  const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const rect = canvas.getBoundingClientRect();
  const withOffsets = (event, x, y) => {
    const values = {
      offsetX: x,
      offsetY: y,
      layerX: x,
      layerY: y,
      pageX: window.scrollX + rect.left + x,
      pageY: window.scrollY + rect.top + y,
      x: rect.left + x,
      y: rect.top + y
    };
    for (const [key, value] of Object.entries(values)) {
      try {
        Object.defineProperty(event, key, { configurable: true, get: () => value });
      } catch (error) {}
    }
    return event;
  };
  const fire = (kind, x, y, buttons) => {
    const clientX = rect.left + x;
    const clientY = rect.top + y;
    const options = {
      bubbles: true,
      cancelable: true,
      composed: true,
      clientX,
      clientY,
      screenX: window.screenX + clientX,
      screenY: window.screenY + clientY,
      button: 0,
      buttons
    };
    const names = { down: 'mousedown', move: 'mousemove', up: 'mouseup' };
    canvas.dispatchEvent(withOffsets(new MouseEvent(names[kind], options), x, y));
    try {
      canvas.dispatchEvent(withOffsets(new PointerEvent('pointer' + kind, {
        ...options,
        pointerId: 1,
        pointerType: 'mouse',
        isPrimary: true,
        pressure: buttons ? 0.5 : 0
      }), x, y));
    } catch (error) {}
  };
  const first = coordinates[0];
  fire('down', first[0], first[1], 1);
  for (let index = 1; index < coordinates.length; index += 1) {
    await delay(8);
    fire('move', coordinates[index][0], coordinates[index][1], 1);
  }
  await delay(8);
  const last = coordinates[coordinates.length - 1];
  fire('up', last[0], last[1], 0);
  return true;
}";

/// Mesure d'encre apres le trace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ink {
    pub count: u64,
    pub min_x: i64,
    pub min_y: i64,
    pub max_x: i64,
    pub max_y: i64,
    pub width: u64,
    pub height: u64,
}

impl Ink {
    /// Vrai si l'encre ne ressemble pas a une signature.
    #[must_use]
    pub fn incomplete(&self) -> bool {
        if self.count < 3 {
            return true;
        }
        let x = ratio(self.min_x, self.max_x, self.width);
        let y = ratio(self.min_y, self.max_y, self.height);
        x.min(y) < MIN_INK_RATIO
    }
}

#[allow(clippy::cast_precision_loss)]
fn ratio(low: i64, high: i64, size: u64) -> f64 {
    (high - low).max(0) as f64 / size.max(1) as f64
}

fn ink_value(value: &Value) -> Option<Ink> {
    Some(Ink {
        count: value.get("count")?.as_u64()?,
        min_x: value.get("minX")?.as_i64()?,
        min_y: value.get("minY")?.as_i64()?,
        max_x: value.get("maxX")?.as_i64()?,
        max_y: value.get("maxY")?.as_i64()?,
        width: value.get("width")?.as_u64()?,
        height: value.get("height")?.as_u64()?,
    })
}

async fn call(element: &Element, function: &str) -> Result<Value, BrowserError> {
    let result = element
        .call_js_fn(function, true)
        .await
        .map_err(|error| BrowserError::new(error.to_string()))?;
    if let Some(details) = result.exception_details {
        return Err(BrowserError::new(format!(
            "trace JavaScript refuse : {}",
            details.text
        )));
    }
    Ok(result.result.value.unwrap_or(Value::Null))
}

/// Capture l'encre avant le trace.
pub async fn snapshot(element: &Element) -> Result<(), BrowserError> {
    let _ = call(element, SNAPSHOT_JS).await?;
    Ok(())
}

/// Compare l'encre courante a la capture.
pub async fn diff(element: &Element) -> Result<Option<Ink>, BrowserError> {
    let value = call(element, DIFF_JS).await?;
    let Some(text) = value.as_str() else {
        return Ok(None);
    };
    let parsed: Value = serde_json::from_str(text)
        .map_err(|error| BrowserError::new(format!("mesure d'encre illisible : {error}")))?;
    Ok(ink_value(&parsed))
}

/// Rejoue les points en evenements DOM pointeur puis souris.
pub async fn draw_dom(element: &Element, coordinates: &[(f64, f64)]) -> Result<(), BrowserError> {
    let list: Vec<[f64; 2]> = coordinates.iter().map(|(x, y)| [*x, *y]).collect();
    let function = DRAW_JS.replace("__COORDINATES__", &json!(list).to_string());
    let _ = call(element, &function).await?;
    Ok(())
}

/// Attend que le canvas cesse de bouger, comme `_stable_box`.
pub async fn stable_box(
    element: &Element,
    timeout: Duration,
) -> Result<Option<chromiumoxide::layout::BoundingBox>, BrowserError> {
    let deadline = Instant::now() + timeout;
    let mut previous = element.bounding_box().await.ok();
    let mut stable = 0;
    while Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(80)).await;
        let current = element.bounding_box().await.ok();
        let same = match (&previous, &current) {
            (Some(previous), Some(current)) => {
                (previous.x - current.x).abs() < 0.5
                    && (previous.y - current.y).abs() < 0.5
                    && (previous.width - current.width).abs() < 0.5
                    && (previous.height - current.height).abs() < 0.5
            }
            _ => false,
        };
        if same {
            stable += 1;
            if stable >= 3 {
                return Ok(current);
            }
        } else {
            stable = 0;
        }
        previous = current;
    }
    Ok(previous)
}

/// Vrai si aucun element ne recouvre le canvas.
pub async fn hittable(element: &Element) -> bool {
    call(element, HITTABLE_JS)
        .await
        .ok()
        .and_then(|value| value.as_bool())
        .unwrap_or(true)
}

/// Attend que l'animation de la popup decouvre le canvas.
pub async fn wait_hittable(element: &Element, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if hittable(element).await {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Rejoue les points a la souris via le protocole CDP.
pub async fn draw_mouse(
    page: &Page,
    frame: &chromiumoxide::layout::BoundingBox,
    coordinates: &[(f64, f64)],
) -> Result<(), BrowserError> {
    let Some(first) = coordinates.first() else {
        return Ok(());
    };
    dispatch(page, DispatchMouseEventType::MouseMoved, first, frame, 0).await?;
    dispatch(page, DispatchMouseEventType::MousePressed, first, frame, 1).await?;
    for (index, point) in coordinates.iter().enumerate().skip(1) {
        let previous = coordinates[index - 1];
        let middle = (
            f64::midpoint(previous.0, point.0),
            f64::midpoint(previous.1, point.1),
        );
        dispatch(page, DispatchMouseEventType::MouseMoved, &middle, frame, 1).await?;
        dispatch(page, DispatchMouseEventType::MouseMoved, point, frame, 1).await?;
        tokio::time::sleep(Duration::from_millis(8)).await;
    }
    if let Some(last) = coordinates.last() {
        dispatch(page, DispatchMouseEventType::MouseMoved, last, frame, 0).await?;
        dispatch(page, DispatchMouseEventType::MouseReleased, last, frame, 0).await?;
    }
    Ok(())
}

async fn dispatch(
    page: &Page,
    kind: DispatchMouseEventType,
    point: &(f64, f64),
    frame: &chromiumoxide::layout::BoundingBox,
    buttons: i64,
) -> Result<(), BrowserError> {
    let params = DispatchMouseEventParams::builder()
        .r#type(kind)
        .x(frame.x + point.0)
        .y(frame.y + point.1)
        .button(MouseButton::Left)
        .buttons(buttons)
        .click_count(i64::from(buttons == 1))
        .build()
        .map_err(|error| BrowserError::new(format!("evenement souris invalide : {error}")))?;
    page.execute(params)
        .await
        .map_err(|error| BrowserError::new(error.to_string()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ink(count: u64, min_x: i64, max_x: i64, min_y: i64, max_y: i64) -> Ink {
        Ink {
            count,
            min_x,
            min_y,
            max_x,
            max_y,
            width: 320,
            height: 150,
        }
    }

    #[test]
    fn refuse_un_point_ou_une_ligne() {
        assert!(ink(1, 0, 0, 0, 0).incomplete());
        assert!(ink(80, 10, 14, 10, 140).incomplete());
        assert!(!ink(80, 10, 300, 10, 140).incomplete());
    }

    #[test]
    fn lit_une_mesure_json() {
        let value = json!({
            "count": 42, "minX": 1, "minY": 2, "maxX": 30, "maxY": 40,
            "width": 320, "height": 150
        });
        let ink = ink_value(&value).expect("encre");
        assert_eq!(ink.count, 42);
        assert!(!ink.incomplete());
    }
}
