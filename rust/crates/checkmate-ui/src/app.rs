//! Application GPUI : fenetre, boucle de rafraichissement et effets.

use std::sync::Arc;
use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    AnimationExt, App, Application, ClipboardItem, Context, Entity, FocusHandle, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PathPromptOptions,
    Render, Task, Window, WindowOptions, px,
};

use checkmate_core::actions::{ActionKind, ActionRequest};
use checkmate_core::setup::{
    Credentials, FinishPayload, SchedulePayload, SetupResult, SignaturePayload, SignaturePoint,
};
use checkmate_core::status::StatusSnapshot;
use checkmate_platform::notify::{Notice, NoticeUrgency, NotifyOutcome};

use crate::animation;
use crate::client::{ApiError, Backend, SetupBackend};
use crate::components;
use crate::native_backend::NativeBackend;
use crate::native_setup::NativeSetup;
use crate::signature;
use crate::state::{
    AppState, Effect, FocusId, Key, Loadable, Overlay, Screen, SignatureOutcome, SignatureResult,
};
use crate::theme::{Motion, Theme};
use crate::views;

/// Intervalle de rafraichissement du tableau de bord.
const REFRESH_INTERVAL: Duration = Duration::from_secs(5);

/// Intervalle de surveillance du fichier d'etat, pour suivre de pres le debut
/// et la fin d'une signature sans interroger le moteur plus souvent.
const STATE_WATCH_INTERVAL: Duration = Duration::from_millis(200);

/// Duree d'affichage de l'animation de fin de signature.
const SIGNATURE_RESULT_DURATION: Duration = Duration::from_millis(2600);

/// Application racine.
#[allow(clippy::struct_excessive_bools)]
pub struct CheckmateApp {
    pub state: AppState,
    pub theme: Theme,
    focus: FocusHandle,
    backend: Arc<dyn Backend>,
    setup: Arc<dyn SetupBackend>,
    refresh: Option<Task<()>>,
    /// Surveillance du fichier d'etat du moteur.
    state_watch: Option<Task<()>>,
    drawing_signature: bool,
    /// Modale deja fermee, gardee le temps de son animation de sortie.
    closing_overlay: Option<Overlay>,
    /// Fenetre d'animation ouverte pendant la signature.
    signature_window: Option<gpui::WindowHandle<SignaturePopup>>,
    /// Vrai quand le moteur a ete vu en signature depuis la derniere fin.
    signature_seen: bool,
    /// Faux pour la fenetre de signature : elle ne doit pas demarrer le moteur.
    auto_start: bool,
    /// Derniere signature connue avant le debut de celle en cours.
    signing_signed_before: Option<String>,
    /// Derniere erreur connue avant le debut de celle en cours.
    signing_error_before: Option<String>,
    /// Fermeture differee deja programmee apres une signature sans resultat.
    signature_close_scheduled: bool,
}

