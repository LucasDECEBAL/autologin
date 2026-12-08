//! Demonstration locale de la fenetre d'animation de signature.
//!
//! Rejoue le vrai chemin : un fichier d'etat simule le moteur, l'interface le
//! surveille, passe en `signing`, ouvre la fenetre sans decoration, puis
//! affiche le resultat avant de la refermer.
//!
//! ```text
//! cargo run -p checkmate-ui --example signature_popup_demo
//! cargo run -p checkmate-ui --example signature_popup_demo -- fail
//! ```

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{Application, WindowOptions, px};

use checkmate_core::actions::ActionRequest;
use checkmate_core::setup::{
    Credentials, FinishPayload, SchedulePayload, SetupResult, SignaturePayload,
};
use checkmate_core::status::{ActionResult, StatusSnapshot};
use checkmate_ui::app::CheckmateApp;
use checkmate_ui::client::{ApiError, Backend, SetupBackend};

/// Etat simule du moteur, relu a chaque rafraichissement.
struct Demo {
    state_file: PathBuf,
}

impl Demo {
    fn label(mode: &str) -> String {
        match mode {
            "signing" => "Signature en cours".to_owned(),
            "signed" => "Presence pointee".to_owned(),
            "error" => "Signature echouee".to_owned(),
            _ => "Surveillance active".to_owned(),
        }
    }
}

impl Backend for Demo {
    fn status(&self) -> Result<StatusSnapshot, ApiError> {
        let text = std::fs::read_to_string(&self.state_file).unwrap_or_default();
        let mode = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|value| {
                value
                    .get("mode")
                    .and_then(|mode| mode.as_str())
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| "watching".to_owned());
        Ok(StatusSnapshot {
            mode: mode.clone(),
            label: Demo::label(&mode),
            engine_running: true,
            ..StatusSnapshot::default()
        })
    }

    fn action(&self, _: &ActionRequest) -> Result<ActionResult, ApiError> {
        Ok(ActionResult::default())
    }

    fn state_file(&self) -> Option<PathBuf> {
        Some(self.state_file.clone())
    }
}

impl SetupBackend for Demo {
    fn setup_state(&self) -> Result<checkmate_core::setup::SetupState, ApiError> {
        Ok(checkmate_core::setup::SetupState::default())
    }
    fn test_login(&self, _: &Credentials) -> Result<SetupResult, ApiError> {
        Ok(SetupResult::default())
    }
    fn save_credentials(&self, _: &Credentials) -> Result<SetupResult, ApiError> {
        Ok(SetupResult::default())
    }
    fn save_signature(&self, _: &SignaturePayload) -> Result<SetupResult, ApiError> {
        Ok(SetupResult::default())
    }
    fn import_signature(&self, _: serde_json::Value) -> Result<SetupResult, ApiError> {
        Ok(SetupResult::default())
    }
    fn save_schedule(&self, _: &SchedulePayload) -> Result<SetupResult, ApiError> {
        Ok(SetupResult::default())
    }
    fn test_notification(&self) -> Result<SetupResult, ApiError> {
        Ok(SetupResult::default())
    }
    fn finish_setup(&self, _: &FinishPayload) -> Result<SetupResult, ApiError> {
        Ok(SetupResult::default())
    }
}

fn write_mode(path: &std::path::Path, mode: &str) {
    let _ = std::fs::write(path, format!("{{\"mode\":\"{mode}\"}}"));
}

fn main() {
    let failed = std::env::args().any(|arg| arg == "fail");
    let directory = std::env::temp_dir().join("checkmate-signature-demo");
    let _ = std::fs::create_dir_all(&directory);
    let state_file = directory.join("state.json");
    write_mode(&state_file, "watching");
    let demo = Arc::new(Demo { state_file });

    Application::new().run(move |cx: &mut gpui::App| {
        let state = demo.state_file.clone();
        let app = cx.new(|cx| CheckmateApp::with_backend(cx, demo.clone(), demo.clone()));
        app.update(cx, CheckmateApp::start);

        let options = WindowOptions {
            app_id: Some(checkmate_platform::APP_ID.to_owned()),
            titlebar: Some(gpui::TitlebarOptions {
                title: Some("CheckMate".into()),
                ..gpui::TitlebarOptions::default()
            }),
            window_bounds: Some(gpui::WindowBounds::Maximized(gpui::Bounds::centered(
                None,
                gpui::Size {
                    width: px(1000.0),
                    height: px(700.0),
                },
                cx,
            ))),
            ..WindowOptions::default()
        };
        let _ = cx.open_window(options, |_, _cx| app.clone());

        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_secs(2)).await;
            write_mode(&state, "signing");
            cx.background_executor().timer(Duration::from_secs(2)).await;
            write_mode(&state, if failed { "error" } else { "signed" });
            cx.background_executor().timer(Duration::from_secs(5)).await;
            write_mode(&state, "watching");
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let _ = cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
