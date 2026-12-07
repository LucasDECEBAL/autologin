//! Trace reel du canvas, reserve aux machines de test.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::time::Duration;

use checkmate_browser::launch::{BrowserSession, LaunchOptions};
use checkmate_browser::session::navigate;
use checkmate_browser::trace;

const PAGE: &str = "<!doctype html><html><body>
<canvas id=\"pad\" width=\"320\" height=\"150\"></canvas>
<script>
const canvas = document.getElementById('pad');
const context = canvas.getContext('2d');
context.lineWidth = 2.5;
context.lineCap = 'round';
context.strokeStyle = '#0f172a';
let drawing = false;
const position = (event) => {
  const rect = canvas.getBoundingClientRect();
  return { x: (event.clientX - rect.left) * (canvas.width / rect.width),
           y: (event.clientY - rect.top) * (canvas.height / rect.height) };
};
canvas.addEventListener('pointerdown', (event) => {
  drawing = true;
  const point = position(event);
  context.beginPath();
  context.moveTo(point.x, point.y);
});
canvas.addEventListener('pointermove', (event) => {
  if (!drawing) return;
  const point = position(event);
  context.lineTo(point.x, point.y);
  context.stroke();
});
canvas.addEventListener('pointerup', () => { drawing = false; });
</script></body></html>";

fn executable() -> Option<PathBuf> {
    if std::env::var("CHECKMATE_CHROMIUM_TEST").as_deref() != Ok("1") {
        return None;
    }
    if let Ok(path) = std::env::var("CHECKMATE_CHROMIUM_PATH") {
        return Some(PathBuf::from(path));
    }
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .map(|directory| directory.join("chromium"))
        .find(|path| path.is_file())
}

fn serve() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("ecoute");
    let port = listener.local_addr().expect("adresse").port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut buffer = [0_u8; 1024];
            let _ = stream.read(&mut buffer);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n{PAGE}",
                PAGE.len()
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });
    port
}

#[tokio::test]
async fn rejoue_les_points_et_mesure_l_encre() {
    let Some(executable) = executable() else {
        return;
    };
    let port = serve();
    let directory = std::env::temp_dir().join(format!("checkmate-trace-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    let session = BrowserSession::open(&LaunchOptions {
        executable,
        profile_dir: directory.join("profile"),
        headless: true,
    })
    .await
    .expect("lancement");
    navigate(&session.page, &format!("http://127.0.0.1:{port}/"))
        .await
        .expect("navigation");
    let canvas = session.page.find_element("#pad").await.expect("canvas");
    trace::snapshot(&canvas).await.expect("capture");
    trace::draw_dom(&canvas, &[(10.0, 10.0), (100.0, 50.0), (300.0, 140.0)])
        .await
        .expect("trace");
    tokio::time::sleep(Duration::from_millis(200)).await;
    let ink = trace::diff(&canvas).await.expect("mesure").expect("encre");
    assert!(!ink.incomplete(), "encre incomplete : {ink:?}");

    checkmate_browser::overlay::show(&canvas)
        .await
        .expect("overlay");
    assert!(checkmate_browser::overlay::present(&session.page).await);
    let pointer_events = checkmate_browser::session::evaluate(
        &session.page,
        "function() {
          const overlay = document.getElementById('checkmate-signature-overlay');
          return overlay ? getComputedStyle(overlay).pointerEvents : '';
        }",
        Vec::new(),
    )
    .await
    .expect("style");
    assert_eq!(pointer_events.as_str(), Some("none"));
    checkmate_browser::overlay::remove(&session.page)
        .await
        .expect("retrait");
    assert!(!checkmate_browser::overlay::present(&session.page).await);

    trace::snapshot(&canvas).await.expect("capture");
    trace::draw_dom(&canvas, &[(5.0, 5.0), (5.0, 5.0)])
        .await
        .expect("clic");
    tokio::time::sleep(Duration::from_millis(200)).await;
    let ink = trace::diff(&canvas).await.expect("mesure").expect("encre");
    assert!(ink.incomplete(), "un clic doit être refusé : {ink:?}");

    session.close().await;
    let _ = std::fs::remove_dir_all(&directory);
}