impl CheckmateApp {
    /// Construit l'application avec le backend local.
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self::with_backend(
            cx,
            Arc::new(NativeBackend::discover()),
            Arc::new(NativeSetup::discover()),
        )
    }

    /// Construit l'application avec des backends injectes (tests).
    pub fn with_backend(
        cx: &mut Context<Self>,
        backend: Arc<dyn Backend>,
        setup: Arc<dyn SetupBackend>,
    ) -> Self {
        let motion = Motion::from_environment();
        let mut app = Self {
            state: AppState::default(),
            theme: Theme::light(motion),
            focus: cx.focus_handle(),
            backend,
            setup,
            refresh: None,
            state_watch: None,
            drawing_signature: false,
            closing_overlay: None,
            signature_window: None,
            signature_seen: false,
            auto_start: true,
            signing_signed_before: None,
            signing_error_before: None,
            signature_close_scheduled: false,
        };
        app.state.ensure_focus();
        app
    }

    /// Demarre le chargement initial et la boucle de rafraichissement.
    pub fn start(&mut self, cx: &mut Context<Self>) {
        self.refresh_status(cx);
        self.start_state_watch(cx);
        if self.refresh.is_some() {
            return;
        }
        self.refresh = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(REFRESH_INTERVAL).await;
                let running = this
                    .update(cx, |app, cx| {
                        app.refresh_status(cx);
                        true
                    })
                    .unwrap_or(false);
                if !running {
                    break;
                }
            }
        }));
    }

    /// Suit le fichier d'etat du moteur et rafraichit des qu'il change, pour
    /// ouvrir la fenetre de signature au vrai debut au lieu du prochain poll.
    fn start_state_watch(&mut self, cx: &mut Context<Self>) {
        if self.state_watch.is_some() {
            return;
        }
        let Some(path) = self.backend.state_file() else {
            return;
        };
        self.state_watch = Some(cx.spawn(async move |this, cx| {
            let mut stamp = state_stamp(&path);
            loop {
                cx.background_executor().timer(STATE_WATCH_INTERVAL).await;
                let current = state_stamp(&path);
                if current == stamp {
                    continue;
                }
                stamp = current;
                let alive = this
                    .update(cx, |app, cx| {
                        app.refresh_status(cx);
                        true
                    })
                    .unwrap_or(false);
                if !alive {
                    break;
                }
            }
        }));
    }

    fn refresh_status(&mut self, cx: &mut Context<Self>) {
        let backend = self.backend.clone();
        if self.state.status.ready().is_none() {
            self.state.status = Loadable::Loading;
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            let (result, signature, last_sent) = cx
                .background_executor()
                .spawn(async move {
                    (
                        backend.status(),
                        backend.signature().ok(),
                        backend.last_sent_signature(),
                    )
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                let previous_mode = app.state.status.ready().map(|status| status.mode.clone());
                let redraw = app.apply_status(result, cx);
                if signing_started(
                    previous_mode.as_deref(),
                    app.state.status.ready().map(|status| status.mode.as_str()),
                ) {
                    app.signature_seen = true;
                    app.signing_signed_before = app
                        .state
                        .status
                        .ready()
                        .and_then(|status| status.last_signed_at.clone());
                    app.signing_error_before = app
                        .state
                        .status
                        .ready()
                        .and_then(|status| status.last_error_at.clone());
                    app.open_signature_popup(cx);
                }
                app.finish_signature(cx);
                // Le moteur passe par un etat intermediaire avant de marquer le
                // creneau : on ne referme pas la fenetre au premier changement,
                // le resultat arrive juste apres.
                if !app.state.is_signing() && app.signature_seen {
                    app.schedule_signature_close(cx);
                }
                let signature_changed = signature.is_some_and(|points| {
                    if app.state.dashboard_signature == points {
                        return false;
                    }
                    app.state.dashboard_signature = points;
                    app.state.signature_animation_start = Some(std::time::Instant::now());
                    true
                });
                let sent_changed = app.state.last_sent_signature != last_sent;
                if sent_changed {
                    app.state.last_sent_signature = last_sent;
                }
                app.maybe_check_updates(cx);
                if redraw || signature_changed || sent_changed {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn apply_status(
        &mut self,
        result: Result<StatusSnapshot, ApiError>,
        cx: &mut Context<Self>,
    ) -> bool {
        let previous = self.state.status.clone();
        self.state.status = match result {
            Ok(status) => {
                self.state.error = None;
                Loadable::Ready(status)
            }
            Err(error) => Loadable::Failed(error),
        };
        if self
            .state
            .status
            .ready()
            .is_some_and(|status| status.engine_running)
        {
            self.state.engine_starting = None;
        }
        let overlay = self.state.overlay.clone();
        self.show_release_note();
        self.start_engine_once(cx);
        self.state.ensure_focus();
        if matches!(previous, Loadable::Loading) && !matches!(self.state.status, Loadable::Loading)
        {
            checkmate_platform::log::info(&format!(
                "statut initial en {} ms",
                launched_at().elapsed().as_millis()
            ));
        }
        let redraw = match (&previous, &self.state.status) {
            (Loadable::Ready(before), Loadable::Ready(after)) => status_changed(before, after),
            (Loadable::Failed(before), Loadable::Failed(after)) => before != after,
            (Loadable::Loading, Loadable::Loading) => false,
            _ => true,
        };
        redraw || self.state.overlay != overlay
    }

    /// Affiche la fin de signature quand le moteur quitte l'etat `signing`.
    fn finish_signature(&mut self, cx: &mut Context<Self>) {
        if !self.signature_seen || self.state.signature_result.is_some() {
            return;
        }
        let Some(status) = self.state.status.ready() else {
            return;
        };
        // Le moteur quitte `signing` avant d'ecrire la signature dans l'etat :
        // on conclut sur le mode, sinon sur l'horodatage de la derniere
        // signature ou de la derniere erreur.
        let mode = status.mode.as_str();
        if mode == "signing" {
            return;
        }
        // Une lecture vide pendant une ecriture atomique ne doit pas passer
        // pour une nouvelle signature : il faut un horodatage present.
        let signed_now =
            status.last_signed_at.is_some() && status.last_signed_at != self.signing_signed_before;
        let failed_now =
            status.last_error_at.is_some() && status.last_error_at != self.signing_error_before;
        let outcome = signature_outcome(mode, signed_now, failed_now);
        let Some(outcome) = outcome else {
            return;
        };
        self.signature_seen = false;
        self.signature_close_scheduled = false;
        let result = SignatureResult {
            outcome,
            start: std::time::Instant::now(),
        };
        self.state.signature_result = Some(result);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(SIGNATURE_RESULT_DURATION)
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.state.signature_result == Some(result) {
                    app.state.signature_result = None;
                    app.close_signature_popup(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Ferme la fenetre si la signature se termine sans resultat affichable.
    fn schedule_signature_close(&mut self, cx: &mut Context<Self>) {
        if self.signature_close_scheduled {
            return;
        }
        self.signature_close_scheduled = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(RESULT_GRACE).await;
            let _ = this.update(cx, |app, cx| {
                app.signature_close_scheduled = false;
                if app.state.signature_result.is_some() || app.state.is_signing() {
                    return;
                }
                app.signature_seen = false;
                app.close_signature_popup(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Ouvre la petite fenetre d'animation de signature, au premier plan sans
    /// voler le focus clavier.
    fn open_signature_popup(&mut self, cx: &mut Context<Self>) {
        if self.signature_window.is_some() {
            return;
        }
        let bounds = gpui::Bounds::centered(
            None,
            gpui::Size {
                width: px(470.0),
                height: px(340.0),
            },
            cx,
        );
        let options = WindowOptions {
            app_id: Some(checkmate_platform::APP_ID.to_owned()),
            titlebar: Some(gpui::TitlebarOptions {
                title: Some("CheckMate - signature".into()),
                // Windows et macOS : masque la barre de titre systeme. Sous
                // Linux, c'est `window_decorations` qui s'en charge.
                appears_transparent: true,
                ..gpui::TitlebarOptions::default()
            }),
            window_bounds: Some(gpui::WindowBounds::Windowed(bounds)),
            kind: gpui::WindowKind::PopUp,
            is_resizable: false,
            focus: false,
            // Sans decoration, la petite fenetre ressemble a une carte posee
            // sur le bureau ; elle se ferme d'elle-meme a la fin du resultat.
            window_decorations: Some(gpui::WindowDecorations::Client),
            ..WindowOptions::default()
        };
        let app = cx.entity();
        let stage = views::SignatureStage::from_state(&self.state);
        match cx.open_window(options, |_window, cx| {
            cx.new(|cx| SignaturePopup::new(&app, stage, cx))
        }) {
            Ok(handle) => self.signature_window = Some(handle),
            Err(error) => checkmate_platform::log::warn(&format!(
                "fenetre d'animation indisponible : {error}"
            )),
        }
    }

    /// Ferme la fenetre d'animation de signature si elle est ouverte.
    fn close_signature_popup(&mut self, cx: &mut Context<Self>) {
        let Some(handle) = self.signature_window.take() else {
            return;
        };
        let _ = handle.update(cx, |_, window, _| window.remove_window());
    }

    /// Empeche la fenetre de demarrer le moteur, en mode signature seule.
    pub fn disable_auto_start(&mut self) {
        self.auto_start = false;
    }

    /// Lance le moteur s'il est arrete, une seule fois par session de l'interface.
    ///
    /// Le demarrage automatique de session passe par la cle Run ; ceci couvre
    /// le cas ou l'utilisateur ouvre CheckMate alors que le moteur est absent.
    fn start_engine_once(&mut self, cx: &mut Context<Self>) {
        if !self.auto_start
            || self.state.auto_start_attempted
            || self.state.screen != Screen::Dashboard
            || self
                .state
                .status
                .ready()
                .is_none_or(|status| status.engine_running)
        {
            return;
        }
        self.state.auto_start_attempted = true;
        self.restart_action(cx);
    }

    /// Ouvre les nouveautes une seule fois, au premier instantane qui les porte.
    fn show_release_note(&mut self) {
        if self.state.screen != Screen::Dashboard || self.state.overlay.is_some() {
            return;
        }
        let note = match self.state.status.ready() {
            Some(status) => status.release_note.clone(),
            None => None,
        };
        if let Some(note) = note {
            self.state.overlay = Some(Overlay::ReleaseNotes(note));
            self.state.focus = FocusId::DialogCancel;
        }
    }

    fn apply_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let overlay = self.state.overlay.clone();
        let key = match translate_key(event) {
            Key::Copy => {
                if let Some(text) = self.state.focused_text() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
                }
                return;
            }
            Key::Paste(_) => Key::Paste(
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .unwrap_or_default(),
            ),
            key => key,
        };
        let effect = self.state.handle_key(key);
        self.state.ensure_focus();
        cx.notify();
        if effect == Effect::CloseOverlay {
            self.animate_closing(overlay, cx);
        }
        self.run_effect(effect, window, cx);
    }

    fn run_effect(&mut self, effect: Effect, window: &mut Window, cx: &mut Context<Self>) {
        match effect {
            Effect::None | Effect::CloseOverlay => {}
            Effect::Refresh => self.refresh_status(cx),
            Effect::Run(kind) => self.run_action(kind, cx),
            Effect::OpenVeille => self.open_veille(cx),
            Effect::OpenDashboard => self.open_dashboard(cx),
            Effect::VeilleCheck => self.veille_check(cx),
            Effect::OpenVeilleSettings => self.open_veille_settings(cx),
            Effect::SaveVeille => self.save_veille(cx),
            Effect::VeilleReset => self.veille_reset(cx),
            Effect::VeilleExpect {
                date,
                course,
                start,
            } => self.veille_expect(&date, &course, &start, cx),
            Effect::SetChannel(channel) => self.run_channel(channel, cx),
            Effect::DismissRelease => self.run_action(ActionKind::DismissRelease, cx),
            Effect::SaveCredentials => self.save_credentials(cx),
            Effect::TestLogin => self.test_login(cx),
            Effect::SaveSignature => self.save_signature(cx),
            Effect::ImportSignature => self.import_signature(cx),
            Effect::SaveSchedule => self.save_schedule(cx),
            Effect::TestNotification => self.test_notification(cx),
            Effect::GenerateSupportBundle => self.generate_support_bundle(cx),
            Effect::Finish => self.finish_setup(cx),
            Effect::ShowSignatureConfirmation => {
                self.state.overlay = Some(Overlay::SignatureConfirmation);
                self.state.focus = FocusId::DialogAccept;
                cx.notify();
            }
            Effect::OpenOnboarding => {
                self.state.open_onboarding();
                self.load_setup(cx);
                window.focus(&self.focus);
            }
            Effect::OpenReconfigure(step) => {
                self.state.open_reconfigure(step);
                self.load_setup(cx);
                window.focus(&self.focus);
            }
            Effect::ExitOnboarding => {
                self.state.finish_onboarding();
                self.refresh_status(cx);
                window.focus(&self.focus);
            }
            Effect::SaveAndExit => self.save_and_exit(cx),
            Effect::Quit => cx.quit(),
        }
    }

    fn run_action(&mut self, kind: ActionKind, cx: &mut Context<Self>) {
        let backend = self.backend.clone();
        self.state.busy = Some(kind);
        self.state.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let request = ActionRequest::new(kind);
            let result = cx
                .background_executor()
                .spawn(async move { backend.action(&request) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.state.busy = None;
                match result {
                    Ok(response) => {
                        app.state.message = Some(response.display_message());
                        app.state.apply_action_result(kind, &response);
                        if kind == ActionKind::CheckUpdate {
                            app.state.propose_pending_update();
                        }
                        if kind == ActionKind::Quit {
                            cx.quit();
                        } else if kind == ActionKind::DismissRelease {
                            app.state.overlay = None;
                        }
                    }
                    Err(error) => {
                        if kind == ActionKind::Restart {
                            app.state.engine_starting = None;
                        }
                        app.state.error = Some(error.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Verifie une seule fois les mises a jour quand une erreur apparait.
    ///
    /// Sans cela, l'archive de support serait proposee meme si une release
    /// plus recente corrige deja l'incident.
    fn maybe_check_updates(&mut self, cx: &mut Context<Self>) {
        if self.state.update_checked {
            return;
        }
        let has_error = matches!(
            self.state.status,
            Loadable::Ready(ref status) if status.mode == "error"
        );
        if !has_error {
            return;
        }
        self.state.update_checked = true;
        self.run_action(ActionKind::CheckUpdate, cx);
    }

    fn generate_support_bundle(&mut self, cx: &mut Context<Self>) {
        let backend = self.backend.clone();
        self.state.error = None;
        self.state.overlay = Some(Overlay::Progress(
            "Création de l'archive de support".to_owned(),
        ));
        self.state.focus = FocusId::DialogCancel;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { backend.support_bundle() })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.state.overlay = Some(match result {
                    Ok(path) => Overlay::Notice {
                        title: "Archive de support créée".to_owned(),
                        body: format!(
                            "{}\n\nEnvoie-la par mail ou sur le Discord de CheckMate.",
                            path.display()
                        ),
                        failed: false,
                    },
                    Err(error) => Overlay::Notice {
                        title: "Archive impossible".to_owned(),
                        body: error.to_string(),
                        failed: true,
                    },
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn run_channel(&mut self, channel: String, cx: &mut Context<Self>) {
        let backend = self.backend.clone();
        self.state.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let request = AppState::channel_request(&channel);
            let result = cx
                .background_executor()
                .spawn(async move { backend.action(&request) })
                .await;
            let _ = this.update(cx, |app, cx| {
                match result {
                    Ok(response) => {
                        app.state.channel_saved = Some(channel);
                        app.state.message = Some(response.display_message());
                    }
                    Err(error) => {
                        app.state.error = Some(error.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn load_setup(&mut self, cx: &mut Context<Self>) {
        let backend = self.setup.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { backend.setup_state() })
                .await;
            let _ = this.update(cx, |app, cx| {
                match result {
                    Ok(setup) => {
                        app.state.form = crate::state::FormState::from_setup(&setup);
                        app.state.saved_form = app.state.form.clone();
                        if setup.has_signature {
                            app.state.message =
                                Some("Une signature est déjà enregistrée.".to_owned());
                        }
                        app.state.setup = Some(setup);
                        app.state.ensure_focus();
                    }
                    Err(error) => {
                        app.state.error = Some(format!(
                            "{error}. L'assistant n'est pas ouvert : lance `checkmate-watcher setup`."
                        ));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn credentials(&self) -> Credentials {
        Credentials {
            base_url: self.state.form.base_url.clone(),
            username: self.state.form.username.clone(),
            password: self.state.form.password.clone(),
        }
    }

    fn test_login(&mut self, cx: &mut Context<Self>) {
        let backend = self.setup.clone();
        let credentials = self.credentials();
        self.state.error = None;
        self.state.message = Some("Test de connexion en cours...".to_owned());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    backend
                        .test_login(&credentials)
                        .and_then(|_| backend.save_credentials(&credentials))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.state.form.password.clear();
                match result {
                    Ok(response) => {
                        app.state.message = Some(response.message);
                        app.state.mark_credentials_saved();
                        if let Some(next) = app.state.step.next() {
                            app.state.step = next;
                        }
                        app.state.ensure_focus();
                    }
                    Err(error) => {
                        app.state.error = Some(error.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_credentials(&mut self, cx: &mut Context<Self>) {
        let backend = self.setup.clone();
        let credentials = self.credentials();
        self.state.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { backend.save_credentials(&credentials) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.state.form.password.clear();
                match result {
                    Ok(response) => {
                        app.state.message = Some(response.message);
                        app.state.mark_credentials_saved();
                    }
                    Err(error) => {
                        app.state.error = Some(error.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_signature(&mut self, cx: &mut Context<Self>) {
        let backend = self.setup.clone();
        let points = self.state.form.signature.clone();
        let payload = SignaturePayload { points };
        self.state.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { backend.save_signature(&payload) })
                .await;
            let _ = this.update(cx, |app, cx| {
                match result {
                    Ok(response) => {
                        app.state.message = Some(response.message);
                        app.state.mark_signature_saved();
                        app.state.ensure_focus();
                    }
                    Err(error) => {
                        app.state.error = Some(error.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn import_signature(&mut self, cx: &mut Context<Self>) {
        let path = self.state.form.import_path.trim().to_owned();
        if path.is_empty() {
            self.state.error = Some("Indique le chemin d'une image PNG ou JPG.".to_owned());
            cx.notify();
            return;
        }
        self.import_signature_path(std::path::Path::new(&path), cx);
    }

    /// Importe une signature depuis un chemin deja resolu.
    ///
    /// Le selecteur natif passe le chemin tel quel : pas de conversion en texte,
    /// qui perdrait un nom finissant par un espace ou non UTF-8.
    fn import_signature_path(&mut self, path: &std::path::Path, cx: &mut Context<Self>) {
        let points = match signature::points_from_path(path) {
            Ok(points) => points,
            Err(error) => {
                self.state.error = Some(error.to_string());
                cx.notify();
                return;
            }
        };
        self.state.form.signature.clone_from(&points);
        self.state.form.imported = true;
        let payload = serde_json::json!({ "points": points });
        let backend = self.setup.clone();
        self.state.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { backend.import_signature(payload) })
                .await;
            let _ = this.update(cx, |app, cx| {
                match result {
                    Ok(response) => {
                        app.state.message = Some(response.message);
                        app.state.mark_signature_saved();
                    }
                    Err(error) => {
                        app.state.error = Some(error.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Enregistre les changements en attente puis revient au tableau de bord.
    fn save_and_exit(&mut self, cx: &mut Context<Self>) {
        let form = self.state.form.clone();
        let saved = self.state.saved_form.clone();
        let credentials_changed = form.base_url != saved.base_url
            || form.username != saved.username
            || form.password != saved.password;
        let signature_changed = form.signature != saved.signature;
        let schedule_changed = form.days != saved.days || form.windows != saved.windows;
        let autostart_changed = form.autostart != saved.autostart;

        if !credentials_changed && !signature_changed && !schedule_changed && !autostart_changed {
            self.state.finish_onboarding();
            self.start(cx);
            cx.notify();
            return;
        }
        if credentials_changed && form.password.trim().is_empty() {
            self.state.error = Some(
                "Saisis ton mot de passe pour enregistrer les identifiants, \
                 ou quitte sans enregistrer."
                    .to_owned(),
            );
            cx.notify();
            return;
        }
        if signature_changed && (!form.has_signature() || !signature::is_usable(&form.signature)) {
            self.state.error = Some(
                "Dessine ou importe une signature valide avant d'enregistrer, \
                 ou quitte sans enregistrer."
                    .to_owned(),
            );
            cx.notify();
            return;
        }

        let backend = self.setup.clone();
        let credentials = Credentials {
            base_url: form.base_url.clone(),
            username: form.username.clone(),
            password: form.password.clone(),
        };
        let signature_payload = SignaturePayload {
            points: form.signature.clone(),
        };
        let schedule_payload = SchedulePayload {
            days: form.days.clone(),
            windows: form.windows.clone(),
        };
        let finish_payload = FinishPayload {
            autostart: form.autostart,
        };
        self.state.error = None;
        self.state.overlay = Some(Overlay::Progress(
            "Enregistrement des modifications".to_owned(),
        ));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    if credentials_changed {
                        backend
                            .test_login(&credentials)
                            .and_then(|_| backend.save_credentials(&credentials))?;
                    }
                    if signature_changed {
                        backend.save_signature(&signature_payload)?;
                    }
                    if schedule_changed {
                        backend.save_schedule(&schedule_payload)?;
                    }
                    if autostart_changed {
                        backend.finish_setup(&finish_payload)?;
                    }
                    Ok::<(), ApiError>(())
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                match result {
                    Ok(()) => {
                        app.state.overlay = None;
                        app.state.finish_onboarding();
                        app.state.message = Some("Modifications enregistrées.".to_owned());
                        app.start(cx);
                    }
                    Err(error) => {
                        app.state.overlay = None;
                        app.state.error = Some(error.to_string());
                    }
                }
                app.state.ensure_focus();
                cx.notify();
            });
        })
        .detach();
    }

    fn save_schedule(&mut self, cx: &mut Context<Self>) {
        let backend = self.setup.clone();
        let payload = SchedulePayload {
            days: self.state.form.days.clone(),
            windows: self.state.form.windows.clone(),
        };
        self.state.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { backend.save_schedule(&payload) })
                .await;
            let _ = this.update(cx, |app, cx| {
                match result {
                    Ok(response) => {
                        app.state.message = Some(response.message);
                        app.state.mark_schedule_saved();
                        if let Some(next) = app.state.step.next() {
                            app.state.step = next;
                        }
                        app.state.ensure_focus();
                    }
                    Err(error) => {
                        app.state.error = Some(error.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn test_notification(&mut self, cx: &mut Context<Self>) {
        self.state.error = None;
        self.state.message = Some("Test de notification en cours...".to_owned());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async {
                    let notice = Notice::new(
                        "CheckMate",
                        "Test de notification. Si tu ne la vois pas, \
                         coupe le mode silencieux.",
                    )
                    .with_urgency(NoticeUrgency::Normal);
                    #[cfg(target_os = "windows")]
                    let notice = notice.with_action("open", "Ouvrir le tableau de bord");
                    checkmate_platform::notify::send_and_wait(&notice)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                match outcome {
                    NotifyOutcome::Shown => {
                        app.state.message = Some(
                            "Notification envoyée. Si tu ne la vois pas, \
                             coupe le mode silencieux."
                                .to_owned(),
                        );
                    }
                    NotifyOutcome::FallbackShown => {
                        app.state.message = Some(
                            "Service de notification indisponible : une fenêtre de \
                             confirmation s'est affichée."
                                .to_owned(),
                        );
                    }
                    NotifyOutcome::Unavailable(reason) => {
                        app.state.error =
                            Some(format!("Notification impossible sur ce système : {reason}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn finish_setup(&mut self, cx: &mut Context<Self>) {
        let backend = self.setup.clone();
        let payload = FinishPayload {
            autostart: self.state.form.autostart,
        };
        self.state.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { backend.finish_setup(&payload) })
                .await;
            let _ = this.update(cx, |app, cx| {
                match result {
                    Ok(response) => {
                        app.state.message = Some(finish_message(&response));
                        app.state.finish_onboarding();
                        // La fenetre de configuration n'avait jamais demarre la
                        // boucle de statut : sans cela le tableau de bord reste
                        // bloque sur « Connexion au service... ».
                        app.start(cx);
                    }
                    Err(error) => {
                        app.state.error = Some(error.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Ouvre l'assistant au demarrage, sans fenetre deja affichee.
    pub fn open_onboarding_initial(&mut self, cx: &mut Context<Self>) {
        self.state.open_onboarding();
        self.load_setup(cx);
    }

    /// Ouvre l'assistant et charge son etat.
    pub fn open_onboarding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_effect(Effect::OpenOnboarding, window, cx);
    }

    /// Ouvre l'assistant sur la mise a jour des identifiants CESAR.
    pub fn open_credentials(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_effect(
            Effect::OpenReconfigure(checkmate_core::setup::SetupStep::Credentials),
            window,
            cx,
        );
    }

    /// Ouvre le panneau de parametres.
    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state.open_settings();
        self.state.ensure_focus();
        window.focus(&self.focus);
        cx.notify();
    }

    /// Ouvre l'ecran de la veille du soir.
    pub fn open_veille(&mut self, cx: &mut Context<Self>) {
        self.state.screen = Screen::Veille;
        self.state.focus = FocusId::VeilleCheck;
        cx.notify();
    }

    /// Revient au tableau de bord.
    pub fn open_dashboard(&mut self, cx: &mut Context<Self>) {
        self.state.screen = Screen::Dashboard;
        self.state.focus = FocusId::OpenVeille;
        cx.notify();
    }

    /// Ouvre les reglages de la veille.
    pub fn open_veille_settings(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = self
            .state
            .status
            .ready()
            .and_then(|status| status.veille.as_ref())
        {
            self.state.veille_form = crate::state::VeilleForm::from_view(view);
        }
        self.state.overlay = Some(Overlay::VeilleSettings);
        self.state.focus = FocusId::VeilleToggleEnabled;
        self.state.error = None;
        cx.notify();
    }

    fn veille_check(&mut self, cx: &mut Context<Self>) {
        let payload = serde_json::json!({
            "date": self.state.current_date(),
            "dry_run": false,
        });
        self.run_veille_action("veille-check", payload, cx);
    }

    fn veille_expect(&mut self, date: &str, course: &str, start: &str, cx: &mut Context<Self>) {
        let payload = serde_json::json!({
            "date": date,
            "course": course,
            "start": start,
        });
        self.run_veille_action("veille-expect", payload, cx);
    }

    fn veille_reset(&mut self, cx: &mut Context<Self>) {
        self.run_veille_action("veille-reset", serde_json::json!({}), cx);
    }

    fn save_veille(&mut self, cx: &mut Context<Self>) {
        let payload = match self.state.veille_form.payload() {
            Ok(payload) => payload,
            Err(error) => {
                self.state.error = Some(error);
                cx.notify();
                return;
            }
        };
        let backend = self.backend.clone();
        self.state.veille_busy = true;
        self.state.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let request = ActionRequest::veille("veille-save", payload);
            let result = cx
                .background_executor()
                .spawn(async move { backend.action(&request) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.state.veille_busy = false;
                match result {
                    Ok(response) => {
                        app.state.overlay = None;
                        app.state.message = Some(response.display_message());
                        app.refresh_status(cx);
                    }
                    Err(error) => {
                        app.state.error = Some(error.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn run_veille_action(
        &mut self,
        action: &'static str,
        payload: serde_json::Value,
        cx: &mut Context<Self>,
    ) {
        let backend = self.backend.clone();
        self.state.veille_busy = true;
        self.state.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let request = ActionRequest::veille(action, payload);
            let result = cx
                .background_executor()
                .spawn(async move { backend.action(&request) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.state.veille_busy = false;
                match result {
                    Ok(response) => {
                        app.state.message = Some(response.display_message());
                        app.refresh_status(cx);
                    }
                    Err(error) => {
                        app.state.error = Some(error.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Demande la sortie de la reconfiguration, avec confirmation si besoin.
    pub fn exit_reconfigure(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let effect = self.state.request_exit_onboarding();
        self.state.ensure_focus();
        window.focus(&self.focus);
        cx.notify();
        self.run_effect(effect, window, cx);
    }

    /// Quitte la reconfiguration sans enregistrer.
    pub fn discard_exit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state.focus = FocusId::DialogDiscard;
        let effect = self.state.handle_key(Key::Enter);
        self.state.ensure_focus();
        self.run_effect(effect, window, cx);
    }

    /// Ferme le panneau de parametres avec son animation de sortie.
    ///
    /// Appele quand le clic tombe hors du panneau : la modale reste affichee
    /// le temps du glissement, puis disparait.
    pub fn close_settings(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.state.overlay, Some(Overlay::Settings)) {
            return;
        }
        let overlay = self.state.overlay.clone();
        self.state.overlay = None;
        self.state.ensure_focus();
        self.animate_closing(overlay, cx);
        cx.notify();
    }

    /// Relance le chargement du tableau de bord.
    pub fn retry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.drawing_signature = false;
        self.run_effect(Effect::Refresh, window, cx);
    }

    /// Active une action du tableau de bord comme si Entree etait pressee.
    pub fn activate_dashboard(
        &mut self,
        kind: ActionKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.focus = FocusId::DashboardAction(kind);
        let effect = self.state.handle_key(Key::Enter);
        self.state.ensure_focus();
        self.run_effect(effect, window, cx);
    }

    /// Active une cible de focus comme si Entree etait pressee.
    pub fn activate_focus(&mut self, focus: FocusId, window: &mut Window, cx: &mut Context<Self>) {
        self.state.focus = focus;
        let effect = self.state.handle_key(Key::Enter);
        self.run_effect(effect, window, cx);
        self.state.ensure_focus();
        cx.notify();
    }

    /// Redemarre le service pour appliquer la configuration.
    ///
    /// Ignore un second clic tant que le moteur n'a pas repondu : le
    /// demarrage prend quelques secondes et le bouton reste visible.
    pub fn restart_action(&mut self, cx: &mut Context<Self>) {
        if self
            .state
            .engine_starting
            .is_some_and(|start| start.elapsed() < std::time::Duration::from_secs(30))
        {
            return;
        }
        self.state.engine_starting = Some(std::time::Instant::now());
        self.run_action(ActionKind::Restart, cx);
    }

    /// Change de canal de mise a jour.
    pub fn set_channel(&mut self, channel: String, cx: &mut Context<Self>) {
        self.state.message = Some(format!("Canal {channel} demande."));
        self.run_channel(channel, cx);
    }

    /// Place le focus sur une cible.
    pub fn set_focus(&mut self, target: FocusId, window: &mut Window, cx: &mut Context<Self>) {
        self.focus(target, window, cx);
    }

    /// Lance le test de connexion.
    pub fn test_login_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_effect(Effect::TestLogin, window, cx);
    }

    /// Enregistre les identifiants sans tester.
    pub fn save_credentials_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_effect(Effect::SaveCredentials, window, cx);
    }

    /// Importe une image de signature.
    pub fn import_signature_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_effect(Effect::ImportSignature, window, cx);
    }

    /// Ouvre le selecteur de fichier natif pour importer une signature.
    pub fn browse_signature_action(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choisir une image de signature".into()),
        });
        cx.spawn(async move |this, cx| {
            let paths = match receiver.await {
                Ok(Ok(paths)) => paths,
                Ok(Err(error)) => {
                    let _ = this.update(cx, |app, cx| {
                        app.state.error = Some(format!("selecteur de fichier : {error}"));
                        cx.notify();
                    });
                    return;
                }
                Err(_) => return,
            };
            let Some(path) = paths.and_then(|paths| paths.into_iter().next()) else {
                return;
            };
            let _ = this.update(cx, |app, cx| {
                app.state.form.import_path = path.display().to_string();
                app.import_signature_path(&path, cx);
            });
        })
        .detach();
    }

    /// Efface le trace courant.
    pub fn clear_signature(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state.form.signature.clear();
        self.state.form.imported = false;
        self.drawing_signature = false;
        self.set_focus(FocusId::SignatureClear, window, cx);
    }

    /// Demande la confirmation de signature.
    pub fn confirm_signature(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_effect(Effect::ShowSignatureConfirmation, window, cx);
    }

    /// Bascule un jour du planning.
    pub fn toggle_day(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.state.focus = FocusId::Day(index);
        self.state.toggle_day(index);
        self.state.ensure_focus();
        window.focus(&self.focus);
        cx.notify();
    }

    /// Declenche le test de notification.
    pub fn test_notification_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.run_effect(Effect::TestNotification, window, cx);
    }

    /// Revient a l'etape precedente, ou quitte la reconfiguration.
    pub fn previous_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let effect = self.state.go_back();
        self.state.ensure_focus();
        window.focus(&self.focus);
        cx.notify();
        self.run_effect(effect, window, cx);
    }

    /// Avance d'une etape, comme Entree sur Continuer.
    pub fn next_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state.focus = FocusId::Next;
        let effect = self.state.handle_key(Key::Enter);
        self.state.ensure_focus();
        self.run_effect(effect, window, cx);
    }

    /// Ferme les nouveautes et marque le resume comme vu.
    pub fn dismiss_release(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state.focus = FocusId::DialogCancel;
        self.run_effect(Effect::DismissRelease, window, cx);
    }

    /// Refuse la fenetre modale courante.
    pub fn cancel_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let overlay = self.state.overlay.clone();
        self.state.focus = FocusId::DialogCancel;
        let effect = self.state.handle_key(Key::Enter);
        self.state.ensure_focus();
        if effect == Effect::CloseOverlay {
            self.animate_closing(overlay, cx);
        }
        self.run_effect(effect, window, cx);
    }

    /// Garde la modale fermee a l'ecran le temps de son animation de sortie.
    fn animate_closing(&mut self, overlay: Option<Overlay>, cx: &mut Context<Self>) {
        let Some(overlay) = overlay else {
            return;
        };
        if self.theme.motion.reduced || matches!(overlay, Overlay::Progress(_)) {
            return;
        }
        self.closing_overlay = Some(overlay);
        cx.notify();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(180))
                .await;
            let _ = this.update(cx, |app, cx| {
                app.closing_overlay = None;
                cx.notify();
            });
        })
        .detach();
    }

    /// Accepte la fenetre modale courante.
    pub fn accept_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.state.focus = FocusId::DialogAccept;
        let effect = self.state.handle_key(Key::Enter);
        self.state.ensure_focus();
        self.run_effect(effect, window, cx);
    }

    /// Poignee de focus racine, pour les tests de rendu.
    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    fn focus(&mut self, target: FocusId, window: &mut Window, cx: &mut Context<Self>) {
        self.state.focus = target;
        window.focus(&self.focus);
        cx.notify();
    }

    fn start_signature(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.button != MouseButton::Left {
            return;
        }
        self.drawing_signature = true;
        self.state.form.imported = false;
        self.state.form.signature.push(SignaturePoint {
            x: f32::from(event.position.x),
            y: f32::from(event.position.y),
            kind: checkmate_core::setup::PointKind::Start,
        });
        window.focus(&self.focus);
        cx.notify();
    }

    fn draw_signature(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !self.drawing_signature {
            return;
        }
        self.state.form.signature.push(SignaturePoint {
            x: f32::from(event.position.x),
            y: f32::from(event.position.y),
            kind: checkmate_core::setup::PointKind::Move,
        });
        cx.notify();
    }

    fn end_signature(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        if !self.drawing_signature {
            return;
        }
        self.drawing_signature = false;
        self.state.form.signature.push(SignaturePoint {
            x: f32::from(event.position.x),
            y: f32::from(event.position.y),
            kind: checkmate_core::setup::PointKind::End,
        });
        cx.notify();
    }
}

/// Instant du lancement du processus, pour mesurer l'ouverture.
static LAUNCH: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

fn launched_at() -> std::time::Instant {
    *LAUNCH.get_or_init(std::time::Instant::now)
}

fn to_f32(value: u32) -> f32 {
    f32::from(u16::try_from(value).unwrap_or(u16::MAX))
}

fn finish_message(response: &SetupResult) -> String {
    match response.autostart.as_deref() {
        Some("installed") => {
            "Configuration terminée. Le démarrage automatique est actif.".to_owned()
        }
        Some("failed") => {
            "Configuration terminée, mais le démarrage automatique à échoué.".to_owned()
        }
        Some("disabled") => {
            "Configuration terminée. Le démarrage automatique est désactivé.".to_owned()
        }
        _ => response.message.clone(),
    }
}

fn translate_key(event: &KeyDownEvent) -> Key {
    let keystroke = &event.keystroke;
    let command = keystroke.modifiers.control || keystroke.modifiers.platform;
    match keystroke.key.as_str() {
        "tab" => {
            if keystroke.modifiers.shift {
                Key::BackTab
            } else {
                Key::Tab
            }
        }
        "enter" | "return" => Key::Enter,
        "space" => Key::Space,
        "escape" => Key::Escape,
        "backspace" => Key::Backspace,
        "c" if command => Key::Copy,
        "v" if command => Key::Paste(String::new()),
        _ if command || keystroke.modifiers.alt => Key::Char(String::new()),
        _ => match &keystroke.key_char {
            Some(text) if !text.is_empty() => Key::Char(text.clone()),
            _ => Key::Char(keystroke.key.clone()),
        },
    }
}

impl Render for CheckmateApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let motion = Motion::from_environment();
        let theme = Theme::for_appearance(window.appearance(), motion);
        if theme != self.theme {
            self.theme = theme;
        }
        let theme = &self.theme;
        let mut root = components::page(theme)
            .relative()
            .debug_selector(|| "app-root".to_owned())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                this.apply_key(event, window, cx);
            }))
            .child(views::header(&self.state, theme, cx));

        root = match self.state.screen {
            Screen::Dashboard => {
                let dashboard = views::dashboard(&self.state, theme, cx);
                if motion.reduced {
                    root.child(dashboard)
                } else {
                    root.child(dashboard.with_animation(
                        "dashboard-enter",
                        animation::tween(Duration::from_millis(420), animation::ease_out_quint),
                        |element, delta| element.opacity(delta).mt(px((1.0 - delta) * 18.0)),
                    ))
                }
            }
            Screen::Veille => root.child(views::veille(&self.state, theme, cx)),
            Screen::Onboarding => root.child(views::onboarding(
                &self.state,
                theme,
                cx,
                views::SignatureHandlers {
                    start: cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        this.start_signature(event, window, cx);
                    }),
                    draw: cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                        this.draw_signature(event, cx);
                    }),
                    end: cx.listener(|this, event: &MouseUpEvent, _, cx| {
                        this.end_signature(event, cx);
                    }),
                },
            )),
        };
        if let Some(stage) = views::signature_stage(&self.state, theme) {
            root = root.child(stage);
        }
        match self.state.overlay.clone() {
            Some(overlay) => root.child(views::modal(&self.state, theme, &overlay, cx, false)),
            None => match self.closing_overlay.clone() {
                Some(overlay) => root.child(views::modal(&self.state, theme, &overlay, cx, true)),
                None => root,
            },
        }
    }
}

/// Fenetre d'animation affichee pendant la signature.
///
/// Elle garde sa propre copie des donnees a afficher : lire l'etat de
/// l'application pendant le rendu est interdit quand l'entite est deja tenue
/// par la mise a jour qui vient d'ouvrir la fenetre.
pub struct SignaturePopup {
    stage: views::SignatureStage,
}

impl SignaturePopup {
    /// Construit la fenetre et suit les changements de l'application.
    pub fn new(
        app: &Entity<CheckmateApp>,
        stage: views::SignatureStage,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(app, |popup, app, cx| {
            popup.stage = views::SignatureStage::from_state(&app.read(cx).state);
            cx.notify();
        })
        .detach();
        Self { stage }
    }
}

impl Render for SignaturePopup {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let motion = Motion::from_environment();
        let theme = Theme::for_appearance(window.appearance(), motion);
        let mut root = components::page(&theme)
            .debug_selector(|| "signature-popup".to_owned())
            .flex()
            .items_center()
            .justify_center();
        if let Some(card) = views::signature_stage_card(&self.stage, &theme) {
            root = root.child(card);
        }
        root
    }
}

/// Date de derniere modification du fichier d'etat, si le fichier existe.
fn state_stamp(path: &std::path::Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .ok()
}

/// Vrai quand le moteur vient d'entrer en signature.
fn signing_started(previous: Option<&str>, current: Option<&str>) -> bool {
    previous != Some("signing") && current == Some("signing")
}

fn signature_outcome(mode: &str, signed_now: bool, failed_now: bool) -> Option<SignatureOutcome> {
    match mode {
        "signed" => Some(SignatureOutcome::Succeeded),
        "error" => Some(SignatureOutcome::Failed),
        _ if signed_now => Some(SignatureOutcome::Succeeded),
        _ if failed_now => Some(SignatureOutcome::Failed),
        _ => None,
    }
}

/// Vrai si l'instantane change quelque chose a l'ecran.
///
/// `now` et `uptime_seconds` bougent a chaque lecture ; seul l'affichage
/// formate de la duree compte, pour eviter un redessin toutes les 5 secondes.
fn status_changed(before: &StatusSnapshot, after: &StatusSnapshot) -> bool {
    if checkmate_core::timefmt::uptime(before.uptime_seconds)
        != checkmate_core::timefmt::uptime(after.uptime_seconds)
    {
        return true;
    }
    let mut left = before.clone();
    let mut right = after.clone();
    left.now.clear();
    right.now.clear();
    left.uptime_seconds = 0;
    right.uptime_seconds = 0;
    left != right
}

/// Lance l'application en fenetre sur le tableau de bord.
pub fn run() {
    run_screen(false, None, None);
}

/// Lance l'application en fenetre sur la veille du soir.
pub fn run_veille(config_path: Option<std::path::PathBuf>) {
    run_screen(false, config_path, Some(Screen::Veille));
}

/// Duree sans signature au bout de laquelle la fenetre lancee par le moteur
/// s'arrete d'elle-meme, pour ne pas laisser un processus perdu.
const SIGNATURE_WINDOW_IDLE: Duration = Duration::from_secs(30);

/// Duree maximale de vie de la fenetre lansee pour une signature.
const SIGNATURE_WINDOW_MAX: Duration = Duration::from_secs(300);

/// Delai accorde au resultat apres la fin de la signature avant de quitter.
const RESULT_GRACE: Duration = Duration::from_secs(4);

/// Lance la fenetre d'animation seule, pour une signature en cours.
///
/// Le moteur demarre ce processus au debut d'une signature, pour que la
/// fenetre apparaisse meme quand le tableau de bord est ferme. Si un tableau
/// de bord tourne deja, c'est lui qui affiche la fenetre et ce processus
/// s'arrete aussitot.
pub fn run_signature(config_path: Option<std::path::PathBuf>) {
    // Ne pas appeler `acquire()` ici : il enverrait une demande de focus au
    // tableau de bord deja ouvert, alors que sa propre fenetre suffit.
    if checkmate_platform::instance::dashboard_running() {
        return;
    }
    let instance = checkmate_platform::instance::acquire();
    if matches!(
        instance,
        checkmate_platform::instance::Acquisition::Existing
    ) {
        return;
    }
    Application::new().run(move |cx: &mut App| {
        // Garde le verrou pendant la signature : aucune autre fenetre ne prend
        // la main tant que l'animation tourne.
        let _guard = match instance {
            checkmate_platform::instance::Acquisition::Primary(guard) => Some(guard),
            _ => None,
        };
        let backend = config_path.map_or_else(NativeBackend::discover, NativeBackend::new);
        let app = cx.new(|cx| {
            CheckmateApp::with_backend(cx, Arc::new(backend), Arc::new(NativeSetup::discover()))
        });
        app.update(cx, |app, _| app.disable_auto_start());
        app.update(cx, CheckmateApp::start);
        cx.spawn(async move |cx| {
            // Sans fenetre, rien d'autre ne retient l'entite.
            let _app = app.clone();
            let started = std::time::Instant::now();
            let mut seen = false;
            let mut ended: Option<std::time::Instant> = None;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(150))
                    .await;
                let signing = cx
                    .update(|cx| app.read(cx).state.is_signing())
                    .unwrap_or(false);
                if signing {
                    seen = true;
                }
                // Une fois la signature finie, laisse le resultat s'afficher
                // et se refermer avant de quitter : le rafraichissement qui
                // pose ce resultat peut arriver juste apres cette lecture.
                if seen && !signing {
                    let ended_at = *ended.get_or_insert_with(std::time::Instant::now);
                    if ended_at.elapsed() > RESULT_GRACE {
                        break;
                    }
                }
                let elapsed = started.elapsed();
                if (!seen && elapsed > SIGNATURE_WINDOW_IDLE) || elapsed > SIGNATURE_WINDOW_MAX {
                    break;
                }
            }
            let _ = cx.update(|cx| cx.quit());
        })
        .detach();
    });
}

/// Lance l'application directement sur l'assistant.
pub fn run_setup() {
    run_screen(true, None, None);
}

/// Lance l'assistant sur un fichier de configuration explicite.
pub fn run_setup_at(config_path: std::path::PathBuf) {
    run_screen(true, Some(config_path), None);
}

#[allow(clippy::too_many_lines)]
fn run_screen(setup: bool, config_path: Option<std::path::PathBuf>, initial: Option<Screen>) {
    let _ = launched_at();
    let instance = checkmate_platform::instance::acquire();
    if matches!(
        instance,
        checkmate_platform::instance::Acquisition::Existing
    ) {
        if setup {
            let _ = checkmate_platform::instance::request_setup();
        } else {
            let _ = checkmate_platform::instance::request_focus();
        }
        return;
    }
    Application::new().run(move |cx: &mut App| {
        if let Err(error) = crate::fonts::register(cx) {
            checkmate_platform::log::warn(&format!("polices embarquees indisponibles : {error}"));
        }
        let spec = checkmate_platform::DASHBOARD_WINDOW;
        let title = if setup {
            "CheckMate - configuration"
        } else {
            "CheckMate"
        };
        let options = WindowOptions {
            app_id: Some(checkmate_platform::APP_ID.to_owned()),
            titlebar: Some(gpui::TitlebarOptions {
                title: Some(title.into()),
                ..gpui::TitlebarOptions::default()
            }),
            window_min_size: Some(gpui::Size {
                width: gpui::px(to_f32(spec.min_width)),
                height: gpui::px(to_f32(spec.min_height)),
            }),
            // Le tableau de bord s'ouvre maximise ; l'assistant reste une fenetre
            // de taille normale pour rester lisible.
            window_bounds: if setup {
                None
            } else {
                Some(gpui::WindowBounds::Maximized(gpui::Bounds::centered(
                    None,
                    gpui::Size {
                        width: gpui::px(to_f32(spec.width)),
                        height: gpui::px(to_f32(spec.height)),
                    },
                    cx,
                )))
            },
            ..WindowOptions::default()
        };
        let window = cx.open_window(options, |window, cx| {
            window.set_window_title(title);
            let app = match config_path.clone() {
                Some(path) => cx.new(|cx| {
                    CheckmateApp::with_backend(
                        cx,
                        Arc::new(NativeBackend::new(path.clone())),
                        Arc::new(NativeSetup::new(path)),
                    )
                }),
                None => cx.new(CheckmateApp::new),
            };
            if setup {
                app.update(cx, CheckmateApp::open_onboarding_initial);
            } else {
                app.update(cx, CheckmateApp::start);
                if let Some(screen) = initial {
                    app.update(cx, |app, _| {
                        app.state.screen = screen;
                        app.state.focus = if screen == Screen::Veille {
                            FocusId::VeilleCheck
                        } else {
                            FocusId::OpenSettings
                        };
                    });
                }
            }
            let focus = app.read(cx).focus.clone();
            window.focus(&focus);
            app
        });
        let window_handle = match window {
            Ok(handle) => {
                checkmate_platform::log::info(&format!(
                    "fenêtre ouverte en {} ms",
                    launched_at().elapsed().as_millis()
                ));
                Some(handle)
            }
            Err(error) => {
                eprintln!("fenêtre indisponible : {error}");
                cx.quit();
                None
            }
        };
        // La fenetre d'animation est un enfant de cette application : la
        // fermer ne doit pas quitter le tableau de bord.
        let dashboard = window_handle.as_ref().map(|handle| handle.window_id());
        if let checkmate_platform::instance::Acquisition::Primary(guard) = instance
            && let Some(handle) = window_handle
        {
            watch_instance(guard, handle, cx);
        }
        cx.on_window_closed(move |cx| {
            if !dashboard_still_open(cx, dashboard) {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
}

/// Vrai quand la fenetre principale est encore ouverte.
///
/// GPUI signale la fermeture de n'importe quelle fenetre ; seule celle du
/// tableau de bord doit arreter l'application.
fn dashboard_still_open(cx: &App, dashboard: Option<gpui::WindowId>) -> bool {
    dashboard.is_some_and(|id| cx.windows().iter().any(|window| window.window_id() == id))
}

/// Repond aux demandes d'un second lancement : focus ou assistant.
fn watch_instance(
    guard: checkmate_platform::instance::InstanceGuard,
    window: gpui::WindowHandle<CheckmateApp>,
    cx: &mut App,
) {
    use checkmate_platform::instance::InstanceRequest;

    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(250))
                .await;
            let Some(request) = guard.take_request() else {
                continue;
            };
            // La poignee designe la fenetre de cette application meme quand
            // elle n'est pas la fenetre active du bureau : `active_window`
            // pouvait rendre `None` et perdre la demande de premier plan.
            let alive = cx.update(|cx| {
                cx.activate(true);
                window
                    .update(cx, |app, window, cx| {
                        if request == InstanceRequest::Setup {
                            app.open_onboarding(window, cx);
                        }
                        window.activate_window();
                    })
                    .is_ok()
            });
            if !alive.unwrap_or(false) {
                break;
            }
        }
    })
    .detach();
}

/// Resume sans fenetre, pour le mode headless et les diagnostics.
pub fn headless_summary(backend: &dyn Backend) -> Result<String, ApiError> {
    let status = backend.status()?;
    Ok(format!(
        "{} {} mode={} creneau={} prochain={}",
        checkmate_core::NAME,
        status.version,
        status.mode,
        status.window.as_deref().unwrap_or("-"),
        status.next_window.as_deref().unwrap_or("-")
    ))
}

/// Libelle accessible de la fenetre courante, utile aux tests et aux journaux.
pub fn describe(state: &AppState) -> String {
    match &state.overlay {
        Some(Overlay::ReleaseNotes(_)) => "Nouveautes".to_owned(),
        Some(Overlay::SignatureConfirmation) => "Confirmation de signature".to_owned(),
        Some(Overlay::ConfirmExitReconfigure) => "Quitter la configuration".to_owned(),
        Some(
            Overlay::ConfirmAction { title, .. }
            | Overlay::Notice { title, .. }
            | Overlay::Progress(title),
        ) => title.clone(),
        Some(Overlay::Settings) => "Parametres".to_owned(),
        Some(Overlay::VeilleSettings) => "Réglages de la veille".to_owned(),
        Some(Overlay::ConfirmVeilleReset) => "Effacer l'historique".to_owned(),
        None => match state.screen {
            Screen::Dashboard => "Tableau de bord".to_owned(),
            Screen::Veille => "Veille du soir".to_owned(),
            Screen::Onboarding => format!("Assistant : {}", state.step.title()),
        },
    }
}

/// Re-export pour les tests de rendu.
pub use crate::views::reference_lines;

#[cfg(test)]
mod tests {
    use super::{describe, headless_summary};
    use crate::client::{ApiError, Backend, SetupBackend};
    use crate::state::{AppState, Screen};
    use checkmate_core::setup::{
        Credentials, FinishPayload, SchedulePayload, SetupResult, SetupState, SignaturePayload,
    };
    use checkmate_core::status::StatusSnapshot;
    use gpui::{KeyDownEvent, Keystroke, Modifiers};

    struct Fake;

    impl Backend for Fake {
        fn status(&self) -> Result<StatusSnapshot, ApiError> {
            let raw = include_str!("../../../fixtures/api/status.json");
            Ok(serde_json::from_str(raw).unwrap())
        }
        fn action(
            &self,
            _: &checkmate_core::actions::ActionRequest,
        ) -> Result<checkmate_core::status::ActionResult, ApiError> {
            Ok(checkmate_core::status::ActionResult {
                ok: true,
                ..Default::default()
            })
        }
    }

    impl SetupBackend for Fake {
        fn setup_state(&self) -> Result<SetupState, ApiError> {
            Ok(SetupState::default())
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

    fn key(key: &str) -> KeyDownEvent {
        KeyDownEvent {
            keystroke: Keystroke {
                key: key.to_owned(),
                key_char: Some(key.to_owned()),
                modifiers: Modifiers::default(),
            },
            is_held: false,
        }
    }

    #[test]
    fn la_fin_de_signature_donne_le_bon_resultat() {
        use crate::state::SignatureOutcome;

        assert_eq!(
            super::signature_outcome("signed", false, false),
            Some(SignatureOutcome::Succeeded)
        );
        assert_eq!(
            super::signature_outcome("error", false, false),
            Some(SignatureOutcome::Failed)
        );
        assert_eq!(
            super::signature_outcome("active", true, false),
            Some(SignatureOutcome::Succeeded)
        );
        assert_eq!(
            super::signature_outcome("active", false, true),
            Some(SignatureOutcome::Failed)
        );
        assert_eq!(super::signature_outcome("active", false, false), None);
    }

    #[test]
    fn la_fenetre_est_mise_en_avant_au_debut_de_la_signature() {
        use super::signing_started;

        assert!(signing_started(Some("watching"), Some("signing")));
        assert!(signing_started(None, Some("signing")));
        assert!(!signing_started(Some("signing"), Some("signing")));
        assert!(!signing_started(Some("signing"), Some("signed")));
        assert!(!signing_started(Some("watching"), Some("watching")));
    }

    #[test]
    fn le_fichier_d_etat_est_suivi_par_sa_date() {
        let directory =
            std::env::temp_dir().join(format!("checkmate-state-watch-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("dossier");
        let path = directory.join("state.json");
        assert!(super::state_stamp(&path).is_none());
        std::fs::write(&path, "{}").expect("etat");
        assert!(super::state_stamp(&path).is_some());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn traduit_les_touches_de_navigation() {
        assert_eq!(super::translate_key(&key("tab")), crate::state::Key::Tab);
        assert_eq!(
            super::translate_key(&key("escape")),
            crate::state::Key::Escape
        );
        assert_eq!(
            super::translate_key(&key("enter")),
            crate::state::Key::Enter
        );
        assert_eq!(
            super::translate_key(&key("e")),
            crate::state::Key::Char("e".to_owned())
        );
    }

    #[test]
    fn traduit_les_raccourcis_du_presse_papiers() {
        let mut copying = key("c");
        copying.keystroke.modifiers = Modifiers {
            control: true,
            ..Modifiers::default()
        };
        assert_eq!(super::translate_key(&copying), crate::state::Key::Copy);
        let mut pasting = key("v");
        pasting.keystroke.modifiers = Modifiers {
            control: true,
            ..Modifiers::default()
        };
        assert_eq!(
            super::translate_key(&pasting),
            crate::state::Key::Paste(String::new())
        );
    }

    #[test]
    fn decrit_l_ecran_courant() {
        let mut state = AppState::default();
        assert_eq!(describe(&state), "Tableau de bord");
        state.screen = Screen::Onboarding;
        assert_eq!(describe(&state), "Assistant : Bienvenue");
    }

    #[test]
    fn le_mode_headless_resume_l_etat() {
        let summary = headless_summary(&Fake).unwrap();
        assert!(summary.contains("mode=signed"));
        assert!(summary.contains("creneau=08:00-12:30"));
    }
}

#[cfg(test)]
mod status_tests {
    use super::status_changed;
    use checkmate_core::status::StatusSnapshot;

    fn instantane() -> StatusSnapshot {
        let raw = include_str!("../../../fixtures/api/status.json");
        serde_json::from_str(raw).expect("fixture")
    }

    #[test]
    fn un_now_different_ne_redessine_pas() {
        let before = instantane();
        let mut after = before.clone();
        after.now = "demain".to_owned();
        assert!(!status_changed(&before, &after));
    }

    #[test]
    fn un_label_different_redessine() {
        let before = instantane();
        let mut after = before.clone();
        after.label.push_str(" !");
        assert!(status_changed(&before, &after));
    }

    #[test]
    fn une_duree_formatee_identique_ne_redessine_pas() {
        let mut before = instantane();
        before.uptime_seconds = 125;
        let mut after = before.clone();
        after.uptime_seconds = 130;
        assert!(!status_changed(&before, &after));
    }

    #[test]
    fn une_minute_de_plus_redessine() {
        let mut before = instantane();
        before.uptime_seconds = 119;
        let mut after = before.clone();
        after.uptime_seconds = 120;
        assert!(status_changed(&before, &after));
    }
}
