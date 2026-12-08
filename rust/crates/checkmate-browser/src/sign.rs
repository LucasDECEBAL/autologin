//! Orchestration de la signature CESAR, sans Python.
//!
//! Port de `CesarSession.open`, `login`, `check`/`_sign` et des garde-fous de
//! `sign`: connexion si necessaire, bouton, canvas, overlay, trace, mesure
//! d'encre, confirmation et verification par rafraichissement. Le navigateur
//! est toujours ferme, y compris sur erreur.

use std::path::PathBuf;
use std::time::Duration;

use checkmate_core::config::Config;
use checkmate_core::setup::SignaturePoint;
use checkmate_core::signature;
use chromiumoxide::element::Element;
use chromiumoxide::page::Page;

use crate::confirm;
use crate::diagnostics::Diagnostics;
use crate::download;
use crate::error::{BrowserError, SignError, is_closed};
use crate::launch::{BrowserSession, LaunchOptions};
use crate::overlay;
use crate::session;
use crate::trace;

/// Delai d'apparition du canvas apres le clic.
pub const CANVAS_TIMEOUT: Duration = Duration::from_secs(20);
/// Delai d'apparition du bouton de confirmation.
pub const SAVE_TIMEOUT: Duration = Duration::from_secs(15);
/// Delai de confirmation apres le clic.
pub const CONFIRM_TIMEOUT: Duration = Duration::from_secs(15);
/// Delai accorde au premier clic avant de le rejouer une fois.
pub const CONFIRM_RETRY_DELAY: Duration = Duration::from_secs(3);
/// Delai avant de rafraichir pour verifier la signature.
pub const RELOAD_VERIFY_DELAY: Duration = Duration::from_secs(1);
/// Delai de connexion après navigation.
pub const LOGIN_TIMEOUT: Duration = Duration::from_secs(20);

/// Selecteurs qui prouvent que la page CESAR est utilisable.
const READY_SELECTORS: [&str; 2] = [".toastui-calendar-day-view", "div.toastui-calendar-layout"];

/// Reglages fournis par le moteur.
#[derive(Debug, Clone)]
pub struct SignOptions {
    /// Configuration complete, selecteurs distants deja fusionnes.
    pub config: Config,
    /// Dossier racine des telechargements Chromium.
    pub chromium_root: PathBuf,
    /// Dossier des diagnostics de signature.
    pub diagnostics_dir: PathBuf,
    /// Valeur de `PHPSESSID` issue de la detection HTTP, jamais journalisee.
    pub session_cookie: Option<String>,
}

/// Resultat rendu au moteur.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub status: String,
    pub confirmation: Option<String>,
    pub message: Option<String>,
    pub label: Option<String>,
}

impl Outcome {
    /// La presence a ete enregistree.
    #[must_use]
    pub fn signed(&self) -> bool {
        self.status == "signed"
    }

    /// Aucun emargement n'etait visible.
    #[must_use]
    pub fn no_signal(&self) -> bool {
        self.status == "no_signal"
    }

    fn signed_with(confirmation: String) -> Self {
        Self {
            status: "signed".to_owned(),
            confirmation: Some(confirmation),
            message: None,
            label: None,
        }
    }

    fn absent() -> Self {
        Self {
            status: "no_signal".to_owned(),
            confirmation: None,
            message: None,
            label: None,
        }
    }
}

/// Echec interne avec l'information « clic de confirmation deja envoye ».
struct Failure {
    error: SignError,
    after_confirmation: bool,
}

