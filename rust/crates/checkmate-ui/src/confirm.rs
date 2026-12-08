//! Fenetre de confirmation d'emargement.
//!
//! Le moteur lance `checkmate-ui --confirm` quand CESAR ouvre un emargement.
//! La fenetre affiche le creneau, le temps restant et trois choix : present,
//! absent ou signature faite a la main. Le code de sortie porte la reponse :
//!
//! - `0` : present, le moteur signe ;
//! - `2` : absent ;
//! - `3` : signature faite a la main ;
//! - `4` : aucune reponse, delai ecoule ou fenetre fermee ;
//! - `1` : fenetre indisponible, le moteur utilise son repli.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use gpui::prelude::*;
use gpui::{
    App, Application, Bounds, Context, Div, FocusHandle, Image, ImageFormat, KeyDownEvent,
    MouseButton, Render, SharedString, Size, Task, TitlebarOptions, Window, WindowBounds,
    WindowKind, WindowOptions, div, px, relative,
};

use checkmate_core::status::Tone;

use crate::components::{self, ButtonKind};
use crate::theme::{Motion, Theme};

/// Code de sortie quand l'utilisateur est present.
pub const EXIT_PRESENT: u8 = 10;
/// Code de sortie quand la fenetre n'a pas pu s'ouvrir.
pub const EXIT_UNAVAILABLE: u8 = 1;
/// Code de sortie quand l'utilisateur est absent.
pub const EXIT_ABSENT: u8 = 2;
/// Code de sortie quand la signature a ete faite a la main sur CESAR.
pub const EXIT_MANUAL_SIGNED: u8 = 3;
/// Code de sortie quand aucune reponse n'a ete donnee.
pub const EXIT_NO_ANSWER: u8 = 4;

/// Largeur logique de la fenetre.
const WINDOW_WIDTH: f32 = 480.0;
/// Hauteur logique de la fenetre.
const WINDOW_HEIGHT: f32 = 420.0;
/// Seuil ou le compte a rebours passe en couleur d'alerte.
const WARNING_SECONDS: u64 = 60;

/// Reponse choisie dans la fenetre.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfirmAnswer {
    Present,
    Absent,
    ManualSigned,
    NoAnswer,
}

impl ConfirmAnswer {
    /// Code de sortie du processus.
    #[must_use]
    pub fn exit_code(self) -> u8 {
        match self {
            Self::Present => EXIT_PRESENT,
            Self::Absent => EXIT_ABSENT,
            Self::ManualSigned => EXIT_MANUAL_SIGNED,
            Self::NoAnswer => EXIT_NO_ANSWER,
        }
    }
}

/// Choix actif au clavier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ConfirmFocus {
    Present,
    Absent,
    Manual,
}

impl ConfirmFocus {
    fn next(self) -> Self {
        match self {
            Self::Present => Self::Absent,
            Self::Absent => Self::Manual,
            Self::Manual => Self::Present,
        }
    }

    fn previous(self) -> Self {
        match self {
            Self::Present => Self::Manual,
            Self::Absent => Self::Present,
            Self::Manual => Self::Absent,
        }
    }

    fn answer(self) -> ConfirmAnswer {
        match self {
            Self::Present => ConfirmAnswer::Present,
            Self::Absent => ConfirmAnswer::Absent,
            Self::Manual => ConfirmAnswer::ManualSigned,
        }
    }
}

/// Options lues sur la ligne de commande.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmOptions {
    /// Nom affiche dans la barre de titre.
    pub app_name: String,
    /// Nom du creneau, par exemple `E14 WINDOWS SERVER`.
    pub label: String,
    /// Delai avant la fermeture automatique.
    pub timeout: Duration,
}

impl Default for ConfirmOptions {
    fn default() -> Self {
        Self {
            app_name: "CheckMate".to_owned(),
            label: "Émargement CESAR".to_owned(),
            timeout: Duration::from_mins(5),
        }
    }
}

