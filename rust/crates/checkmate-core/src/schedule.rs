//! Planning de surveillance : jours, plages horaires et prochaine ouverture.
//!
//! Port direct de `watcher/src/checkmate_watcher/schedule.py`. Seules les
//! regles pures sont ici, sans horloge systeme : l'instant courant est toujours
//! fourni par l'appelant. La validation sert aussi au chargement de
//! `config.toml` (T3.1).

use std::fmt;

use time::macros::format_description;
use time::{Date, Duration, PrimitiveDateTime, Time, Weekday};

/// Noms de jours acceptes, indexes comme `datetime.weekday()` (lundi = 0).
pub const DAY_NAMES: [(&str, u8); 7] = [
    ("mon", 0),
    ("tue", 1),
    ("wed", 2),
    ("thu", 3),
    ("fri", 4),
    ("sat", 5),
    ("sun", 6),
];

/// Jours proposes par defaut : du lundi au vendredi.
pub const DEFAULT_DAYS: [&str; 5] = ["mon", "tue", "wed", "thu", "fri"];

/// Plages proposees par defaut.
pub const DEFAULT_WINDOWS: [&str; 2] = ["09:00-12:00", "13:30-16:30"];

/// Plage horaire invalide.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduleError(pub String);

impl fmt::Display for ScheduleError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl std::error::Error for ScheduleError {}

/// Une plage `[debut, fin)` dans une journee.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    pub start: Time,
    pub end: Time,
}

impl Window {
    /// L'instant appartient a la plage, fin exclue.
    #[must_use]
    pub fn contains(&self, moment: Time) -> bool {
        self.start <= moment && moment < self.end
    }
}

impl fmt::Display for Window {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let pattern = format_description!("[hour]:[minute]");
        write!(
            formatter,
            "{}-{}",
            self.start.format(&pattern).unwrap_or_default(),
            self.end.format(&pattern).unwrap_or_default()
        )
    }
}

/// Etat du planning a un instant donne.
///
/// Les variantes reprennent les motif de `Situation.reason` cote Python, qui
/// alimente les libelles du tableau de bord.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SituationReason {
    /// Planning desactive.
    Disabled,
    /// Hors d'une plage couverte.
    Outside,
    /// Plage active, rien de termine.
    Active,
    /// Creneau deja termine par une signature.
    Signed,
    /// Creneau deja termine par une absence.
    Absent,
}

impl SituationReason {
    /// Motif textuel, identique a Python.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::Outside => "outside",
            Self::Active => "active",
            Self::Signed => "signed",
            Self::Absent => "absent",
        }
    }

    /// Motif d'un creneau termine, `signed` par defaut comme Python.
    #[must_use]
    pub fn from_reason(value: &str) -> Self {
        if value == "absent" {
            Self::Absent
        } else {
            Self::Signed
        }
    }
}

/// Situation d'un creneau : motif, plage et cle stable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Situation {
    pub reason: SituationReason,
    pub window: Option<Window>,
    pub key: Option<String>,
}

/// Planning de surveillance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schedule {
    pub enabled: bool,
    pub days: Vec<u8>,
    pub windows: Vec<Window>,
}

impl Default for Schedule {
    fn default() -> Self {
        Self {
            enabled: false,
            days: DEFAULT_DAYS.iter().map(|name| day_index(name)).collect(),
            windows: Vec::new(),
        }
    }
}

fn weekday_index(day: Date) -> u8 {
    match day.weekday() {
        Weekday::Monday => 0,
        Weekday::Tuesday => 1,
        Weekday::Wednesday => 2,
        Weekday::Thursday => 3,
        Weekday::Friday => 4,
        Weekday::Saturday => 5,
        Weekday::Sunday => 6,
    }
}

impl Schedule {
    /// Le jour est couvert par le planning.
    #[must_use]
    pub fn covers(&self, moment: PrimitiveDateTime) -> bool {
        self.days.contains(&weekday_index(moment.date()))
    }

    /// Plage active a cet instant, ou `None`.
    #[must_use]
    pub fn active_window(&self, moment: PrimitiveDateTime) -> Option<Window> {
        if !self.enabled || !self.covers(moment) {
            return None;
        }
        let current = moment.time();
        self.windows
            .iter()
            .copied()
            .find(|window| window.contains(current))
    }

    /// Cle stable d'un creneau : date ISO et index de plage.
    #[must_use]
    pub fn window_key(&self, moment: PrimitiveDateTime) -> Option<String> {
        if !self.enabled {
            return None;
        }
        let window = self.active_window(moment)?;
        let index = self.windows.iter().position(|item| *item == window)?;
        let pattern = format_description!("[year]-[month]-[day]");
        Some(format!("{}#{index}", moment.date().format(&pattern).ok()?))
    }

