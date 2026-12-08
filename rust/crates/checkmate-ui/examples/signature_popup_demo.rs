//! Demonstration locale de la fenetre d'animation de signature.
//!
//! Ouvre la meme fenetre que pendant un pointage reel, sans moteur ni CESAR :
//! 2,6 s d'attente, puis 2,6 s de resultat, puis fermeture.
//!
//! ```text
//! cargo run -p checkmate-ui --example signature_popup_demo
//! cargo run -p checkmate-ui --example signature_popup_demo -- fail
//! ```

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{Application, WindowOptions, px};

use checkmate_core::actions::ActionRequest;
use checkmate_core::setup::{
    Credentials, FinishPayload, SchedulePayload, SetupResult, SignaturePayload,
};
use checkmate_core::status::{ActionResult, StatusSnapshot};
use checkmate_ui::app::{CheckmateApp, SignaturePopup};
use checkmate_ui::client::{ApiError, Backend, SetupBackend};
use checkmate_ui::state::{Loadable, SignatureOutcome, SignatureResult};

const SIGNING: Duration = Duration::from_millis(2600);
const RESULT: Duration = Duration::from_millis(2600);

struct Demo;

impl Backend for Demo {
    fn status(&self) -> Result<StatusSnapshot, ApiError> {
        Ok(StatusSnapshot {
            mode: "signing".to_owned(),
            label: "Signature en cours".to_owned(),
            ..StatusSnapshot::default()
        })
    }

    fn action(&self, _: &ActionRequest) -> Result<ActionResult, ApiError> {
        Ok(ActionResult::default())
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

fn main() {
    let outcome = if std::env::args().any(|arg| arg == "fail") {
        SignatureOutcome::Failed
    } else {
        SignatureOutcome::Succeeded
    };
    Application::new().run(move |cx: &mut gpui::App| {
        let app = cx.new(|cx| CheckmateApp::with_backend(cx, Arc::new(Demo), Arc::new(Demo)));
        app.update(cx, |app, cx| {
            app.state.status = Loadable::Ready(Demo.status().expect("statut de demonstration"));
            cx.notify();
        });
        let options = WindowOptions {
            app_id: Some(checkmate_platform::APP_ID.to_owned()),
            titlebar: Some(gpui::TitlebarOptions {
                title: Some("CheckMate - signature".into()),
                appears_transparent: true,
                ..gpui::TitlebarOptions::default()
            }),
            window_bounds: Some(gpui::WindowBounds::Windowed(gpui::Bounds::centered(
                None,
                gpui::Size {
                    width: px(470.0),
                    height: px(340.0),
                },
                cx,
            ))),
            kind: gpui::WindowKind::PopUp,
            is_resizable: false,
            focus: false,
            window_decorations: Some(gpui::WindowDecorations::Client),
            ..WindowOptions::default()
        };
        let popup = cx.open_window(options, |_window, cx| {
            cx.new(|cx| SignaturePopup::new(app.clone(), cx))
        });
        let Ok(popup) = popup else {
            eprintln!("fenetre indisponible");
            cx.quit();
            return;
        };
        cx.spawn(async move |cx| {
            cx.background_executor().timer(SIGNING).await;
            let _ = app.update(cx, |app, cx| {
                app.state.status = Loadable::Ready(StatusSnapshot {
                    mode: "signed".to_owned(),
                    label: "Presence pointee".to_owned(),
                    ..StatusSnapshot::default()
                });
                app.state.signature_result = Some(SignatureResult {
                    outcome,
                    start: Instant::now(),
                });
                cx.notify();
            });
            cx.background_executor().timer(RESULT).await;
            let _ = app.update(cx, |app, cx| {
                app.state.signature_result = None;
                cx.notify();
            });
            let _ = popup.update(cx, |_, window, _| window.remove_window());
            let _ = cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