impl ConfirmOptions {
    /// Analyse les arguments qui suivent `--confirm`.
    pub fn from_args(args: &[String]) -> Result<Self, String> {
        let mut options = Self::default();
        let mut index = 0;
        while index < args.len() {
            match args[index].as_str() {
                "--app-name" => {
                    options.app_name = argument(args, index, "--app-name")?;
                    index += 2;
                }
                "--label" => {
                    options.label = argument(args, index, "--label")?;
                    index += 2;
                }
                "--timeout" => {
                    let value = argument(args, index, "--timeout")?;
                    let seconds = value
                        .parse::<u64>()
                        .map_err(|_| format!("délai invalide : {value}"))?
                        .clamp(1, 86_400);
                    options.timeout = Duration::from_secs(seconds);
                    index += 2;
                }
                other => return Err(format!("option inconnue : {other}")),
            }
        }
        options.app_name = clean_line(&options.app_name);
        if options.app_name.is_empty() {
            "CheckMate".clone_into(&mut options.app_name);
        }
        options.label = clean_line(&options.label);
        if options.label.is_empty() {
            "Émargement CESAR".clone_into(&mut options.label);
        }
        Ok(options)
    }
}

fn argument(args: &[String], index: usize, name: &str) -> Result<String, String> {
    args.get(index + 1)
        .cloned()
        .ok_or_else(|| format!("valeur manquante pour {name}"))
}

fn clean_line(value: &str) -> String {
    value
        .replace(['\r', '\n', '\t'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Lance la fenetre et rend le code de sortie a transmettre au moteur.
#[must_use]
pub fn run(options: ConfirmOptions) -> i32 {
    let answer = Arc::new(AtomicU8::new(EXIT_NO_ANSWER));
    let app_answer = Arc::clone(&answer);

    Application::new().run(move |cx: &mut App| {
        if let Err(error) = crate::fonts::register(cx) {
            checkmate_platform::log::warn(&format!("polices embarquées indisponibles : {error}"));
        }
        let window_options = WindowOptions {
            app_id: Some(checkmate_platform::APP_ID.to_owned()),
            titlebar: Some(TitlebarOptions {
                title: Some(options.app_name.clone().into()),
                appears_transparent: true,
                ..TitlebarOptions::default()
            }),
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                Size {
                    width: px(WINDOW_WIDTH),
                    height: px(WINDOW_HEIGHT),
                },
                cx,
            ))),
            window_min_size: Some(Size {
                width: px(WINDOW_WIDTH),
                height: px(WINDOW_HEIGHT),
            }),
            focus: true,
            show: true,
            kind: WindowKind::PopUp,
            is_movable: true,
            is_resizable: false,
            is_minimizable: false,
            #[cfg(target_os = "linux")]
            window_decorations: Some(gpui::WindowDecorations::Client),
            ..WindowOptions::default()
        };

        let window = cx.open_window(window_options, |window, cx| {
            let app = cx.new(|cx| ConfirmApp::new(options.clone(), Arc::clone(&app_answer), cx));
            app.update(cx, ConfirmApp::start);
            let focus = app.read(cx).focus.clone();
            window.focus(&focus);
            app
        });

        match window {
            Ok(handle) => {
                handle
                    .update(cx, |_, window, _| window.activate_window())
                    .ok();
            }
            Err(error) => {
                eprintln!("fenêtre de confirmation indisponible : {error}");
                app_answer.store(EXIT_UNAVAILABLE, Ordering::SeqCst);
                cx.quit();
            }
        }

        cx.on_window_closed(|cx| cx.quit()).detach();
        cx.activate(true);
    });

    i32::from(answer.load(Ordering::SeqCst))
}

/// Lance la fenetre depuis les arguments du binaire.
#[must_use]
pub fn run_from_args(args: &[String]) -> i32 {
    if checkmate_platform::headless_by_environment() {
        eprintln!("confirmation : mode sans fenêtre actif");
        return i32::from(EXIT_UNAVAILABLE);
    }
    match ConfirmOptions::from_args(args) {
        Ok(options) => run(options),
        Err(message) => {
            eprintln!("confirmation : {message}");
            i32::from(EXIT_UNAVAILABLE)
        }
    }
}

