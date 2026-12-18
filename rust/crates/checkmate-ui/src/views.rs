//! Rendu des ecrans : tableau de bord, assistant, fenetres modales.
//!
//! Les vues ne prennent aucune decision : elles lisent `AppState` et
//! delèguent les actions a `CheckmateApp`.

use std::time::Duration;

use gpui::prelude::*;
use gpui::{
    AnimationExt, AnyElement, App, ClickEvent, Context, Div, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, ObjectFit, SharedString, div, px,
};

use checkmate_core::absence;
use checkmate_core::actions::ActionKind;
use checkmate_core::setup::{DAYS, PointKind, SetupStep, SignaturePoint};
use checkmate_core::status::{
    StatusSnapshot, Tone, VeilleFindingView, VeilleLessonView, VeilleView,
};
use checkmate_core::timefmt;

use crate::animation;
use crate::app::CheckmateApp;
use crate::components::{self, ButtonKind};
use crate::signature;
use crate::state::{
    AppState, Field, FocusId, Loadable, Overlay, Screen, SignatureOutcome, SignatureResult,
};
use crate::theme::Theme;

/// Gestionnaires de la zone de signature, fournis par l'application.
pub struct SignatureHandlers<S, D, U> {
    pub start: S,
    pub draw: D,
    pub end: U,
}

/// En-tete commun.
/// Logo CheckMate embarque, partage avec le README et les installeurs.
const LOGO_PNG: &[u8] = include_bytes!("../../../../watcher/assets/checkmate.png");

fn logo() -> gpui::Img {
    gpui::img(std::sync::Arc::new(gpui::Image::from_bytes(
        gpui::ImageFormat::Png,
        LOGO_PNG.to_vec(),
    )))
}

#[allow(clippy::too_many_lines)]
pub fn header(state: &AppState, theme: &Theme, cx: &mut Context<CheckmateApp>) -> Div {
    let version = state.status.ready().map_or_else(
        || checkmate_core::VERSION.to_owned(),
        |status| status.version.clone(),
    );
    let channel = state
        .status
        .ready()
        .map_or_else(String::new, |status| status.channel.clone());
    let build = state.status.ready().map_or_else(
        || checkmate_core::VERSION.to_owned(),
        |status| status.build.clone(),
    );
    div()
        .debug_selector(|| "header".to_owned())
        .flex()
        .items_center()
        .justify_between()
        .w_full()
        .px(theme.spacing.xl)
        .py(theme.spacing.md)
        .border_b_1()
        .border_color(theme.border)
        .bg(theme.surface)
        .child(
            div()
                .flex()
                .items_center()
                .gap(theme.spacing.md)
                .child(logo().size(px(36.0)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_size(px(21.0))
                                .font_family(theme.font_display.clone())
                                .font_weight(Theme::weight_bold())
                                .child(checkmate_core::NAME),
                        )
                        .child(components::muted(
                            theme,
                            format!("version {version} · build {build}"),
                        )),
                )
                .when(!channel.is_empty(), |header| {
                    header.child(components::badge(
                        theme,
                        format!("canal {channel}"),
                        checkmate_core::status::Tone::Neutral,
                    ))
                }),
        )
        .when(
            matches!(state.screen, Screen::Dashboard | Screen::Veille),
            |header| {
                header.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme.spacing.xs)
                        .child(nav_item(
                            state,
                            theme,
                            cx,
                            "Tableau de bord",
                            Screen::Dashboard,
                            &FocusId::OpenDashboard,
                        ))
                        .child(nav_item(
                            state,
                            theme,
                            cx,
                            "Veille du soir",
                            Screen::Veille,
                            &FocusId::OpenVeille,
                        )),
                )
            },
        )
        .when(state.screen == Screen::Dashboard, |header| {
            header.child(
                components::button(
                    theme,
                    "header-settings",
                    "Parametres",
                    ButtonKind::Secondary,
                    true,
                )
                .debug_selector(|| "header-settings".to_owned())
                .when(state.focus == FocusId::OpenSettings, |button| {
                    button.border_2().border_color(theme.focus_ring)
                })
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.open_settings(window, cx);
                })),
            )
        })
        .when(
            state.screen == Screen::Onboarding && state.reconfigure_from.is_some(),
            |header| {
                header.child(
                    components::button(
                        theme,
                        "exit-reconfigure",
                        "Quitter",
                        ButtonKind::Secondary,
                        true,
                    )
                    .debug_selector(|| "exit-reconfigure".to_owned())
                    .when(state.focus == FocusId::ExitReconfigure, |button| {
                        button.border_2().border_color(theme.focus_ring)
                    })
                    .on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| {
                            this.exit_reconfigure(window, cx);
                        },
                    )),
                )
            },
        )
}

fn nav_item(
    state: &AppState,
    theme: &Theme,
    cx: &mut Context<CheckmateApp>,
    label: &'static str,
    screen: Screen,
    focus: &FocusId,
) -> gpui::Stateful<Div> {
    let active = state.screen == screen;
    let id = format!("nav-{}", label.replace(' ', "-").to_lowercase());
    components::button(
        theme,
        id,
        label,
        if active {
            ButtonKind::Secondary
        } else {
            ButtonKind::Ghost
        },
        true,
    )
    .when(active, |button| button.border_color(theme.accent))
    .when(state.focus == *focus, |button| {
        button.border_2().border_color(theme.focus_ring)
    })
    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
        if screen == Screen::Veille {
            this.open_veille(cx);
        } else {
            this.open_dashboard(cx);
        }
    }))
}

fn describe_focus(state: &AppState) -> String {
    match &state.focus {
        FocusId::DashboardAction(action) => format!("focus : {}", action.label()),
        FocusId::OpenDashboard => "focus : tableau de bord".to_owned(),
        FocusId::OpenVeille => "focus : veille du soir".to_owned(),
        FocusId::VeilleCheck => "focus : vérifier la veille".to_owned(),
        FocusId::VeilleSettings => "focus : réglages de la veille".to_owned(),
        FocusId::VeilleReset => "focus : réinitialiser l'historique".to_owned(),
        FocusId::VeilleSave => "focus : enregistrer la veille".to_owned(),
        FocusId::VeilleCancel => "focus : annuler".to_owned(),
        FocusId::VeilleToggleEnabled => "focus : activer la veille".to_owned(),
        FocusId::VeilleTogglePerCourse => "focus : signal par cours".to_owned(),
        FocusId::VeilleToggleDailyVolume => "focus : volume quotidien".to_owned(),
        FocusId::VeilleToggleNotify => "focus : notification".to_owned(),
        FocusId::VeilleExpect(index) => format!("focus : absence prévue {index}"),
        FocusId::OpenSettings => "focus : parametres".to_owned(),
        FocusId::SettingsCredentials => "focus : identifiants".to_owned(),
        FocusId::SettingsSignature => "focus : signature".to_owned(),
        FocusId::SettingsSchedule => "focus : planning".to_owned(),
        FocusId::SettingsCheckUpdate => "focus : vérifier les mises à jour".to_owned(),
        FocusId::SettingsOpenLogs => "focus : ouvrir les logs".to_owned(),
        FocusId::SettingsSupportBundle => "focus : archive de support".to_owned(),
        FocusId::SettingsQuit => "focus : quitter".to_owned(),
        FocusId::SupportProposal => "focus : signaler un probleme".to_owned(),
        FocusId::Retry => "focus : Réessayer".to_owned(),
        FocusId::Channel(channel) => format!("focus : canal {channel}"),
        FocusId::Field(field) => format!("focus : {}", field_label(field)),
        FocusId::Next => "focus : Continuer".to_owned(),
        FocusId::Back => "focus : Retour".to_owned(),
        FocusId::ExitReconfigure => "focus : terminer".to_owned(),
        FocusId::Day(index) => format!(
            "focus : {}",
            DAYS.get(*index).map_or("jour", |(_, label)| *label)
        ),
        FocusId::Autostart => "focus : demarrage automatique".to_owned(),
        FocusId::SignatureClear => "focus : effacer".to_owned(),
        FocusId::SignatureConfirm => "focus : valider".to_owned(),
        FocusId::ImportSignature => "focus : importer".to_owned(),
        FocusId::Window(index) => format!("focus : creneau {}", index + 1),
        FocusId::Step(step) => format!("focus : {}", step.title()),
        FocusId::DialogAccept | FocusId::DialogCancel | FocusId::DialogDiscard => {
            "focus : fenêtre".to_owned()
        }
    }
}

fn field_label(field: &Field) -> &'static str {
    match field {
        Field::BaseUrl => "adresse du site",
        Field::Username => "identifiant",
        Field::Password => "mot de passe",
        Field::ImportPath => "chemin de l'image",
        Field::VeilleTime => "heure du contrôle",
        Field::VeilleWeeks => "semaines de référence",
        Field::VeilleThreshold => "seuil de volume",
    }
}

/// Tableau de bord.
pub fn dashboard(
    state: &AppState,
    theme: &Theme,
    cx: &mut Context<CheckmateApp>,
) -> gpui::Stateful<Div> {
    div()
        .flex()
        .flex_col()
        .debug_selector(|| "dashboard".to_owned())
        .items_center()
        .w_full()
        .flex_1()
        .id("dashboard-scroll")
        .overflow_y_scroll()
        .child(
            components::content_column(theme)
                .py(theme.spacing.xl)
                .when_some(state.error.clone(), |column, error| {
                    column.child(components::error_banner(theme, error))
                })
                .when_some(state.message.clone(), |column, message| {
                    column.child(info_banner(theme, message))
                })
                .child(match &state.status {
                    Loadable::Loading => components::card(theme)
                        .child(components::empty_state(
                            theme,
                            "Connexion au service...",
                            "Lecture de l'état local",
                        ))
                        .into_any_element(),
                    Loadable::Failed(_) => error_screen(state, theme, cx).into_any_element(),
                    Loadable::Ready(status) => {
                        dashboard_ready(state, status, theme, cx).into_any_element()
                    }
                }),
        )
}

fn info_banner(theme: &Theme, message: String) -> Div {
    div()
        .p(theme.spacing.md)
        .rounded(theme.radius_sm())
        .border_1()
        .border_color(theme.border)
        .bg(theme.surface_raised)
        .text_size(px(13.0))
        .child(message)
}

fn error_screen(state: &AppState, theme: &Theme, cx: &mut Context<CheckmateApp>) -> Div {
    let (detail, guidance) = state
        .error_explanation()
        .unwrap_or_else(|| ("Erreur inconnue".to_owned(), ""));
    components::card(theme)
        .items_center()
        .child(components::heading(theme, "CheckMate n'est pas joignable"))
        .child(components::body(theme, detail))
        .child(components::muted(theme, guidance))
        .child(
            components::button(theme, "retry", "Réessayer", ButtonKind::Primary, true)
                .when(state.focus == FocusId::Retry, |button| {
                    button.border_2().border_color(theme.focus_ring)
                })
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.retry(window, cx);
                })),
        )
}

fn dashboard_ready(
    state: &AppState,
    status: &StatusSnapshot,
    theme: &Theme,
    cx: &mut Context<CheckmateApp>,
) -> Div {
    let tone = status.tone();
    let hero = components::card(theme)
        .child(components::section_label(theme, "Aujourd'hui"))
        .child({
            let mode = mode_label(&status.mode);
            let header = div()
                .flex()
                .items_center()
                .justify_between()
                .child(components::title(theme, status.label.clone()));
            if mode == status.label {
                header.child(components::badge(
                    theme,
                    "Tout va bien",
                    checkmate_core::status::Tone::Active,
                ))
            } else {
                header.child(components::badge(theme, mode, tone))
            }
        })
        .child(components::muted(
            theme,
            if status.started_at.is_empty() {
                "Moteur non démarré".to_owned()
            } else {
                format!(
                    "Surveillance active depuis {}",
                    timefmt::uptime(status.uptime_seconds)
                )
            },
        ))
        .child(components::divider(theme))
        .child(next_window_summary(status, theme))
        .child(facts_row(status, theme));
    let hero = animate_hero(hero, theme, &status.mode);
    let mut column = components::content_column(theme)
        .child(hero)
        .when_some(status.veille.clone(), |column, veille| {
            column.child(veille_dashboard_card(state, &veille, theme, cx))
        })
        .when(
            status.last_error_kind.as_deref() == Some("credentials"),
            |column| {
                column.child(
                    components::card(theme)
                        .child(components::body(theme, "Le mot de passe CESAR est refusé."))
                        .child(components::muted(
                            theme,
                            "Mets-le à jour pour reprendre la surveillance.",
                        ))
                        .child(
                            div().flex().justify_end().child(
                                components::button(
                                    theme,
                                    "update-password",
                                    "Mettre à jour le mot de passe",
                                    ButtonKind::Primary,
                                    true,
                                )
                                .debug_selector(|| "update-password".to_owned())
                                .on_click(cx.listener(
                                    |this, _: &ClickEvent, window, cx| {
                                        this.open_credentials(window, cx);
                                    },
                                )),
                            ),
                        ),
                )
            },
        )
        .children(engine_banners(state, status, theme, cx));

    column = column
        .child(
            div()
                .flex()
                .items_start()
                .gap(theme.spacing.lg)
                .child(div().flex_1().child(signature_card(state, theme)))
                .child(div().w(px(300.0)).child(schedule_card(status, theme))),
        )
        .child(counters_card(status, theme))
        .child(events_card(status, theme));
    if state.should_offer_support() {
        column = column.child(support_proposal_card(state, theme, cx));
    }
    column.child(actions_row(state, theme, cx))
}

