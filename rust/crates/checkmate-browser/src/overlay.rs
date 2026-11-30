//! Overlay de signature : habillage non interactif, progression et retrait.
//!
//! Port de `SIGNATURE_OVERLAY_SHOW_JS`, `SIGNATURE_OVERLAY_PROGRESS_JS` et
//! `SIGNATURE_OVERLAY_REMOVE_JS`. L'overlay ne doit jamais intercepter un
//! clic : `pointer-events: none` et un decoupage qui laisse le canvas visible.
//! Il est retire avant le clic de confirmation.

use chromiumoxide::element::Element;
use chromiumoxide::page::Page;
use serde_json::json;

use crate::error::BrowserError;

/// Identifiant du noeud d'overlay, pour les tests et le retrait.
pub const OVERLAY_ID: &str = "checkmate-signature-overlay";

const SHOW_JS: &str = r#"function() {
  const canvas = this;
  const styleId = 'checkmate-signature-overlay-style';
  const overlayId = 'checkmate-signature-overlay';
  if (!document.getElementById(styleId)) {
    const style = document.createElement('style');
    style.id = styleId;
    style.textContent = `
      #checkmate-signature-overlay {
        position: fixed;
        inset: 0;
        z-index: 2147483647;
        pointer-events: none;
        opacity: 0;
        transition: opacity 0.35s ease;
        background:
          radial-gradient(1200px 600px at 10% 10%, rgba(124,58,237,.20), transparent 60%),
          radial-gradient(900px 500px at 90% 90%, rgba(167,139,250,.16), transparent 60%),
          repeating-linear-gradient(45deg, rgba(139,92,246,.04) 0 18px, transparent 18px 36px);
        overflow: hidden;
      }
      #checkmate-signature-overlay.cm-visible { opacity: 1; }
      #checkmate-signature-overlay .cm-particles { position: absolute; inset: 0; }
      #checkmate-signature-overlay .cm-particle {
        position: absolute; font-size: 22px; color: rgba(167,139,250,.20);
        animation: cm-float 7s ease-in-out infinite; user-select: none;
      }
      @keyframes cm-float {
        0%, 100% { transform: translate(0,0) rotate(0deg); opacity: .18; }
        50% { transform: translate(12px,-18px) rotate(18deg); opacity: .34; }
      }
      #checkmate-signature-overlay .cm-badge {
        position: absolute; right: 22px; bottom: 22px; display: flex;
        align-items: center; gap: 14px; padding: 14px 18px; border-radius: 18px;
        background: linear-gradient(135deg, rgba(30,20,60,.90), rgba(49,46,129,.82));
        border: 1px solid rgba(167,139,250,.55); color: #f5f3ff;
        font-family: system-ui, -apple-system, Segoe UI, Roboto, sans-serif;
        backdrop-filter: blur(10px); box-shadow: 0 12px 40px rgba(88,28,135,.45);
        animation: cm-badge-float 2.2s ease-in-out infinite;
      }
      @keyframes cm-badge-float {
        0%, 100% { transform: translateY(0); }
        50% { transform: translateY(-7px); }
      }
      #checkmate-signature-overlay .cm-board-wrap {
        position: relative; width: 46px; height: 46px; border-radius: 12px;
        background: #4c1d95; display: flex; align-items: center;
        justify-content: center; box-shadow: 0 0 18px rgba(124,58,237,.45);
      }
      #checkmate-signature-overlay .cm-board {
        position: relative; width: 34px; height: 34px; display: grid;
        grid-template-columns: repeat(4, 1fr); grid-template-rows: repeat(4, 1fr);
        border-radius: 6px; overflow: hidden; background: #241443;
      }
      #checkmate-signature-overlay .cm-cell { background: #35205f; }
      #checkmate-signature-overlay .cm-cell.light { background: #4b2c83; }
      #checkmate-signature-overlay .cm-cell.lit { background: #c4b5fd; }
      #checkmate-signature-overlay .cm-piece {
        position: absolute; top: 0; left: 0; width: 25%; height: 25%;
        display: flex; align-items: center; justify-content: center;
        font-size: 11px; line-height: 1; color: #fff;
        text-shadow: 0 1px 2px rgba(0,0,0,.55); z-index: 2; will-change: transform;
      }
      #checkmate-signature-overlay .cm-piece.done { color: #f5d0fe; }
      #checkmate-signature-overlay .cm-text {
        display: flex; flex-direction: column; line-height: 1.15; gap: 2px;
      }
      #checkmate-signature-overlay .cm-title {
        font-size: 15px; font-weight: 700;
        background: linear-gradient(90deg, #f5f3ff, #c4b5fd);
        -webkit-background-clip: text; background-clip: text; color: transparent;
      }
      #checkmate-signature-overlay .cm-sub { font-size: 11px; color: #c4b5fd; }
      #checkmate-signature-overlay .cm-progress {
        width: 100%; height: 3px; border-radius: 2px;
        background: rgba(255,255,255,.12); overflow: hidden; margin-top: 6px;
      }
      #checkmate-signature-overlay .cm-progress-bar {
        height: 100%; width: 0; background: #c4b5fd;
        transition: width 0.08s linear;
      }
      @media (prefers-reduced-motion: reduce) {
        #checkmate-signature-overlay, #checkmate-signature-overlay * {
          animation: none !important;
        }
      }
    `;
    document.head.appendChild(style);
  }

  let overlay = document.getElementById(overlayId);
  if (!overlay) {
    overlay = document.createElement('div');
    overlay.id = overlayId;
    const pieces = ['\u265f','\u265e','\u265d','\u265c','\u265b'];
    let particles = '';
    for (let index = 0; index < 14; index += 1) {
      const left = Math.round(Math.random() * 100);
      const top = Math.round(Math.random() * 100);
      const delay = (Math.random() * 5).toFixed(2);
      particles += `<span class="cm-particle" style="left:${left}%;` +
        `top:${top}%;animation-delay:${delay}s">` +
        `${pieces[index % pieces.length]}</span>`;
    }
    let cells = '';
    for (let index = 0; index < 16; index += 1) {
      const row = Math.floor(index / 4);
      const col = index % 4;
      cells += `<span class="cm-cell${(row + col) % 2 ? ' light' : ''}"></span>`;
    }
    overlay.innerHTML = `
      <div class="cm-particles">${particles}</div>
      <div class="cm-badge">
        <div class="cm-board-wrap">
          <div class="cm-board">${cells}<span class="cm-piece">\u265e</span></div>
        </div>
        <div class="cm-text">
          <span class="cm-title">CheckMate</span>
          <span class="cm-sub">Signature en cours\u2026</span>
          <div class="cm-progress"><div class="cm-progress-bar"></div></div>
        </div>
      </div>
    `;
    document.body.appendChild(overlay);
    requestAnimationFrame(() => overlay.classList.add('cm-visible'));
  }

  const cutout = () => {
    const rect = canvas.getBoundingClientRect();
    const margin = 24;
    const x1 = Math.max(0, rect.left - margin);
    const y1 = Math.max(0, rect.top - margin);
    const x2 = Math.min(window.innerWidth, rect.right + margin);
    const y2 = Math.min(window.innerHeight, rect.bottom + margin);
    const width = window.innerWidth;
    const height = window.innerHeight;
    overlay.style.clipPath =
      `polygon(evenodd, 0 0, ${width}px 0, ${width}px ${height}px, 0 ${height}px, 0 0, ` +
      `${x1}px ${y1}px, ${x1}px ${y2}px, ${x2}px ${y2}px, ${x2}px ${y1}px, ${x1}px ${y1}px)`;
  };
  cutout();
  window.__checkmateSignatureCutout = cutout;

  let lastIndex = -1;
  const path = [
    [0,3],[1,3],[2,3],[3,3],
    [3,2],[2,2],[1,2],[0,2],
    [0,1],[1,1],[2,1],[3,1],
    [3,0],[2,0],[1,0],[0,0]
  ];
  window.__checkmateSignatureProgress = (value) => {
    const progress = Math.max(0, Math.min(1, value));
    const index = Math.min(15, Math.floor(progress * 16));
    const piece = overlay.querySelector('.cm-piece');
    const cells = overlay.querySelectorAll('.cm-cell');
    const bar = overlay.querySelector('.cm-progress-bar');
    const sub = overlay.querySelector('.cm-sub');
    if (bar) bar.style.width = `${progress * 100}%`;
    if (sub) {
      sub.textContent = progress >= 1
        ? 'Signature jouee'
        : `Signature en cours\u2026 ${Math.round(progress * 100)} %`;
    }
    if (!piece || !cells.length) return;
    if (index !== lastIndex) {
      lastIndex = index;
      const [col, row] = path[index];
      piece.style.transform = `translate(${col * 100}%, ${row * 100}%)`;
      cells.forEach((cell, cellIndex) => {
        cell.classList.toggle('lit', cellIndex <= index);
      });
    }
    if (progress >= 1) {
      piece.textContent = '\u265b';
      piece.classList.add('done');
    }
  };
  return true;
}"#;