    /// Decrit le creneau courant, en interrogeant l'etat du disque.
    ///
    /// `is_done` indique qu'un creneau a deja ete traite et `reason_for` donne
    /// son motif. Un motif absent ou inconnu retombe sur `signed`, comme
    /// `Situation.reason or "signed"` cote Python.
    pub fn situation<F, R>(&self, moment: PrimitiveDateTime, is_done: F, reason_for: R) -> Situation
    where
        F: Fn(&str) -> bool,
        R: Fn(&str) -> Option<String>,
    {
        if !self.enabled {
            return Situation {
                reason: SituationReason::Disabled,
                window: None,
                key: None,
            };
        }
        let Some(window) = self.active_window(moment) else {
            return Situation {
                reason: SituationReason::Outside,
                window: None,
                key: None,
            };
        };
        let key = self.window_key(moment);
        let reason = match key.as_deref() {
            Some(value) if is_done(value) => reason_for(value)
                .as_deref()
                .map_or(SituationReason::Signed, SituationReason::from_reason),
            _ => SituationReason::Active,
        };
        Situation {
            reason,
            window: Some(window),
            key,
        }
    }

    /// Prochain debut de plage strictement apres cet instant.
    #[must_use]
    pub fn next_start(&self, moment: PrimitiveDateTime) -> Option<PrimitiveDateTime> {
        if !self.enabled {
            return None;
        }
        for offset in 0..8 {
            let day = moment.date().checked_add(Duration::days(offset))?;
            if !self.covers_day(day) {
                continue;
            }
            if let Some(candidate) = self.first_start_after(day, moment) {
                return Some(candidate);
            }
        }
        None
    }

    /// Delai avant la prochaine ouverture, au moins une seconde.
    #[must_use]
    #[allow(clippy::cast_precision_loss)]
    pub fn seconds_until_next(&self, moment: PrimitiveDateTime) -> f64 {
        match self.next_start(moment) {
            None => 3600.0,
            Some(next) => {
                let seconds = (next - moment).whole_milliseconds() as f64 / 1000.0;
                seconds.max(1.0)
            }
        }
    }

    /// Description lisible, identique a `Schedule.describe`.
    #[must_use]
    pub fn describe(&self) -> String {
        if !self.enabled {
            return "desactivee".to_owned();
        }
        let days = DAY_NAMES
            .iter()
            .filter(|(_, index)| self.days.contains(index))
            .map(|(name, _)| *name)
            .collect::<Vec<_>>()
            .join(",");
        let windows = self
            .windows
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        format!("{days} {windows}")
    }

    fn covers_day(&self, day: Date) -> bool {
        self.days.contains(&weekday_index(day))
    }

    fn first_start_after(&self, day: Date, moment: PrimitiveDateTime) -> Option<PrimitiveDateTime> {
        let mut windows = self.windows.clone();
        windows.sort_by_key(|window| window.start);
        for window in windows {
            let candidate = PrimitiveDateTime::new(day, window.start);
            if candidate > moment {
                return Some(candidate);
            }
        }
        None
    }
}

/// Lit `HH:MM`, avec les memes refus que Python.
pub fn parse_time(value: &str) -> Result<Time, ScheduleError> {
    let text = value.trim();
    let Some((hours, minutes)) = text.split_once(':') else {
        return Err(ScheduleError(format!(
            "heure invalide : {value:?} (attendu HH:MM)"
        )));
    };
    let hours = hours.trim().parse::<u8>();
    let minutes = minutes.trim().parse::<u8>();
    let (Ok(hours), Ok(minutes)) = (hours, minutes) else {
        return Err(ScheduleError(format!(
            "heure invalide : {value:?} (attendu HH:MM)"
        )));
    };
    Time::from_hms(hours, minutes, 0)
        .map_err(|_| ScheduleError(format!("heure invalide : {value:?} (attendu HH:MM)")))
}

/// Lit une plage `HH:MM-HH:MM`, fin strictement apres le debut.
pub fn parse_window(value: &str) -> Result<Window, ScheduleError> {
    let text = value.trim();
    let Some((start, end)) = text.split_once('-') else {
        return Err(ScheduleError(format!(
            "plage invalide : {value:?} (attendu HH:MM-HH:MM)"
        )));
    };
    let start = parse_time(start)?;
    let end = parse_time(end)?;
    if end <= start {
        return Err(ScheduleError(format!(
            "plage invalide : {value:?} (fin avant debut)"
        )));
    }
    Ok(Window { start, end })
}

fn sequence(values: &[String], message: &str) -> Result<Vec<String>, ScheduleError> {
    if values.is_empty() {
        return Err(ScheduleError(message.to_owned()));
    }
    Ok(values.to_vec())
}

/// Lit et trie une liste de plages, en refusant les chevauchements.
pub fn parse_windows(values: &[String]) -> Result<Vec<Window>, ScheduleError> {
    let message = "windows doit etre une liste non vide de plages HH:MM-HH:MM";
    let items = sequence(values, message)?;
    let mut windows = items
        .iter()
        .map(|value| parse_window(value))
        .collect::<Result<Vec<_>, _>>()?;
    windows.sort_by_key(|window| window.start);
    for pair in windows.windows(2) {
        if pair[1].start < pair[0].end {
            return Err(ScheduleError(format!(
                "les plages se chevauchent : {} et {}",
                pair[0], pair[1]
            )));
        }
    }
    Ok(windows)
}

