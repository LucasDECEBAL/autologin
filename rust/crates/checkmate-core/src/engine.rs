//! Decisions pures de la boucle de surveillance.
//!
//! Port des regles de `watcher.py` qui ne dependent ni du reseau ni de
//! l'horloge : raison de pause, plan de traitement d'un signal, seuil de
//! redemarrage et decoupage des attentes. La boucle qui dort et appelle CESAR
//! reste dans `checkmate-platform`.

use time::{Duration, PrimitiveDateTime};

use crate::schedule::{Schedule, SituationReason};

/// Nombre d'erreurs consecutives avant de redemarrer la session.
pub const MAX_CONSECUTIVE_ERRORS: u32 = 3;
/// Attente maximale entre deux verifications du planning, en secondes.
pub const MAX_WAIT_CHUNK_SECONDS: f64 = 5.0;
/// Attente minimale, pour ne pas boucler a vide.
pub const MIN_WAIT_CHUNK_SECONDS: f64 = 0.5;
/// Intervalle entre deux annonces de surveillance active.
pub const HEARTBEAT_SECONDS: f64 = 300.0;
/// Intervalle de verification quand une version minimale bloque.
pub const BLOCKED_POLL_SECONDS: f64 = 2.0;
/// Attente par defaut quand le planning n'a plus d'ouverture.
pub const FALLBACK_WAIT_SECONDS: f64 = 3600.0;

/// Attente apres un refus des identifiants CESAR.
///
/// Inutile de retenter toutes les 10 s : le mot de passe ne change qu'apres
/// une intervention de l'utilisateur, qui redemarrera le moteur.
pub const CREDENTIALS_BACKOFF_SECONDS: f64 = 600.0;

/// Raison de suspendre la surveillance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PauseReason {
    Outside,
    Signed,
    Absent,
}

impl PauseReason {
    /// Libelle francais affiche dans le journal.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Outside => "hors plage",
            Self::Signed => "creneau deja signe",
            Self::Absent => "absence declaree",
        }
    }

    /// Motif textuel de la situation.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Outside => "outside",
            Self::Signed => "signed",
            Self::Absent => "absent",
        }
    }
}

/// Pause jusqu'a la prochaine ouverture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pause {
    pub reason: PauseReason,
    pub resume: PrimitiveDateTime,
    pub window_key: Option<String>,
}

/// Plan de traitement d'un signal detecte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignalPlan {
    /// Deja traite dans la fenetre de deduplication.
    AlreadySeen,
    /// Une demande est deja en attente pour ce signal.
    Cooldown,
    /// Mode detection seule.
    DryRun,
    /// Signature automatique.
    AutoSign,
    /// Confirmation a demander a l'utilisateur.
    Prompt,
    /// Aucune confirmation possible, nouvelle tentative plus tard.
    NoAnswer,
}

/// Reponse de l'utilisateur a la confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
    ManualSigned,
    None,
}

/// Decision tiree de la reponse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnswerDecision {
    Sign,
    Absent,
    ManualSigned,
    NoAnswer,
}

impl AnswerDecision {
    /// Traduit une reponse, `None` couvrant le delai depasse.
    #[must_use]
    pub fn from_answer(answer: Answer) -> Self {
        match answer {
            Answer::Yes => Self::Sign,
            Answer::No => Self::Absent,
            Answer::ManualSigned => Self::ManualSigned,
            Answer::None => Self::NoAnswer,
        }
    }
}

