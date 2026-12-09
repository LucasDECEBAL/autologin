//! Etat de l'interface, navigation clavier et effets.
//!
//! Tout est testable sans fenetre : les vues lisent cet etat, les tests
//! simulent des touches et verifient les effets produits.

use checkmate_core::actions::{ActionKind, ActionRequest};
use checkmate_core::setup::{
    DAYS, DEFAULT_DAYS, DEFAULT_WINDOWS, SetupState, SetupStep, SignaturePoint,
};
use checkmate_core::status::{ActionResult, ReleaseNote};

use crate::client::ApiError;

/// Resultat d'une signature, pour l'animation de fin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignatureOutcome {
    /// Le moteur a signe le creneau.
    Succeeded,
    /// Le moteur a echoue ou CESAR a refuse.
    Failed,
}

/// Resultat affiche apres la fenetre de signature.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignatureResult {
    pub outcome: SignatureOutcome,
    pub start: std::time::Instant,
}

/// Ecran principal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Dashboard,
    Veille,
    Onboarding,
}

/// Fenetre modale au premier plan.
#[derive(Debug, Clone, PartialEq)]
pub enum Overlay {
    ReleaseNotes(ReleaseNote),
    SignatureConfirmation,
    /// Confirmation de sortie d'une reconfiguration modifiee.
    ConfirmExitReconfigure,
    ConfirmAction {
        action: ActionKind,
        title: String,
        body: String,
    },
    Settings,
    /// Reglages de la veille du soir.
    VeilleSettings,
    /// Confirmation d'effacement de l'historique de la veille.
    ConfirmVeilleReset,
    /// Travail en cours, sans action possible.
    Progress(String),
    /// Resultat d'une action, ferme par Échap ou le bouton.
    Notice {
        title: String,
        body: String,
        failed: bool,
    },
}

/// Etat d'un chargement.
#[derive(Debug, Clone, PartialEq)]
pub enum Loadable<T> {
    Loading,
    Ready(T),
    Failed(ApiError),
}

impl<T> Loadable<T> {
    pub fn ready(&self) -> Option<&T> {
        match self {
            Self::Ready(value) => Some(value),
            _ => None,
        }
    }
}

/// Cible de focus, dans l'ordre de tabulation.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FocusId {
    DashboardAction(ActionKind),
    OpenDashboard,
    OpenVeille,
    VeilleCheck,
    VeilleSettings,
    VeilleReset,
    VeilleSave,
    VeilleCancel,
    VeilleToggleEnabled,
    VeilleTogglePerCourse,
    VeilleToggleDailyVolume,
    VeilleToggleNotify,
    VeilleExpect(usize),
    OpenSettings,
    SettingsCredentials,
    SettingsSignature,
    SettingsSchedule,
    SettingsCheckUpdate,
    SettingsOpenLogs,
    SettingsSupportBundle,
    SettingsQuit,
    ExitReconfigure,
    SupportProposal,
    Retry,
    Channel(String),
    Step(SetupStep),
    Back,
    Next,
    Field(Field),
    Day(usize),
    Window(usize),
    Autostart,
    SignatureClear,
    SignatureConfirm,
    ImportSignature,
    DialogAccept,
    DialogCancel,
    DialogDiscard,
}

/// Champ de saisie.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Field {
    BaseUrl,
    Username,
    Password,
    ImportPath,
    VeilleTime,
    VeilleWeeks,
    VeilleThreshold,
}

/// Evenement clavier normalise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Key {
    Tab,
    BackTab,
    Enter,
    Space,
    Escape,
    Backspace,
    /// Copier le champ actif.
    Copy,
    /// Coller le texte du presse-papiers.
    Paste(String),
    Char(String),
}

/// Effet demande par une touche.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    None,
    Refresh,
    Run(ActionKind),
    OpenVeille,
    OpenDashboard,
    VeilleCheck,
    OpenVeilleSettings,
    SaveVeille,
    VeilleReset,
    VeilleExpect {
        date: String,
        course: String,
        start: String,
    },
    SetChannel(String),
    SaveCredentials,
    TestLogin,
    SaveSignature,
    ShowSignatureConfirmation,
    ImportSignature,
    SaveSchedule,
    TestNotification,
    GenerateSupportBundle,
    Finish,
    DismissRelease,
    OpenOnboarding,
    OpenReconfigure(SetupStep),
    ExitOnboarding,
    SaveAndExit,
    CloseOverlay,
    Quit,
}

/// Saisie de l'assistant.
#[derive(Debug, Clone, PartialEq)]
pub struct FormState {
    pub base_url: String,
    pub username: String,
    pub password: String,
    pub days: Vec<String>,
    pub windows: Vec<String>,
    pub autostart: bool,
    pub signature: Vec<SignaturePoint>,
    /// Vrai quand la signature vient d'une image importee, pas du dessin.
    pub imported: bool,
    pub import_path: String,
}

impl Default for FormState {
    fn default() -> Self {
        Self {
            base_url: "https://cesar.emineo-education.fr".to_owned(),
            username: String::new(),
            password: String::new(),
            days: DEFAULT_DAYS.iter().map(|day| (*day).to_owned()).collect(),
            windows: DEFAULT_WINDOWS
                .iter()
                .map(|window| (*window).to_owned())
                .collect(),
            autostart: true,
            signature: Vec::new(),
            imported: false,
            import_path: String::new(),
        }
    }
}

impl FormState {
    /// Reprend l'etat deja enregistre par Python.
    pub fn from_setup(state: &SetupState) -> Self {
        let mut form = Self::default();
        if !state.base_url.is_empty() {
            form.base_url.clone_from(&state.base_url);
        }
        form.username.clone_from(&state.username);
        if !state.days.is_empty() {
            form.days.clone_from(&state.days);
        }
        if !state.windows.is_empty() {
            form.windows.clone_from(&state.windows);
        }
        form
    }

    /// Vrai si la signature contient un trace exploitable.
    pub fn has_signature(&self) -> bool {
        self.signature.len() >= 2
    }
}

/// Saisie des reglages de la veille.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VeilleForm {
    pub time: String,
    pub reference_weeks: String,
    pub volume_threshold: String,
    pub enabled: bool,
    pub per_course: bool,
    pub daily_volume: bool,
    pub notify: bool,
}

impl Default for VeilleForm {
    fn default() -> Self {
        Self {
            time: "19:00".to_owned(),
            reference_weeks: "8".to_owned(),
            volume_threshold: "1".to_owned(),
            enabled: true,
            per_course: true,
            daily_volume: true,
            notify: true,
        }
    }
}

