//! Tests de rendu `gpui::test` et captures textuelles de reference.
//!
//! GPUI 0.2.2 ne fournit pas d'API de capture d'image. Les captures sont donc
//! textuelles : elles figent l'ecran, le focus et les donnees affichees. Une
//! derive echoue avec un diff explicite. Pour regenerer volontairement :
//!
//! ```text
//! UPDATE_SNAPSHOTS=1 cargo test -p checkmate-ui --test render
//! ```

#![cfg(any(target_os = "linux", target_os = "freebsd"))]

use std::sync::Arc;

use gpui::{Modifiers, TestAppContext};

use checkmate_core::actions::ActionRequest;
use checkmate_core::setup::{
    Credentials, FinishPayload, SchedulePayload, SetupResult, SetupState, SetupStep,
    SignaturePayload,
};
use checkmate_core::status::{
    ActionResult, StatusSnapshot, VeilleExpectedView, VeilleFindingView, VeilleHistoryPoint,
    VeilleLessonView, VeilleView,
};
use checkmate_ui::app::{CheckmateApp, SignaturePopup};
use checkmate_ui::client::{ApiError, Backend, SetupBackend};
use checkmate_ui::state::{
    FocusId, FormState, Loadable, Overlay, Screen, SignatureOutcome, SignatureResult, VeilleForm,
};
use checkmate_ui::views;

struct Fake;

impl Fake {
    fn status() -> StatusSnapshot {
        serde_json::from_str(include_str!("../../../fixtures/api/status.json")).unwrap()
    }

    fn setup() -> SetupState {
        serde_json::from_str(include_str!("../../../fixtures/api/setup-state.json")).unwrap()
    }
}

fn veille_status() -> StatusSnapshot {
    StatusSnapshot {
        veille: Some(VeilleView {
            enabled: true,
            time: "19:00".to_owned(),
            reference_weeks: 8,
            per_course: true,
            daily_volume: true,
            volume_threshold: 1,
            notify: true,
            last_check_at: Some("2026-11-27T19:00:00".to_owned()),
            last_check_date: Some("2026-11-27".to_owned()),
            lessons: vec![
                VeilleLessonView {
                    start: "08:30".to_owned(),
                    end: "09:30".to_owned(),
                    course: "Mathématiques".to_owned(),
                    room: Some("A12".to_owned()),
                    status: "present".to_owned(),
                    expected: false,
                    finding: false,
                },
                VeilleLessonView {
                    start: "10:00".to_owned(),
                    end: "11:00".to_owned(),
                    course: "Anglais".to_owned(),
                    room: Some("A04".to_owned()),
                    status: "absent".to_owned(),
                    expected: false,
                    finding: true,
                },
            ],
            findings: vec![VeilleFindingView {
                course: "Anglais".to_owned(),
                start: "10:00".to_owned(),
                end: "11:00".to_owned(),
                reason: "usual_presence".to_owned(),
                reference_seen: 8,
                reference_present: 8,
            }],
            expected: vec![VeilleExpectedView {
                date: "2026-11-27".to_owned(),
                course: "Histoire".to_owned(),
                start: "14:00".to_owned(),
                note: None,
            }],
            history: vec![VeilleHistoryPoint {
                date: "2026-11-27".to_owned(),
                lessons: 2,
                absences: 1,
                unusual: true,
                findings: 1,
                expected: 0,
            }],
            reference_days: 40,
            daily_absences: 1,
            daily_median: 0,
            daily_threshold: 1,
            expected_count: 1,
            cancelled: 0,
            not_open: 0,
            unusual: true,
            checked_today: true,
        }),
        ..Fake::status()
    }
}

impl Backend for Fake {
    fn status(&self) -> Result<StatusSnapshot, ApiError> {
        Ok(Self::status())
    }
    fn action(&self, _: &ActionRequest) -> Result<ActionResult, ApiError> {
        Ok(ActionResult {
            ok: true,
            ..ActionResult::default()
        })
    }
}

impl SetupBackend for Fake {
    fn setup_state(&self) -> Result<SetupState, ApiError> {
        Ok(Self::setup())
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

type Harness<'a> = (gpui::Entity<CheckmateApp>, &'a mut gpui::VisualTestContext);

fn harness(cx: &mut TestAppContext) -> Harness<'_> {
    let (view, visual) =
        cx.add_window_view(|_, cx| CheckmateApp::with_backend(cx, Arc::new(Fake), Arc::new(Fake)));
    view.update(&mut visual.cx, |app, cx| {
        app.state.status = Loadable::Ready(Fake::status());
        app.state.ensure_focus();
        cx.notify();
    });
    (view, visual)
}