fn veille_dashboard_card(
    state: &AppState,
    veille: &VeilleView,
    theme: &Theme,
    cx: &mut Context<CheckmateApp>,
) -> Div {
    let pending = veille.last_check_date.is_none() || veille.last_check_at.is_none();
    let detail = if !veille.enabled {
        "Désactivée. Ouvre les réglages pour choisir l'heure et les signaux.".to_owned()
    } else if pending {
        format!(
            "Aucun contrôle enregistré. Prochain contrôle à {}.",
            veille.time
        )
    } else if veille.unusual {
        let mut names = veille
            .findings
            .iter()
            .take(3)
            .map(|finding| format!("{} {}", finding.course, finding.start))
            .collect::<Vec<_>>();
        if veille.findings.len() > 3 {
            names.push(format!("et {} autres", veille.findings.len() - 3));
        }
        names.join(", ")
    } else if !veille.checked_today {
        format!(
            "En attente du contrôle du jour. Prochain contrôle à {}.",
            veille.time
        )
    } else {
        format!(
            "Aucune absence inhabituelle. Prochain contrôle à {}.",
            veille.time
        )
    };
    let last = veille
        .last_check_at
        .as_deref()
        .map_or_else(|| "jamais contrôlée".to_owned(), timefmt::date_time);
    components::card(theme)
        .debug_selector(|| "veille-card".to_owned())
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(theme.spacing.md)
                .child(components::section_label(theme, "Veille du soir"))
                .child(components::badge(
                    theme,
                    veille.status_label(),
                    veille.tone(),
                )),
        )
        .child(components::body(theme, detail))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(theme.spacing.md)
                .child(components::muted(
                    theme,
                    format!("Dernier contrôle : {last}"),
                ))
                .child(
                    components::button(
                        theme,
                        "open-veille",
                        "Voir le détail",
                        ButtonKind::Secondary,
                        true,
                    )
                    .when(state.focus == FocusId::OpenVeille, |button| {
                        button.border_2().border_color(theme.focus_ring)
                    })
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.open_veille(cx);
                    })),
                ),
        )
}

/// Ecran de la veille du soir.
pub fn veille(
    state: &AppState,
    theme: &Theme,
    cx: &mut Context<CheckmateApp>,
) -> gpui::Stateful<Div> {
    div()
        .flex()
        .flex_col()
        .debug_selector(|| "veille".to_owned())
        .items_center()
        .w_full()
        .flex_1()
        .id("veille-scroll")
        .overflow_y_scroll()
        .child(
            components::content_column(theme)
                .py(theme.spacing.xl)
                .when_some(state.error.clone(), |column, error| {
                    column.child(components::error_banner(theme, error))
                })
                .when_some(state.message.clone(), |column, message| {
                    column.child(info_banner(theme, message))
                })
                .child(match &state.status {
                    Loadable::Loading => components::card(theme)
                        .child(components::empty_state(
                            theme,
                            "Chargement de la veille...",
                            "Lecture de l'historique local",
                        ))
                        .into_any_element(),
                    Loadable::Failed(_) => error_screen(state, theme, cx).into_any_element(),
                    Loadable::Ready(status) => {
                        veille_ready(state, status, theme, cx).into_any_element()
                    }
                }),
        )
}

fn veille_hero_title(veille: &VeilleView) -> String {
    if !veille.enabled {
        "Veille désactivée".to_owned()
    } else if veille.last_check_date.is_none() || veille.last_check_at.is_none() {
        "En attente du premier contrôle".to_owned()
    } else if veille.unusual {
        match veille.findings.len() {
            1 => "1 absence inhabituelle".to_owned(),
            count => format!("{count} absences inhabituelles"),
        }
    } else if !veille.checked_today {
        "En attente du contrôle du jour".to_owned()
    } else {
        "Journée normale".to_owned()
    }
}

fn veille_hero_section(veille: &VeilleView) -> &'static str {
    let pending = veille.last_check_date.is_none() || veille.last_check_at.is_none();
    if pending || veille.checked_today {
        "Aujourd'hui"
    } else {
        "Dernier contrôle"
    }
}

fn veille_hero_detail(veille: &VeilleView) -> String {
    let last = veille.last_check_at.as_deref().map_or_else(
        || "aucun contrôle enregistré".to_owned(),
        timefmt::date_time,
    );
    if veille.enabled {
        format!(
            "Dernier contrôle : {last}. Prochain contrôle à {}.",
            veille.time
        )
    } else {
        format!("Dernier contrôle : {last}. Aucun contrôle automatique planifié.")
    }
}

#[allow(clippy::too_many_lines)]
fn veille_ready(
    state: &AppState,
    status: &StatusSnapshot,
    theme: &Theme,
    cx: &mut Context<CheckmateApp>,
) -> Div {
    let Some(veille) = status.veille.as_ref() else {
        return components::card(theme)
            .child(components::heading(theme, "Veille du soir"))
            .child(components::muted(
                theme,
                "Le service n'a pas encore publié l'état de la veille.",
            ));
    };
    let title = veille_hero_title(veille);
    let detail = veille_hero_detail(veille);
    let mut hero = components::card(theme)
        .child(components::section_label(
            theme,
            veille_hero_section(veille),
        ))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(theme.spacing.md)
                .child(components::heading(theme, title))
                .child(components::badge(
                    theme,
                    veille.status_label(),
                    veille.tone(),
                )),
        )
        .child(components::muted(theme, detail))
        .child(components::divider(theme))
        .child(
            div()
                .flex()
                .justify_between()
                .gap(theme.spacing.md)
                .child(components::stat(
                    theme,
                    "Absences",
                    veille.daily_absences.to_string(),
                ))
                .child(components::stat(
                    theme,
                    "Prévues",
                    veille.expected_count.to_string(),
                ))
                .child(components::stat(
                    theme,
                    "Annulés",
                    veille.cancelled.to_string(),
                ))
                .child(components::stat(
                    theme,
                    "Référence",
                    format!("{} sem.", veille.reference_weeks),
                )),
        );
    if !veille.findings.is_empty() {
        hero =
            hero.child(components::divider(theme)).child(
                div().flex().flex_col().gap(theme.spacing.xs).children(
                    veille.findings.iter().enumerate().map(|(index, finding)| {
                        veille_finding_row(state, theme, cx, index, finding)
                    }),
                ),
            );
    } else if veille.enabled {
        hero = hero.child(components::muted(
            theme,
            "Aucune absence inhabituelle n'a été détectée.",
        ));
    }

    let mut column = components::content_column(theme)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(theme.spacing.md)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(components::title(theme, "Veille du soir"))
                        .child(components::muted(
                            theme,
                            "Compare les absences CESAR à ton habitude, chaque soir.",
                        )),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(theme.spacing.sm)
                        .child(
                            components::button(
                                theme,
                                "veille-check",
                                if state.veille_busy {
                                    "Vérification..."
                                } else {
                                    "Vérifier maintenant"
                                },
                                ButtonKind::Secondary,
                                !state.veille_busy,
                            )
                            .debug_selector(|| "veille-check".to_owned())
                            .when(state.focus == FocusId::VeilleCheck, |button| {
                                button.border_2().border_color(theme.focus_ring)
                            })
                            .on_click(cx.listener(
                                |this, _: &ClickEvent, window, cx| {
                                    this.activate_focus(FocusId::VeilleCheck, window, cx);
                                },
                            )),
                        )
                        .child(
                            components::button(
                                theme,
                                "veille-settings",
                                "Réglages",
                                ButtonKind::Ghost,
                                true,
                            )
                            .debug_selector(|| "veille-settings".to_owned())
                            .when(state.focus == FocusId::VeilleSettings, |button| {
                                button.border_2().border_color(theme.focus_ring)
                            })
                            .on_click(cx.listener(
                                |this, _: &ClickEvent, window, cx| {
                                    this.activate_focus(FocusId::VeilleSettings, window, cx);
                                },
                            )),
                        ),
                ),
        )
        .child(hero)
        .child(
            div()
                .flex()
                .items_start()
                .gap(theme.spacing.lg)
                .child(div().flex_1().child(veille_lessons_card(veille, theme)))
                .child(
                    div()
                        .w(px(310.0))
                        .flex()
                        .flex_col()
                        .gap(theme.spacing.lg)
                        .child(veille_reference_card(veille, theme))
                        .child(veille_expected_card(veille, theme)),
                ),
        )
        .child(veille_history_card(state, veille, theme, cx));
    column = column.child(
        div()
            .flex()
            .justify_between()
            .items_center()
            .child(components::muted(
                theme,
                "Les données sont lues dans CESAR puis conservées uniquement sur cet appareil.",
            )),
    );
    column
}

fn veille_finding_row(
    state: &AppState,
    theme: &Theme,
    cx: &mut Context<CheckmateApp>,
    index: usize,
    finding: &VeilleFindingView,
) -> Div {
    let reason = if finding.reason == "usual_presence" {
        "cours habituellement suivi"
    } else {
        "volume quotidien inhabituel"
    };
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(theme.spacing.md)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(1.0))
                .child(components::body(
                    theme,
                    format!("{} · {}", finding.course, finding.start),
                ))
                .child(components::muted(theme, reason)),
        )
        .child(
            components::button(
                theme,
                format!("veille-expect-{index}"),
                "Marquer prévue",
                ButtonKind::Secondary,
                !state.veille_busy,
            )
            .debug_selector(move || format!("veille-expect-{index}"))
            .when(state.focus == FocusId::VeilleExpect(index), |button| {
                button.border_2().border_color(theme.focus_ring)
            })
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.activate_focus(FocusId::VeilleExpect(index), window, cx);
            })),
        )
}

fn veille_lessons_card(veille: &VeilleView, theme: &Theme) -> Div {
    let mut card = components::card(theme).child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .child(components::section_label(theme, "Cours du jour"))
            .child(components::muted(
                theme,
                veille.last_check_date.clone().unwrap_or_default(),
            )),
    );
    if veille.lessons.is_empty() {
        card = card.child(components::muted(
            theme,
            "Aucun cours lu dans CESAR. Le contrôle du soir les récupérera.",
        ));
        return card;
    }
    card.child(
        div().flex().flex_col().children(
            veille
                .lessons
                .iter()
                .map(|lesson| veille_lesson_row(theme, lesson)),
        ),
    )
}

fn veille_lesson_row(theme: &Theme, lesson: &VeilleLessonView) -> Div {
    let badge = if lesson.expected {
        (String::from("Prévue"), Tone::Neutral)
    } else if lesson.finding {
        (String::from("Inhabituelle"), Tone::Warning)
    } else {
        match lesson.status.as_str() {
            "present" => (String::from("Présent"), Tone::Active),
            "absent" => (String::from("Absent"), Tone::Error),
            "justified" => (String::from("Justifiée"), Tone::Neutral),
            "cancelled" => (String::from("Annulé"), Tone::Neutral),
            "not_open" => (String::from("Non ouvert"), Tone::Idle),
            _ => (String::from("Inconnu"), Tone::Neutral),
        }
    };
    div()
        .flex()
        .items_center()
        .gap(theme.spacing.md)
        .py(theme.spacing.sm)
        .border_t_1()
        .border_color(theme.border)
        .child(
            div()
                .w(px(46.0))
                .font_family(theme.mono_family.clone())
                .text_size(px(12.0))
                .text_color(theme.text_muted)
                .child(lesson.start.clone()),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(1.0))
                .flex_1()
                .min_w(px(0.0))
                .child(
                    div()
                        .text_size(px(14.0))
                        .font_weight(Theme::weight_medium())
                        .child(lesson.course.clone()),
                )
                .when_some(lesson.room.clone(), |column, room| {
                    column.child(components::muted(theme, room))
                }),
        )
        .child(components::badge(theme, badge.0, badge.1))
}

fn veille_reference_card(veille: &VeilleView, theme: &Theme) -> Div {
    components::card(theme)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(components::section_label(theme, "Référence"))
                .child(components::muted(
                    theme,
                    format!("{} semaines", veille.reference_weeks),
                )),
        )
        .child(veille_ref_row(
            theme,
            "Fenêtre",
            format!("{} semaines", veille.reference_weeks),
        ))
        .child(veille_ref_row(
            theme,
            "Seuil de volume",
            format!("Médiane + {}", veille.volume_threshold),
        ))
        .child(veille_ref_row(
            theme,
            "Jours de référence",
            veille.reference_days.to_string(),
        ))
        .child(veille_ref_row(
            theme,
            "Signal par cours",
            if veille.per_course { "Oui" } else { "Non" }.to_owned(),
        ))
        .child(veille_ref_row(
            theme,
            "Volume quotidien",
            if veille.daily_volume { "Oui" } else { "Non" }.to_owned(),
        ))
}

fn veille_ref_row(theme: &Theme, label: &str, value: String) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(theme.spacing.md)
        .py(px(4.0))
        .child(components::muted(theme, label.to_owned()))
        .child(
            div()
                .text_size(px(13.0))
                .font_weight(Theme::weight_medium())
                .child(value),
        )
}

fn veille_expected_card(veille: &VeilleView, theme: &Theme) -> Div {
    let mut card =
        components::card(theme).child(components::section_label(theme, "Absences prévues"));
    if veille.expected.is_empty() {
        return card.child(components::muted(theme, "Aucune absence prévue."));
    }
    card = card.child(div().flex().flex_col().gap(theme.spacing.xs).children(
        veille.expected.iter().map(|expected| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(theme.spacing.sm)
                .child(components::body(
                    theme,
                    format!("{} · {}", expected.course, expected.start),
                ))
                .child(components::muted(theme, timefmt::date(&expected.date)))
        }),
    ));
    card.child(components::muted(
        theme,
        "Ajoute une absence avec `checkmate veille expect`.",
    ))
}

fn veille_history_card(
    state: &AppState,
    veille: &VeilleView,
    theme: &Theme,
    cx: &mut Context<CheckmateApp>,
) -> Div {
    components::card(theme)
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(components::section_label(theme, "Historique"))
                .child(components::muted(
                    theme,
                    format!("{} dernières semaines", veille.reference_weeks),
                )),
        )
        .child(veille_history_grid(state, veille, theme))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(theme.spacing.md)
                .child(veille_history_legend(theme))
                .child(
                    components::button(
                        theme,
                        "veille-reset",
                        "Réinitialiser l'historique",
                        ButtonKind::Danger,
                        true,
                    )
                    .debug_selector(|| "veille-reset".to_owned())
                    .when(state.focus == FocusId::VeilleReset, |button| {
                        button.border_2().border_color(theme.focus_ring)
                    })
                    .on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| {
                            this.activate_focus(FocusId::VeilleReset, window, cx);
                        },
                    )),
                ),
        )
}