impl VeilleForm {
    /// Reprend les valeurs affichees par le statut.
    pub fn from_view(view: &checkmate_core::status::VeilleView) -> Self {
        Self {
            time: view.time.clone(),
            reference_weeks: view.reference_weeks.to_string(),
            volume_threshold: view.volume_threshold.to_string(),
            enabled: view.enabled,
            per_course: view.per_course,
            daily_volume: view.daily_volume,
            notify: view.notify,
        }
    }

    /// Construit le corps JSON envoye a l'API locale.
    pub fn payload(&self) -> Result<serde_json::Value, String> {
        let time = checkmate_core::schedule::parse_time(&self.time)
            .map(|value| checkmate_core::schedule::time_text(value))
            .map_err(|error| error.0)?;
        let reference_weeks = self
            .reference_weeks
            .trim()
            .parse::<u8>()
            .map_err(|_| "Semaines de référence : entier entre 4 et 12 attendu.".to_owned())?;
        if !(4..=12).contains(&reference_weeks) {
            return Err("Semaines de référence : valeur entre 4 et 12 attendue.".to_owned());
        }
        let volume_threshold = self
            .volume_threshold
            .trim()
            .parse::<i64>()
            .map_err(|_| "Seuil de volume : entier entre 0 et 5 attendu.".to_owned())?;
        if !(0..=5).contains(&volume_threshold) {
            return Err("Seuil de volume : valeur entre 0 et 5 attendue.".to_owned());
        }
        Ok(serde_json::json!({
            "veille": {
                "enabled": self.enabled,
                "time": time,
                "reference_weeks": reference_weeks,
                "per_course": self.per_course,
                "daily_volume": self.daily_volume,
                "volume_threshold": volume_threshold,
                "notify": self.notify,
            }
        }))
    }
}

/// Etat complet de la coquille.
#[derive(Debug, Clone)]
pub struct AppState {
    pub screen: Screen,
    pub overlay: Option<Overlay>,
    pub status: Loadable<checkmate_core::status::StatusSnapshot>,
    pub setup: Option<SetupState>,
    pub step: SetupStep,
    pub form: FormState,
    /// Reglages de la veille en cours de saisie.
    pub veille_form: VeilleForm,
    /// Vrai pendant un controle ou une action de veille.
    pub veille_busy: bool,
    /// Valeurs enregistrees, pour detecter les modifications en cours.
    pub saved_form: FormState,
    pub focus: FocusId,
    pub busy: Option<ActionKind>,
    pub message: Option<String>,
    pub error: Option<String>,
    pub channel_saved: Option<String>,
    /// Version proposee par la derniere verification, si une mise a jour existe.
    pub pending_update: Option<String>,
    /// Vrai apres la premiere verification de mise a jour de la session.
    pub update_checked: bool,
    /// Mot de passe affiche en clair dans l'assistant.
    pub show_password: bool,
    /// Vrai apres une tentative de lancement automatique du moteur.
    pub auto_start_attempted: bool,
    /// Debut d'une demande de demarrage, tant que le moteur n'a pas repondu.
    pub engine_starting: Option<std::time::Instant>,
    /// Etape d'entree quand on reconfigure depuis les reglages.
    pub reconfigure_from: Option<SetupStep>,
    /// Signature enregistree, affichee en apercu sur le tableau de bord.
    pub dashboard_signature: Vec<SignaturePoint>,
    /// Debut du trace anime de la signature, quand elle vient d'etre chargee.
    pub signature_animation_start: Option<std::time::Instant>,
    /// Resultat de la derniere signature, affiche quelques secondes.
    pub signature_result: Option<SignatureResult>,
    /// Derniere signature envoyee, image du canvas et nom du diagnostic.
    pub last_sent_signature: Option<(std::path::PathBuf, String)>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            screen: Screen::Dashboard,
            overlay: None,
            status: Loadable::Loading,
            setup: None,
            step: SetupStep::Presentation,
            form: FormState::default(),
            veille_form: VeilleForm::default(),
            veille_busy: false,
            saved_form: FormState::default(),
            focus: FocusId::OpenSettings,
            busy: None,
            message: None,
            error: None,
            channel_saved: None,
            pending_update: None,
            update_checked: false,
            show_password: false,
            auto_start_attempted: false,
            engine_starting: None,
            reconfigure_from: None,
            dashboard_signature: Vec::new(),
            signature_animation_start: None,
            signature_result: None,
            last_sent_signature: None,
        }
    }
}

impl AppState {
    /// Actions de premier plan : signature manuelle et mise a jour prete.
    ///
    /// Le reste (assistant, logs, test de notification, canal, quitter) vit
    /// dans le panneau de parametres pour garder le tableau de bord lisible.
    pub fn primary_actions(&self) -> Vec<ActionKind> {
        let mut actions = Vec::new();
        let slot_finished = self
            .status
            .ready()
            .is_none_or(|status| matches!(status.mode.as_str(), "signed" | "absent" | "outside"));
        if !slot_finished {
            actions.push(ActionKind::MarkSigned);
        }
        if self.pending_update.is_some() {
            actions.push(ActionKind::InstallUpdate);
        }
        actions
    }

    /// Vrai pendant que le moteur rejoue la signature.
    pub fn is_signing(&self) -> bool {
        self.status
            .ready()
            .is_some_and(|status| status.mode == "signing")
    }

    /// Vrai quand une erreur survient sur une version deja a jour.
    ///
    /// On ne propose l'archive de support que si aucune release plus recente
    /// n'est disponible sur le canal courant : un incident deja corrige ne doit
    /// pas generer de rapport.
    pub fn should_offer_support(&self) -> bool {
        self.pending_update.is_none()
            && self.update_checked
            && self
                .status
                .ready()
                .is_some_and(|status| status.mode == "error")
    }

    /// Actions visibles, avec l'installation quand une mise a jour est prete.
    pub fn dashboard_actions(&self) -> Vec<ActionKind> {
        let mut actions = ActionKind::dashboard_actions().to_vec();
        let slot_finished = self
            .status
            .ready()
            .is_some_and(|status| matches!(status.mode.as_str(), "signed" | "absent" | "outside"));
        if slot_finished {
            actions.retain(|action| *action != ActionKind::MarkSigned);
        }
        if self.pending_update.is_some() {
            let after_check = actions
                .iter()
                .position(|action| *action == ActionKind::CheckUpdate)
                .map_or(0, |index| index + 1);
            actions.insert(after_check, ActionKind::InstallUpdate);
        }
        actions
    }