struct ConfirmApp {
    app_name: SharedString,
    label: SharedString,
    total: Duration,
    remaining: Duration,
    deadline: Instant,
    answer: Arc<AtomicU8>,
    answered: Option<ConfirmAnswer>,
    selection: ConfirmFocus,
    theme: Theme,
    focus: FocusHandle,
    timer: Option<Task<()>>,
}

impl ConfirmApp {
    fn new(options: ConfirmOptions, answer: Arc<AtomicU8>, cx: &mut Context<Self>) -> Self {
        let total = options.timeout;
        Self {
            app_name: options.app_name.into(),
            label: options.label.into(),
            total,
            remaining: total,
            deadline: Instant::now() + total,
            answer,
            answered: None,
            selection: ConfirmFocus::Present,
            theme: Theme::light(Motion::from_environment()),
            focus: cx.focus_handle(),
            timer: None,
        }
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        if self.timer.is_some() {
            return;
        }
        self.timer = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                let done = this
                    .update(cx, |app, cx| {
                        app.tick(cx);
                        app.answered.is_some()
                    })
                    .unwrap_or(true);
                if done {
                    break;
                }
            }
        }));
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        if self.answered.is_some() {
            return;
        }
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            self.finish(ConfirmAnswer::NoAnswer, cx);
            return;
        }
        if remaining.as_secs() != self.remaining.as_secs() {
            self.remaining = remaining;
            cx.notify();
        }
    }

    fn finish(&mut self, answer: ConfirmAnswer, cx: &mut Context<Self>) {
        if self.answered.is_some() {
            return;
        }
        self.answered = Some(answer);
        self.answer.store(answer.exit_code(), Ordering::SeqCst);
        cx.quit();
    }
}

impl Render for ConfirmApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::for_appearance(window.appearance(), Motion::from_environment());
        if theme != self.theme {
            self.theme = theme;
        }
        let theme = &self.theme;
        let warning = self.remaining.as_secs() <= WARNING_SECONDS;

        components::page(theme)
            .debug_selector(|| "confirm-root".to_owned())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => this.finish(ConfirmAnswer::NoAnswer, cx),
                    "tab" => {
                        this.selection = if event.keystroke.modifiers.shift {
                            this.selection.previous()
                        } else {
                            this.selection.next()
                        };
                        cx.notify();
                    }
                    "enter" | "return" => {
                        let answer = this.selection.answer();
                        this.finish(answer, cx);
                    }
                    _ => {}
                }
            }))
            .child(titlebar(theme, self.app_name.clone(), cx))
            .child(body(self, theme, warning, cx))
    }
}

fn titlebar(theme: &Theme, app_name: SharedString, cx: &mut Context<ConfirmApp>) -> Div {
    div()
        .flex()
        .items_center()
        .h(px(44.0))
        .px(px(16.0))
        .gap(px(8.0))
        .bg(theme.surface)
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(9.0))
                .flex_1()
                .h_full()
                .on_mouse_down(MouseButton::Left, |_, window, _| {
                    window.start_window_move();
                })
                .child(logo().size(px(22.0)))
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(Theme::weight_bold())
                        .text_color(theme.text)
                        .child(app_name),
                ),
        )
        .child(
            div()
                .id("confirm-close")
                .flex()
                .items_center()
                .justify_center()
                .size(px(28.0))
                .rounded(theme.radius_sm())
                .text_size(px(18.0))
                .text_color(theme.text_muted)
                .cursor_pointer()
                .hover(|style| style.bg(theme.surface_raised).text_color(theme.text))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.finish(ConfirmAnswer::NoAnswer, cx);
                }))
                .child("×"),
        )
}

fn body(app: &ConfirmApp, theme: &Theme, warning: bool, cx: &mut Context<ConfirmApp>) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .gap(px(14.0))
        .p(px(24.0))
        .child(status_row(app, theme, warning))
        .child(progress_bar(app, theme, warning))
        .child(content(app, theme))
        .child(actions(app, theme, cx))
        .child(manual_action(app, theme, cx))
        .child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(4.0))
                .child(footer(theme))
                .child(components::hint(
                    theme,
                    "Entrée pour valider · Échap pour fermer",
                )),
        )
}