fn veille_history_grid(state: &AppState, veille: &VeilleView, theme: &Theme) -> Div {
    let Some(today) = absence::parse_date(&state.current_date()) else {
        return components::muted(theme, "Date locale indisponible.");
    };
    let weeks = i64::from(
        veille
            .reference_weeks
            .clamp(absence::MIN_REFERENCE_WEEKS, absence::MAX_REFERENCE_WEEKS),
    );
    let today_index = i64::from(absence::weekday_index(today));
    let monday = today - time::Duration::days(today_index);
    let points = veille
        .history
        .iter()
        .filter_map(|point| absence::parse_date(&point.date).map(|date| (date, point.clone())))
        .collect::<std::collections::BTreeMap<_, _>>();
    let labels = div().flex().flex_col().gap(px(4.0)).pt(px(15.0)).children(
        ["L", "M", "M", "J", "V"].into_iter().map(|label| {
            div()
                .h(px(14.0))
                .flex()
                .items_center()
                .text_size(px(9.0))
                .text_color(theme.text_muted)
                .child(label)
        }),
    );
    div()
        .flex()
        .items_start()
        .gap(px(8.0))
        .child(labels)
        .children((0..weeks).rev().map(|week| {
            let week_start = monday - time::Duration::weeks(week);
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .children((0..5).map(|day| {
                    let date = week_start + time::Duration::days(day);
                    let point = points.get(&date);
                    let color = match point {
                        None => theme.surface_raised,
                        Some(point) if point.lessons == 0 => theme.surface_raised,
                        Some(point) if point.unusual => theme.error,
                        Some(point) if point.expected > 0 => theme.warning,
                        Some(point) if point.absences > 0 => theme.idle,
                        Some(_) => theme.active,
                    };
                    div()
                        .size(px(16.0))
                        .rounded(px(4.0))
                        .bg(color)
                        .border_1()
                        .border_color(theme.border)
                }))
        }))
}

fn veille_history_legend(theme: &Theme) -> Div {
    let item = |label: &'static str, color: gpui::Rgba| {
        div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(div().size(px(9.0)).rounded(px(2.0)).bg(color))
            .child(
                div()
                    .text_size(px(9.5))
                    .text_color(theme.text_muted)
                    .child(label),
            )
    };
    div()
        .flex()
        .items_center()
        .gap(theme.spacing.md)
        .child(item("Présent", theme.active))
        .child(item("Absence", theme.idle))
        .child(item("Inhabituelle", theme.error))
        .child(item("Prévue", theme.warning))
        .child(item("Pas de cours", theme.surface_raised))
}

/// Bannieres d'etat du moteur : arret, redemarrage, blocage, migration.
fn engine_banners(
    state: &AppState,
    status: &StatusSnapshot,
    theme: &Theme,
    cx: &mut Context<CheckmateApp>,
) -> Vec<AnyElement> {
    let mut banners = Vec::new();
    let starting = state
        .engine_starting
        .is_some_and(|start| start.elapsed() < std::time::Duration::from_secs(30));
    if !status.engine_running && starting {
        banners.push(
            components::card(theme)
                .debug_selector(|| "engine-starting".to_owned())
                .child(components::body(theme, "Démarrage de CheckMate..."))
                .child(components::muted(
                    theme,
                    "L'icône apparaîtra dès qu'il sera prêt.",
                ))
                .into_any_element(),
        );
    } else if !status.engine_running {
        banners.push(
            components::card(theme)
                .child(components::body(theme, "CheckMate ne répond pas."))
                .child(
                    div().flex().justify_end().child(
                        components::button(
                            theme,
                            "start-engine",
                            "Démarrer maintenant",
                            ButtonKind::Primary,
                            true,
                        )
                        .debug_selector(|| "start-engine".to_owned())
                        .on_click(cx.listener(
                            |this, _: &ClickEvent, _, cx| {
                                this.restart_action(cx);
                            },
                        )),
                    ),
                )
                .into_any_element(),
        );
    } else if status.restart_required {
        banners.push(
            components::card(theme)
                .child(components::body(
                    theme,
                    "La configuration a changé. Redémarre CheckMate pour l'appliquer.",
                ))
                .child(
                    div().flex().justify_end().child(
                        components::button(
                            theme,
                            "restart-now",
                            "Redémarrer maintenant",
                            ButtonKind::Primary,
                            true,
                        )
                        .debug_selector(|| "restart-now".to_owned())
                        .on_click(cx.listener(
                            |this, _: &ClickEvent, _, cx| {
                                this.restart_action(cx);
                            },
                        )),
                    ),
                )
                .into_any_element(),
        );
    }
    if let Some(blocked) = status.blocked.clone() {
        banners.push(
            components::info_banner(
                theme,
                format!(
                    "Mise a jour obligatoire : {}. {}",
                    blocked.tag,
                    blocked.reason.unwrap_or_default()
                ),
            )
            .into_any_element(),
        );
    }
    if let Some(migration) = status.migration.clone() {
        banners.push(
            components::info_banner(
                theme,
                format!(
                    "Migration requise : {}. {}",
                    migration.tag,
                    migration.reason.unwrap_or_default()
                ),
            )
            .into_any_element(),
        );
    }
    banners
}

fn support_proposal_card(state: &AppState, theme: &Theme, cx: &mut Context<CheckmateApp>) -> Div {
    components::card(theme)
        .child(components::section_label(theme, "Signaler un probleme"))
        .child(components::body(
            theme,
            "Une erreur recente a ete detectee et aucune mise a jour ne la corrige. \
             Genere l'archive de support, puis envoie-la par mail ou sur le Discord de CheckMate.",
        ))
        .child(
            components::button(
                theme,
                "support-bundle",
                "Generer l'archive de support",
                ButtonKind::Secondary,
                true,
            )
            .when(state.focus == FocusId::SupportProposal, |button| {
                button.border_2().border_color(theme.focus_ring)
            })
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.activate_focus(FocusId::SupportProposal, window, cx);
            })),
        )
}

fn detail(theme: &Theme, label: &str, value: String) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .child(
            div()
                .text_size(px(11.5))
                .text_color(theme.text_muted)
                .child(label.to_owned()),
        )
        .child(
            div()
                .text_size(px(14.5))
                .font_weight(Theme::weight_medium())
                .child(value),
        )
}

fn big_value(theme: &Theme, text: String) -> Div {
    div()
        .text_size(px(44.0))
        .font_family(theme.font_display.clone())
        .font_weight(Theme::weight_bold())
        .text_color(theme.accent)
        .child(text)
}

fn next_window_summary(status: &StatusSnapshot, theme: &Theme) -> Div {
    let column = div().flex().flex_col().gap(px(4.0));
    if let Some(window) = status.window.as_deref() {
        let range = window.split_once('-').map_or_else(
            || window.to_owned(),
            |(start, end)| format!("{start} - {end}"),
        );
        return column
            .child(components::section_label(theme, "Créneau en cours"))
            .child(big_value(theme, range))
            .when_some(status.next_window.as_deref(), |column, next| {
                column.child(components::muted(
                    theme,
                    format!("Prochain creneau : {}", timefmt::date_long(next)),
                ))
            });
    }
    match status.next_window.as_deref() {
        Some(next) => {
            let delay =
                timefmt::remaining(next, &status.now).unwrap_or_else(|| timefmt::date_time(next));
            column
                .child(components::section_label(theme, "Prochain creneau"))
                .child(big_value(theme, delay))
                .child(components::muted(theme, timefmt::date_long(next)))
        }
        None => column.child(components::muted(
            theme,
            "Aucun créneau programme pour les prochains jours.",
        )),
    }
}

fn facts_row(status: &StatusSnapshot, theme: &Theme) -> Div {
    let last_error = status.last_error_at.as_deref().map_or_else(
        || "aucun incident recent".to_owned(),
        |at| {
            let fresh = timefmt::age_seconds(at, &status.now)
                .is_some_and(|age| (0..=86_400).contains(&age));
            if !fresh {
                return format!(
                    "aucun incident recent, le dernier date du {}",
                    timefmt::date(at)
                );
            }
            let message = status
                .last_error_message
                .clone()
                .filter(|message| !message.is_empty())
                .unwrap_or_else(|| "erreur sans detail".to_owned());
            format!("{} : {message}", timefmt::date_long(at))
        },
    );
    div()
        .flex()
        .flex_col()
        .gap(theme.spacing.md)
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap(theme.spacing.xl)
                .child(
                    div().flex_1().min_w(px(0.0)).child(detail(
                        theme,
                        "Derniere signature",
                        status
                            .last_signed_at
                            .as_deref()
                            .map_or_else(|| "aucune".to_owned(), timefmt::date_long),
                    )),
                )
                .child(
                    div().flex_1().min_w(px(0.0)).child(detail(
                        theme,
                        "Derniere detection",
                        status
                            .last_detection_at
                            .as_deref()
                            .map_or_else(|| "aucune".to_owned(), timefmt::date_long),
                    )),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .w_full()
                .min_w(px(0.0))
                .child(components::section_label(theme, "Dernier probleme"))
                .child(components::body(theme, last_error)),
        )
}

fn signature_card(state: &AppState, theme: &Theme) -> Div {
    if let Some((path, name)) = &state.last_sent_signature {
        return components::card(theme)
            .child(components::section_label(
                theme,
                "Derniere signature envoyee",
            ))
            .child(
                div()
                    .w_full()
                    .h(px(170.0))
                    .rounded(theme.radius_sm())
                    .overflow_hidden()
                    .bg(gpui::rgb(0x00F7_F4EE))
                    .child(
                        gpui::img(path.clone())
                            .w_full()
                            .h_full()
                            .object_fit(ObjectFit::Contain),
                    ),
            )
            .child(components::muted(
                theme,
                format!("Image du canvas CESAR, {}.", diagnostic_date(name)),
            ))
            .child(components::muted(
                theme,
                "Utile pour reperer un trace partiel ou une signature ratee.",
            ));
    }
    components::card(theme)
        .child(components::section_label(theme, "Signature enregistrée"))
        .child(trace_canvas(
            &state.dashboard_signature,
            theme,
            "Aucune signature enregistrée",
            state.signature_animation_start,
        ))
        .child(components::muted(
            theme,
            "C'est le tracé appliqué à chaque émargement.",
        ))
}

fn diagnostic_date(name: &str) -> String {
    let mut parts = name.split('-');
    let _ = parts.next();
    let date = parts.next().unwrap_or_default();
    let time = parts.next().unwrap_or_default();
    if date.len() == 8 && time.len() >= 4 {
        return format!(
            "le {}/{}/{} à {}:{}",
            &date[6..8],
            &date[4..6],
            &date[0..4],
            &time[0..2],
            &time[2..4]
        );
    }
    "envoyee recemment".to_owned()
}

fn mode_label(mode: &str) -> String {
    match mode {
        "active" | "disabled" => "Surveillance active",
        "outside" => "Hors creneau",
        "signed" => "Creneau signe",
        "absent" => "Creneau absent",
        "error" => "Erreur recente",
        "blocked" => "Mise a jour obligatoire",
        other => other,
    }
    .to_owned()
}

fn schedule_card(status: &StatusSnapshot, theme: &Theme) -> Div {
    components::card(theme)
        .child(components::section_label(theme, "Creneaux surveilles"))
        .child(div().flex().flex_wrap().gap(theme.spacing.xs).children(
            status.schedule.days.iter().map(|day| {
                components::chip(theme, format!("schedule-day-{day}"), day_label(day), true)
            }),
        ))
        .child(components::muted(
            theme,
            status.schedule.windows.join("   "),
        ))
}

fn day_label(day: &str) -> String {
    DAYS.iter()
        .find(|(name, _)| *name == day)
        .map_or_else(|| day.to_owned(), |(_, label)| (*label).to_owned())
}

fn counters_card(status: &StatusSnapshot, theme: &Theme) -> Div {
    components::card(theme)
        .child(components::section_label(theme, "Compteurs"))
        .child(
            div()
                .flex()
                .justify_between()
                .gap(theme.spacing.md)
                .children(
                    status
                        .counters
                        .series()
                        .into_iter()
                        .map(|(label, value)| components::stat(theme, label, value.to_string())),
                ),
        )
}

fn visible_error(status: &StatusSnapshot) -> Option<String> {
    if status.mode != "error" {
        return None;
    }
    status
        .last_error_message
        .clone()
        .filter(|message| !message.is_empty())
}

fn events_card(status: &StatusSnapshot, theme: &Theme) -> Div {
    let error = visible_error(status);
    components::card(theme)
        .child(components::section_label(theme, "Derniers evenements"))
        .child(event_row(
            theme,
            "Demarre le",
            if status.started_at.is_empty() {
                "inconnu".to_owned()
            } else {
                timefmt::date_time(&status.started_at)
            },
        ))
        .child(event_row(
            theme,
            "Derniere signature",
            status
                .last_signed_at
                .as_deref()
                .map_or_else(|| "aucune".to_owned(), timefmt::date_time),
        ))
        .child(event_row(
            theme,
            "Derniere detection",
            status
                .last_detection_at
                .as_deref()
                .map_or_else(|| "aucune".to_owned(), timefmt::date_time),
        ))
        .when_some(error, |card, message| {
            card.child(components::error_banner(theme, message))
        })
}

fn event_row(theme: &Theme, label: &str, value: String) -> Div {
    div()
        .flex()
        .justify_between()
        .child(components::muted(theme, label.to_owned()))
        .child(components::body(theme, value))
}

fn actions_row(state: &AppState, theme: &Theme, cx: &mut Context<CheckmateApp>) -> Div {
    let actions = state.primary_actions();
    div()
        .flex()
        .flex_wrap()
        .gap(theme.spacing.sm)
        .children(actions.into_iter().map(|kind| {
            let focused = state.focus == FocusId::DashboardAction(kind);
            let busy = state.busy == Some(kind);
            let style = if kind == ActionKind::Quit {
                ButtonKind::Danger
            } else if kind == ActionKind::TestNotification {
                ButtonKind::Primary
            } else {
                ButtonKind::Secondary
            };
            let label = if busy {
                "En cours...".to_owned()
            } else {
                state.action_label(kind)
            };
            components::button(
                theme,
                format!("action-{}", kind.name()),
                label,
                style,
                !busy,
            )
            .debug_selector(move || format!("action-{}", kind.name()))
            .when(focused, |button| {
                button.border_2().border_color(theme.focus_ring)
            })
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.activate_dashboard(kind, window, cx);
            }))
        }))
}

fn channel_choice(
    state: &AppState,
    theme: &Theme,
    current: &str,
    cx: &mut Context<CheckmateApp>,
) -> Div {
    div()
        .flex()
        .gap(theme.spacing.xs)
        .children(["stable", "beta"].into_iter().map(|channel| {
            let focused = state.focus == FocusId::Channel(channel.to_owned());
            let selected = current == channel;
            components::chip(
                theme,
                format!("channel-{channel}"),
                channel.to_owned(),
                selected,
            )
            .when(focused, |chip| {
                chip.border_2().border_color(theme.focus_ring)
            })
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.set_channel(channel.to_owned(), cx);
            }))
        }))
}