    /// Libelle d'une action, avec la version quand elle est connue.
    pub fn action_label(&self, action: ActionKind) -> String {
        if action != ActionKind::InstallUpdate {
            return action.label().to_owned();
        }
        match self.pending_update.as_deref() {
            Some(version) if !version.is_empty() => format!("Installer {version}"),
            _ => action.label().to_owned(),
        }
    }

    /// Retient ou efface la mise a jour proposee par une verification.
    pub fn apply_action_result(&mut self, action: ActionKind, result: &ActionResult) {
        if action != ActionKind::CheckUpdate {
            return;
        }
        self.pending_update = match result.available {
            Some(true) => Some(result.version.clone().unwrap_or_default()),
            _ => None,
        };
    }

    /// Cibles de focus de l'ecran courant, dans l'ordre.
    pub fn focus_order(&self) -> Vec<FocusId> {
        if let Some(overlay) = &self.overlay {
            return match overlay {
                Overlay::ReleaseNotes(_) | Overlay::Notice { .. } => {
                    vec![FocusId::DialogCancel]
                }
                Overlay::SignatureConfirmation | Overlay::ConfirmAction { .. } => {
                    vec![FocusId::DialogAccept, FocusId::DialogCancel]
                }
                Overlay::ConfirmExitReconfigure => {
                    vec![
                        FocusId::DialogCancel,
                        FocusId::DialogDiscard,
                        FocusId::DialogAccept,
                    ]
                }
                Overlay::Settings => self.settings_focus(),
                Overlay::VeilleSettings => self.veille_settings_focus(),
                Overlay::ConfirmVeilleReset => {
                    vec![FocusId::DialogAccept, FocusId::DialogCancel]
                }
                Overlay::Progress(_) => Vec::new(),
            };
        }
        match self.screen {
            Screen::Dashboard => self.dashboard_focus(),
            Screen::Veille => self.veille_focus(),
            Screen::Onboarding => self.onboarding_focus(),
        }
    }

    fn veille_focus(&self) -> Vec<FocusId> {
        let mut order = vec![
            FocusId::OpenDashboard,
            FocusId::OpenVeille,
            FocusId::VeilleCheck,
            FocusId::VeilleSettings,
        ];
        if let Some(veille) = self
            .status
            .ready()
            .and_then(|status| status.veille.as_ref())
        {
            order.extend((0..veille.findings.len()).map(FocusId::VeilleExpect));
        }
        order.push(FocusId::VeilleReset);
        order
    }

    fn veille_settings_focus(&self) -> Vec<FocusId> {
        vec![
            FocusId::VeilleToggleEnabled,
            FocusId::Field(Field::VeilleTime),
            FocusId::Field(Field::VeilleWeeks),
            FocusId::Field(Field::VeilleThreshold),
            FocusId::VeilleTogglePerCourse,
            FocusId::VeilleToggleDailyVolume,
            FocusId::VeilleToggleNotify,
            FocusId::VeilleSave,
            FocusId::VeilleCancel,
        ]
    }

    fn dashboard_focus(&self) -> Vec<FocusId> {
        let mut order: Vec<FocusId> = self
            .primary_actions()
            .into_iter()
            .map(FocusId::DashboardAction)
            .collect();
        if self.status_is_failed() {
            order.insert(0, FocusId::Retry);
        }
        if self.should_offer_support() {
            order.push(FocusId::SupportProposal);
        }
        order.push(FocusId::OpenVeille);
        order.push(FocusId::OpenSettings);
        order
    }

    fn settings_focus(&self) -> Vec<FocusId> {
        let mut order = vec![
            FocusId::SettingsCredentials,
            FocusId::SettingsSignature,
            FocusId::SettingsSchedule,
            FocusId::SettingsCheckUpdate,
        ];
        if self.status.ready().is_some() {
            order.push(FocusId::Channel("stable".to_owned()));
            order.push(FocusId::Channel("beta".to_owned()));
        }
        order.push(FocusId::SettingsOpenLogs);
        order.push(FocusId::SettingsSupportBundle);
        order.push(FocusId::SettingsQuit);
        order.push(FocusId::DialogCancel);
        order
    }

    fn onboarding_focus(&self) -> Vec<FocusId> {
        let mut order = vec![FocusId::Step(self.step)];
        match self.step {
            SetupStep::Presentation => {}
            SetupStep::Credentials => {
                order.push(FocusId::Field(Field::BaseUrl));
                order.push(FocusId::Field(Field::Username));
                order.push(FocusId::Field(Field::Password));
            }
            SetupStep::Signature => {
                order.push(FocusId::SignatureClear);
                order.push(FocusId::Field(Field::ImportPath));
                order.push(FocusId::ImportSignature);
                order.push(FocusId::SignatureConfirm);
            }
            SetupStep::Schedule => {
                for index in 0..DAYS.len() {
                    order.push(FocusId::Day(index));
                }
                for index in 0..self.form.windows.len() {
                    order.push(FocusId::Window(index));
                }
                order.push(FocusId::Autostart);
            }
            SetupStep::Finish => {
                order.push(FocusId::Autostart);
            }
        }
        if self.step.previous().is_some() {
            order.push(FocusId::Back);
        }
        order.push(FocusId::Next);
        if self.reconfigure_from.is_some() {
            order.push(FocusId::ExitReconfigure);
        }
        order
    }

    /// Vrai si la coquille n'a pas pu joindre le service.
    pub fn status_is_failed(&self) -> bool {
        matches!(self.status, Loadable::Failed(_))
    }

    /// Ecran d'erreur explicite a la place du tableau de bord.
    pub fn error_explanation(&self) -> Option<(String, &'static str)> {
        match &self.status {
            Loadable::Failed(error) => Some((error.to_string(), error.guidance())),
            _ => None,
        }
    }

    /// Fait avancer ou reculer le focus.
    pub fn move_focus(&mut self, forward: bool) {
        let order = self.focus_order();
        if order.is_empty() {
            return;
        }
        let current = order.iter().position(|item| item == &self.focus);
        let next = match (current, forward) {
            (Some(index), true) => (index + 1) % order.len(),
            (Some(0) | None, false) => order.len() - 1,
            (Some(index), false) => index - 1,
            (None, true) => 0,
        };
        self.focus = order[next].clone();
    }

    /// Applique une touche et renvoie l'effet a executer.
    pub fn handle_key(&mut self, key: Key) -> Effect {
        match key {
            Key::Tab => {
                self.move_focus(true);
                Effect::None
            }
            Key::BackTab => {
                self.move_focus(false);
                Effect::None
            }
            Key::Escape => self.escape(),
            Key::Enter => self.activate(),
            Key::Space => {
                if self.edits_text() {
                    self.edit_text(|text| text.push(' '));
                    Effect::None
                } else {
                    self.activate()
                }
            }
            Key::Backspace => {
                self.edit_text(|text| {
                    text.pop();
                });
                Effect::None
            }
            Key::Copy => Effect::None,
            Key::Paste(text) => {
                self.edit_text(|field| field.push_str(&text));
                Effect::None
            }
            Key::Char(text) => {
                self.edit_text(|field| field.push_str(&text));
                Effect::None
            }
        }
    }