const PROGRESS_JS: &str = "function(value) {
  if (window.__checkmateSignatureProgress) {
    window.__checkmateSignatureProgress(value);
  }
  return true;
}";

const REMOVE_JS: &str = "function() {
  window.__checkmateSignatureProgress = null;
  window.__checkmateSignatureCutout = null;
  document.getElementById('checkmate-signature-overlay')?.remove();
  document.getElementById('checkmate-signature-overlay-style')?.remove();
  return true;
}";

const PRESENT_JS: &str = "function() {
  return document.getElementById('checkmate-signature-overlay') !== null;
}";

/// Affiche l'overlay autour du canvas.
pub async fn show(canvas: &Element) -> Result<(), BrowserError> {
    canvas.call_js_fn(SHOW_JS, true).await.map_err(|error| {
        BrowserError::new(format!("overlay de signature indisponible : {error}"))
    })?;
    Ok(())
}

/// Met a jour la progression, sans bloquer le trace.
pub async fn progress(page: &Page, value: f64) -> Result<(), BrowserError> {
    let _ = crate::session::evaluate(page, PROGRESS_JS, vec![json!(value)]).await;
    Ok(())
}

/// Retire l'overlay avant le clic de confirmation.
pub async fn remove(page: &Page) -> Result<(), BrowserError> {
    let _ = crate::session::evaluate(page, REMOVE_JS, Vec::new()).await;
    Ok(())
}

/// Vrai si l'overlay est encore dans le DOM.
pub async fn present(page: &Page) -> bool {
    crate::session::evaluate(page, PRESENT_JS, Vec::new())
        .await
        .ok()
        .and_then(|value| value.as_bool())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    #[test]
    fn le_script_ne_capture_aucun_clic() {
        assert!(super::SHOW_JS.contains("pointer-events: none"));
        assert!(super::SHOW_JS.contains("clipPath"));
        assert!(super::REMOVE_JS.contains("checkmate-signature-overlay"));
    }
}