/// Assistant en cinq etapes.
pub fn onboarding<S, D, U>(
    state: &AppState,
    theme: &Theme,
    cx: &mut Context<CheckmateApp>,
    handlers: SignatureHandlers<S, D, U>,
) -> gpui::Stateful<Div>
where
    S: Fn(&MouseDownEvent, &mut gpui::Window, &mut App) + 'static,
    D: Fn(&MouseMoveEvent, &mut gpui::Window, &mut App) + 'static,
    U: Fn(&MouseUpEvent, &mut gpui::Window, &mut App) + 'static,
{
    let mut column = components::content_column(theme)
        .debug_selector(move || format!("step-{}", state.step.index()))
        .py(theme.spacing.xl)
        .child(stepper(state, theme))
        .when_some(state.error.clone(), |column, error| {
            column.child(components::error_banner(theme, error))
        })
        .when_some(state.message.clone(), |column, message| {
            column.child(info_banner(theme, message))
        });

    column = match state.step {
        SetupStep::Presentation => column.child(presentation(state, theme)),
        SetupStep::Credentials => column.child(credentials(state, theme, cx)),
        SetupStep::Signature => column.child(signature_step(state, theme, cx, handlers)),
        SetupStep::Schedule => column.child(schedule_step(state, theme, cx)),
        SetupStep::Finish => column.child(finish_step(state, theme, cx)),
    };
    div()
        .flex()
        .flex_col()
        .items_center()
        .w_full()
        .flex_1()
        .id("onboarding-scroll")
        .overflow_y_scroll()
        .child(column.child(navigation(state, theme, cx)))
}

fn stepper(state: &AppState, theme: &Theme) -> Div {
    div()
        .flex()
        .items_center()
        .justify_center()
        .w_full()
        .gap(theme.spacing.lg)
        .py(theme.spacing.sm)
        .children(SetupStep::ALL.into_iter().map(|step| {
            let active = step == state.step;
            let done = step.index() < state.step.index();
            let color = if active {
                theme.accent
            } else {
                theme.text_muted
            };
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .when(active, |item| {
                    item.rounded(px(999.0))
                        .px(px(10.0))
                        .py(px(4.0))
                        .bg(theme.surface_raised)
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(22.0))
                        .rounded(px(999.0))
                        .border_1()
                        .border_color(color)
                        .when(done || active, |dot| {
                            dot.bg(theme.accent).border_color(theme.accent)
                        })
                        .text_size(px(11.0))
                        .text_color(if done || active {
                            theme.on_accent
                        } else {
                            color
                        })
                        .child((step.index() + 1).to_string()),
                )
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(if active { theme.text } else { color })
                        .font_weight(if active {
                            Theme::weight_bold()
                        } else {
                            Theme::weight_regular()
                        })
                        .child(step.title()),
                )
        }))
}

fn presentation(state: &AppState, theme: &Theme) -> Div {
    let _ = state;
    components::card(theme)
        .child(components::title(theme, "Bienvenue dans CheckMate"))
        .child(components::body(
            theme,
            "CheckMate surveille tes créneaux CESAR et signe ta présence à ta place.",
        ))
        .child(components::muted(
            theme,
            "Cet assistant configure le compte, la signature et le planning. Rien n'est envoyé avant la fin.",
        ))
        .child(components::muted(
            theme,
            "Deux minutes suffisent.",
        ))
}

fn credentials(state: &AppState, theme: &Theme, cx: &mut Context<CheckmateApp>) -> Div {
    components::card(theme)
        .child(components::heading(theme, "Identifiants CESAR"))
        .child(text_field(
            state,
            theme,
            cx,
            Field::BaseUrl,
            "Adresse du site",
            &state.form.base_url,
            false,
        ))
        .child(text_field(
            state,
            theme,
            cx,
            Field::Username,
            "Identifiant",
            &state.form.username,
            false,
        ))
        .child(text_field(
            state,
            theme,
            cx,
            Field::Password,
            "Mot de passe",
            &state.form.password,
            true,
        ))
        .child(components::muted(
            theme,
            "Le mot de passe part directement au service local Python. Il n'est jamais écrit par cette interface.",
        ))
        .child(
            div()
                .flex()
                .gap(theme.spacing.sm)
                .child(
                    components::button(
                        theme,
                        "test-login",
                        "Tester la connexion",
                        ButtonKind::Secondary,
                        true,
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.test_login_action(window, cx);
                    })),
                )
                .child(
                    components::button(
                        theme,
                        "save-credentials",
                        "Enregistrer",
                        ButtonKind::Primary,
                        true,
                    )
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.save_credentials_action(window, cx);
                    })),
                ),
        )
}

fn text_field(
    state: &AppState,
    theme: &Theme,
    cx: &mut Context<CheckmateApp>,
    field: Field,
    label: &str,
    value: &str,
    masked: bool,
) -> Div {
    let focused = state.focus == FocusId::Field(field.clone());
    let hidden = masked && !state.show_password;
    let display = if hidden {
        "*".repeat(value.chars().count())
    } else {
        value.to_owned()
    };
    let display = if focused {
        format!("{display}|")
    } else if display.is_empty() {
        field_label(&field).to_owned()
    } else {
        display
    };
    let dim = value.is_empty() && !focused;
    let id = format!("field-{}", field_label(&field).replace(' ', "-"));
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(components::field_label(theme, label.to_owned()))
        .child(
            div()
                .id(SharedString::from(id))
                .h(px(36.0))
                .px(theme.spacing.md)
                .flex()
                .items_center()
                .gap(theme.spacing.sm)
                .rounded(theme.radius_sm())
                .border_1()
                .border_color(if focused {
                    theme.focus_ring
                } else {
                    theme.border
                })
                .bg(theme.surface_raised)
                .text_size(px(14.0))
                .when(dim, |input| input.text_color(theme.text_muted))
                .cursor_text()
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.set_focus(FocusId::Field(field.clone()), window, cx);
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .when(hidden, |text| text.font_family(theme.mono_family.clone()))
                        .child(display),
                )
                .when(masked, |input| {
                    input.child(
                        div()
                            .id("toggle-password")
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(theme.text_muted)
                            .hover(|style| style.text_color(theme.text))
                            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                                this.state.show_password = !this.state.show_password;
                                cx.notify();
                            }))
                            .child(if state.show_password {
                                "Masquer"
                            } else {
                                "Afficher"
                            }),
                    )
                }),
        )
}

fn signature_step<S, D, U>(
    state: &AppState,
    theme: &Theme,
    cx: &mut Context<CheckmateApp>,
    handlers: SignatureHandlers<S, D, U>,
) -> Div
where
    S: Fn(&MouseDownEvent, &mut gpui::Window, &mut App) + 'static,
    D: Fn(&MouseMoveEvent, &mut gpui::Window, &mut App) + 'static,
    U: Fn(&MouseUpEvent, &mut gpui::Window, &mut App) + 'static,
{
    components::card(theme)
        .child(components::heading(theme, "Signature"))
        .child(components::muted(
            theme,
            "Dessine ta signature au doigt ou à la souris, ou importe une image PNG ou JPG.",
        ))
        .child(signature_pad(state, theme, cx, handlers))
        .when(state.form.has_signature(), |card| {
            card.child(signature_preview(state, theme))
        })
        .child(signature_tools(state, theme, cx))
        .child(signature_buttons(state, theme, cx))
}

fn signature_pad<S, D, U>(
    state: &AppState,
    theme: &Theme,
    cx: &mut Context<CheckmateApp>,
    handlers: SignatureHandlers<S, D, U>,
) -> gpui::Stateful<Div>
where
    S: Fn(&MouseDownEvent, &mut gpui::Window, &mut App) + 'static,
    D: Fn(&MouseMoveEvent, &mut gpui::Window, &mut App) + 'static,
    U: Fn(&MouseUpEvent, &mut gpui::Window, &mut App) + 'static,
{
    let pad_focused = state.focus == FocusId::SignatureConfirm;
    let trace = state.form.signature.clone();
    let color = theme.accent;
    div()
        .id("signature-pad")
        .debug_selector(|| "signature-pad".to_owned())
        .relative()
        .flex()
        .items_center()
        .justify_center()
        .h(px(signature::PAD_HEIGHT))
        .w_full()
        .rounded(theme.radius_md())
        .border_1()
        .border_color(if pad_focused {
            theme.focus_ring
        } else {
            theme.border
        })
        .bg(theme.surface_raised)
        .text_color(theme.text_muted)
        .text_size(px(13.0))
        .when(state.form.signature.is_empty(), |pad| {
            pad.child("Dessine ici")
        })
        .when(!trace.is_empty(), |pad| {
            let imported = state.form.imported;
            pad.child(
                gpui::canvas(
                    move |bounds, _, _| (bounds, trace.clone()),
                    move |_, (bounds, trace), window, _| {
                        if imported {
                            let fitted = signature::fit_points(
                                &trace,
                                f32::from(bounds.size.width),
                                f32::from(bounds.size.height),
                            );
                            paint_trace(window, bounds.origin, &fitted, color);
                        } else {
                            // Les points du dessin sont deja dans le repere de la
                            // fenetre, celui de `paint_path`.
                            paint_trace(window, gpui::point(px(0.0), px(0.0)), &trace, color);
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
        })
        .on_mouse_down(gpui::MouseButton::Left, handlers.start)
        .on_mouse_move(handlers.draw)
        .on_mouse_up(gpui::MouseButton::Left, handlers.end)
        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
            this.set_focus(FocusId::SignatureConfirm, window, cx);
        }))
}

fn signature_tools(state: &AppState, theme: &Theme, cx: &mut Context<CheckmateApp>) -> Div {
    div()
        .flex()
        .items_end()
        .gap(theme.spacing.sm)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .flex_1()
                .child(text_field(
                    state,
                    theme,
                    cx,
                    Field::ImportPath,
                    "Importer une image",
                    &state.form.import_path,
                    false,
                )),
        )
        .child(
            components::button(
                theme,
                "signature-import",
                "Importer",
                ButtonKind::Secondary,
                true,
            )
            .when(state.focus == FocusId::ImportSignature, |button| {
                button.border_2().border_color(theme.focus_ring)
            })
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.import_signature_action(window, cx);
            })),
        )
        .child(
            components::button(
                theme,
                "signature-browse",
                "Parcourir...",
                ButtonKind::Secondary,
                true,
            )
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.browse_signature_action(cx);
            })),
        )
}

fn signature_buttons(state: &AppState, theme: &Theme, cx: &mut Context<CheckmateApp>) -> Div {
    div().flex().gap(theme.spacing.sm).child(
        components::button(theme, "signature-clear", "Effacer", ButtonKind::Ghost, true)
            .when(state.focus == FocusId::SignatureClear, |button| {
                button.border_2().border_color(theme.focus_ring)
            })
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.clear_signature(window, cx);
            })),
    )
}

fn signature_preview(state: &AppState, theme: &Theme) -> Div {
    trace_canvas(&state.form.signature, theme, "Aperçu de la signature", None)
}

/// Dessine un trace en respectant les leves de crayon (`Start`/`End`).
fn paint_trace(
    window: &mut gpui::Window,
    offset: gpui::Point<gpui::Pixels>,
    points: &[SignaturePoint],
    color: gpui::Rgba,
) {
    let place =
        |point: &SignaturePoint| gpui::point(px(point.x) + offset.x, px(point.y) + offset.y);
    let mut path = gpui::PathBuilder::stroke(px(2.0));
    let mut drawing = false;
    for point in points {
        let position = place(point);
        match point.kind {
            PointKind::Start => {
                path.move_to(position);
                drawing = true;
            }
            PointKind::End => {
                if drawing {
                    path.line_to(position);
                } else {
                    path.move_to(position);
                }
                drawing = false;
            }
            PointKind::Move => {
                if drawing {
                    path.line_to(position);
                } else {
                    path.move_to(position);
                    drawing = true;
                }
            }
        }
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

fn trace_canvas(
    trace: &[checkmate_core::setup::SignaturePoint],
    theme: &Theme,
    empty_label: &'static str,
    start: Option<std::time::Instant>,
) -> Div {
    let trace = trace.to_vec();
    let has_trace = trace.len() >= 2;
    let color = theme.accent;
    let reduced = theme.motion.reduced;
    div()
        .relative()
        .w_full()
        .h(px(signature::PREVIEW_HEIGHT))
        .rounded(theme.radius_sm())
        .bg(theme.surface_raised)
        .when(!has_trace, |preview| {
            preview
                .flex()
                .items_center()
                .justify_center()
                .child(components::muted(theme, empty_label))
        })
        .when(has_trace, |preview| {
            preview.child(
                gpui::canvas(
                    move |bounds, _, _| {
                        let width = f32::from(bounds.size.width);
                        let height = f32::from(bounds.size.height);
                        (bounds, signature::fit_points(&trace, width, height))
                    },
                    move |_, (bounds, points), window, _| {
                        let visible = match start {
                            Some(start) if !reduced => {
                                let playback = animation::Playback::from_start(
                                    start,
                                    Duration::from_millis(1200),
                                    false,
                                );
                                let total = u128::try_from(points.len()).unwrap_or(u128::MAX);
                                let elapsed = playback.elapsed().as_millis().saturating_mul(total);
                                let visible =
                                    usize::try_from(elapsed / 1_200).unwrap_or(usize::MAX);
                                if visible < points.len() {
                                    window.request_animation_frame();
                                }
                                visible.max(1)
                            }
                            _ => points.len(),
                        };
                        let points = &points[..visible.min(points.len())];
                        paint_trace(window, bounds.origin, points, color);
                    },
                )
                .absolute()
                .size_full(),
            )
        })
}

fn schedule_step(state: &AppState, theme: &Theme, cx: &mut Context<CheckmateApp>) -> Div {
    components::card(theme)
        .child(components::heading(theme, "Planning"))
        .child(components::section_label(theme, "Jours surveilles"))
        .child(div().flex().flex_wrap().gap(theme.spacing.xs).children(
            DAYS.iter().enumerate().map(|(index, (name, label))| {
                let focused = state.focus == FocusId::Day(index);
                let selected = state.form.days.iter().any(|day| day == name);
                components::chip(
                    theme,
                    format!("toggle-{name}"),
                    (*label).to_owned(),
                    selected,
                )
                .when(focused, |chip| {
                    chip.border_2().border_color(theme.focus_ring)
                })
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.toggle_day(index, window, cx);
                }))
            }),
        ))
        .child(components::section_label(theme, "Creneaux"))
        .child(div().flex().flex_col().gap(theme.spacing.sm).children(
            (0..state.form.windows.len().max(2)).map(|index| {
                let value = state.form.windows.get(index).cloned().unwrap_or_default();
                window_field(state, theme, cx, index, &value)
            }),
        ))
        .child(components::muted(
            theme,
            "Format attendu : 08:00-12:30, plusieurs créneaux séparés par une virgule.",
        ))
        .child(
            div()
                .flex()
                .items_center()
                .gap(theme.spacing.sm)
                .child(components::body(theme, "Démarrer avec la session"))
                .child(toggle(
                    state,
                    theme,
                    cx,
                    &FocusId::Autostart,
                    state.form.autostart,
                ))
                .child(
                    components::button(
                        theme,
                        "test-notification",
                        "Tester la notification",
                        ButtonKind::Secondary,
                        true,
                    )
                    .on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| {
                            this.test_notification_action(window, cx);
                        },
                    )),
                ),
        )
}