    fn escape(&mut self) -> Effect {
        if matches!(self.overlay, Some(Overlay::Progress(_))) {
            return Effect::None;
        }
        if self.overlay.is_none() && self.reconfigure_from.is_some() {
            return self.request_exit_onboarding();
        }
        if self.overlay.is_some() {
            self.overlay = None;
            self.focus = self
                .focus_order()
                .first()
                .cloned()
                .unwrap_or(FocusId::Retry);
            return Effect::CloseOverlay;
        }
        Effect::None
    }

    fn edits_text(&self) -> bool {
        matches!(&self.focus, FocusId::Field(_) | FocusId::Window(_))
    }

    /// Texte du champ actif, pour l'action copier.
    pub fn focused_text(&self) -> Option<&str> {
        match &self.focus {
            FocusId::Field(Field::BaseUrl) => Some(&self.form.base_url),
            FocusId::Field(Field::Username) => Some(&self.form.username),
            FocusId::Field(Field::Password) => Some(&self.form.password),
            FocusId::Field(Field::ImportPath) => Some(&self.form.import_path),
            FocusId::Field(Field::VeilleTime) => Some(&self.veille_form.time),
            FocusId::Field(Field::VeilleWeeks) => Some(&self.veille_form.reference_weeks),
            FocusId::Field(Field::VeilleThreshold) => Some(&self.veille_form.volume_threshold),
            FocusId::Window(index) => self.form.windows.get(*index).map(String::as_str),
            _ => None,
        }
    }

    fn edit_text(&mut self, edit: impl FnOnce(&mut String)) {
        match &self.focus {
            FocusId::Field(field) => {
                let target = match field {
                    Field::BaseUrl => &mut self.form.base_url,
                    Field::Username => &mut self.form.username,
                    Field::Password => &mut self.form.password,
                    Field::ImportPath => &mut self.form.import_path,
                    Field::VeilleTime => &mut self.veille_form.time,
                    Field::VeilleWeeks => &mut self.veille_form.reference_weeks,
                    Field::VeilleThreshold => &mut self.veille_form.volume_threshold,
                };
                edit(target);
            }
            FocusId::Window(index) => {
                if let Some(window) = self.form.windows.get_mut(*index) {
                    edit(window);
                }
            }
            _ => {}
        }
    }

    fn activate(&mut self) -> Effect {
        if let Some(overlay) = &self.overlay {
            return match (overlay.clone(), self.focus.clone()) {
                (Overlay::ReleaseNotes(_), _) => {
                    self.overlay = None;
                    Effect::DismissRelease
                }
                (Overlay::SignatureConfirmation, FocusId::DialogAccept) => {
                    self.overlay = None;
                    self.step = SetupStep::Schedule;
                    self.reset_focus();
                    Effect::SaveSignature
                }
                (Overlay::SignatureConfirmation, _) => {
                    self.overlay = None;
                    self.form.signature.clear();
                    Effect::CloseOverlay
                }
                (Overlay::ConfirmExitReconfigure, FocusId::DialogAccept) => {
                    self.overlay = None;
                    Effect::SaveAndExit
                }
                (Overlay::ConfirmExitReconfigure, FocusId::DialogDiscard) => {
                    self.overlay = None;
                    Effect::ExitOnboarding
                }
                (Overlay::ConfirmAction { action, .. }, FocusId::DialogAccept) => {
                    self.overlay = None;
                    Effect::Run(action)
                }
                (
                    Overlay::ConfirmExitReconfigure
                    | Overlay::ConfirmAction { .. }
                    | Overlay::Notice { .. },
                    _,
                ) => {
                    self.overlay = None;
                    Effect::CloseOverlay
                }
                (Overlay::Progress(_), _) => Effect::None,
                (Overlay::Settings, _) => self.activate_settings(),
                (Overlay::VeilleSettings, _) => self.activate_veille_settings(),
                (Overlay::ConfirmVeilleReset, FocusId::DialogAccept) => {
                    self.overlay = None;
                    Effect::VeilleReset
                }
                (Overlay::ConfirmVeilleReset, _) => {
                    self.overlay = None;
                    Effect::CloseOverlay
                }
            };
        }
        match self.focus.clone() {
            FocusId::DashboardAction(action) => self.dashboard_action(action),
            FocusId::OpenSettings => {
                self.overlay = Some(Overlay::Settings);
                self.reset_focus();
                Effect::None
            }
            FocusId::SupportProposal => Effect::GenerateSupportBundle,
            FocusId::Retry => Effect::Refresh,
            FocusId::Channel(channel) => Effect::SetChannel(channel),
            FocusId::Back => self.go_back(),
            FocusId::ExitReconfigure => self.request_exit_onboarding(),
            FocusId::Next => self.next_step(),
            FocusId::Day(index) => {
                self.toggle_day(index);
                Effect::None
            }
            FocusId::Autostart => {
                self.form.autostart = !self.form.autostart;
                Effect::None
            }
            FocusId::SignatureClear => {
                self.form.signature.clear();
                Effect::None
            }
            FocusId::SignatureConfirm => {
                if self.form.has_signature() && crate::signature::is_usable(&self.form.signature) {
                    Effect::ShowSignatureConfirmation
                } else {
                    self.error = Some("Dessine ou importe d'abord une signature.".to_owned());
                    Effect::None
                }
            }
            FocusId::ImportSignature => Effect::ImportSignature,
            FocusId::OpenDashboard => {
                self.screen = Screen::Dashboard;
                self.reset_focus();
                Effect::None
            }
            FocusId::OpenVeille => {
                self.screen = Screen::Veille;
                self.reset_focus();
                Effect::None
            }
            FocusId::VeilleCheck => Effect::VeilleCheck,
            FocusId::VeilleSettings => {
                if let Some(view) = self
                    .status
                    .ready()
                    .and_then(|status| status.veille.as_ref())
                {
                    self.veille_form = VeilleForm::from_view(view);
                }
                self.overlay = Some(Overlay::VeilleSettings);
                self.reset_focus();
                Effect::None
            }
            FocusId::VeilleReset => {
                self.overlay = Some(Overlay::ConfirmVeilleReset);
                self.focus = FocusId::DialogCancel;
                Effect::None
            }
            FocusId::VeilleExpect(index) => {
                let date = self.current_date();
                let finding = self
                    .status
                    .ready()
                    .and_then(|status| status.veille.as_ref())
                    .and_then(|veille| veille.findings.get(index))
                    .cloned();
                match finding {
                    Some(finding) => Effect::VeilleExpect {
                        date,
                        course: finding.course,
                        start: finding.start,
                    },
                    None => Effect::None,
                }
            }
            FocusId::VeilleSave
            | FocusId::VeilleCancel
            | FocusId::VeilleToggleEnabled
            | FocusId::VeilleTogglePerCourse
            | FocusId::VeilleToggleDailyVolume
            | FocusId::VeilleToggleNotify => Effect::None,
            FocusId::SettingsCredentials
            | FocusId::SettingsSignature
            | FocusId::SettingsSchedule
            | FocusId::SettingsCheckUpdate
            | FocusId::SettingsOpenLogs
            | FocusId::SettingsSupportBundle
            | FocusId::SettingsQuit
            | FocusId::Step(_)
            | FocusId::Field(_)
            | FocusId::Window(_)
            | FocusId::DialogAccept
            | FocusId::DialogCancel
            | FocusId::DialogDiscard => Effect::None,
        }
    }