/// Signature complete, avec une seule nouvelle tentative si le navigateur est
/// ferme avant le clic de confirmation.
pub async fn sign(options: &SignOptions) -> Result<Outcome, SignError> {
    let points =
        signature::load(&options.config.signature.file).map_err(|error| SignError::new(error.0))?;
    let executable = executable(options)?;
    let mut retried = false;
    loop {
        match attempt(options, &executable, &points).await {
            Ok(outcome) => return Ok(outcome),
            Err(failure) if !failure.after_confirmation && !retried => {
                retried = true;
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
            Err(failure) => return Err(failure.error),
        }
    }
}

fn executable(options: &SignOptions) -> Result<PathBuf, SignError> {
    if let Some(configured) = &options.config.watcher.executable_path {
        let path = PathBuf::from(configured);
        if path.is_file() {
            return Ok(path);
        }
        return Err(SignError::new(format!(
            "executable_path introuvable : {}",
            path.display()
        )));
    }
    download::ensure(&options.chromium_root).map_err(|error| SignError::new(error.0))
}

async fn attempt(
    options: &SignOptions,
    executable: &std::path::Path,
    points: &[SignaturePoint],
) -> Result<Outcome, Failure> {
    let mut after_confirmation = false;
    let result = attempt_inner(options, executable, points, &mut after_confirmation).await;
    result.map_err(|error| Failure {
        error: SignError::from_browser(&error),
        after_confirmation,
    })
}

async fn attempt_inner(
    options: &SignOptions,
    executable: &std::path::Path,
    points: &[SignaturePoint],
    after_confirmation: &mut bool,
) -> Result<Outcome, BrowserError> {
    let session = BrowserSession::open(&LaunchOptions {
        executable: executable.to_path_buf(),
        profile_dir: options.config.watcher.profile_dir.clone(),
        headless: options.config.watcher.headless,
    })
    .await?;
    let result = run_session(&session, options, points, after_confirmation).await;
    session.close().await;
    result
}

async fn run_session(
    session: &BrowserSession,
    options: &SignOptions,
    points: &[SignaturePoint],
    after_confirmation: &mut bool,
) -> Result<Outcome, BrowserError> {
    let page = &session.page;
    if let Some(cookie) = &options.session_cookie {
        session::set_session_cookie(page, &options.config.cesar.base_url, cookie).await?;
    }
    open_dashboard(session, options).await?;
    if login_required(page, options).await? {
        login(session, options).await?;
        open_dashboard(session, options).await?;
    }
    let buttons = &options.config.selectors.attendance_button;
    let Ok(selector) = session::wait_visible(page, buttons, session::FIND_TIMEOUT).await else {
        return Ok(Outcome::absent());
    };
    let button = page
        .find_element(selector)
        .await
        .map_err(|error| BrowserError::new(error.to_string()))?;
    button
        .click()
        .await
        .map_err(|error| BrowserError::new(format!("clic d'emargement refuse : {error}")))?;
    sign_canvas(session, options, points, after_confirmation).await
}

async fn open_dashboard(
    session: &BrowserSession,
    options: &SignOptions,
) -> Result<(), BrowserError> {
    let page = &session.page;
    session::navigate(page, &options.config.cesar.dashboard_url()).await?;
    let mut ready: Vec<String> = READY_SELECTORS
        .iter()
        .map(|selector| (*selector).to_owned())
        .collect();
    ready.extend(options.config.selectors.attendance_button.iter().cloned());
    ready.extend(options.config.selectors.login_username.iter().cloned());
    let _ = session::wait_visible(page, &ready, Duration::from_secs(6)).await;
    Ok(())
}

async fn login_required(page: &Page, options: &SignOptions) -> Result<bool, BrowserError> {
    if session::current_url(page)
        .await
        .contains(&options.config.cesar.login_path)
    {
        return Ok(true);
    }
    let user = session::first_visible(page, &options.config.selectors.login_username).await?;
    let password = session::first_visible(page, &options.config.selectors.login_password).await?;
    Ok(user.is_some() && password.is_some())
}

async fn login(session: &BrowserSession, options: &SignOptions) -> Result<(), BrowserError> {
    let page = &session.page;
    session::navigate(page, &options.config.cesar.login_url()).await?;
    let user = session::wait_visible(
        page,
        &options.config.selectors.login_username,
        LOGIN_TIMEOUT,
    )
    .await?;
    let password = session::wait_visible(
        page,
        &options.config.selectors.login_password,
        LOGIN_TIMEOUT,
    )
    .await?;
    fill(page, &user, &options.config.cesar.username).await?;
    fill(page, &password, &options.config.cesar.password).await?;
    let submit =
        session::wait_visible(page, &options.config.selectors.login_submit, LOGIN_TIMEOUT).await?;
    page.find_element(submit)
        .await
        .map_err(|error| BrowserError::new(error.to_string()))?
        .click()
        .await
        .map_err(|error| BrowserError::new(format!("bouton de connexion refusé : {error}")))?;
    session::wait_url_not(
        page,
        &options.config.cesar.login_path,
        session::NAVIGATION_TIMEOUT,
    )
    .await
}

async fn fill(page: &Page, selector: &str, value: &str) -> Result<(), BrowserError> {
    let element = page
        .find_element(selector)
        .await
        .map_err(|error| BrowserError::new(error.to_string()))?;
    element
        .click()
        .await
        .map_err(|error| BrowserError::new(format!("champ de connexion refusé : {error}")))?;
    element
        .type_str(value)
        .await
        .map_err(|error| BrowserError::new(format!("saisie du champ impossible : {error}")))?;
    Ok(())
}

async fn sign_canvas(
    session: &BrowserSession,
    options: &SignOptions,
    points: &[SignaturePoint],
    after_confirmation: &mut bool,
) -> Result<Outcome, BrowserError> {
    let page = &session.page;
    let selector = session::wait_visible(
        page,
        &options.config.selectors.signature_canvas,
        CANVAS_TIMEOUT,
    )
    .await?;
    let canvas = page
        .find_element(selector)
        .await
        .map_err(|error| BrowserError::new(error.to_string()))?;
    let _ = canvas.scroll_into_view().await;
    let frame = trace::stable_box(&canvas, Duration::from_secs(2))
        .await?
        .ok_or_else(|| BrowserError::new("canvas de signature sans dimensions"))?;
    if frame.width <= 0.0 || frame.height <= 0.0 {
        return Err(BrowserError::new("canvas de signature sans dimensions"));
    }
    let mut diagnostics = Diagnostics::new(&options.diagnostics_dir);
    diagnostics.begin(&canvas).await;
    draw_signature(session, &canvas, &frame, options, points, &mut diagnostics).await?;
    diagnostics.save(&canvas, page).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let previous = confirm::confirmation_text(page, &options.config.selectors.confirmation).await?;
    let save =
        session::wait_visible(page, &options.config.selectors.signature_save, SAVE_TIMEOUT).await?;
    overlay::remove(page).await?;
    click_save(page, &save).await?;
    *after_confirmation = true;
    let confirmation = confirm_after_click(page, options, &previous).await?;
    if !confirm::is_success(&confirmation) {
        return Err(BrowserError::new(format!(
            "confirmation inattendue du site : {confirmation}"
        )));
    }
    tokio::time::sleep(RELOAD_VERIFY_DELAY).await;
    verify_after_reload(page, options).await?;
    Ok(Outcome::signed_with(confirmation))
}

async fn click_save(page: &Page, selector: &str) -> Result<(), BrowserError> {
    page.find_element(selector)
        .await
        .map_err(|error| BrowserError::new(error.to_string()))?
        .click()
        .await
        .map_err(|error| BrowserError::new(format!("clic de confirmation refusé : {error}")))?;
    Ok(())
}

/// Attend la confirmation puis rejoue le clic une fois s'il a ete perdu.
///
/// Une modale animee peut deplacer le bouton entre sa mesure et le clic : le
/// site accuse alors la presence sans que le navigateur ne lise le message.
async fn confirm_after_click(
    page: &Page,
    options: &SignOptions,
    previous: &str,
) -> Result<String, BrowserError> {
    let selectors = &options.config.selectors.confirmation;
    let first = confirm::wait_confirmation(page, selectors, previous, CONFIRM_RETRY_DELAY).await;
    if let Ok(text) = first {
        return Ok(text);
    }
    if click_save_again(page, options).await {
        let again =
            confirm::wait_confirmation(page, selectors, previous, CONFIRM_RETRY_DELAY).await;
        if let Ok(text) = again {
            return Ok(text);
        }
    }
    confirm::wait_confirmation(page, selectors, previous, CONFIRM_TIMEOUT).await
}

/// Reclique le bouton s'il est encore affiche, sinon la modale est deja fermee.
async fn click_save_again(page: &Page, options: &SignOptions) -> bool {
    let save = &options.config.selectors.signature_save;
    let Ok(selector) = session::wait_visible(page, save, CONFIRM_RETRY_DELAY).await else {
        return false;
    };
    click_save(page, &selector).await.is_ok()
}

async fn draw_signature(
    session: &BrowserSession,
    canvas: &Element,
    frame: &chromiumoxide::layout::BoundingBox,
    options: &SignOptions,
    points: &[SignaturePoint],
    diagnostics: &mut Diagnostics,
) -> Result<(), BrowserError> {
    overlay::show(canvas).await?;
    let result = draw_checked(session, canvas, frame, options, points, diagnostics).await;
    let _ = overlay::remove(&session.page).await;
    result
}

async fn draw_checked(
    session: &BrowserSession,
    canvas: &Element,
    frame: &chromiumoxide::layout::BoundingBox,
    options: &SignOptions,
    points: &[SignaturePoint],
    diagnostics: &mut Diagnostics,
) -> Result<(), BrowserError> {
    let page = &session.page;
    let coordinates = signature::fit(
        points,
        frame.width,
        frame.height,
        options.config.signature.padding_ratio,
    );
    trace::snapshot(canvas).await?;
    trace::draw_dom(canvas, &coordinates).await?;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let ink = trace::diff(canvas).await?;
    diagnostics.add_step("trace direct", canvas, ink).await;
    if ink.is_some_and(|ink| !ink.incomplete()) {
        overlay::progress(page, 1.0).await?;
        return Ok(());
    }
    if trace::wait_hittable(canvas, Duration::from_secs(3)).await {
        let frame = trace::stable_box(canvas, Duration::from_secs(2))
            .await?
            .unwrap_or_else(|| frame.clone());
        let coordinates = signature::fit(
            points,
            frame.width,
            frame.height,
            options.config.signature.padding_ratio,
        );
        trace::draw_mouse(page, &frame, &coordinates).await?;
    } else {
        trace::draw_dom(canvas, &coordinates).await?;
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    let ink = trace::diff(canvas).await?;
    diagnostics.add_step("rejeu souris", canvas, ink).await;
    overlay::progress(page, 1.0).await?;
    if ink.is_none_or(|ink| ink.incomplete()) {
        return Err(BrowserError::new(
            "la signature n'a pas été prise par le canvas CESAR (trace réduit à un point ou à une ligne)",
        ));
    }
    Ok(())
}

async fn verify_after_reload(page: &Page, options: &SignOptions) -> Result<(), BrowserError> {
    page.reload()
        .await
        .map_err(|error| BrowserError::new(format!("rafraichissement impossible : {error}")))?;
    session::wait_interactive(page, session::NAVIGATION_TIMEOUT).await?;
    let still = session::first_visible(page, &options.config.selectors.attendance_button).await?;
    if still.is_some() {
        return Err(BrowserError::new(
            "bouton d'emargement toujours visible apres rafraichissement",
        ));
    }
    Ok(())
}

/// Vrai si l'erreur remontee par un echec est une fermeture du navigateur.
#[must_use]
pub fn closed(error: &BrowserError) -> bool {
    is_closed(&error.0)
}