fn window_field(
    state: &AppState,
    theme: &Theme,
    cx: &mut Context<CheckmateApp>,
    index: usize,
    value: &str,
) -> Div {
    let focused = state.focus == FocusId::Window(index);
    let display = if focused {
        format!("{value}|")
    } else {
        value.to_owned()
    };
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(components::field_label(
            theme,
            format!("Creneau {}", index + 1),
        ))
        .child(
            div()
                .id(SharedString::from(format!("window-{index}")))
                .h(px(34.0))
                .px(theme.spacing.md)
                .flex()
                .items_center()
                .rounded(theme.radius_sm())
                .border_1()
                .border_color(if focused {
                    theme.focus_ring
                } else {
                    theme.border
                })
                .bg(theme.surface_raised)
                .text_size(px(14.0))
                .cursor_text()
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.set_focus(FocusId::Window(index), window, cx);
                }))
                .child(display),
        )
}

fn toggle(
    state: &AppState,
    theme: &Theme,
    cx: &mut Context<CheckmateApp>,
    id: &FocusId,
    value: bool,
) -> gpui::Stateful<Div> {
    let focused = state.focus == *id;
    let target = id.clone();
    let track = div()
        .id("autostart-toggle")
        .debug_selector(|| "autostart-toggle".to_owned())
        .cursor_pointer()
        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
            this.activate_focus(target.clone(), window, cx);
        }))
        .flex()
        .items_center()
        .px(px(4.0))
        .w(px(44.0))
        .h(px(24.0))
        .rounded(px(999.0))
        .border_1()
        .border_color(if value { theme.accent } else { theme.border })
        .bg(if value {
            theme.accent
        } else {
            theme.surface_raised
        })
        .when(focused, |element| {
            element.border_2().border_color(theme.focus_ring)
        })
        .child(div().size(px(16.0)).rounded(px(999.0)).bg(if value {
            theme.on_accent
        } else {
            theme.text_muted
        }));
    if value { track.justify_end() } else { track }
}

fn finish_step(state: &AppState, theme: &Theme, cx: &mut Context<CheckmateApp>) -> Div {
    components::card(theme)
        .child(components::heading(theme, "Tout est pret"))
        .child(components::body(
            theme,
            format!(
                "Compte {} : {} créneaux sur {} jours.",
                state.form.username,
                state.form.windows.len(),
                state.form.days.len()
            ),
        ))
        .child(
            div()
                .flex()
                .items_center()
                .gap(theme.spacing.sm)
                .child(components::body(
                    theme,
                    "Ouvrir CheckMate à l'ouverture de session",
                ))
                .child(toggle(
                    state,
                    theme,
                    cx,
                    &FocusId::Autostart,
                    state.form.autostart,
                )),
        )
        .child(components::muted(
            theme,
            "Le démarrage automatique est proposé et son résultat est affiché après validation.",
        ))
}

fn navigation(state: &AppState, theme: &Theme, cx: &mut Context<CheckmateApp>) -> Div {
    let next_label = match state.step {
        SetupStep::Presentation => "Commencer",
        SetupStep::Credentials => "Tester et continuer",
        SetupStep::Signature => "Valider la signature",
        SetupStep::Schedule => "Enregistrer le planning",
        SetupStep::Finish => "Terminer",
    };
    div()
        .flex()
        .justify_between()
        .child(
            components::button(theme, "step-back", "Retour", ButtonKind::Ghost, true)
                .when(
                    state.step.previous().is_none() && state.reconfigure_from.is_none(),
                    |button| button.opacity(0.4),
                )
                .when(state.focus == FocusId::Back, |button| {
                    button.border_2().border_color(theme.focus_ring)
                })
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.previous_step(window, cx);
                })),
        )
        .child(
            components::button(theme, "step-next", next_label, ButtonKind::Primary, true)
                .when(state.focus == FocusId::Next, |button| {
                    button.border_2().border_color(theme.focus_ring)
                })
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.next_step(window, cx);
                })),
        )
}

/// Fenetre modale, seule zone interactive tant qu'elle est ouverte.
pub fn modal(
    state: &AppState,
    theme: &Theme,
    overlay: &Overlay,
    cx: &mut Context<CheckmateApp>,
    closing: bool,
) -> AnyElement {
    let content = match overlay {
        Overlay::ReleaseNotes(note) => release_card(state, theme, note, cx),
        Overlay::SignatureConfirmation => signature_confirmation(state, theme, cx),
        Overlay::ConfirmExitReconfigure => exit_reconfigure_card(state, theme, cx),
        Overlay::ConfirmAction {
            action,
            title,
            body,
        } => confirm_card(state, theme, *action, title.clone(), body.clone(), cx),
        Overlay::Settings => settings_card(state, theme, cx),
        Overlay::VeilleSettings => veille_settings_card(state, theme, cx),
        Overlay::ConfirmVeilleReset => confirm_veille_reset_card(state, theme, cx),
        Overlay::Progress(title) => progress_card(theme, title),
        Overlay::Notice {
            title,
            body,
            failed,
        } => notice_card(state, theme, cx, title, body, *failed),
    };
    let settings = matches!(overlay, Overlay::Settings);
    let content = if settings {
        content.on_mouse_down(
            MouseButton::Left,
            cx.listener(|_, _: &MouseDownEvent, _, cx| cx.stop_propagation()),
        )
    } else {
        content
    };
    let content = animate_modal_content(content, theme, settings, closing);
    let container = div()
        .debug_selector(|| "modal".to_owned())
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .bg(gpui::rgba(0x0000_00AA));
    let container = if settings {
        container
            .items_start()
            .justify_end()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _, cx| this.close_settings(cx)),
            )
            .child(content)
    } else {
        container.items_center().justify_center().child(content)
    };
    if theme.motion.reduced {
        return container.into_any_element();
    }
    container
        .with_animation(
            "modal-backdrop",
            animation::tween(Duration::from_millis(180), animation::ease_out_quint),
            gpui::Styled::opacity,
        )
        .into_any_element()
}

fn animate_hero(hero: Div, theme: &Theme, mode: &str) -> AnyElement {
    if theme.motion.reduced {
        return hero.into_any_element();
    }
    hero.with_animation(
        SharedString::from(format!("hero-{mode}")),
        animation::tween(theme.motion.normal, animation::ease_out_quint),
        |element, delta| element.opacity(0.3 + 0.7 * delta),
    )
    .into_any_element()
}

fn animate_modal_content(
    content: gpui::Stateful<Div>,
    theme: &Theme,
    slide: bool,
    closing: bool,
) -> AnyElement {
    if theme.motion.reduced {
        return content.into_any_element();
    }
    let (id, duration, sens) = if closing {
        ("modal-content-out", Duration::from_millis(180), -1.0)
    } else {
        ("modal-content-in", Duration::from_millis(320), 1.0)
    };
    let timeline = animation::Timeline::new(false).with_step(
        "avancement",
        Duration::ZERO,
        duration,
        animation::ease_out_quint,
    );
    content
        .with_animation(
            id,
            animation::tween(duration, animation::linear),
            move |element, delta| {
                let elapsed = duration.mul_f32(delta);
                let avancement = timeline.sample("avancement", elapsed).unwrap_or(1.0);
                let avancement = if sens > 0.0 {
                    avancement
                } else {
                    1.0 - avancement
                };
                let element = element.opacity(avancement);
                if slide {
                    element.mr(px(-(1.0 - avancement) * 120.0))
                } else {
                    element.mt(px((1.0 - avancement) * 18.0))
                }
            },
        )
        .into_any_element()
}

/// Donnees d'affichage de l'animation de signature.
///
/// La fenetre d'animation les garde en propre : elle ne lit pas l'etat de
/// l'application pendant son rendu, ce que GPUI refuse si la mise a jour qui
/// vient d'ouvrir la fenetre tient encore l'entite.
#[derive(Clone, Default)]
pub struct SignatureStage {
    pub signing: bool,
    pub result: Option<SignatureResult>,
    pub detail: Option<String>,
}

impl SignatureStage {
    /// Extrait les donnees d'affichage de l'etat de l'application.
    #[must_use]
    pub fn from_state(state: &AppState) -> Self {
        Self {
            signing: state.is_signing(),
            result: state.signature_result,
            detail: state
                .status
                .ready()
                .and_then(|status| status.last_error_message.clone()),
        }
    }
}

/// Carte commune a l'attente et au resultat, pour que la transition reste
/// continue : le logo s'efface sous le cercle pendant que le texte change.
pub fn signature_stage(state: &AppState, theme: &Theme) -> Option<AnyElement> {
    let animation = SignatureStage::from_state(state);
    let card = signature_stage_card(&animation, theme)?;
    let overlay = div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui::rgba(0x0000_00AA))
        .child(card);
    let overlay = if state.signature_result.is_some() {
        overlay.debug_selector(|| "signature-result-overlay".to_owned())
    } else {
        overlay.debug_selector(|| "signing-overlay".to_owned())
    };
    Some(overlay.into_any_element())
}

/// Carte d'attente ou de resultat de signature, partagee par l'overlay du
/// tableau de bord et la fenetre d'animation.
pub fn signature_stage_card(stage: &SignatureStage, theme: &Theme) -> Option<AnyElement> {
    let result = stage.result;
    if result.is_none() && !stage.signing {
        return None;
    }
    let detail = stage.detail.clone();
    let card = components::card(theme)
        .w(px(430.0))
        .items_center()
        .gap(theme.spacing.md)
        .child(stage_mark(theme, result))
        .child(stage_text(theme, result, detail));
    let card = if theme.motion.reduced {
        card.into_any_element()
    } else {
        card.with_animation(
            "signature-stage-card",
            animation::tween(Duration::from_millis(320), animation::ease_out_quint),
            |element, delta| element.opacity(delta).mt(px((1.0 - delta) * 12.0)),
        )
        .into_any_element()
    };
    Some(card)
}

/// Cote de la zone visuelle, partagee par le logo et le cercle de resultat.
const STAGE_MARK_BOX: f32 = 132.0;

/// Zone visuelle : logo qui respire, puis cercle et coche ou croix.
fn stage_mark(theme: &Theme, result: Option<SignatureResult>) -> Div {
    let container = div().relative().size(px(STAGE_MARK_BOX));
    let Some(result) = result else {
        return container
            .flex()
            .items_center()
            .justify_center()
            .child(signing_mark(theme));
    };
    let logo = signing_mark(theme);
    let logo = if theme.motion.reduced {
        logo.into_any_element()
    } else {
        logo.with_animation(
            "signing-mark-out",
            animation::tween(Duration::from_millis(220), animation::ease_out_quint),
            |element, delta| element.opacity(1.0 - delta),
        )
        .into_any_element()
    };
    // Les deux marques sont superposees : posees cote a cote, la largeur des
    // deux boites decalait le cercle vers la droite du conteneur.
    container.child(centered_layer(logo)).child(centered_layer(
        result_mark(theme, result).into_any_element(),
    ))
}

/// Couche absolue qui centre son contenu dans la zone visuelle.
fn centered_layer(child: AnyElement) -> Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(child)
}

/// Textes de l'attente et du resultat, superposes pour un fondu enchainee.
fn stage_text(theme: &Theme, result: Option<SignatureResult>, detail: Option<String>) -> Div {
    let signing = signing_text(theme);
    let container = div().relative().w_full().h(px(118.0));
    let Some(result) = result else {
        return container.child(signing);
    };
    let leaving = if theme.motion.reduced {
        signing.into_any_element()
    } else {
        signing
            .with_animation(
                "signing-text-out",
                animation::tween(Duration::from_millis(200), animation::ease_out_quint),
                |element, delta| element.opacity(1.0 - delta),
            )
            .into_any_element()
    };
    let entering = result_text(theme, result, detail);
    let entering = if theme.motion.reduced {
        entering.into_any_element()
    } else {
        entering
            .with_animation(
                "result-text-in",
                animation::tween(Duration::from_millis(280), animation::ease_out_quint),
                gpui::Styled::opacity,
            )
            .into_any_element()
    };
    container.child(leaving).child(entering)
}

fn signing_text(theme: &Theme) -> Div {
    div()
        .absolute()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(theme.spacing.sm)
        .child(components::heading(theme, "Signature en cours"))
        .child(components::muted(
            theme,
            "CheckMate rejoue ta signature dans CESAR en arrière-plan. Ça prend quelques secondes.",
        ))
        .child(signing_bar(theme))
}

fn result_text(theme: &Theme, result: SignatureResult, detail: Option<String>) -> Div {
    let success = result.outcome == SignatureOutcome::Succeeded;
    let title = if success {
        "Signature envoyée"
    } else {
        "Signature échouée"
    };
    div()
        .absolute()
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(theme.spacing.sm)
        .child(components::heading(theme, title))
        .child(components::muted(theme, result_message(success, detail)))
}

/// Logo qui respire dans un halo, sans points.
#[allow(clippy::cast_precision_loss)]
fn signing_mark(theme: &Theme) -> Div {
    const BOX: f32 = 104.0;
    let mark = div()
        .relative()
        .size(px(BOX))
        .flex()
        .items_center()
        .justify_center();
    if theme.motion.reduced {
        return mark.child(logo().size(px(64.0)));
    }
    let halo = div()
        .absolute()
        .rounded(px(20.0))
        .bg(theme.accent)
        .with_animation(
            "signing-halo",
            animation::repeat(Duration::from_millis(2400)),
            move |element, delta| {
                let wave = 0.5 - 0.5 * (delta * std::f32::consts::TAU).cos();
                let size = 64.0 + 30.0 * wave;
                element
                    .size(px(size))
                    .top(px((BOX - size) / 2.0))
                    .left(px((BOX - size) / 2.0))
                    .opacity(0.10 + 0.22 * wave)
            },
        );
    let picture = logo().size(px(64.0)).with_animation(
        "signing-logo",
        animation::repeat(Duration::from_millis(2400)),
        |element, delta| {
            let wave = 0.5 - 0.5 * (delta * std::f32::consts::TAU).cos();
            element
                .size(px(62.0 + 6.0 * wave))
                .opacity(0.85 + 0.15 * wave)
        },
    );
    mark.child(halo).child(picture)
}