fn draw(cx: &mut gpui::VisualTestContext) {
    cx.update(|window, app| {
        let _ = window.draw(app);
    });
}

fn snapshot(state: &checkmate_ui::state::AppState, name: &str) {
    let expected = views::reference_lines(state).join("\n") + "\n";
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("snapshots")
        .join(format!("{name}-{}.txt", std::env::consts::OS));
    if std::env::var("UPDATE_SNAPSHOTS").is_ok_and(|value| value == "1") {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &expected).unwrap();
        return;
    }
    let actual = std::fs::read_to_string(&path).unwrap_or_else(|_| {
        panic!(
            "capture absente : {}. Lance UPDATE_SNAPSHOTS=1 cargo test -p checkmate-ui --test render",
            path.display()
        )
    });
    assert_eq!(actual, expected, "derive de rendu dans {}", path.display());
}

#[gpui::test]
fn le_tableau_de_bord_se_rend(cx: &mut TestAppContext) {
    let (view, visual) = harness(cx);
    draw(visual);
    assert!(visual.debug_bounds("dashboard").is_some());
    assert!(visual.debug_bounds("header").is_some());
    assert!(
        visual.debug_bounds("header-settings").is_some(),
        "bouton Parametres absent"
    );
    let actions = view.read_with(&visual.cx, |app, _| app.state.primary_actions());
    for action in actions {
        let selector = match action {
            checkmate_core::actions::ActionKind::MarkSigned => "action-mark-signed",
            checkmate_core::actions::ActionKind::InstallUpdate => "action-install-update",
            _ => continue,
        };
        assert!(
            visual.debug_bounds(selector).is_some(),
            "bouton absent : {selector}"
        );
    }
    view.update(&mut visual.cx, |app, cx| {
        app.state.open_settings();
        app.state.ensure_focus();
        cx.notify();
    });
    draw(visual);
    for selector in [
        "settings-credentials",
        "settings-signature",
        "settings-schedule",
        "settings-check-update",
        "settings-open-logs",
        "settings-support-bundle",
        "settings-quit",
    ] {
        assert!(
            visual.debug_bounds(selector).is_some(),
            "bouton de paramètres absent : {selector}"
        );
    }
    view.update(&mut visual.cx, |app, cx| {
        app.state.overlay = None;
        app.state.ensure_focus();
        cx.notify();
    });
    draw(visual);
    view.update(&mut visual.cx, |app, _| snapshot(&app.state, "dashboard"));
}

#[gpui::test]
fn la_fenetre_d_attente_s_affiche_pendant_la_signature(cx: &mut TestAppContext) {
    let (view, visual) = harness(cx);
    draw(visual);
    assert!(visual.debug_bounds("signing-overlay").is_none());
    view.update(&mut visual.cx, |app, cx| {
        app.state.status = Loadable::Ready(StatusSnapshot {
            mode: "signing".to_owned(),
            label: "Signature en cours".to_owned(),
            ..StatusSnapshot::default()
        });
        cx.notify();
    });
    draw(visual);
    assert!(visual.debug_bounds("signing-overlay").is_some());
}

#[gpui::test]
fn la_fin_de_signature_s_affiche(cx: &mut TestAppContext) {
    let (view, visual) = harness(cx);
    draw(visual);
    assert!(visual.debug_bounds("signature-result-overlay").is_none());
    for outcome in [SignatureOutcome::Succeeded, SignatureOutcome::Failed] {
        view.update(&mut visual.cx, |app, cx| {
            app.state.signature_result = Some(SignatureResult {
                outcome,
                start: std::time::Instant::now(),
            });
            cx.notify();
        });
        draw(visual);
        assert!(
            visual.debug_bounds("signature-result").is_some(),
            "la carte de fin de signature doit s'afficher"
        );
    }
}