fn status_row(app: &ConfirmApp, theme: &Theme, warning: bool) -> Div {
    let countdown = format_countdown(app.remaining);
    let status_color = if warning { theme.warning } else { theme.text };
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(components::badge(theme, "Émargement ouvert", Tone::Active))
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .font_family(theme.mono_family.clone())
                        .text_size(px(14.0))
                        .font_weight(Theme::weight_bold())
                        .text_color(status_color)
                        .child(countdown),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(theme.text_muted)
                        .child("restant"),
                ),
        )
}

fn progress_bar(app: &ConfirmApp, theme: &Theme, warning: bool) -> Div {
    let ratio = progress_ratio(app.remaining, app.total);
    div()
        .w_full()
        .h(px(5.0))
        .rounded(px(999.0))
        .bg(theme.surface_raised)
        .child(
            div()
                .h_full()
                .w(relative(ratio))
                .rounded(px(999.0))
                .bg(if warning { theme.warning } else { theme.accent }),
        )
}

fn content(app: &ConfirmApp, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(components::title(theme, app.label.clone()))
        .child(components::body(theme, "Es-tu présent en cours ?"))
        .child(components::muted(
            theme,
            "Si tu réponds présent, CheckMate signe à ta place sur CESAR.",
        ))
}

fn actions(app: &ConfirmApp, theme: &Theme, cx: &mut Context<ConfirmApp>) -> Div {
    div()
        .flex()
        .gap(px(10.0))
        .child(
            components::button(
                theme,
                "confirm-present",
                "Je suis présent",
                ButtonKind::Primary,
                true,
            )
            .flex_1()
            .h(px(44.0))
            .when(app.selection == ConfirmFocus::Present, |button| {
                button.border_2().border_color(theme.focus_ring)
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.finish(ConfirmAnswer::Present, cx);
            })),
        )
        .child(
            components::button(
                theme,
                "confirm-absent",
                "Je suis absent",
                ButtonKind::Secondary,
                true,
            )
            .flex_1()
            .h(px(44.0))
            .when(app.selection == ConfirmFocus::Absent, |button| {
                button.border_2().border_color(theme.focus_ring)
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.finish(ConfirmAnswer::Absent, cx);
            })),
        )
}

fn manual_action(app: &ConfirmApp, theme: &Theme, cx: &mut Context<ConfirmApp>) -> Div {
    div().w_full().child(
        components::button(
            theme,
            "confirm-manual",
            "J'ai signé à la main sur CESAR",
            ButtonKind::Ghost,
            true,
        )
        .w_full()
        .h(px(38.0))
        .when(app.selection == ConfirmFocus::Manual, |button| {
            button.border_2().border_color(theme.focus_ring)
        })
        .on_click(cx.listener(|this, _, _, cx| {
            this.finish(ConfirmAnswer::ManualSigned, cx);
        })),
    )
}

fn footer(theme: &Theme) -> Div {
    div().flex().justify_center().child(
        div()
            .id("confirm-open-dashboard")
            .text_size(px(12.0))
            .font_weight(Theme::weight_medium())
            .text_color(theme.accent)
            .cursor_pointer()
            .hover(|style| style.text_color(theme.text))
            .on_click(|_, _, _| {
                let _ = checkmate_platform::spawn_dashboard();
            })
            .child("Ouvrir CheckMate"),
    )
}

/// Logo partage avec le tableau de bord et les installeurs.
const LOGO_PNG: &[u8] = include_bytes!("../../../../watcher/assets/checkmate.png");

fn logo() -> gpui::Img {
    gpui::img(Arc::new(Image::from_bytes(
        ImageFormat::Png,
        LOGO_PNG.to_vec(),
    )))
}