    fn activate_settings(&mut self) -> Effect {
        match self.focus.clone() {
            FocusId::SettingsCredentials => {
                self.overlay = None;
                Effect::OpenReconfigure(SetupStep::Credentials)
            }
            FocusId::SettingsSignature => {
                self.overlay = None;
                Effect::OpenReconfigure(SetupStep::Signature)
            }
            FocusId::SettingsSchedule => {
                self.overlay = None;
                Effect::OpenReconfigure(SetupStep::Schedule)
            }
            FocusId::SettingsCheckUpdate => Effect::Run(ActionKind::CheckUpdate),
            FocusId::SettingsOpenLogs => {
                self.overlay = None;
                Effect::Run(ActionKind::OpenLogs)
            }
            FocusId::SettingsSupportBundle => {
                self.overlay = None;
                Effect::GenerateSupportBundle
            }
            FocusId::SettingsQuit => self.dashboard_action(ActionKind::Quit),
            FocusId::Channel(channel) => Effect::SetChannel(channel),
            _ => {
                self.overlay = None;
                Effect::CloseOverlay
            }
        }
    }

    fn activate_veille_settings(&mut self) -> Effect {
        match self.focus.clone() {
            FocusId::VeilleToggleEnabled => {
                self.veille_form.enabled = !self.veille_form.enabled;
                Effect::None
            }
            FocusId::VeilleTogglePerCourse => {
                self.veille_form.per_course = !self.veille_form.per_course;
                Effect::None
            }
            FocusId::VeilleToggleDailyVolume => {
                self.veille_form.daily_volume = !self.veille_form.daily_volume;
                Effect::None
            }
            FocusId::VeilleToggleNotify => {
                self.veille_form.notify = !self.veille_form.notify;
                Effect::None
            }
            FocusId::VeilleSave => Effect::SaveVeille,
            FocusId::VeilleCancel => {
                self.overlay = None;
                Effect::CloseOverlay
            }
            _ => {
                self.overlay = None;
                Effect::CloseOverlay
            }
        }
    }

    pub fn current_date(&self) -> String {
        if let Some(status) = self.status.ready() {
            if let Some(date) = status.now.split('T').next().filter(|date| !date.is_empty()) {
                return date.to_owned();
            }
            if let Some(date) = status
                .veille
                .as_ref()
                .and_then(|veille| veille.last_check_date.as_deref())
            {
                return date.to_owned();
            }
        }
        let moment =
            time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
        checkmate_core::absence::date_key(moment.date())
    }

    /// Ouvre la confirmation d'installation quand une mise a jour vient d'etre trouvee.
    pub fn propose_pending_update(&mut self) {
        if self.pending_update.is_some() {
            let _ = self.dashboard_action(ActionKind::InstallUpdate);
        }
    }

    fn dashboard_action(&mut self, action: ActionKind) -> Effect {
        if action.needs_confirmation() {
            self.overlay = Some(Overlay::ConfirmAction {
                action,
                title: match action {
                    ActionKind::Quit => "Quitter CheckMate ?".to_owned(),
                    ActionKind::MarkSigned => "Marquer le créneau comme signé ?".to_owned(),
                    _ => "Installer la mise à jour ?".to_owned(),
                },
                body: match action {
                    ActionKind::Quit => {
                        "La surveillance s'arrete jusqu'au prochain démarrage.".to_owned()
                    }
                    ActionKind::MarkSigned => {
                        "A utiliser seulement si tu as deja signe sur CESAR. \
                         CheckMate ne redemandera plus pour ce creneau."
                            .to_owned()
                    }
                    _ => "CheckMate redémarre après l'installation.".to_owned(),
                },
            });
            self.focus = FocusId::DialogCancel;
            Effect::None
        } else {
            Effect::Run(action)
        }
    }

    fn next_step(&mut self) -> Effect {
        match self.step {
            SetupStep::Presentation => {
                self.step = SetupStep::Credentials;
                self.reset_focus();
                Effect::None
            }
            SetupStep::Credentials => Effect::TestLogin,
            SetupStep::Signature => {
                if self.form.has_signature() && crate::signature::is_usable(&self.form.signature) {
                    Effect::ShowSignatureConfirmation
                } else {
                    self.error = Some("Dessine ou importe d'abord une signature.".to_owned());
                    Effect::None
                }
            }
            SetupStep::Schedule => Effect::SaveSchedule,
            SetupStep::Finish => Effect::Finish,
        }
    }

    /// Bascule un jour du planning.
    pub fn toggle_day(&mut self, index: usize) {
        let Some((name, _)) = DAYS.get(index) else {
            return;
        };
        if let Some(position) = self.form.days.iter().position(|day| day == name) {
            self.form.days.remove(position);
        } else {
            self.form.days.push((*name).to_owned());
        }
    }

    fn reset_focus(&mut self) {
        self.focus = self.focus_order().first().cloned().unwrap_or(FocusId::Next);
    }

    /// Passe a l'ecran d'onboarding et charge son etat.
    /// Ouvre l'assistant sur une etape precise, en reconfiguration.
    pub fn open_reconfigure(&mut self, step: SetupStep) {
        self.screen = Screen::Onboarding;
        self.step = step;
        self.overlay = None;
        self.show_password = false;
        self.reconfigure_from = Some(step);
        self.saved_form = self.form.clone();
        self.reset_focus();
    }