#[gpui::test]
fn chaque_etape_de_l_assistant_se_rend(cx: &mut TestAppContext) {
    let (view, visual) = harness(cx);
    view.update(&mut visual.cx, |app, cx| {
        app.state.open_onboarding();
        app.state.setup = Some(Fake::setup());
        app.state.form = FormState::from_setup(&Fake::setup());
        cx.notify();
    });
    for step in SetupStep::ALL {
        view.update(&mut visual.cx, |app, cx| {
            app.state.step = step;
            app.state.ensure_focus();
            cx.notify();
        });
        draw(visual);
        let selector = match step {
            SetupStep::Presentation => "step-0",
            SetupStep::Credentials => "step-1",
            SetupStep::Signature => "step-2",
            SetupStep::Schedule => "step-3",
            SetupStep::Finish => "step-4",
        };
        assert!(
            visual.debug_bounds(selector).is_some(),
            "etape absente : {selector}"
        );
        if step == SetupStep::Signature {
            assert!(visual.debug_bounds("signature-pad").is_some());
        }
        view.update(&mut visual.cx, |app, _| {
            snapshot(&app.state, &format!("assistant-{}", step.index() + 1));
        });
    }
}

#[gpui::test]
fn la_modale_piege_le_focus(cx: &mut TestAppContext) {
    let (view, visual) = harness(cx);
    let note = Fake::status().release_note.unwrap();
    view.update(&mut visual.cx, |app, cx| {
        app.state.overlay = Some(Overlay::ReleaseNotes(note));
        app.state.ensure_focus();
        cx.notify();
    });
    draw(visual);
    assert!(visual.debug_bounds("modal").is_some(), "fond modal absent");
    assert!(
        visual.debug_bounds("modal-card").is_some(),
        "carte modale absente"
    );
    view.update(&mut visual.cx, |app, _| {
        assert_eq!(
            app.state.focus_order().len(),
            1,
            "focus piege dans la modale"
        );
    });
    view.update(&mut visual.cx, |app, _| {
        snapshot(&app.state, "modale-nouveautes");
    });
}

#[gpui::test]
fn un_clic_hors_des_reglages_ferme_le_panneau(cx: &mut TestAppContext) {
    let (view, visual) = harness(cx);
    view.update(&mut visual.cx, |app, cx| {
        app.state.open_settings();
        app.state.ensure_focus();
        cx.notify();
    });
    draw(visual);
    let modal = visual.debug_bounds("modal").expect("fond modal absent");
    let outside = modal.origin + gpui::point(gpui::px(8.0), gpui::px(8.0));
    visual.simulate_click(outside, Modifiers::default());
    view.update(&mut visual.cx, |app, _| {
        assert!(
            app.state.overlay.is_none(),
            "le clic hors du panneau doit le fermer"
        );
    });
    draw(visual);
    assert!(
        visual.debug_bounds("settings-panel").is_some(),
        "le panneau doit rester visible pendant son animation de sortie"
    );
}

#[gpui::test]
fn la_reconfiguration_offre_un_bouton_quitter_confirme(cx: &mut TestAppContext) {
    let (view, visual) = harness(cx);
    view.update(&mut visual.cx, |app, cx| {
        app.state.open_onboarding();
        cx.notify();
    });
    draw(visual);
    assert!(
        visual.debug_bounds("exit-reconfigure").is_none(),
        "la configuration initiale ne doit pas proposer de sortie"
    );

    view.update(&mut visual.cx, |app, cx| {
        app.state.open_reconfigure(SetupStep::Credentials);
        app.state.form.username.push('x');
        app.state.ensure_focus();
        cx.notify();
    });
    draw(visual);
    let bounds = visual
        .debug_bounds("exit-reconfigure")
        .expect("bouton quitter absent en reconfiguration");
    let centre = bounds.origin + gpui::point(bounds.size.width / 2.0, bounds.size.height / 2.0);
    visual.simulate_click(centre, Modifiers::default());
    view.update(&mut visual.cx, |app, _| {
        assert_eq!(
            app.state.overlay,
            Some(Overlay::ConfirmExitReconfigure),
            "la sortie doit demander confirmation"
        );
    });
    draw(visual);
    assert!(visual.debug_bounds("exit-stay").is_some());
    assert!(visual.debug_bounds("exit-discard").is_some());
    assert!(visual.debug_bounds("exit-save").is_some());
}