/// Pause eventuelle a cet instant.
///
/// `None` signifie que la surveillance continue : planning desactive ou plage
/// active. Une plage deja signee ou declaree absente suspend jusqu'a la
/// prochaine ouverture, comme `_pause_reason`.
#[allow(clippy::cast_possible_truncation)]
pub fn pause_reason<F, R>(
    schedule: &Schedule,
    now: PrimitiveDateTime,
    is_done: F,
    reason_for: R,
) -> Option<Pause>
where
    F: Fn(&str) -> bool,
    R: Fn(&str) -> Option<String>,
{
    let situation = schedule.situation(now, is_done, reason_for);
    let reason = match situation.reason {
        SituationReason::Outside => PauseReason::Outside,
        SituationReason::Signed => PauseReason::Signed,
        SituationReason::Absent => PauseReason::Absent,
        SituationReason::Disabled | SituationReason::Active => return None,
    };
    let seconds = schedule.seconds_until_next(now);
    // La reprise est l'ouverture exacte, pas `now` plus un delai arrondi : sans
    // cela, les fractions de seconde perdues affichent une minute de moins.
    let resume = schedule
        .next_start(now)
        .unwrap_or_else(|| now + Duration::milliseconds((seconds * 1000.0).ceil() as i64));
    Some(Pause {
        reason,
        resume,
        window_key: situation.key,
    })
}

/// Reglages qui orientent le traitement d'un signal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignalOptions {
    pub dry_run: bool,
    pub auto: bool,
    pub notifications_enabled: bool,
}

/// Plan de traitement d'un signal.
///
/// L'ordre reprend `run_loop` : deduplication, cooldown, detection seule,
/// signature automatique, confirmation, puis absence de confirmation.
#[must_use]
pub fn plan_signal(
    seen: bool,
    cooldown_until: Option<f64>,
    now: f64,
    options: SignalOptions,
) -> SignalPlan {
    if seen {
        return SignalPlan::AlreadySeen;
    }
    if cooldown_until.is_some_and(|until| until > now) {
        return SignalPlan::Cooldown;
    }
    if options.dry_run {
        return SignalPlan::DryRun;
    }
    if options.auto {
        return SignalPlan::AutoSign;
    }
    if options.notifications_enabled {
        SignalPlan::Prompt
    } else {
        SignalPlan::NoAnswer
    }
}

/// Date d'expiration d'un cooldown de demande.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn cooldown_until(now: f64, prompt_retry: i64) -> f64 {
    now + prompt_retry.max(0) as f64
}

/// Trois erreurs consecutives demandent un redemarrage.
#[must_use]
pub fn should_restart(consecutive_errors: u32) -> bool {
    consecutive_errors >= MAX_CONSECUTIVE_ERRORS
}

/// Tranche d'attente avant de reverifier le planning.
#[must_use]
pub fn wait_chunk(remaining_seconds: f64) -> f64 {
    remaining_seconds.clamp(MIN_WAIT_CHUNK_SECONDS, MAX_WAIT_CHUNK_SECONDS)
}