fn result_message(success: bool, detail: Option<String>) -> String {
    if success {
        return "Le créneau est enregistré comme signé.".to_owned();
    }
    detail
        .filter(|text| !text.trim().is_empty())
        .unwrap_or_else(|| {
            "CESAR a refusé la signature. CheckMate réessaiera au prochain créneau.".to_owned()
        })
}

fn result_mark(theme: &Theme, result: SignatureResult) -> Div {
    let box_size = STAGE_MARK_BOX;
    let success = result.outcome == SignatureOutcome::Succeeded;
    let color = if success { theme.accent } else { theme.error };
    let mark = div()
        .relative()
        .size(px(box_size))
        .debug_selector(|| "signature-result".to_owned())
        .flex()
        .items_center()
        .justify_center();
    if theme.motion.reduced {
        return mark.child(
            div()
                .size(px(box_size * 0.72))
                .rounded(px(999.0))
                .border_2()
                .border_color(color)
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(34.0))
                .text_color(color)
                .child(if success { "✓" } else { "✕" }),
        );
    }
    let start = result.start;
    mark.child(
        gpui::canvas(
            move |bounds, _, _| (bounds, start),
            move |_, (bounds, start), window, _| {
                paint_result_mark(window, bounds, start, success, color);
            },
        )
        .absolute()
        .size_full(),
    )
}

/// Duree du trace du cercle et de l'icone de signature.
const SIGNATURE_MARK_DURATION: Duration = Duration::from_millis(900);
const SIGNATURE_CIRCLE_DURATION: Duration = Duration::from_millis(550);
const SIGNATURE_ICON_START: Duration = Duration::from_millis(450);
const SIGNATURE_ICON_DURATION: Duration = Duration::from_millis(450);

fn paint_result_mark(
    window: &mut gpui::Window,
    bounds: gpui::Bounds<gpui::Pixels>,
    start: std::time::Instant,
    success: bool,
    color: gpui::Rgba,
) {
    let timeline = animation::Timeline::new(false)
        .with_step(
            "circle",
            Duration::ZERO,
            SIGNATURE_CIRCLE_DURATION,
            animation::linear,
        )
        .with_step(
            "icon",
            SIGNATURE_ICON_START,
            SIGNATURE_ICON_DURATION,
            animation::linear,
        );
    let playback = animation::Playback::from_start(start, SIGNATURE_MARK_DURATION, false);
    let elapsed = playback.elapsed();
    let circle = timeline.sample("circle", elapsed).unwrap_or(1.0);
    let icon = timeline.sample("icon", elapsed).unwrap_or(1.0);
    if circle > 0.0 {
        animation::canvas::paint_circle(window, bounds, circle, px(3.0), color);
    }
    let center = gpui::point(
        bounds.origin.x + bounds.size.width / 2.0,
        bounds.origin.y + bounds.size.height / 2.0,
    );
    let span = f32::from(bounds.size.width.min(bounds.size.height));
    if success {
        animation::canvas::paint_check(window, center, span, icon, px(3.0), color);
    } else {
        animation::canvas::paint_cross(window, center, span, icon, px(3.0), color);
    }
    playback.request_frame(window);
}

fn signing_bar(theme: &Theme) -> Div {
    let track = div()
        .w(px(220.0))
        .h(px(4.0))
        .rounded(px(2.0))
        .bg(theme.border)
        .overflow_hidden();
    if theme.motion.reduced {
        return track;
    }
    track.child(
        div()
            .h_full()
            .rounded(px(2.0))
            .bg(theme.accent)
            .with_animation(
                "signing-bar",
                animation::repeat(Duration::from_millis(1200)),
                |element, delta| {
                    let sweep = 0.5 - 0.5 * (delta * std::f32::consts::TAU).cos();
                    let width = 36.0 + 64.0 * sweep;
                    element.w(px(width)).ml(px((220.0 - width) * delta))
                },
            ),
    )
}

fn modal_card(theme: &Theme) -> gpui::Stateful<Div> {
    components::card(theme)
        .w(px(560.0))
        .max_h(px(600.0))
        .id("modal-card")
        .overflow_y_scroll()
        .debug_selector(|| "modal-card".to_owned())
}

fn release_card(
    state: &AppState,
    theme: &Theme,
    note: &checkmate_core::status::ReleaseNote,
    cx: &mut Context<CheckmateApp>,
) -> gpui::Stateful<Div> {
    let focused = state.focus == FocusId::DialogCancel;
    let mut content = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h(px(0.0))
        .gap(theme.spacing.lg)
        .id("release-content")
        .overflow_y_scroll()
        .child(release_hero(theme, note));
    if !note.metrics.is_empty() {
        content = content.child(release_metrics(theme, &note.metrics));
    }
    if let Some(performance) = &note.performance
        && !performance.items.is_empty()
    {
        content = content.child(release_performance(theme, performance));
    }
    if !note.features.is_empty() {
        content = content
            .child(div().h(px(1.0)).bg(theme.border))
            .child(components::section_label(theme, "Ce qui change"));
        for (row, chunk) in note.features.chunks(2).enumerate() {
            let mut line = div().flex().gap(theme.spacing.md);
            for (column, feature) in chunk.iter().enumerate() {
                line = line.child(release_feature(theme, row * 2 + column, feature));
            }
            if chunk.len() == 1 {
                line = line.child(div().flex_1());
            }
            content = content.child(line);
        }
    }
    components::card(theme)
        .w(px(700.0))
        .max_h(px(860.0))
        .gap(theme.spacing.md)
        .id("modal-card")
        .debug_selector(|| "modal-card".to_owned())
        .child(content)
        .child(
            div()
                .flex()
                .gap(theme.spacing.sm)
                .child(
                    components::button(
                        theme,
                        "release-close",
                        "Decouvrir CheckMate 1.0",
                        ButtonKind::Primary,
                        true,
                    )
                    .flex_1()
                    .when(focused, |button| {
                        button.border_2().border_color(theme.focus_ring)
                    })
                    .on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| {
                            this.dismiss_release(window, cx);
                        },
                    )),
                )
                .child(
                    components::button(
                        theme,
                        "release-later",
                        "Plus tard",
                        ButtonKind::Ghost,
                        true,
                    )
                    .on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| {
                            this.dismiss_release(window, cx);
                        },
                    )),
                ),
        )
}

fn release_hero(theme: &Theme, note: &checkmate_core::status::ReleaseNote) -> Div {
    div()
        .relative()
        .flex_shrink_0()
        .w_full()
        .h(px(180.0))
        .overflow_hidden()
        .rounded(theme.radius_lg())
        .border_1()
        .border_color(gpui::rgba(0x9B7B_FF4D))
        .bg(gpui::linear_gradient(
            135.0,
            gpui::linear_color_stop(gpui::rgba(0x3320_5FFF), 0.0),
            gpui::linear_color_stop(gpui::rgba(0x0F0B_1BFF), 1.0),
        ))
        .child(
            div()
                .absolute()
                .top(px(-120.0))
                .right(px(-90.0))
                .size(px(340.0))
                .rounded_full()
                .bg(gpui::rgba(0x7C5C_FF1F)),
        )
        .child(
            div()
                .absolute()
                .bottom(px(-140.0))
                .right(px(70.0))
                .size(px(280.0))
                .rounded_full()
                .bg(gpui::rgba(0x4C2B_D91A)),
        )
        .child(
            div()
                .absolute()
                .top(px(-40.0))
                .right(px(10.0))
                .text_size(px(190.0))
                .font_family(theme.font_display.clone())
                .font_weight(Theme::weight_bold())
                .text_color(gpui::rgba(0xFFFF_FF0A))
                .child("1.0"),
        )
        .child(
            logo()
                .absolute()
                .right(px(24.0))
                .bottom(px(16.0))
                .size(px(120.0))
                .opacity(0.10),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(theme.spacing.lg)
                .p(theme.spacing.lg)
                .child(signing_mark(theme))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w(px(0.0))
                        .gap(px(6.0))
                        .child(components::section_label(
                            theme,
                            format!("Nouveautes {}", note.version),
                        ))
                        .child(components::title(
                            theme,
                            note.title
                                .clone()
                                .unwrap_or_else(|| "Mise a jour terminee.".to_owned()),
                        ))
                        .when_some(note.summary.clone(), |hero, summary| {
                            hero.child(components::body(theme, summary))
                        })
                        .when_some(note.teaser.clone(), |hero, teaser| {
                            hero.child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(theme.spacing.sm)
                                    .child(div().h(px(2.0)).w(px(18.0)).bg(theme.accent))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .text_size(px(11.0))
                                            .font_weight(Theme::weight_medium())
                                            .text_color(theme.accent)
                                            .child(teaser),
                                    ),
                            )
                        }),
                ),
        )
}

fn release_metrics(theme: &Theme, metrics: &[checkmate_core::status::ReleaseMetric]) -> Div {
    div()
        .flex()
        .gap(theme.spacing.sm)
        .children(metrics.iter().enumerate().map(|(index, metric)| {
            let (value, suffix) = split_metric(&metric.value);
            let duration = Duration::from_millis(1100);
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w(px(0.0))
                .gap(px(4.0))
                .p(theme.spacing.md)
                .rounded(theme.radius_sm())
                .border_1()
                .border_color(theme.border)
                .bg(theme.surface_raised)
                .child(
                    div()
                        .h(px(2.0))
                        .w_full()
                        .rounded_full()
                        .bg(gpui::linear_gradient(
                            0.0,
                            gpui::linear_color_stop(gpui::rgba(0x7C5C_FFFF), 0.0),
                            gpui::linear_color_stop(gpui::rgba(0x7C5C_FF33), 1.0),
                        )),
                )
                .child(
                    div()
                        .mt(px(2.0))
                        .text_size(px(30.0))
                        .font_family(theme.mono_family.clone())
                        .font_weight(Theme::weight_bold())
                        .text_color(theme.text)
                        .with_animation(
                            SharedString::from(format!("release-metric-{index}")),
                            animation::tween(duration, animation::ease_out_quint),
                            move |element, delta| {
                                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                                let current = (value * f64::from(delta)).round() as u64;
                                element.child(format!("{current}{suffix}"))
                            },
                        ),
                )
                .child(components::section_label(theme, metric.label.clone()))
                .when_some(metric.detail.clone(), |tile, detail| {
                    tile.child(
                        div()
                            .text_size(px(11.0))
                            .text_color(theme.text_muted)
                            .child(detail),
                    )
                })
                .child(release_metric_visual(theme, index))
        }))
}

fn release_metric_visual(theme: &Theme, index: usize) -> Div {
    let visual = match index {
        0 => div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(3.0))
            .child(
                div()
                    .h(px(5.0))
                    .w_full()
                    .rounded_full()
                    .bg(theme.text_muted),
            )
            .child(
                div()
                    .h(px(5.0))
                    .w(gpui::relative(0.06))
                    .rounded_full()
                    .bg(theme.accent),
            ),
        1 => div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(div().size(px(30.0)).rounded_full().bg(theme.border))
            .child(div().size(px(10.0)).rounded_full().bg(theme.accent)),
        _ => div()
            .flex()
            .items_end()
            .gap(px(5.0))
            .child(
                div()
                    .w(px(8.0))
                    .h(px(30.0))
                    .rounded(px(3.0))
                    .bg(theme.border),
            )
            .child(
                div()
                    .w(px(8.0))
                    .h(px(4.0))
                    .rounded(px(2.0))
                    .bg(theme.accent),
            ),
    };
    div()
        .h(px(30.0))
        .mt(px(4.0))
        .flex()
        .items_center()
        .child(visual)
}

fn split_metric(value: &str) -> (f64, String) {
    let number: String = value
        .chars()
        .take_while(|character| character.is_ascii_digit() || matches!(character, '.' | ','))
        .collect();
    let suffix = value[number.len()..].to_owned();
    let parsed = number.replace(',', ".").parse::<f64>().unwrap_or(0.0);
    (parsed, suffix)
}

fn release_performance(
    theme: &Theme,
    performance: &checkmate_core::status::PerformanceSection,
) -> Div {
    let mut block = div()
        .flex()
        .flex_col()
        .gap(theme.spacing.sm)
        .rounded(theme.radius_sm())
        .p(theme.spacing.md)
        .bg(theme.surface_raised)
        .child(components::section_label(theme, performance.title.clone()))
        .child(components::muted(theme, performance.description.clone()))
        .child(
            div()
                .flex()
                .items_center()
                .gap(theme.spacing.md)
                .child(release_legend(theme, "0.7 Python", theme.text_muted))
                .child(release_legend(theme, "1.0 Rust", theme.accent)),
        );
    for (index, item) in performance.items.iter().enumerate() {
        let row = if index == 0 {
            release_race(theme, item)
        } else {
            release_performance_row(theme, index, item)
        };
        block = block.child(row);
    }
    block
}

#[allow(
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::cast_possible_truncation
)]
fn release_race(theme: &Theme, item: &checkmate_core::status::PerformanceItem) -> Div {
    let gain = ((1.0 - item.ratio()) * 100.0).round() as u64;
    div()
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .justify_between()
                .items_center()
                .child(components::muted(theme, item.label.clone()))
                .child(
                    div()
                        .rounded(px(4.0))
                        .bg(gpui::rgba(0x7C5C_FF2E))
                        .px(px(5.0))
                        .py(px(1.0))
                        .text_size(px(10.0))
                        .font_family(theme.mono_family.clone())
                        .text_color(theme.accent)
                        .flex_none()
                        .child(format!("-{gain}%")),
                ),
        )
        .child(release_race_lane(
            theme,
            "0.7",
            &format_number(item.before, &item.unit),
            theme.text_muted,
            u64::from(item.before as u32),
            "release-race-slow",
        ))
        .child(release_race_lane(
            theme,
            "1.0",
            &format_number(item.after, &item.unit),
            theme.accent,
            u64::from(item.after as u32).max(3),
            "release-race-fast",
        ))
}