#[gpui::test]
fn echap_ferme_la_modale_au_clavier(cx: &mut TestAppContext) {
    let (view, visual) = harness(cx);
    view.update(&mut visual.cx, |app, cx| {
        app.state.overlay = Some(Overlay::SignatureConfirmation);
        app.state.ensure_focus();
        cx.notify();
    });
    let focus = view.read_with(&visual.cx, |app, _| app.focus_handle());
    visual.update(|window, _| window.focus(&focus));
    draw(visual);
    visual.simulate_event(gpui::KeyDownEvent {
        keystroke: gpui::Keystroke {
            key: "escape".to_owned(),
            key_char: None,
            modifiers: Modifiers::default(),
        },
        is_held: false,
    });
    view.update(&mut visual.cx, |app, _| {
        assert!(app.state.overlay.is_none(), "Echap doit fermer la modale");
    });
}

#[gpui::test]
fn le_focus_se_deplace_au_clavier(cx: &mut TestAppContext) {
    let (view, visual) = harness(cx);
    draw(visual);
    let focus = view.read_with(&visual.cx, |app, _| app.focus_handle());
    visual.update(|window, _| window.focus(&focus));
    visual.simulate_keystrokes("tab");
    view.update(&mut visual.cx, |app, _| {
        // Le statut de reference est « signed » : aucune action de premier plan.
        // Le focus part de Parametres et passe d'abord a l'onglet Veille.
        assert_eq!(app.state.focus, checkmate_ui::state::FocusId::OpenVeille);
    });
    visual.simulate_keystrokes("tab");
    view.update(&mut visual.cx, |app, _| {
        assert_eq!(app.state.focus, checkmate_ui::state::FocusId::OpenSettings);
    });
}

#[gpui::test]
fn deux_traits_de_signature_restent_tous_les_deux(cx: &mut TestAppContext) {
    let (view, visual) = harness(cx);
    view.update(&mut visual.cx, |app, cx| {
        app.state.open_onboarding();
        app.state.setup = Some(Fake::setup());
        app.state.form = FormState::from_setup(&Fake::setup());
        app.state.step = SetupStep::Signature;
        app.state.ensure_focus();
        cx.notify();
    });
    draw(visual);
    let bounds = visual
        .debug_bounds("signature-pad")
        .expect("zone de signature absente");
    assert!(
        bounds.size.height >= gpui::px(checkmate_ui::signature::PAD_HEIGHT),
        "zone de signature trop basse pour dessiner : {:?}",
        bounds.size.height
    );
    let at = |x: f32, y: f32| bounds.origin + gpui::point(gpui::px(x), gpui::px(y));
    let modifiers = Modifiers::default();
    for (x, y) in [(20.0, 20.0), (60.0, 30.0)] {
        visual.simulate_mouse_down(at(x, y), gpui::MouseButton::Left, modifiers);
        visual.simulate_mouse_move(
            at(x + 15.0, y + 8.0),
            Some(gpui::MouseButton::Left),
            modifiers,
        );
        visual.simulate_mouse_up(at(x + 30.0, y + 16.0), gpui::MouseButton::Left, modifiers);
    }
    let trace = view.read_with(&visual.cx, |app, _| app.state.form.signature.clone());
    let starts = trace
        .iter()
        .filter(|point| point.kind == checkmate_core::setup::PointKind::Start)
        .count();
    assert_eq!(starts, 2, "le second trait a efface le premier");
    assert!(trace.len() >= 6, "trace trop court : {}", trace.len());
}

#[gpui::test]
#[gpui::test]
fn le_bouton_autostart_bascule_au_clic(cx: &mut TestAppContext) {
    let (view, visual) = harness(cx);
    view.update(&mut visual.cx, |app, cx| {
        app.state.open_onboarding();
        app.state.setup = Some(Fake::setup());
        app.state.form = FormState::from_setup(&Fake::setup());
        app.state.step = SetupStep::Schedule;
        app.state.ensure_focus();
        cx.notify();
    });
    draw(visual);
    let avant = view.read_with(&visual.cx, |app, _| app.state.form.autostart);
    let bounds = visual
        .debug_bounds("autostart-toggle")
        .expect("bascule absente");
    let centre = bounds.origin + gpui::point(bounds.size.width / 2.0, bounds.size.height / 2.0);
    visual.simulate_click(centre, Modifiers::default());
    let apres = view.read_with(&visual.cx, |app, _| app.state.form.autostart);
    assert_ne!(
        avant, apres,
        "le clic n'a pas bascule le demarrage automatique"
    );
}