fn format_countdown(remaining: Duration) -> String {
    let seconds = remaining.as_secs();
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

fn progress_ratio(remaining: Duration, total: Duration) -> f32 {
    if total.is_zero() {
        return 0.0;
    }
    (remaining.as_secs_f32() / total.as_secs_f32()).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::{
        ConfirmAnswer, ConfirmFocus, ConfirmOptions, EXIT_ABSENT, EXIT_MANUAL_SIGNED,
        EXIT_NO_ANSWER, EXIT_PRESENT, format_countdown, progress_ratio,
    };
    use std::time::Duration;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(ToString::to_string).collect()
    }

    #[test]
    fn les_codes_de_sortie_sont_stables() {
        assert_eq!(EXIT_PRESENT, 10);
        assert_ne!(EXIT_PRESENT, 0);
        assert_eq!(ConfirmAnswer::Present.exit_code(), EXIT_PRESENT);
        assert_eq!(ConfirmAnswer::Absent.exit_code(), EXIT_ABSENT);
        assert_eq!(ConfirmAnswer::ManualSigned.exit_code(), EXIT_MANUAL_SIGNED);
        assert_eq!(ConfirmAnswer::NoAnswer.exit_code(), EXIT_NO_ANSWER);
    }

    #[test]
    fn les_options_sont_lues() {
        let options = ConfirmOptions::from_args(&args(&[
            "--app-name",
            "CheckMate",
            "--label",
            "E14 WINDOWS SERVER",
            "--timeout",
            "42",
        ]))
        .expect("options valides");
        assert_eq!(options.app_name, "CheckMate");
        assert_eq!(options.label, "E14 WINDOWS SERVER");
        assert_eq!(options.timeout, Duration::from_secs(42));
    }

    #[test]
    fn les_valeurs_qui_ressemblent_a_des_options_sont_acceptees() {
        let options = ConfirmOptions::from_args(&args(&[
            "--app-name",
            "--help",
            "--label",
            "--version",
            "--timeout",
            "30",
        ]))
        .expect("les valeurs sont prises telles quelles");
        assert_eq!(options.app_name, "--help");
        assert_eq!(options.label, "--version");
        assert_eq!(options.timeout, Duration::from_secs(30));
    }

    #[test]
    fn les_options_ont_des_valeurs_sures() {
        let options = ConfirmOptions::from_args(&args(&["--label", "  E14\nWINDOWS  "]))
            .expect("options valides");
        assert_eq!(options.label, "E14 WINDOWS");
        assert_eq!(options.timeout, Duration::from_mins(5));
        assert!(ConfirmOptions::from_args(&args(&["--timeout"])).is_err());
        assert!(ConfirmOptions::from_args(&args(&["--inconnue"])).is_err());
    }

    #[test]
    fn la_navigation_clavier_fait_le_tour() {
        assert_eq!(ConfirmFocus::Present.next(), ConfirmFocus::Absent);
        assert_eq!(ConfirmFocus::Absent.next(), ConfirmFocus::Manual);
        assert_eq!(ConfirmFocus::Manual.next(), ConfirmFocus::Present);
        assert_eq!(ConfirmFocus::Present.previous(), ConfirmFocus::Manual);
        assert_eq!(ConfirmFocus::Manual.answer(), ConfirmAnswer::ManualSigned);
    }

    #[test]
    fn le_compte_a_rebours_est_formate() {
        assert_eq!(format_countdown(Duration::from_secs(272)), "04:32");
        assert_eq!(format_countdown(Duration::from_secs(5)), "00:05");
        assert_eq!(format_countdown(Duration::ZERO), "00:00");
    }

    #[test]
    fn la_barre_suit_le_temps_restant() {
        let total = Duration::from_secs(300);
        assert!((progress_ratio(Duration::from_secs(150), total) - 0.5).abs() < f32::EPSILON);
        assert!((progress_ratio(Duration::ZERO, total) - 0.0).abs() < f32::EPSILON);
        assert!((progress_ratio(total, Duration::ZERO) - 0.0).abs() < f32::EPSILON);
    }
}