    pub fn open_onboarding(&mut self) {
        self.screen = Screen::Onboarding;
        self.step = SetupStep::Presentation;
        self.overlay = None;
        self.show_password = false;
        self.saved_form = self.form.clone();
        self.reset_focus();
    }

    /// Ouvre le panneau de parametres.
    pub fn open_settings(&mut self) {
        self.overlay = Some(Overlay::Settings);
        self.reset_focus();
    }

    /// Revient au tableau de bord apres la fin de l'assistant.
    pub fn finish_onboarding(&mut self) {
        self.reconfigure_from = None;
        self.screen = Screen::Dashboard;
        self.overlay = None;
        self.step = SetupStep::Finish;
        self.saved_form = self.form.clone();
        self.reset_focus();
    }

    /// Vrai quand le formulaire de reconfiguration differe des valeurs enregistrees.
    pub fn has_unsaved_changes(&self) -> bool {
        self.form.base_url != self.saved_form.base_url
            || self.form.username != self.saved_form.username
            || self.form.password != self.saved_form.password
            || self.form.signature != self.saved_form.signature
            || self.form.days != self.saved_form.days
            || self.form.windows != self.saved_form.windows
            || self.form.autostart != self.saved_form.autostart
    }

    /// Quitte la reconfiguration, avec confirmation si des changements sont en attente.
    pub fn request_exit_onboarding(&mut self) -> Effect {
        if self.reconfigure_from.is_none() {
            return Effect::None;
        }
        if self.has_unsaved_changes() {
            self.overlay = Some(Overlay::ConfirmExitReconfigure);
            self.focus = FocusId::DialogCancel;
            return Effect::None;
        }
        Effect::ExitOnboarding
    }

    /// Revient en arriere, ou quitte la reconfiguration au premier ecran.
    pub fn go_back(&mut self) -> Effect {
        if self.reconfigure_from == Some(self.step) {
            return self.request_exit_onboarding();
        }
        if let Some(previous) = self.step.previous() {
            self.step = previous;
            self.reset_focus();
        }
        Effect::None
    }

    /// Marque les identifiants comme enregistres.
    pub fn mark_credentials_saved(&mut self) {
        self.saved_form.base_url.clone_from(&self.form.base_url);
        self.saved_form.username.clone_from(&self.form.username);
        self.saved_form.password.clone_from(&self.form.password);
    }

    /// Marque la signature comme enregistree.
    pub fn mark_signature_saved(&mut self) {
        self.saved_form.signature.clone_from(&self.form.signature);
    }

    /// Marque le planning comme enregistre.
    pub fn mark_schedule_saved(&mut self) {
        self.saved_form.days.clone_from(&self.form.days);
        self.saved_form.windows.clone_from(&self.form.windows);
    }

    /// Corrige le focus s'il n'existe plus sur l'ecran courant.
    pub fn ensure_focus(&mut self) {
        let order = self.focus_order();
        if !order.contains(&self.focus) {
            self.focus = order.first().cloned().unwrap_or(FocusId::Retry);
        }
    }