#[allow(clippy::cast_precision_loss)]
fn release_race_lane(
    theme: &Theme,
    name: &'static str,
    value: &str,
    color: gpui::Rgba,
    milliseconds: u64,
    id: &'static str,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(
            div()
                .w(px(24.0))
                .text_size(px(10.0))
                .font_family(theme.mono_family.clone())
                .text_color(theme.text_muted)
                .child(name),
        )
        .child(
            div()
                .relative()
                .flex_1()
                .h(px(6.0))
                .rounded_full()
                .bg(theme.border)
                .child(
                    div()
                        .relative()
                        .h_full()
                        .rounded_full()
                        .bg(color)
                        .child(
                            div()
                                .absolute()
                                .right(px(-4.0))
                                .top(px(-3.0))
                                .size(px(12.0))
                                .rounded_full()
                                .bg(gpui::rgba(0xFFFF_FF33))
                                .child(
                                    div().m(px(3.0)).size(px(6.0)).rounded_full().bg(theme.text),
                                ),
                        )
                        .with_animation(
                            id,
                            animation::tween(
                                Duration::from_millis(milliseconds.max(3)),
                                animation::linear,
                            ),
                            move |element, delta| element.w(gpui::relative(delta)),
                        ),
                ),
        )
        .child(
            div()
                .w(px(58.0))
                .text_size(px(10.0))
                .font_family(theme.mono_family.clone())
                .text_color(color)
                .child(value.to_owned()),
        )
}

fn release_legend(theme: &Theme, label: &'static str, color: gpui::Rgba) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.0))
        .child(div().size(px(7.0)).rounded_full().bg(color))
        .child(
            div()
                .text_size(px(10.0))
                .text_color(theme.text_muted)
                .child(label),
        )
}

#[allow(
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::cast_possible_truncation
)]
fn release_performance_row(
    theme: &Theme,
    index: usize,
    item: &checkmate_core::status::PerformanceItem,
) -> Div {
    let before = format_number(item.before, &item.unit);
    let after = format_number(item.after, &item.unit);
    let ratio = item.ratio().max(0.02);
    let gain = ((1.0 - item.ratio()) * 100.0).round() as u64;
    let bar = div()
        .relative()
        .h(px(9.0))
        .w_full()
        .rounded_full()
        .bg(theme.border)
        .child(
            div()
                .relative()
                .h_full()
                .rounded_full()
                .bg(gpui::linear_gradient(
                    0.0,
                    gpui::linear_color_stop(gpui::rgba(0x9B7B_FFFF), 0.0),
                    gpui::linear_color_stop(gpui::rgba(0x7C5C_FFFF), 1.0),
                ))
                .child(
                    div()
                        .absolute()
                        .right(px(-4.0))
                        .top(px(-3.0))
                        .size(px(15.0))
                        .rounded_full()
                        .bg(gpui::rgba(0x7C5C_FF40))
                        .child(div().m(px(4.0)).size(px(7.0)).rounded_full().bg(theme.text)),
                )
                .with_animation(
                    SharedString::from(format!("release-perf-{index}")),
                    animation::tween(Duration::from_millis(950), animation::ease_out_quint),
                    move |element, delta| element.w(gpui::relative(ratio * delta)),
                ),
        );
    div()
        .flex()
        .flex_col()
        .gap(px(5.0))
        .child(
            div()
                .flex()
                .justify_between()
                .items_center()
                .child(components::muted(theme, item.label.clone()))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .text_size(px(11.0))
                        .font_family(theme.mono_family.clone())
                        .child(div().text_color(theme.text_muted).child(before))
                        .child(div().text_color(theme.text_muted).child("->"))
                        .child(div().text_color(theme.text).child(after))
                        .child(
                            div()
                                .rounded(px(4.0))
                                .bg(gpui::rgba(0x7C5C_FF2E))
                                .px(px(5.0))
                                .py(px(1.0))
                                .text_color(theme.accent)
                                .flex_none()
                                .child(format!("-{gain}%")),
                        ),
                ),
        )
        .child(bar)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn format_number(value: f64, unit: &str) -> String {
    let number = value.fract().abs();
    let value = if number < f64::EPSILON {
        format!("{}", value as i64)
    } else {
        format!("{value:.1}").replace('.', ",")
    };
    format!("{value} {unit}")
}

fn release_feature(
    theme: &Theme,
    index: usize,
    feature: &checkmate_core::status::ReleaseFeature,
) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(px(0.0))
        .gap(px(5.0))
        .p(theme.spacing.md)
        .rounded(theme.radius_sm())
        .border_1()
        .border_color(theme.border)
        .bg(theme.surface_raised)
        .child(
            div()
                .flex()
                .items_center()
                .gap(theme.spacing.sm)
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .size(px(22.0))
                        .rounded(px(7.0))
                        .bg(gpui::linear_gradient(
                            135.0,
                            gpui::linear_color_stop(gpui::rgba(0x9B7B_FFFF), 0.0),
                            gpui::linear_color_stop(gpui::rgba(0x5B3B_D9FF), 1.0),
                        ))
                        .text_size(px(12.0))
                        .font_weight(Theme::weight_bold())
                        .text_color(theme.on_accent)
                        .child("\u{2713}"),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(13.0))
                        .font_weight(Theme::weight_medium())
                        .text_color(theme.text)
                        .child(feature.title.clone()),
                )
                .child(
                    div()
                        .text_size(px(10.0))
                        .font_family(theme.mono_family.clone())
                        .text_color(theme.text_muted)
                        .child(format!("{:02}", index + 1)),
                ),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(theme.text_muted)
                .child(feature.description.clone()),
        )
}

fn signature_confirmation(
    state: &AppState,
    theme: &Theme,
    cx: &mut Context<CheckmateApp>,
) -> gpui::Stateful<Div> {
    new_modal(theme)
        .child(components::heading(theme, "Signature prete"))
        .child(components::body(
            theme,
            format!(
                "{} points dessinés. Utiliser cette signature pour les prochains émargements ?",
                state.form.signature.len()
            ),
        ))
        .child(modal_buttons(
            state,
            theme,
            cx,
            "Utiliser cette signature".to_owned(),
            "Recommencer".to_owned(),
        ))
}

fn exit_reconfigure_card(
    state: &AppState,
    theme: &Theme,
    cx: &mut Context<CheckmateApp>,
) -> gpui::Stateful<Div> {
    new_modal(theme)
        .debug_selector(|| "confirm-exit-reconfigure".to_owned())
        .child(components::heading(theme, "Quitter la configuration ?"))
        .child(components::body(
            theme,
            "Des modifications ne sont pas enregistrées. \
             Enregistre-les avant de quitter, ou choisis de les abandonner.",
        ))
        .child(
            div()
                .flex()
                .justify_end()
                .gap(theme.spacing.sm)
                .child(
                    components::button(theme, "exit-stay", "Rester", ButtonKind::Ghost, true)
                        .debug_selector(|| "exit-stay".to_owned())
                        .when(state.focus == FocusId::DialogCancel, |button| {
                            button.border_2().border_color(theme.focus_ring)
                        })
                        .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                            this.cancel_modal(window, cx);
                        })),
                )
                .child(
                    components::button(
                        theme,
                        "exit-discard",
                        "Quitter sans enregistrer",
                        ButtonKind::Danger,
                        true,
                    )
                    .when(state.focus == FocusId::DialogDiscard, |button| {
                        button.border_2().border_color(theme.focus_ring)
                    })
                    .debug_selector(|| "exit-discard".to_owned())
                    .on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| {
                            this.discard_exit(window, cx);
                        },
                    )),
                )
                .child(
                    components::button(
                        theme,
                        "exit-save",
                        "Enregistrer et quitter",
                        ButtonKind::Primary,
                        true,
                    )
                    .when(state.focus == FocusId::DialogAccept, |button| {
                        button.border_2().border_color(theme.focus_ring)
                    })
                    .debug_selector(|| "exit-save".to_owned())
                    .on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| {
                            this.accept_modal(window, cx);
                        },
                    )),
                ),
        )
}

fn confirm_card(
    state: &AppState,
    theme: &Theme,
    action: ActionKind,
    title: String,
    body: String,
    cx: &mut Context<CheckmateApp>,
) -> gpui::Stateful<Div> {
    let accept = match action {
        ActionKind::Quit => "Quitter".to_owned(),
        ActionKind::MarkSigned => "J'ai signé à la main".to_owned(),
        ActionKind::InstallUpdate => "Installer".to_owned(),
        _ => "Confirmer".to_owned(),
    };
    new_modal(theme)
        .child(components::heading(theme, title))
        .child(components::body(theme, body))
        .child(modal_buttons(
            state,
            theme,
            cx,
            accept,
            "Annuler".to_owned(),
        ))
}

#[allow(clippy::too_many_lines)]
fn veille_settings_card(
    state: &AppState,
    theme: &Theme,
    cx: &mut Context<CheckmateApp>,
) -> gpui::Stateful<Div> {
    let mut card = components::card(theme)
        .id("veille-settings")
        .debug_selector(|| "veille-settings".to_owned())
        .w(px(560.0))
        .p(theme.spacing.xl)
        .child(components::heading(theme, "Réglages de la veille"))
        .child(components::muted(
            theme,
            "Un contrôle par soir, puis une notification seulement si une absence sort de l'ordinaire.",
        ))
        .child(components::divider(theme))
        .child(veille_toggle_row(
            state,
            theme,
            cx,
            "veille-enabled",
            "Activer la veille",
            "Un seul contrôle par jour, sans surveiller CESAR en continu.",
            state.veille_form.enabled,
            &FocusId::VeilleToggleEnabled,
        ))
        .child(text_field(
            state,
            theme,
            cx,
            Field::VeilleTime,
            "Heure du contrôle",
            &state.veille_form.time,
            false,
        ))
        .child(
            div()
                .flex()
                .gap(theme.spacing.md)
                .child(
                    div().flex_1().child(text_field(
                        state,
                        theme,
                        cx,
                        Field::VeilleWeeks,
                        "Semaines de référence",
                        &state.veille_form.reference_weeks,
                        false,
                    )),
                )
                .child(
                    div().flex_1().child(text_field(
                        state,
                        theme,
                        cx,
                        Field::VeilleThreshold,
                        "Seuil (médiane + N)",
                        &state.veille_form.volume_threshold,
                        false,
                    )),
                ),
        )
        .child(components::muted(
            theme,
            "Format HH:MM. Semaines entre 4 et 12. Seuil entre 0 et 5.",
        ))
        .child(components::divider(theme))
        .child(veille_toggle_row(
            state,
            theme,
            cx,
            "veille-per-course",
            "Signal par cours",
            "Signaler une absence sur un cours habituellement suivi.",
            state.veille_form.per_course,
            &FocusId::VeilleTogglePerCourse,
        ))
        .child(veille_toggle_row(
            state,
            theme,
            cx,
            "veille-daily-volume",
            "Volume quotidien",
            "Signaler une journée avec plus d'absences que d'habitude.",
            state.veille_form.daily_volume,
            &FocusId::VeilleToggleDailyVolume,
        ))
        .child(veille_toggle_row(
            state,
            theme,
            cx,
            "veille-notify",
            "Notification",
            "Résumé avec un bouton vers cet écran.",
            state.veille_form.notify,
            &FocusId::VeilleToggleNotify,
        ));
    if let Some(error) = state.error.clone() {
        card = card.child(
            div()
                .text_size(px(13.0))
                .text_color(theme.error)
                .child(error),
        );
    }
    if state.veille_busy {
        card = card.child(components::muted(theme, "Enregistrement..."));
    }
    card.child(
        div()
            .flex()
            .justify_end()
            .gap(theme.spacing.sm)
            .child(
                components::button(theme, "veille-cancel", "Annuler", ButtonKind::Ghost, true)
                    .debug_selector(|| "veille-cancel".to_owned())
                    .when(state.focus == FocusId::VeilleCancel, |button| {
                        button.border_2().border_color(theme.focus_ring)
                    })
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.activate_focus(FocusId::VeilleCancel, window, cx);
                    })),
            )
            .child(
                components::button(
                    theme,
                    "veille-save",
                    "Enregistrer",
                    ButtonKind::Primary,
                    !state.veille_busy,
                )
                .debug_selector(|| "veille-save".to_owned())
                .when(state.focus == FocusId::VeilleSave, |button| {
                    button.border_2().border_color(theme.focus_ring)
                })
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.activate_focus(FocusId::VeilleSave, window, cx);
                })),
            ),
    )
}

#[allow(clippy::too_many_arguments)]
fn veille_toggle_row(
    state: &AppState,
    theme: &Theme,
    cx: &mut Context<CheckmateApp>,
    id: &'static str,
    title: &'static str,
    description: &'static str,
    enabled: bool,
    focus: &FocusId,
) -> Div {
    let target = (*focus).clone();
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(theme.spacing.md)
        .py(theme.spacing.sm)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(Theme::weight_medium())
                        .child(title),
                )
                .child(components::muted(theme, description)),
        )
        .child(
            components::button(
                theme,
                id,
                if enabled { "Activée" } else { "Désactivée" },
                ButtonKind::Secondary,
                true,
            )
            .debug_selector(move || id.to_owned())
            .when(state.focus == *focus, |button| {
                button.border_2().border_color(theme.focus_ring)
            })
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.activate_focus(target.clone(), window, cx);
            })),
        )
}

fn confirm_veille_reset_card(
    state: &AppState,
    theme: &Theme,
    cx: &mut Context<CheckmateApp>,
) -> gpui::Stateful<Div> {
    components::card(theme)
        .id("confirm-veille-reset")
        .w(px(460.0))
        .p(theme.spacing.xl)
        .child(components::heading(theme, "Effacer l'historique ?"))
        .child(components::body(
            theme,
            "Les journées lues dans CESAR et les absences prévues seront supprimées. \
             La veille repartira d'une référence vide.",
        ))
        .child(
            div()
                .flex()
                .justify_end()
                .gap(theme.spacing.sm)
                .child(
                    components::button(
                        theme,
                        "veille-reset-cancel",
                        "Annuler",
                        ButtonKind::Ghost,
                        true,
                    )
                    .when(state.focus == FocusId::DialogCancel, |button| {
                        button.border_2().border_color(theme.focus_ring)
                    })
                    .on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| {
                            this.activate_focus(FocusId::DialogCancel, window, cx);
                        },
                    )),
                )
                .child(
                    components::button(
                        theme,
                        "veille-reset-confirm",
                        "Effacer",
                        ButtonKind::Danger,
                        true,
                    )
                    .when(state.focus == FocusId::DialogAccept, |button| {
                        button.border_2().border_color(theme.focus_ring)
                    })
                    .on_click(cx.listener(
                        |this, _: &ClickEvent, window, cx| {
                            this.activate_focus(FocusId::DialogAccept, window, cx);
                        },
                    )),
                ),
        )
}