/// Delai avant la prochaine ouverture, au moins une seconde.
#[must_use]
pub fn seconds_until_next(schedule: &Schedule, now: PrimitiveDateTime) -> f64 {
    schedule.seconds_until_next(now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schedule::{parse_days, parse_windows};
    use time::macros::format_description;

    fn moment(text: &str) -> PrimitiveDateTime {
        let pattern = format_description!("[year]-[month]-[day]T[hour]:[minute]:[second]");
        PrimitiveDateTime::parse(text, &pattern).expect("instant")
    }

    fn plan() -> Schedule {
        Schedule {
            enabled: true,
            days: parse_days(&["mon".to_owned(), "tue".to_owned()]).expect("jours"),
            windows: parse_windows(&["09:00-12:00".to_owned()]).expect("plages"),
        }
    }

    #[test]
    fn suspend_hors_plage() {
        let pause = pause_reason(&plan(), moment("2026-11-16T12:30:00"), |_| false, |_| None)
            .expect("pause");
        assert_eq!(pause.reason, PauseReason::Outside);
        assert_eq!(pause.resume, moment("2026-11-17T09:00:00"));
        assert_eq!(pause.window_key, None);
    }

    #[test]
    fn annonce_l_ouverture_exacte_sans_fraction() {
        let now = moment("2026-11-16T08:59:58") + Duration::nanoseconds(123_456_789);
        let pause = pause_reason(&plan(), now, |_| false, |_| None).expect("pause");
        assert_eq!(pause.resume, moment("2026-11-16T09:00:00"));
    }

    #[test]
    fn suspend_un_creneau_deja_traite() {
        let done = |key: &str| key == "2026-11-16#0";
        let signed =
            pause_reason(&plan(), moment("2026-11-16T10:00:00"), done, |_| None).expect("pause");
        assert_eq!(signed.reason, PauseReason::Signed);
        assert_eq!(signed.window_key.as_deref(), Some("2026-11-16#0"));
        let absent = pause_reason(&plan(), moment("2026-11-16T10:00:00"), done, |_| {
            Some("absent".to_owned())
        })
        .expect("pause");
        assert_eq!(absent.reason, PauseReason::Absent);
    }

    #[test]
    fn continue_pendant_la_plage() {
        assert_eq!(
            pause_reason(&plan(), moment("2026-11-16T10:00:00"), |_| false, |_| None),
            None
        );
        let disabled = Schedule {
            enabled: false,
            ..plan()
        };
        assert_eq!(
            pause_reason(
                &disabled,
                moment("2026-11-16T23:00:00"),
                |_| false,
                |_| None
            ),
            None
        );
    }

    #[test]
    fn ordonne_les_plans_de_signal() {
        let auto = SignalOptions {
            dry_run: false,
            auto: true,
            notifications_enabled: true,
        };
        assert_eq!(
            plan_signal(true, Some(100.0), 50.0, auto),
            SignalPlan::AlreadySeen
        );
        assert_eq!(
            plan_signal(false, Some(100.0), 50.0, auto),
            SignalPlan::Cooldown
        );
        assert_eq!(
            plan_signal(
                false,
                Some(10.0),
                50.0,
                SignalOptions {
                    dry_run: true,
                    ..auto
                }
            ),
            SignalPlan::DryRun
        );
        assert_eq!(plan_signal(false, None, 50.0, auto), SignalPlan::AutoSign);
        let prompt = SignalOptions {
            dry_run: false,
            auto: false,
            notifications_enabled: true,
        };
        assert_eq!(plan_signal(false, None, 50.0, prompt), SignalPlan::Prompt);
        let silent = SignalOptions {
            notifications_enabled: false,
            ..prompt
        };
        assert_eq!(plan_signal(false, None, 50.0, silent), SignalPlan::NoAnswer);
    }

    #[test]
    fn decide_sur_la_reponse() {
        assert_eq!(
            AnswerDecision::from_answer(Answer::Yes),
            AnswerDecision::Sign
        );
        assert_eq!(
            AnswerDecision::from_answer(Answer::No),
            AnswerDecision::Absent
        );
        assert_eq!(
            AnswerDecision::from_answer(Answer::ManualSigned),
            AnswerDecision::ManualSigned
        );
        assert_eq!(
            AnswerDecision::from_answer(Answer::None),
            AnswerDecision::NoAnswer
        );
        assert_eq!(cooldown_until(10.0, 30), 40.0);
        assert_eq!(cooldown_until(10.0, -5), 10.0);
    }

    #[test]
    fn redemarre_apres_trois_erreurs() {
        assert!(!should_restart(0));
        assert!(!should_restart(2));
        assert!(should_restart(3));
        assert!(should_restart(4));
    }

    #[test]
    fn borne_les_attentes() {
        assert!((wait_chunk(0.0) - 0.5).abs() < f64::EPSILON);
        assert!((wait_chunk(2.0) - 2.0).abs() < f64::EPSILON);
        assert!((wait_chunk(60.0) - 5.0).abs() < f64::EPSILON);
        assert!(
            (seconds_until_next(&plan(), moment("2026-11-16T08:00:00")) - 3600.0).abs() < 0.001
        );
    }
}