/// Index d'un jour a partir de ses trois premieres lettres.
#[must_use]
pub fn day_index(value: &str) -> u8 {
    let key = value.trim().to_lowercase();
    let key: String = key.chars().take(3).collect();
    DAY_NAMES
        .iter()
        .find(|(name, _)| *name == key.as_str())
        .map_or(7, |(_, index)| *index)
}

/// Lit et trie une liste de jours.
pub fn parse_days(values: &[String]) -> Result<Vec<u8>, ScheduleError> {
    let items = sequence(values, "days doit etre une liste non vide de jours")?;
    let mut days = Vec::new();
    for item in items {
        let index = day_index(&item);
        if index > 6 {
            return Err(ScheduleError(format!(
                "jour inconnu : {item:?} (mon, tue, wed, ...)"
            )));
        }
        if !days.contains(&index) {
            days.push(index);
        }
    }
    days.sort_unstable();
    Ok(days)
}

/// Nom court d'un jour a partir de son index, pour l'ecriture TOML.
#[must_use]
pub fn day_name(index: u8) -> Option<&'static str> {
    DAY_NAMES
        .iter()
        .find(|(_, value)| *value == index)
        .map(|(name, _)| *name)
}

/// Arrondit les secondes d'une plage pour l'affichage `HH:MM`.
#[must_use]
pub fn time_text(time: Time) -> String {
    format!("{:02}:{:02}", time.hour(), time.minute())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moment(text: &str) -> PrimitiveDateTime {
        let pattern = format_description!("[year]-[month]-[day]T[hour]:[minute]:[second]");
        PrimitiveDateTime::parse(text, &pattern).expect("instant")
    }

    fn plan() -> Schedule {
        Schedule {
            enabled: true,
            days: parse_days(&DEFAULT_DAYS.map(str::to_owned)).expect("jours"),
            windows: parse_windows(&DEFAULT_WINDOWS.map(str::to_owned)).expect("plages"),
        }
    }

    #[test]
    fn refuse_les_plages_invalides() {
        assert!(parse_window("9h-12h").is_err());
        assert!(parse_window("12:00-09:00").is_err());
        assert!(parse_window("09:00").is_err());
        assert!(parse_window("").is_err());
    }

    #[test]
    fn accepte_les_abreviations_de_jour() {
        let values = ["Mon", "tue", "WED"].map(str::to_owned);
        assert_eq!(parse_days(&values).expect("jours"), vec![0, 1, 2]);
        assert!(parse_days(&["lundi".to_owned()]).is_err());
    }

    #[test]
    fn trouve_la_prochaine_ouverture() {
        let plan = plan();
        assert_eq!(
            plan.next_start(moment("2026-11-20T18:00:00")),
            Some(moment("2026-11-23T09:00:00"))
        );
        assert_eq!(
            plan.next_start(moment("2026-11-16T12:30:00")),
            Some(moment("2026-11-16T13:30:00"))
        );
    }

    #[test]
    fn calcule_la_cle_du_creneau() {
        let plan = plan();
        assert_eq!(
            plan.window_key(moment("2026-11-16T10:00:00")).as_deref(),
            Some("2026-11-16#0")
        );
        assert_eq!(plan.window_key(moment("2026-11-16T12:30:00")), None);
    }

    #[test]
    fn nomme_les_jours_dans_l_ordre() {
        assert_eq!(day_name(0), Some("mon"));
        assert_eq!(day_name(6), Some("sun"));
    }

    #[test]
    fn decrit_la_situation_du_creneau() {
        let plan = plan();
        let never = |_: &str| false;
        let none = |_: &str| None;
        let disabled = Schedule {
            enabled: false,
            ..plan.clone()
        };
        assert_eq!(
            disabled
                .situation(moment("2026-11-16T10:00:00"), never, none)
                .reason,
            SituationReason::Disabled
        );
        assert_eq!(
            plan.situation(moment("2026-11-16T12:30:00"), never, none)
                .reason,
            SituationReason::Outside
        );
        let active = plan.situation(moment("2026-11-16T10:00:00"), never, none);
        assert_eq!(active.reason, SituationReason::Active);
        assert_eq!(
            active.window.map(|window| window.to_string()).as_deref(),
            Some("09:00-12:00")
        );
        assert_eq!(active.key.as_deref(), Some("2026-11-16#0"));
    }

    #[test]
    fn reprend_le_motif_d_un_creneau_termine() {
        let plan = plan();
        let done = |key: &str| key == "2026-11-16#0";
        let signe = plan.situation(moment("2026-11-16T10:00:00"), done, |_| None);
        assert_eq!(signe.reason, SituationReason::Signed);
        let absent = plan.situation(moment("2026-11-16T10:00:00"), done, |_| {
            Some("absent".to_owned())
        });
        assert_eq!(absent.reason, SituationReason::Absent);
        let inconnu = plan.situation(moment("2026-11-16T10:00:00"), done, |_| {
            Some("bizarre".to_owned())
        });
        assert_eq!(inconnu.reason, SituationReason::Signed);
    }
}