#[allow(clippy::too_many_lines)]
fn settings_card(
    state: &AppState,
    theme: &Theme,
    cx: &mut Context<CheckmateApp>,
) -> gpui::Stateful<Div> {
    let current = state
        .channel_saved
        .clone()
        .or_else(|| state.status.ready().map(|status| status.channel.clone()))
        .unwrap_or_default();
    let mut card = components::card(theme)
        .id("settings-panel")
        .debug_selector(|| "settings-panel".to_owned())
        .w(px(520.0))
        .h_full()
        .rounded(px(0.0))
        .border_t_0()
        .border_r_0()
        .border_b_0()
        .p(theme.spacing.xl)
        .overflow_y_scroll()
        .child(components::heading(theme, "Parametres"))
        .child(components::muted(
            theme,
            "Compte, mises à jour et diagnostic",
        ))
        .child(components::divider(theme))
        .child(components::section_label(theme, "Configuration"))
        .child(settings_row(
            state,
            theme,
            cx,
            "settings-credentials",
            "Identifiants CESAR",
            Some("Compte et mot de passe"),
            "Modifier",
            &FocusId::SettingsCredentials,
            ButtonKind::Secondary,
        ))
        .child(settings_row(
            state,
            theme,
            cx,
            "settings-signature",
            "Signature",
            Some("Trace enregistre"),
            "Modifier",
            &FocusId::SettingsSignature,
            ButtonKind::Secondary,
        ))
        .child(settings_row(
            state,
            theme,
            cx,
            "settings-schedule",
            "Planning",
            Some("Jours et créneaux surveillés"),
            "Modifier",
            &FocusId::SettingsSchedule,
            ButtonKind::Secondary,
        ))
        .child(components::divider(theme))
        .child(components::section_label(theme, "Mises a jour"))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(theme.spacing.md)
                .py(theme.spacing.sm)
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(Theme::weight_medium())
                                .child("Canal"),
                        )
                        .child(components::muted(theme, "Versions stables ou beta")),
                )
                .child(if current.is_empty() {
                    div()
                } else {
                    channel_choice(state, theme, &current, cx)
                }),
        )
        .child(settings_row(
            state,
            theme,
            cx,
            "settings-check-update",
            "Vérifier les mises à jour",
            Some("Rechercher une nouvelle version"),
            "Verifier",
            &FocusId::SettingsCheckUpdate,
            ButtonKind::Secondary,
        ))
        .when(state.busy == Some(ActionKind::CheckUpdate), |card| {
            card.child(components::muted(
                theme,
                "Recherche d'une nouvelle version...",
            ))
        })
        .when(
            state.busy != Some(ActionKind::CheckUpdate),
            |card| match state.message.clone() {
                Some(message) => card.child(components::muted(theme, message)),
                None => card,
            },
        )
        .when_some(state.error.clone(), |card, error| {
            card.child(
                div()
                    .text_size(px(13.0))
                    .text_color(theme.error)
                    .child(error),
            )
        })
        .child(components::divider(theme))
        .child(components::section_label(theme, "Avance"))
        .child(settings_row(
            state,
            theme,
            cx,
            "settings-open-logs",
            "Ouvrir les logs",
            None,
            "Ouvrir",
            &FocusId::SettingsOpenLogs,
            ButtonKind::Secondary,
        ))
        .child(settings_row(
            state,
            theme,
            cx,
            "settings-support-bundle",
            "Archive de support",
            Some("A envoyer par mail ou sur Discord"),
            "Generer",
            &FocusId::SettingsSupportBundle,
            ButtonKind::Secondary,
        ))
        .child(components::divider(theme))
        .child(settings_row(
            state,
            theme,
            cx,
            "settings-quit",
            "Quitter CheckMate",
            Some("La surveillance s'arrete"),
            "Quitter",
            &FocusId::SettingsQuit,
            ButtonKind::Danger,
        ));
    card = card.child(
        div().flex().justify_end().child(
            components::button(theme, "settings-close", "Fermer", ButtonKind::Primary, true)
                .when(state.focus == FocusId::DialogCancel, |button| {
                    button.border_2().border_color(theme.focus_ring)
                })
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.cancel_modal(window, cx);
                })),
        ),
    );
    card
}

#[allow(clippy::too_many_arguments)]
fn settings_row(
    state: &AppState,
    theme: &Theme,
    cx: &mut Context<CheckmateApp>,
    id: &'static str,
    title: &'static str,
    description: Option<&'static str>,
    action: &'static str,
    focus: &FocusId,
    kind: ButtonKind,
) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(theme.spacing.md)
        .py(theme.spacing.sm)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(13.5))
                        .font_weight(Theme::weight_medium())
                        .child(title),
                )
                .when_some(description, |column, text| {
                    column.child(components::muted(theme, text))
                }),
        )
        .child(settings_button(state, theme, cx, id, action, focus, kind))
}

fn settings_button(
    state: &AppState,
    theme: &Theme,
    cx: &mut Context<CheckmateApp>,
    id: &'static str,
    label: &'static str,
    focus: &FocusId,
    kind: ButtonKind,
) -> gpui::Stateful<Div> {
    let target = (*focus).clone();
    components::button(theme, id, label, kind, true)
        .debug_selector(move || id.to_owned())
        .when(state.focus == *focus, |button| {
            button.border_2().border_color(theme.focus_ring)
        })
        .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
            this.activate_focus(target.clone(), window, cx);
        }))
}

/// Attente d'un travail long : logo qui respire et barre indeterminate.
fn progress_card(theme: &Theme, title: &str) -> gpui::Stateful<Div> {
    components::card(theme)
        .id("progress-card")
        .w(px(420.0))
        .items_center()
        .gap(theme.spacing.md)
        .child(signing_mark(theme))
        .child(components::heading(theme, title.to_owned()))
        .child(components::muted(theme, "Ça prend quelques secondes."))
        .child(signing_bar(theme))
}

/// Resultat d'une action, en clair et avec une sortie explicite.
fn notice_card(
    state: &AppState,
    theme: &Theme,
    cx: &mut Context<CheckmateApp>,
    title: &str,
    body: &str,
    failed: bool,
) -> gpui::Stateful<Div> {
    components::card(theme)
        .id("notice-card")
        .w(px(480.0))
        .child(components::heading(theme, title.to_owned()))
        .child(
            div()
                .text_size(px(13.5))
                .text_color(if failed { theme.error } else { theme.text })
                .child(body.to_owned()),
        )
        .child(
            div().flex().justify_end().child(
                components::button(theme, "notice-close", "Fermer", ButtonKind::Primary, true)
                    .when(state.focus == FocusId::DialogCancel, |button| {
                        button.border_2().border_color(theme.focus_ring)
                    })
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.cancel_modal(window, cx);
                    })),
            ),
        )
}

fn new_modal(theme: &Theme) -> gpui::Stateful<Div> {
    modal_card(theme)
}

fn modal_buttons(
    state: &AppState,
    theme: &Theme,
    cx: &mut Context<CheckmateApp>,
    accept_label: String,
    cancel_label: String,
) -> Div {
    div()
        .flex()
        .justify_end()
        .gap(theme.spacing.sm)
        .child(
            components::button(theme, "modal-cancel", cancel_label, ButtonKind::Ghost, true)
                .when(state.focus == FocusId::DialogCancel, |button| {
                    button.border_2().border_color(theme.focus_ring)
                })
                .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                    this.cancel_modal(window, cx);
                })),
        )
        .child(
            components::button(
                theme,
                "modal-accept",
                accept_label,
                ButtonKind::Primary,
                true,
            )
            .when(state.focus == FocusId::DialogAccept, |button| {
                button.border_2().border_color(theme.focus_ring)
            })
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.accept_modal(window, cx);
            })),
        )
}

/// Lignes de reference deterministes, utilisees par les tests de rendu.
pub fn reference_lines(state: &AppState) -> Vec<String> {
    let mut lines = vec![format!("ecran: {}", screen_name(state))];
    lines.push(format!("focus: {}", describe_focus(state)));
    if let Some(status) = state.status.ready() {
        lines.push(format!("titre: {}", status.label));
        lines.push(format!("version: {} ({})", status.version, status.channel));
        lines.push(format!("creneaux: {}", status.schedule.windows.join(", ")));
        lines.push(format!("jours: {}", status.schedule.days.join(",")));
        lines.push(format!("compteurs: {}", counters_line(status)));
        if let Some(veille) = status.veille.as_ref() {
            lines.push(format!("veille: {}", veille_hero_title(veille)));
            lines.push(format!("veille-detail: {}", veille_hero_detail(veille)));
            lines.push(format!("veille-cours: {}", veille.lessons.len()));
            lines.push(format!("veille-trouvees: {}", veille.findings.len()));
        }
    }
    if matches!(&state.overlay, Some(Overlay::VeilleSettings)) {
        lines.push(format!("veille-active: {}", state.veille_form.enabled));
        lines.push(format!("veille-heure: {}", state.veille_form.time));
        lines.push(format!(
            "veille-semaines: {}",
            state.veille_form.reference_weeks
        ));
        lines.push(format!(
            "veille-seuil: {}",
            state.veille_form.volume_threshold
        ));
        lines.push(format!(
            "veille-par-cours: {}",
            state.veille_form.per_course
        ));
        lines.push(format!("veille-volume: {}", state.veille_form.daily_volume));
        lines.push(format!("veille-notification: {}", state.veille_form.notify));
    }
    if matches!(state.status, Loadable::Failed(_)) {
        lines.push("erreur: service injoignable".to_owned());
    }
    if state.screen == Screen::Onboarding {
        lines.push(format!(
            "etape: {} ({})",
            state.step.title(),
            state.step.index() + 1
        ));
        lines.push(format!("compte: {}", state.form.username));
        lines.push(format!("signature: {} points", state.form.signature.len()));
    }
    lines
}

/// Nom court de l'ecran.
pub fn screen_name(state: &AppState) -> String {
    if let Some(overlay) = &state.overlay {
        return match overlay {
            Overlay::ReleaseNotes(_) => "nouveautes".to_owned(),
            Overlay::SignatureConfirmation => "confirmation-signature".to_owned(),
            Overlay::ConfirmExitReconfigure => "confirmation-quitter".to_owned(),
            Overlay::ConfirmAction { .. } => "confirmation".to_owned(),
            Overlay::Settings => "parametres".to_owned(),
            Overlay::VeilleSettings => "reglages-veille".to_owned(),
            Overlay::ConfirmVeilleReset => "confirmation-veille".to_owned(),
            Overlay::Progress(_) => "attente".to_owned(),
            Overlay::Notice { .. } => "resultat".to_owned(),
        };
    }
    match state.screen {
        Screen::Dashboard => "tableau-de-bord".to_owned(),
        Screen::Veille => "veille".to_owned(),
        Screen::Onboarding => "assistant".to_owned(),
    }
}

fn counters_line(status: &StatusSnapshot) -> String {
    status
        .counters
        .series()
        .into_iter()
        .map(|(label, value)| format!("{label}={value}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Points utilises par les tests d'apercu.
pub fn preview_points(points: &[SignaturePoint]) -> Vec<(f32, f32)> {
    signature::fit_points(points, signature::PREVIEW_WIDTH, signature::PREVIEW_HEIGHT)
        .into_iter()
        .map(|point| (point.x, point.y))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{veille_hero_detail, veille_hero_section, veille_hero_title, visible_error};
    use checkmate_core::status::{StatusSnapshot, VeilleFindingView, VeilleView};

    fn status(mode: &str, message: Option<&str>) -> StatusSnapshot {
        StatusSnapshot {
            mode: mode.to_owned(),
            last_error_message: message.map(str::to_owned),
            ..StatusSnapshot::default()
        }
    }

    #[test]
    fn une_erreur_resolue_n_est_plus_affichee() {
        assert!(visible_error(&status("active", Some("ancienne erreur"))).is_none());
        assert!(visible_error(&status("outside", Some("ancienne erreur"))).is_none());
        assert_eq!(
            visible_error(&status("error", Some("erreur recente"))).as_deref(),
            Some("erreur recente")
        );
        assert!(visible_error(&status("error", Some(""))).is_none());
    }

    #[test]
    fn le_titre_de_la_veille_accorde_le_pluriel() {
        let mut veille = VeilleView {
            enabled: true,
            unusual: true,
            last_check_at: Some("2026-11-27T19:00:00".to_owned()),
            last_check_date: Some("2026-11-27".to_owned()),
            checked_today: true,
            ..VeilleView::default()
        };
        veille.findings.push(VeilleFindingView::default());
        assert_eq!(veille_hero_title(&veille), "1 absence inhabituelle");
        veille.findings.push(VeilleFindingView::default());
        assert_eq!(veille_hero_title(&veille), "2 absences inhabituelles");
    }

    #[test]
    fn le_titre_de_la_veille_en_attente() {
        let veille = VeilleView {
            enabled: true,
            ..VeilleView::default()
        };
        assert_eq!(veille_hero_title(&veille), "En attente du premier contrôle");
    }

    #[test]
    fn le_titre_de_la_veille_attend_le_controle_du_jour() {
        let veille = VeilleView {
            enabled: true,
            last_check_at: Some("2026-12-17T19:00:00".to_owned()),
            last_check_date: Some("2026-12-17".to_owned()),
            ..VeilleView::default()
        };
        assert_eq!(veille_hero_title(&veille), "En attente du contrôle du jour");
        assert_eq!(veille_hero_section(&veille), "Dernier contrôle");
    }

    #[test]
    fn la_veille_desactivee_n_annonce_pas_de_prochain_controle() {
        let veille = VeilleView {
            enabled: false,
            time: "19:00".to_owned(),
            last_check_at: Some("2026-11-27T19:00:00".to_owned()),
            ..VeilleView::default()
        };
        let detail = veille_hero_detail(&veille);
        assert!(!detail.contains("Prochain contrôle"));
        assert!(detail.contains("Aucun contrôle automatique planifié"));
    }
}