#[gpui::test]
fn la_banniere_de_redemarrage_propose_le_bouton(cx: &mut TestAppContext) {
    let (view, visual) = harness(cx);
    draw(visual);
    assert!(visual.debug_bounds("restart-now").is_none());
    view.update(&mut visual.cx, |app, cx| {
        if let Loadable::Ready(status) = &mut app.state.status {
            status.engine_running = true;
            status.restart_required = true;
        }
        cx.notify();
    });
    draw(visual);
    assert!(visual.debug_bounds("restart-now").is_some());
}

#[gpui::test]
fn le_moteur_arrete_propose_de_le_demarrer(cx: &mut TestAppContext) {
    let (_, visual) = harness(cx);
    draw(visual);
    assert!(visual.debug_bounds("start-engine").is_some());
}

#[gpui::test]
fn le_demarrage_du_moteur_affiche_l_attente(cx: &mut TestAppContext) {
    let (view, visual) = harness(cx);
    view.update(&mut visual.cx, |app, cx| {
        app.state.engine_starting = Some(std::time::Instant::now());
        cx.notify();
    });
    draw(visual);
    assert!(visual.debug_bounds("engine-starting").is_some());
}

#[gpui::test]
fn un_mot_de_passe_refuse_propose_de_le_changer(cx: &mut TestAppContext) {
    let (view, visual) = harness(cx);
    view.update(&mut visual.cx, |app, cx| {
        if let Loadable::Ready(status) = &mut app.state.status {
            status.last_error_kind = Some("credentials".to_owned());
        }
        cx.notify();
    });
    draw(visual);
    assert!(visual.debug_bounds("update-password").is_some());
}

#[gpui::test]
fn le_popup_de_signature_affiche_l_animation(cx: &mut TestAppContext) {
    let (view, _visual) = harness(cx);
    let stage = views::SignatureStage {
        signing: true,
        ..views::SignatureStage::default()
    };
    let (_popup, popup_visual) = cx.add_window_view(|_, cx| SignaturePopup::new(&view, stage, cx));
    view.update(&mut popup_visual.cx, |app, _| {
        app.state.status = Loadable::Ready(StatusSnapshot {
            mode: "signing".to_owned(),
            label: "Signature en cours".to_owned(),
            ..StatusSnapshot::default()
        });
    });
    popup_visual.update(|window, app| {
        let _ = window.draw(app);
    });
    assert!(
        popup_visual.debug_bounds("signature-popup").is_some(),
        "la fenetre d'animation doit se rendre"
    );
}

#[gpui::test]
fn l_ecran_veille_se_rend(cx: &mut TestAppContext) {
    let (view, visual) = harness(cx);
    view.update(&mut visual.cx, |app, cx| {
        app.state.screen = Screen::Veille;
        app.state.status = Loadable::Ready(veille_status());
        app.state.focus = FocusId::VeilleCheck;
        app.state.ensure_focus();
        cx.notify();
    });
    draw(visual);
    assert!(
        visual.debug_bounds("veille").is_some(),
        "ecran Veille absent"
    );
    for selector in [
        "veille-check",
        "veille-settings",
        "veille-expect-0",
        "veille-reset",
    ] {
        assert!(
            visual.debug_bounds(selector).is_some(),
            "controle de la veille absent : {selector}"
        );
    }
    view.update(&mut visual.cx, |app, _| snapshot(&app.state, "veille"));
}

#[gpui::test]
fn les_reglages_de_la_veille_se_rendent(cx: &mut TestAppContext) {
    let (view, visual) = harness(cx);
    let status = veille_status();
    let form = VeilleForm::from_view(status.veille.as_ref().expect("veille garnie"));
    view.update(&mut visual.cx, |app, cx| {
        app.state.screen = Screen::Veille;
        app.state.status = Loadable::Ready(status);
        app.state.veille_form = form;
        app.state.overlay = Some(Overlay::VeilleSettings);
        app.state.focus = FocusId::VeilleToggleEnabled;
        app.state.ensure_focus();
        cx.notify();
    });
    draw(visual);
    assert!(visual.debug_bounds("modal").is_some(), "fond modal absent");
    assert!(
        visual.debug_bounds("veille-settings").is_some(),
        "carte des reglages absente"
    );
    for selector in [
        "veille-enabled",
        "veille-per-course",
        "veille-daily-volume",
        "veille-notify",
        "veille-save",
        "veille-cancel",
    ] {
        assert!(
            visual.debug_bounds(selector).is_some(),
            "controle des reglages absent : {selector}"
        );
    }
    view.update(&mut visual.cx, |app, _| {
        snapshot(&app.state, "reglages-veille");
    });
}