    /// Corps d'action pour le canal courant.
    pub fn channel_request(channel: &str) -> ActionRequest {
        ActionRequest::channel(ActionKind::SetChannel, channel)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::field_reassign_with_default)]
    use super::{AppState, Effect, Field, FocusId, Key, Loadable, Overlay, SetupStep};
    use checkmate_core::actions::ActionKind;

    #[test]
    fn le_focus_suit_l_ordre_de_tabulation() {
        let mut state = AppState::default();
        state.status = Loadable::Ready(checkmate_core::status::StatusSnapshot {
            mode: "active".to_owned(),
            ..Default::default()
        });
        state.pending_update = Some("1.0.0-beta.21".to_owned());
        state.focus = FocusId::DashboardAction(ActionKind::MarkSigned);
        state.handle_key(Key::Tab);
        assert_eq!(
            state.focus,
            FocusId::DashboardAction(ActionKind::InstallUpdate)
        );
        state.handle_key(Key::Tab);
        assert_eq!(state.focus, FocusId::OpenVeille);
        state.handle_key(Key::Tab);
        assert_eq!(state.focus, FocusId::OpenSettings);
        state.handle_key(Key::BackTab);
        assert_eq!(state.focus, FocusId::OpenVeille);
        state.handle_key(Key::BackTab);
        assert_eq!(
            state.focus,
            FocusId::DashboardAction(ActionKind::InstallUpdate)
        );
    }

    #[test]
    fn reconfiguration_commence_aux_identifiants_et_sort() {
        let mut state = AppState::default();
        state.open_reconfigure(SetupStep::Credentials);
        assert_eq!(state.screen, super::Screen::Onboarding);
        assert_eq!(state.step, SetupStep::Credentials);
        assert_eq!(state.reconfigure_from, Some(SetupStep::Credentials));

        assert_eq!(state.handle_key(Key::Escape), Effect::ExitOnboarding);

        state.finish_onboarding();
        assert_eq!(state.screen, super::Screen::Dashboard);
        assert_eq!(state.reconfigure_from, None);
    }

    #[test]
    fn reconfiguration_directe_sur_le_planning() {
        let mut state = AppState::default();
        state.open_reconfigure(SetupStep::Schedule);
        assert_eq!(state.step, SetupStep::Schedule);
        state.focus = FocusId::Back;
        assert_eq!(state.handle_key(Key::Enter), Effect::ExitOnboarding);
    }

    #[test]
    fn retour_depuis_l_entree_de_reconfiguration_sort() {
        let mut state = AppState::default();
        state.open_reconfigure(SetupStep::Credentials);
        state.focus = FocusId::Back;
        assert_eq!(state.handle_key(Key::Enter), Effect::ExitOnboarding);
    }

    #[test]
    fn une_modification_demande_confirmation_avant_de_sortir() {
        let mut state = AppState::default();
        state.open_reconfigure(SetupStep::Credentials);
        state.focus = FocusId::Field(Field::Username);
        state.handle_key(Key::Char("x".to_owned()));

        assert!(state.has_unsaved_changes());
        assert_eq!(state.handle_key(Key::Escape), Effect::None);
        assert_eq!(state.overlay, Some(Overlay::ConfirmExitReconfigure));
        assert_eq!(state.focus, FocusId::DialogCancel);

        assert_eq!(state.handle_key(Key::Enter), Effect::CloseOverlay);
        assert!(state.overlay.is_none());
        assert_eq!(state.screen, super::Screen::Onboarding);
    }

    #[test]
    fn enregistrer_et_quitter_demande_la_sauvegarde() {
        let mut state = AppState::default();
        state.open_reconfigure(SetupStep::Schedule);
        state.focus = FocusId::Day(0);
        state.handle_key(Key::Enter);
        state.handle_key(Key::Escape);
        state.focus = FocusId::DialogAccept;

        assert_eq!(state.handle_key(Key::Enter), Effect::SaveAndExit);
        assert!(state.overlay.is_none());
    }

    #[test]
    fn quitter_sans_enregistrer_abandonne_la_reconfiguration() {
        let mut state = AppState::default();
        state.open_reconfigure(SetupStep::Schedule);
        state.focus = FocusId::Day(0);
        state.handle_key(Key::Enter);
        state.handle_key(Key::Escape);
        state.focus = FocusId::DialogDiscard;

        assert_eq!(state.handle_key(Key::Enter), Effect::ExitOnboarding);
        assert!(state.overlay.is_none());
    }

    #[test]
    fn une_sauvegarde_efface_les_modifications() {
        let mut state = AppState::default();
        state.open_reconfigure(SetupStep::Credentials);
        state.focus = FocusId::Field(Field::Username);
        state.handle_key(Key::Char("x".to_owned()));
        state.mark_credentials_saved();

        assert!(!state.has_unsaved_changes());
        assert_eq!(state.handle_key(Key::Escape), Effect::ExitOnboarding);
    }

    #[test]
    fn le_bouton_quitter_n_apparait_qu_en_reconfiguration() {
        let mut reconfiguration = AppState::default();
        reconfiguration.open_reconfigure(SetupStep::Schedule);
        assert!(
            reconfiguration
                .focus_order()
                .contains(&FocusId::ExitReconfigure)
        );

        let mut initiale = AppState::default();
        initiale.open_onboarding();
        assert!(!initiale.focus_order().contains(&FocusId::ExitReconfigure));
    }

    #[test]
    fn le_retour_au_premier_ecran_quitte_la_reconfiguration() {
        let mut state = AppState::default();
        state.open_reconfigure(SetupStep::Credentials);
        state.step = SetupStep::Signature;

        assert_eq!(state.go_back(), Effect::None);
        assert_eq!(state.step, SetupStep::Credentials);
        assert_eq!(state.go_back(), Effect::ExitOnboarding);
    }

    #[test]
    fn le_resultat_se_ferme_et_l_attente_ignore_echap() {
        let mut state = AppState::default();
        state.overlay = Some(Overlay::Progress("Création".to_owned()));
        assert_eq!(state.handle_key(Key::Escape), Effect::None);
        assert!(state.overlay.is_some());

        state.overlay = Some(Overlay::Notice {
            title: "Fini".to_owned(),
            body: "chemin".to_owned(),
            failed: false,
        });
        state.focus = FocusId::DialogCancel;
        assert_eq!(state.handle_key(Key::Enter), Effect::CloseOverlay);
        assert!(state.overlay.is_none());
    }

    #[test]
    fn escape_ferme_la_modale_sans_agir() {
        let mut state = AppState::default();
        state.overlay = Some(Overlay::SignatureConfirmation);
        state.focus = FocusId::DialogAccept;
        assert_eq!(state.handle_key(Key::Escape), Effect::CloseOverlay);
        assert!(state.overlay.is_none());
    }

    #[test]
    fn l_acceptation_de_la_signature_avance() {
        let mut state = AppState::default();
        state.screen = super::Screen::Onboarding;
        state.step = SetupStep::Signature;
        state.form.signature = vec![
            checkmate_core::setup::SignaturePoint {
                x: 0.0,
                y: 0.0,
                kind: checkmate_core::setup::PointKind::Start,
            },
            checkmate_core::setup::SignaturePoint {
                x: 10.0,
                y: 10.0,
                kind: checkmate_core::setup::PointKind::End,
            },
        ];
        state.overlay = Some(Overlay::SignatureConfirmation);
        state.focus = FocusId::DialogAccept;
        assert_eq!(state.handle_key(Key::Enter), Effect::SaveSignature);
        assert_eq!(state.step, SetupStep::Schedule);
    }

    #[test]
    fn le_refus_de_la_signature_efface_le_trace() {
        let mut state = AppState::default();
        state.form.signature = vec![checkmate_core::setup::SignaturePoint {
            x: 1.0,
            y: 2.0,
            kind: checkmate_core::setup::PointKind::Move,
        }];
        state.overlay = Some(Overlay::SignatureConfirmation);
        state.focus = FocusId::DialogCancel;
        assert_eq!(state.handle_key(Key::Enter), Effect::CloseOverlay);
        assert_eq!(state.form.signature.len(), 0);
        assert_eq!(state.step, SetupStep::Presentation);
    }

    #[test]
    fn la_saisie_alimente_le_champ_focus() {
        let mut state = AppState::default();
        state.screen = super::Screen::Onboarding;
        state.step = SetupStep::Credentials;
        state.focus = FocusId::Field(Field::Username);
        for character in "etudiant".chars() {
            state.handle_key(Key::Char(character.to_string()));
        }
        state.handle_key(Key::Backspace);
        assert_eq!(state.form.username, "etudian");
    }

    #[test]
    fn une_action_risquee_ouvre_une_confirmation() {
        let mut state = AppState::default();
        state.focus = FocusId::DashboardAction(ActionKind::Quit);
        assert_eq!(state.handle_key(Key::Enter), Effect::None);
        assert!(matches!(state.overlay, Some(Overlay::ConfirmAction { .. })));
        assert_eq!(state.focus, FocusId::DialogCancel);
    }

    #[test]
    fn la_confirmation_renvoie_la_bonne_action() {
        let mut state = AppState::default();
        state.overlay = Some(Overlay::ConfirmAction {
            action: ActionKind::InstallUpdate,
            title: String::new(),
            body: String::new(),
        });
        state.focus = FocusId::DialogAccept;
        assert_eq!(
            state.handle_key(Key::Enter),
            Effect::Run(ActionKind::InstallUpdate)
        );
        assert!(state.overlay.is_none());
    }

    #[test]
    fn les_jours_se_basculent_au_clavier() {
        let mut state = AppState::default();
        state.screen = super::Screen::Onboarding;
        state.step = SetupStep::Schedule;
        state.focus = FocusId::Day(5);
        state.handle_key(Key::Enter);
        assert!(state.form.days.contains(&"sat".to_owned()));
        state.handle_key(Key::Enter);
        assert!(!state.form.days.contains(&"sat".to_owned()));
    }

    #[test]
    fn l_espace_s_ecrit_dans_un_champ() {
        let mut state = AppState::default();
        state.screen = super::Screen::Onboarding;
        state.step = SetupStep::Credentials;
        state.focus = FocusId::Field(Field::Username);
        state.handle_key(Key::Char("a".to_owned()));
        state.handle_key(Key::Space);
        assert_eq!(state.form.username, "a ");
    }

    #[test]
    fn un_creneau_se_modifie_au_clavier() {
        let mut state = AppState::default();
        state.screen = super::Screen::Onboarding;
        state.step = SetupStep::Schedule;
        state.focus = FocusId::Window(0);
        state.form.windows[0].clear();
        for character in "09:00-10:00".chars() {
            state.handle_key(Key::Char(character.to_string()));
        }
        assert_eq!(state.form.windows[0], "09:00-10:00");
    }

    #[test]
    fn une_signature_vide_n_ouvre_pas_la_confirmation() {
        let mut state = AppState::default();
        state.screen = super::Screen::Onboarding;
        state.step = SetupStep::Signature;
        state.focus = FocusId::SignatureConfirm;
        assert_eq!(state.handle_key(Key::Enter), Effect::None);
        assert!(state.overlay.is_none());
        assert!(state.error.is_some());
    }

    #[test]
    fn un_ecran_vide_ne_perd_pas_le_focus() {
        let mut state = AppState::default();
        state.focus = FocusId::DialogAccept;
        state.ensure_focus();
        assert_eq!(state.focus, FocusId::OpenVeille);
    }

    #[test]
    fn l_etat_initial_reprend_les_valeurs_de_python() {
        let raw = include_str!("../../../fixtures/api/setup-state.json");
        let setup: checkmate_core::setup::SetupState = serde_json::from_str(raw).unwrap();
        let form = super::FormState::from_setup(&setup);
        assert_eq!(form.username, "etudiant.exemple");
        assert_eq!(form.days, ["mon", "tue", "wed", "thu", "fri"]);
        assert_eq!(form.windows.len(), 2);
    }

    #[test]
    fn les_reglages_de_la_veille_sont_valides() {
        let form = super::VeilleForm {
            time: "19:30".to_owned(),
            reference_weeks: "8".to_owned(),
            volume_threshold: "1".to_owned(),
            enabled: true,
            per_course: true,
            daily_volume: true,
            notify: true,
        };
        let payload = form.payload().expect("payload");
        assert_eq!(payload["veille"]["time"], "19:30");
        assert_eq!(payload["veille"]["reference_weeks"], 8);
        assert_eq!(payload["veille"]["volume_threshold"], 1);
    }

    #[test]
    fn refuse_une_heure_de_veille_invalide() {
        let form = super::VeilleForm {
            time: "25:00".to_owned(),
            ..super::VeilleForm::default()
        };
        assert!(form.payload().is_err());
    }

    #[test]
    fn refuse_un_seuil_de_veille_hors_bornes() {
        let form = super::VeilleForm {
            volume_threshold: "9".to_owned(),
            ..super::VeilleForm::default()
        };
        assert!(form.payload().is_err());
    }

    #[test]
    fn une_mise_a_jour_disponible_ajoute_le_bouton_installer() {
        let mut state = AppState::default();
        assert!(
            !state
                .dashboard_actions()
                .contains(&ActionKind::InstallUpdate)
        );

        state.apply_action_result(
            ActionKind::CheckUpdate,
            &checkmate_core::status::ActionResult {
                available: Some(true),
                version: Some("1.0.0-beta.14".to_owned()),
                ..checkmate_core::status::ActionResult::default()
            },
        );
        let actions = state.dashboard_actions();
        assert!(actions.contains(&ActionKind::InstallUpdate));
        assert_eq!(
            state.action_label(ActionKind::InstallUpdate),
            "Installer 1.0.0-beta.14"
        );
        assert!(
            state
                .focus_order()
                .contains(&FocusId::DashboardAction(ActionKind::InstallUpdate))
        );

        state.apply_action_result(
            ActionKind::CheckUpdate,
            &checkmate_core::status::ActionResult {
                available: Some(false),
                ..checkmate_core::status::ActionResult::default()
            },
        );
        assert!(
            !state
                .dashboard_actions()
                .contains(&ActionKind::InstallUpdate)
        );
    }

    #[test]
    fn une_mise_a_jour_trouvee_ouvre_la_confirmation_d_installation() {
        let mut state = AppState::default();
        state.apply_action_result(
            ActionKind::CheckUpdate,
            &checkmate_core::status::ActionResult {
                available: Some(true),
                version: Some("1.0.0-rc.2".to_owned()),
                ..checkmate_core::status::ActionResult::default()
            },
        );

        state.propose_pending_update();

        assert_eq!(
            state.overlay,
            Some(Overlay::ConfirmAction {
                action: ActionKind::InstallUpdate,
                title: "Installer la mise à jour ?".to_owned(),
                body: "CheckMate redémarre après l'installation.".to_owned(),
            })
        );
        assert_eq!(state.focus, FocusId::DialogCancel);
    }

    #[test]
    fn aucune_mise_a_jour_ne_ferme_pas_la_confirmation() {
        let mut state = AppState::default();

        state.propose_pending_update();

        assert_eq!(state.overlay, None);
    }

    #[test]
    fn colle_le_presse_papiers_dans_le_champ_actif() {
        let mut state = AppState::default();
        state.focus = FocusId::Field(Field::Username);
        state.form.username.push_str("eleve");

        state.handle_key(Key::Paste("123".to_owned()));

        assert_eq!(state.form.username, "eleve123");
        assert_eq!(state.focused_text(), Some("eleve123"));
    }

    #[test]
    fn la_copie_lit_le_champ_actif() {
        let mut state = AppState::default();
        state.focus = FocusId::Field(Field::Username);
        state.form.username = "eleve".to_owned();

        assert_eq!(state.focused_text(), Some("eleve"));

        state.focus = FocusId::OpenSettings;
        assert_eq!(state.focused_text(), None);
    }

    fn status_with_mode(mode: &str) -> Loadable<checkmate_core::status::StatusSnapshot> {
        Loadable::Ready(checkmate_core::status::StatusSnapshot {
            mode: mode.to_owned(),
            ..checkmate_core::status::StatusSnapshot::default()
        })
    }

    #[test]
    fn le_marquage_manuel_disparait_quand_le_creneau_est_fini() {
        let mut state = AppState::default();
        state.status = status_with_mode("active");
        assert!(state.dashboard_actions().contains(&ActionKind::MarkSigned));

        for mode in ["signed", "absent", "outside"] {
            state.status = status_with_mode(mode);
            assert!(
                !state.dashboard_actions().contains(&ActionKind::MarkSigned),
                "bouton encore visible en mode {mode}"
            );
        }
    }
}
