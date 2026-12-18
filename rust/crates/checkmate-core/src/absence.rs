//! Veille du soir : historique local et detection des absences inhabituelles.
//!
//! Le module est pur : il ne lit ni le disque ni le reseau et ne consulte pas
//! l'horloge. Le lecteur CESAR fournit les journees, l'appelant fournit la date
//! du controle. Les regles reprennent l'issue : reference sur les dernieres
//! semaines, meme jour de la semaine et meme cours, puis seuil de volume
//! quotidien.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use time::macros::format_description;
use time::{Date, Duration, Month, PrimitiveDateTime, Time, Weekday};

use crate::html;

/// Version du format `history.json`.
pub const HISTORY_VERSION: u32 = 1;
/// Fenetre de reference par defaut, en semaines.
pub const DEFAULT_REFERENCE_WEEKS: u8 = 8;
/// Fenetre minimale acceptee.
pub const MIN_REFERENCE_WEEKS: u8 = 4;
/// Fenetre maximale acceptee.
pub const MAX_REFERENCE_WEEKS: u8 = 12;
/// Seuil de volume par defaut : la mediane plus une absence.
pub const DEFAULT_VOLUME_THRESHOLD: i64 = 1;
/// Conservation par defaut de l'historique, en jours.
pub const DEFAULT_RETENTION_DAYS: i64 = 365;
/// Nombre minimal de occurrences pour juger un cours habituel.
pub const MIN_REFERENCE_OCCURRENCES: usize = 3;
/// Part de presences au-dessus de laquelle un cours est juge habituel.
pub const PRESENCE_RATIO: f64 = 0.8;

/// Statut d'un cours lu dans CESAR.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LessonStatus {
    /// Presence enregistree ou signature validee.
    Present,
    /// Absence enregistree par CESAR.
    Absent,
    /// Absence enregistree mais justifiee par l'etudiant.
    Justified,
    /// Cours annule par l'etablissement.
    Cancelled,
    /// Emargement jamais ouvert : ce n'est pas une absence.
    NotOpen,
    /// Statut inconnu ou illisible.
    #[default]
    Unknown,
}

impl LessonStatus {
    /// Libelle stable pour le statut de l'interface.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Present => "present",
            Self::Absent => "absent",
            Self::Justified => "justified",
            Self::Cancelled => "cancelled",
            Self::NotOpen => "not_open",
            Self::Unknown => "unknown",
        }
    }
}

/// Cours d'une journee.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lesson {
    /// Debut au format `HH:MM`.
    pub start: String,
    /// Fin au format `HH:MM`.
    pub end: String,
    /// Libelle du cours.
    pub course: String,
    /// Salle, si CESAR la fournit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<String>,
    /// Statut de presence.
    #[serde(default)]
    pub status: LessonStatus,
}

impl Lesson {
    /// Cle stable d'un cours : libelle normalise et heure de debut.
    #[must_use]
    pub fn key(&self) -> String {
        course_key(&self.course, &self.start)
    }

    /// Vrai si le cours compte comme une absence reelle.
    #[must_use]
    pub fn is_absence(&self) -> bool {
        self.status == LessonStatus::Absent
    }
}

/// Journee lue dans CESAR.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayRecord {
    /// Cours de la journee.
    #[serde(default)]
    pub lessons: Vec<Lesson>,
    /// Source de la lecture, pour le diagnostic.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub source: String,
    /// Instant de la lecture, au format ISO local.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetched_at: Option<String>,
}

impl DayRecord {
    /// Trie les cours par heure de debut.
    pub fn sort_lessons(&mut self) {
        self.lessons.sort_by(|left, right| {
            left.start
                .cmp(&right.start)
                .then_with(|| left.end.cmp(&right.end))
                .then_with(|| left.course.cmp(&right.course))
        });
    }
}

/// Absence marquee comme prevue par l'utilisateur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpectedAbsence {
    /// Date au format `AAAA-MM-JJ`.
    pub date: String,
    /// Libelle du cours.
    pub course: String,
    /// Heure de debut au format `HH:MM`.
    pub start: String,
    /// Note libre.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Instant de creation, au format ISO local.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
}

impl ExpectedAbsence {
    /// Cle stable d'une absence prevue.
    #[must_use]
    pub fn key(&self) -> String {
        expected_key(&self.date, &self.course, &self.start)
    }
}

/// Resume d'anomalie d'une journee, pour l'historique de l'interface.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DayFlags {
    /// Vrai si la journee contenait une absence inhabituelle.
    #[serde(default)]
    pub unusual: bool,
    /// Nombre d'absences signalees.
    #[serde(default)]
    pub findings: u64,
}

/// Historique local conserve dans `history.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct History {
    /// Version du format.
    #[serde(default = "history_version")]
    pub version: u32,
    /// Journees indexees par date ISO.
    #[serde(default)]
    pub days: BTreeMap<String, DayRecord>,
    /// Resume des anomalies par date.
    #[serde(default)]
    pub flags: BTreeMap<String, DayFlags>,
    /// Absences prevues.
    #[serde(default)]
    pub expected: Vec<ExpectedAbsence>,
    /// Instant du dernier controle reussi.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_check: Option<String>,
    /// Date du dernier controle reussi.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_check_date: Option<String>,
    /// Journee effectivement controlee lors du dernier controle reussi.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_checked_day: Option<String>,
}

fn history_version() -> u32 {
    HISTORY_VERSION
}

impl Default for History {
    fn default() -> Self {
        Self {
            version: HISTORY_VERSION,
            days: BTreeMap::new(),
            flags: BTreeMap::new(),
            expected: Vec::new(),
            last_check: None,
            last_check_date: None,
            last_checked_day: None,
        }
    }
}

impl History {
    /// Lit un historique depuis un texte JSON.
    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }

    /// Serialise l'historique avec une indentation stable.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Journee enregistree pour cette date.
    #[must_use]
    pub fn day(&self, date: Date) -> Option<&DayRecord> {
        self.days.get(&date_key(date))
    }

    /// Enregistre une journee et trie ses cours.
    pub fn record_day(&mut self, date: Date, mut day: DayRecord, fetched_at: Option<&str>) {
        day.sort_lessons();
        if let Some(stamp) = fetched_at {
            day.fetched_at = Some(stamp.to_owned());
        }
        self.days.insert(date_key(date), day);
    }

    /// Marque la date et l'instant du dernier controle.
    pub fn set_last_check(&mut self, date: Date, checked_at: &str) {
        self.last_check = Some(checked_at.to_owned());
        self.last_check_date = Some(date_key(date));
    }

    /// Ajoute une absence prevue, ou met a jour sa note.
    ///
    /// Rend vrai si une nouvelle entree a ete creee.
    pub fn expect(
        &mut self,
        date: Date,
        course: &str,
        start: &str,
        note: Option<&str>,
        created_at: Option<&str>,
    ) -> bool {
        let date_text = date_key(date);
        let key = expected_key(&date_text, course, start);
        if let Some(existing) = self.expected.iter_mut().find(|item| item.key() == key) {
            if note.is_some() {
                existing.note = note.map(str::to_owned);
            }
            return false;
        }
        self.expected.push(ExpectedAbsence {
            date: date_text,
            course: course.to_owned(),
            start: start.to_owned(),
            note: note.map(str::to_owned),
            created_at: created_at.map(str::to_owned),
        });
        self.sort_expected();
        true
    }

    /// Retire une absence prevue. Rend vrai si elle existait.
    pub fn remove_expected(&mut self, date: Date, course: &str, start: &str) -> bool {
        let key = expected_key(&date_key(date), course, start);
        let before = self.expected.len();
        self.expected.retain(|item| item.key() != key);
        before != self.expected.len()
    }

    /// Vrai si cette absence est marquee comme prevue.
    #[must_use]
    pub fn is_expected(&self, date: Date, course: &str, start: &str) -> bool {
        let key = expected_key(&date_key(date), course, start);
        self.expected.iter().any(|item| item.key() == key)
    }

    /// Absences prevues pour une date, triees par heure.
    #[must_use]
    pub fn expected_for(&self, date: Date) -> Vec<&ExpectedAbsence> {
        let date_text = date_key(date);
        self.expected
            .iter()
            .filter(|item| item.date == date_text)
            .collect()
    }

    /// Supprime les journees et absences plus vieilles que la retention.
    ///
    /// Rend vrai si le contenu a change.
    pub fn prune(&mut self, today: Date, retention_days: i64) -> bool {
        let cutoff = today - Duration::days(retention_days.max(0));
        let before_days = self.days.len();
        let before_expected = self.expected.len();
        let before_flags = self.flags.len();
        let before_last_check = self.last_check_date.clone();
        let before_checked_day = self.last_checked_day.clone();
        self.days
            .retain(|date, _| parse_date(date).is_some_and(|value| value >= cutoff));
        self.flags
            .retain(|date, _| parse_date(date).is_some_and(|value| value >= cutoff));
        self.expected
            .retain(|item| parse_date(&item.date).is_some_and(|value| value >= cutoff));
        self.last_check_date = self
            .last_check_date
            .take()
            .filter(|date| parse_date(date).is_some_and(|value| value >= cutoff));
        self.last_checked_day = self
            .last_checked_day
            .take()
            .filter(|date| parse_date(date).is_some_and(|value| value >= cutoff));
        before_days != self.days.len()
            || before_flags != self.flags.len()
            || before_expected != self.expected.len()
            || before_last_check != self.last_check_date
            || before_checked_day != self.last_checked_day
    }

    /// Efface tout l'historique et les absences prevues.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    fn sort_expected(&mut self) {
        self.expected.sort_by(|left, right| {
            left.date
                .cmp(&right.date)
                .then_with(|| left.start.cmp(&right.start))
                .then_with(|| left.course.cmp(&right.course))
        });
    }
}

/// Reglages de detection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DetectionConfig {
    /// Nombre de semaines de reference.
    pub reference_weeks: u8,
    /// Active le signal par cours.
    pub per_course: bool,
    /// Active le signal de volume quotidien.
    pub daily_volume: bool,
    /// Nombre d'absences au-dessus de la mediane avant alerte.
    pub volume_threshold: i64,
}

impl Default for DetectionConfig {
    fn default() -> Self {
        Self {
            reference_weeks: DEFAULT_REFERENCE_WEEKS,
            per_course: true,
            daily_volume: true,
            volume_threshold: DEFAULT_VOLUME_THRESHOLD,
        }
    }
}

/// Raison pour laquelle une absence est signalee.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindingReason {
    /// Absence sur un cours habituellement suivi.
    UsualPresence,
    /// Volume quotidien au-dessus de la mediane.
    DailyVolume,
}

impl FindingReason {
    /// Libelle court pour l'interface et les journaux.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::UsualPresence => "cours habituellement suivi",
            Self::DailyVolume => "volume quotidien inhabituel",
        }
    }
}

/// Absence signalee par la detection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AbsenceFinding {
    /// Cours concerne.
    pub course: String,
    /// Debut au format `HH:MM`.
    pub start: String,
    /// Fin au format `HH:MM`.
    pub end: String,
    /// Raison du signalement.
    pub reason: FindingReason,
    /// Occurrences du cours dans la reference.
    pub reference_seen: usize,
    /// Presences parmi ces occurrences.
    pub reference_present: usize,
}

impl AbsenceFinding {
    /// Cle stable de l'absence.
    #[must_use]
    pub fn key(&self) -> String {
        course_key(&self.course, &self.start)
    }
}

/// Resultat du signal de volume quotidien.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DailyCheck {
    /// Absences reelles du jour.
    pub absences: usize,
    /// Mediane des absences des jours de reference.
    pub median: i64,
    /// Seuil applique au-dessus de la mediane.
    pub threshold: i64,
    /// Nombre de jours de reference exploitables.
    pub reference_days: usize,
    /// Vrai si le volume du jour depasse le seuil.
    pub unusual: bool,
}

impl Default for DailyCheck {
    fn default() -> Self {
        Self {
            absences: 0,
            median: 0,
            threshold: DEFAULT_VOLUME_THRESHOLD,
            reference_days: 0,
            unusual: false,
        }
    }
}

/// Resultat complet d'un controle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Detection {
    /// Date controlee.
    pub date: Date,
    /// Nombre de cours lus.
    pub lessons: usize,
    /// Absences marquees comme prevues.
    pub expected: usize,
    /// Cours annules.
    pub cancelled: usize,
    /// Emargements non ouverts.
    pub not_open: usize,
    /// Jours de reference pris en compte.
    pub reference_days: usize,
    /// Signal de volume.
    pub daily: DailyCheck,
    /// Absences inhabituelles, triees par heure.
    pub findings: Vec<AbsenceFinding>,
}

impl Detection {
    /// Vrai si au moins une absence inhabituelle est signalee.
    #[must_use]
    pub fn unusual(&self) -> bool {
        !self.findings.is_empty()
    }

    /// Resume court pour les notifications.
    #[must_use]
    pub fn summary(&self) -> String {
        match self.findings.len() {
            0 => "Aucune absence inhabituelle.".to_owned(),
            1 => "1 absence inhabituelle.".to_owned(),
            count => format!("{count} absences inhabituelles."),
        }
    }
}

/// Enregistre une journee, met a jour le dernier controle et detecte.
///
/// Rend la detection apres purge de l'historique. Une journee sans cours est
/// enregistree telle quelle : elle ne declenche rien mais evite de relire CESAR.
#[must_use]
#[allow(clippy::too_many_arguments)]
pub fn record_and_detect(
    history: &mut History,
    date: Date,
    today: Date,
    lessons: Vec<Lesson>,
    config: DetectionConfig,
    retention_days: i64,
    fetched_at: &str,
    source: &str,
) -> Detection {
    let day = DayRecord {
        lessons,
        source: source.to_owned(),
        fetched_at: Some(fetched_at.to_owned()),
    };
    history.record_day(date, day, Some(fetched_at));
    history.set_last_check(today, fetched_at);
    history.last_checked_day = Some(date_key(date));
    let detection = detect(history, date, config);
    history.flags.insert(
        date_key(date),
        DayFlags {
            unusual: detection.unusual(),
            findings: u64::try_from(detection.findings.len()).unwrap_or(u64::MAX),
        },
    );
    history.prune(today, retention_days);
    detection
}

/// Detecte les absences inhabituelles du jour.
#[must_use]
#[allow(clippy::cast_precision_loss)]
pub fn detect(history: &History, date: Date, config: DetectionConfig) -> Detection {
    let empty = DayRecord::default();
    let day = history.day(date).unwrap_or(&empty);
    let reference = reference_days(history, date, config.reference_weeks);
    let mut expected = 0;
    let mut cancelled = 0;
    let mut not_open = 0;
    let mut absences = Vec::new();
    for lesson in &day.lessons {
        if history.is_expected(date, &lesson.course, &lesson.start) {
            expected += 1;
            continue;
        }
        match lesson.status {
            LessonStatus::Absent => absences.push(lesson),
            LessonStatus::Cancelled => cancelled += 1,
            LessonStatus::NotOpen => not_open += 1,
            LessonStatus::Justified | LessonStatus::Present | LessonStatus::Unknown => {}
        }
    }

    let mut findings = Vec::new();
    if config.per_course {
        for lesson in &absences {
            let (seen, present) = reference_for_lesson(&reference, lesson);
            if seen >= MIN_REFERENCE_OCCURRENCES && present as f64 / seen as f64 >= PRESENCE_RATIO {
                findings.push(AbsenceFinding {
                    course: lesson.course.clone(),
                    start: lesson.start.clone(),
                    end: lesson.end.clone(),
                    reason: FindingReason::UsualPresence,
                    reference_seen: seen,
                    reference_present: present,
                });
            }
        }
    }

    let daily = daily_check(history, &reference, absences.len(), config);
    if daily.unusual {
        for lesson in &absences {
            if findings.iter().any(|finding| finding.key() == lesson.key()) {
                continue;
            }
            let (seen, present) = reference_for_lesson(&reference, lesson);
            findings.push(AbsenceFinding {
                course: lesson.course.clone(),
                start: lesson.start.clone(),
                end: lesson.end.clone(),
                reason: FindingReason::DailyVolume,
                reference_seen: seen,
                reference_present: present,
            });
        }
    }
    findings.sort_by(|left, right| {
        left.start
            .cmp(&right.start)
            .then_with(|| left.course.cmp(&right.course))
    });

    Detection {
        date,
        lessons: day.lessons.len(),
        expected,
        cancelled,
        not_open,
        reference_days: reference.len(),
        daily,
        findings,
    }
}

fn daily_check(
    history: &History,
    reference: &[(Date, &DayRecord)],
    absences: usize,
    config: DetectionConfig,
) -> DailyCheck {
    let threshold = config.volume_threshold.max(0);
    let mut counts = Vec::new();
    if config.daily_volume {
        for (day_date, day) in reference {
            let count = day
                .lessons
                .iter()
                .filter(|lesson| {
                    lesson.is_absence()
                        && !history.is_expected(*day_date, &lesson.course, &lesson.start)
                })
                .count();
            counts.push(count);
        }
    }
    let median = median(&counts);
    let unusual = config.daily_volume
        && counts.len() >= MIN_REFERENCE_OCCURRENCES
        && i64::try_from(absences).unwrap_or(i64::MAX) > median + threshold;
    DailyCheck {
        absences,
        median,
        threshold,
        reference_days: counts.len(),
        unusual,
    }
}

fn median(values: &[usize]) -> i64 {
    if values.is_empty() {
        return 0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_unstable();
    let middle = sorted.len() / 2;
    if sorted.len() % 2 == 1 {
        i64::try_from(sorted[middle]).unwrap_or(i64::MAX)
    } else {
        let left = i64::try_from(sorted[middle - 1]).unwrap_or(i64::MAX);
        let right = i64::try_from(sorted[middle]).unwrap_or(i64::MAX);
        i64::midpoint(left, right)
    }
}

fn reference_days(history: &History, date: Date, weeks: u8) -> Vec<(Date, &DayRecord)> {
    let weeks = weeks.clamp(MIN_REFERENCE_WEEKS, MAX_REFERENCE_WEEKS);
    let start = date - Duration::days(i64::from(weeks) * 7);
    let mut days = Vec::new();
    for (key, day) in &history.days {
        let Some(day_date) = parse_date(key) else {
            continue;
        };
        if day_date >= date || day_date < start || day_date.weekday() != date.weekday() {
            continue;
        }
        if day.lessons.is_empty() {
            continue;
        }
        days.push((day_date, day));
    }
    days.sort_by_key(|(day_date, _)| *day_date);
    days
}

fn reference_for_lesson(reference: &[(Date, &DayRecord)], lesson: &Lesson) -> (usize, usize) {
    let key = lesson.key();
    let mut seen = 0;
    let mut present = 0;
    for (_, day) in reference {
        let Some(candidate) = day.lessons.iter().find(|item| item.key() == key) else {
            continue;
        };
        seen += 1;
        if candidate.status == LessonStatus::Present {
            present += 1;
        }
    }
    (seen, present)
}

/// Fusionne les cours du calendrier avec les absences du tableau CESAR.
///
/// Le calendrier donne les cours attendus et le statut de la ligne de
/// l'etudiant. Le tableau d'absences est prioritaire lorsqu'il connait le meme
/// cours : une absence justifiee remplace une presence ou un emargement non
/// ouvert. Les cours du calendrier sans timestamp exploitable sont ignores.
#[must_use]
pub fn merge_lessons(day: Vec<Lesson>, absences: Vec<Lesson>) -> Vec<Lesson> {
    let mut merged = day;
    for absence in absences {
        if let Some(existing) = merged
            .iter_mut()
            .find(|lesson| same_lesson(lesson, &absence))
        {
            if !absence.start.is_empty() {
                existing.start.clone_from(&absence.start);
            }
            if !absence.end.is_empty() {
                existing.end.clone_from(&absence.end);
            }
            if absence.room.is_some() {
                existing.room.clone_from(&absence.room);
            }
            if !absence.course.is_empty() {
                existing.course.clone_from(&absence.course);
            }
            existing.status = absence.status;
        } else {
            merged.push(absence);
        }
    }
    merged.sort_by(|left, right| {
        left.start
            .cmp(&right.start)
            .then_with(|| left.course.cmp(&right.course))
    });
    merged
}

fn same_lesson(left: &Lesson, right: &Lesson) -> bool {
    let time_matches = left.start == right.start || left.start.is_empty() || right.start.is_empty();
    time_matches && course_base(&left.course) == course_base(&right.course)
}

fn course_base(course: &str) -> String {
    let trimmed = course.trim();
    let base = trimmed
        .split_once('[')
        .map_or(trimmed, |(base, _)| base)
        .trim();
    normalize_course(base)
}

/// Normalise un libelle de cours.
#[must_use]
pub fn normalize_course(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// Cle stable d'un cours : libelle normalise et heure de debut.
#[must_use]
pub fn course_key(course: &str, start: &str) -> String {
    format!("{}|{}", course_base(course), start.trim())
}

/// Cle stable d'une absence prevue.
#[must_use]
pub fn expected_key(date: &str, course: &str, start: &str) -> String {
    format!("{date}|{}|{}", course_base(course), start.trim())
}

/// Date ISO `AAAA-MM-JJ`.
#[must_use]
pub fn date_key(date: Date) -> String {
    date.format(&format_description!("[year]-[month]-[day]"))
        .unwrap_or_default()
}

/// Lit une date ISO `AAAA-MM-JJ`.
#[must_use]
pub fn parse_date(value: &str) -> Option<Date> {
    Date::parse(value.trim(), &format_description!("[year]-[month]-[day]")).ok()
}

/// Decision de planification du controle du soir.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CheckDecision {
    /// La veille est desactivee.
    Disabled,
    /// Un controle est du pour cette date.
    Check { date: Date },
    /// Attendre le prochain controle.
    Wait {
        next: PrimitiveDateTime,
        seconds: f64,
    },
}

/// Decide s'il faut controler maintenant, et pour quelle date.
///
/// Le controle a lieu une fois par jour a `check_time`. Si l'application etait
/// fermee le soir, le demarrage suivant rattrape la veille (une seule fois, la
/// plus recente). Un controle deja fait aujourd'hui attend le lendemain.
#[must_use]
pub fn check_decision(
    enabled: bool,
    check_time: Time,
    now: PrimitiveDateTime,
    last_check_date: Option<Date>,
) -> CheckDecision {
    if !enabled {
        return CheckDecision::Disabled;
    }
    let today = now.date();
    if last_check_date.is_some_and(|last| last >= today) {
        let next = PrimitiveDateTime::new(today + Duration::days(1), check_time);
        return CheckDecision::Wait {
            next,
            seconds: seconds_until(next, now),
        };
    }
    if now.time() >= check_time {
        return CheckDecision::Check { date: today };
    }
    if let Some(last) = last_check_date
        && last < today - Duration::days(1)
    {
        return CheckDecision::Check {
            date: today - Duration::days(1),
        };
    }
    let next = PrimitiveDateTime::new(today, check_time);
    CheckDecision::Wait {
        next,
        seconds: seconds_until(next, now),
    }
}

#[allow(clippy::cast_precision_loss)]
fn seconds_until(next: PrimitiveDateTime, now: PrimitiveDateTime) -> f64 {
    ((next - now).whole_milliseconds() as f64 / 1000.0).max(1.0)
}

/// Attribut qui porte la liste des cours et absences du jour.
pub const ABSENCES_MARKER: &str = "data-checkmate-absences-value";

/// Lit la page d'absences CESAR.
///
/// Le marqueur est configurable pour permettre d'adapter la lecture apres une
/// capture du vrai site sans modifier le code. Le JSON accepte soit une liste
/// de cours, soit un objet qui contient une cle `lessons`. Si le marqueur est
/// absent, la page reelle est lue comme un tableau dont les en-tetes sont
/// `Date de séance`, `Matière` et `Statut justificatif`.
pub fn parse_absences(page: &str, date: Date, marker: &str) -> Result<Vec<Lesson>, String> {
    let marker = if marker.trim().is_empty() {
        ABSENCES_MARKER
    } else {
        marker.trim()
    };
    if let Some(payload) = html::elements(page)
        .into_iter()
        .find_map(|element| element.attributes.get(marker).cloned())
    {
        return parse_absences_payload(&payload, date);
    }
    parse_absence_table(page, date).ok_or_else(|| {
        format!("marqueur d'absences CESAR absent et tableau d'absences introuvable : {marker}")
    })
}

fn parse_absences_payload(payload: &str, date: Date) -> Result<Vec<Lesson>, String> {
    let value: Value =
        serde_json::from_str(payload).map_err(|_| "liste d'absences CESAR invalide".to_owned())?;
    let items = match value {
        Value::Array(items) => items,
        Value::Object(mut object) => match object.remove("lessons") {
            Some(Value::Array(items)) => items,
            _ => return Err("liste d'absences CESAR invalide".to_owned()),
        },
        _ => return Err("liste d'absences CESAR invalide".to_owned()),
    };
    let expected_date = date_key(date);
    let mut lessons = Vec::new();
    for item in items {
        let Value::Object(object) = item else {
            continue;
        };
        if let Some(item_date) = object.get("date").and_then(Value::as_str)
            && !item_date.trim().is_empty()
            && item_date != expected_date
        {
            continue;
        }
        let start = text_field(&object, "start");
        let end = text_field(&object, "end");
        let course = text_field(&object, "course");
        if start.is_empty() && course.is_empty() {
            continue;
        }
        let room = object
            .get("room")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned);
        lessons.push(Lesson {
            start,
            end,
            course: if course.is_empty() {
                "Cours".to_owned()
            } else {
                course
            },
            room,
            status: lesson_status(&object),
        });
    }
    lessons.sort_by(|left, right| left.start.cmp(&right.start));
    Ok(lessons)
}

fn parse_absence_table(page: &str, date: Date) -> Option<Vec<Lesson>> {
    let table_re = Regex::new(r"(?is)<table\b[^>]*>(.*?)</table>").ok()?;
    let row_re = Regex::new(r"(?is)<tr\b[^>]*>(.*?)</tr>").ok()?;
    let cell_re = Regex::new(r"(?is)<t[dh]\b[^>]*>(.*?)</t[dh]>").ok()?;
    let tag_re = Regex::new(r"(?is)<[^>]+>").ok()?;
    for table in table_re.captures_iter(page) {
        let Some(body) = table.get(1) else {
            continue;
        };
        let rows = row_re
            .captures_iter(body.as_str())
            .map(|row| {
                cell_re
                    .captures_iter(row.get(1).map_or("", |capture| capture.as_str()))
                    .map(|cell| {
                        clean_table_cell(
                            cell.get(1).map_or("", |capture| capture.as_str()),
                            &tag_re,
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>();
        let Some(header_index) = rows.iter().position(|cells| {
            let joined = cells.join(" ").to_lowercase();
            joined.contains("date de séance") || joined.contains("date de seance")
        }) else {
            continue;
        };
        let headers = &rows[header_index];
        let column = |needle: &str| {
            headers
                .iter()
                .position(|cell| cell.to_lowercase().contains(needle))
        };
        let Some(date_index) = column("date de séance").or_else(|| column("date de seance"))
        else {
            continue;
        };
        let Some(course_index) = column("matière").or_else(|| column("matiere")) else {
            continue;
        };
        let nature_index = column("nature");
        let status_index = column("statut");
        let mut lessons = Vec::new();
        for cells in rows.iter().skip(header_index + 1) {
            if cells.is_empty() {
                continue;
            }
            let Some((lesson_date, start, end)) =
                parse_table_date(cells.get(date_index).map_or("", String::as_str))
            else {
                continue;
            };
            if lesson_date != date {
                continue;
            }
            if let Some(nature) = nature_index.and_then(|index| cells.get(index)) {
                let nature = nature.to_lowercase();
                if !nature.is_empty() && !nature.contains("absence") {
                    continue;
                }
            }
            let course = cells
                .get(course_index)
                .map_or("", String::as_str)
                .trim()
                .to_owned();
            if course.is_empty() {
                continue;
            }
            let status = status_index
                .and_then(|index| cells.get(index))
                .map_or("", String::as_str)
                .to_lowercase();
            let status = if status.contains("non justifi") {
                LessonStatus::Absent
            } else if status.contains("justifi") {
                LessonStatus::Justified
            } else {
                LessonStatus::Absent
            };
            lessons.push(Lesson {
                start,
                end,
                course,
                room: None,
                status,
            });
        }
        lessons.sort_by(|left, right| left.start.cmp(&right.start));
        return Some(lessons);
    }
    None
}

fn clean_table_cell(html: &str, tag_re: &Regex) -> String {
    let text = tag_re.replace_all(html, " ");
    html::unescape_entities(&text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

static TABLE_DATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(\d{1,2})/(\d{1,2})/(\d{4})\s+(\d{1,2}):(\d{2})\s*-\s*(\d{1,2}):(\d{2})")
        .expect("expression reguliere de date valide")
});

fn parse_table_date(text: &str) -> Option<(Date, String, String)> {
    let capture = TABLE_DATE.captures(text)?;
    let day = capture.get(1)?.as_str().parse::<u8>().ok()?;
    let month = Month::try_from(capture.get(2)?.as_str().parse::<u8>().ok()?).ok()?;
    let year = capture.get(3)?.as_str().parse::<i32>().ok()?;
    let start_hour = capture.get(4)?.as_str().parse::<u8>().ok()?;
    let start_minute = capture.get(5)?.as_str().parse::<u8>().ok()?;
    let end_hour = capture.get(6)?.as_str().parse::<u8>().ok()?;
    let end_minute = capture.get(7)?.as_str().parse::<u8>().ok()?;
    if start_hour > 23 || start_minute > 59 || end_hour > 23 || end_minute > 59 {
        return None;
    }
    let date = Date::from_calendar_date(year, month, day).ok()?;
    Some((
        date,
        format!("{start_hour:02}:{start_minute:02}"),
        format!("{end_hour:02}:{end_minute:02}"),
    ))
}

fn text_field(object: &serde_json::Map<String, Value>, key: &str) -> String {
    object
        .get(key)
        .and_then(Value::as_str)
        .map_or_default(str::trim)
        .to_owned()
}

fn lesson_status(object: &serde_json::Map<String, Value>) -> LessonStatus {
    if let Some(status) = object.get("status").and_then(Value::as_str) {
        return match status.trim().to_lowercase().as_str() {
            "present" | "presence" | "signed" | "signe" => LessonStatus::Present,
            "absent" | "absence" => LessonStatus::Absent,
            "justified" | "justifie" | "justifiee" | "justifiée" => LessonStatus::Justified,
            "cancelled" | "canceled" | "annule" | "annulee" => LessonStatus::Cancelled,
            "not_open" | "not-open" | "non_ouvert" | "non-ouvert" => LessonStatus::NotOpen,
            _ => LessonStatus::Unknown,
        };
    }
    if object.get("signed").and_then(Value::as_bool) == Some(true) {
        return LessonStatus::Present;
    }
    if object.get("absent").and_then(Value::as_bool) == Some(true) {
        return LessonStatus::Absent;
    }
    if object.get("cancelled").and_then(Value::as_bool) == Some(true)
        || object.get("canceled").and_then(Value::as_bool) == Some(true)
    {
        return LessonStatus::Cancelled;
    }
    LessonStatus::Unknown
}

/// Jour de la semaine indexe comme le planning (lundi = 0).
#[must_use]
pub fn weekday_index(date: Date) -> u8 {
    match date.weekday() {
        Weekday::Monday => 0,
        Weekday::Tuesday => 1,
        Weekday::Wednesday => 2,
        Weekday::Thursday => 3,
        Weekday::Friday => 4,
        Weekday::Saturday => 5,
        Weekday::Sunday => 6,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    fn lesson(course: &str, start: &str, status: LessonStatus) -> Lesson {
        Lesson {
            start: start.to_owned(),
            end: "10:00".to_owned(),
            course: course.to_owned(),
            room: None,
            status,
        }
    }

    fn day(lessons: Vec<Lesson>) -> DayRecord {
        DayRecord {
            lessons,
            source: "test".to_owned(),
            fetched_at: None,
        }
    }

    fn wednesday(weeks_ago: i64) -> Date {
        date!(2026 - 12 - 09) - Duration::weeks(weeks_ago)
    }

    fn history_with_presence() -> History {
        let mut history = History::default();
        for weeks_ago in 1..=8 {
            history.record_day(
                wednesday(weeks_ago),
                day(vec![lesson("Anglais", "10:00", LessonStatus::Present)]),
                None,
            );
        }
        history
    }

    #[test]
    fn aller_retour_de_l_historique() {
        let mut history = History::default();
        history.record_day(
            date!(2026 - 12 - 09),
            day(vec![lesson("Anglais", "10:00", LessonStatus::Absent)]),
            Some("2026-12-09T19:00:00"),
        );
        assert!(history.expect(
            date!(2026 - 12 - 10),
            "Histoire",
            "14:00",
            Some("rendez-vous"),
            Some("2026-12-09T19:01:00")
        ));
        let parsed = History::from_json(&history.to_json()).expect("historique");
        assert_eq!(parsed, history);
        assert_eq!(parsed.version, HISTORY_VERSION);
    }

    #[test]
    fn purge_les_journees_trop_vieilles() {
        let mut history = History::default();
        history.record_day(
            date!(2024 - 01 - 01),
            day(vec![lesson("Anglais", "10:00", LessonStatus::Present)]),
            None,
        );
        history.record_day(
            date!(2026 - 12 - 01),
            day(vec![lesson("Anglais", "10:00", LessonStatus::Present)]),
            None,
        );
        assert!(history.prune(date!(2026 - 12 - 09), 365));
        assert!(history.day(date!(2024 - 01 - 01)).is_none());
        assert!(history.day(date!(2026 - 12 - 01)).is_some());
    }

    #[test]
    fn purge_retire_les_dates_invalides() {
        let mut history = History {
            last_check_date: Some("date-invalide".to_owned()),
            last_checked_day: Some("date-invalide".to_owned()),
            ..History::default()
        };
        history.days.insert("date-invalide".to_owned(), day(vec![]));
        history
            .flags
            .insert("date-invalide".to_owned(), DayFlags::default());
        history.expected.push(ExpectedAbsence {
            date: "2026-13-40".to_owned(),
            course: "Anglais".to_owned(),
            start: "10:00".to_owned(),
            note: None,
            created_at: None,
        });
        assert!(history.prune(date!(2026 - 12 - 09), 365));
        assert!(history.days.is_empty());
        assert!(history.flags.is_empty());
        assert_eq!(history.expected, Vec::<ExpectedAbsence>::new());
        assert!(history.last_check_date.is_none());
        assert!(history.last_checked_day.is_none());
        assert!(!history.prune(date!(2026 - 12 - 09), 365));
    }

    #[test]
    fn purge_signale_la_date_de_controle_retiree() {
        let mut history = History {
            last_check_date: Some("2024-01-01".to_owned()),
            ..History::default()
        };
        assert!(history.prune(date!(2026 - 12 - 09), 365));
        assert!(history.last_check_date.is_none());
    }

    #[test]
    fn signale_une_absence_sur_un_cours_habituel() {
        let mut history = history_with_presence();
        history.record_day(
            date!(2026 - 12 - 09),
            day(vec![lesson("Anglais", "10:00", LessonStatus::Absent)]),
            None,
        );
        let detection = detect(&history, date!(2026 - 12 - 09), DetectionConfig::default());
        assert!(detection.unusual());
        assert_eq!(detection.findings.len(), 1);
        assert_eq!(detection.findings[0].reason, FindingReason::UsualPresence);
        assert_eq!(detection.findings[0].reference_seen, 8);
        assert_eq!(detection.findings[0].reference_present, 8);
    }

    #[test]
    fn ignore_une_absence_prevue() {
        let mut history = history_with_presence();
        history.record_day(
            date!(2026 - 12 - 09),
            day(vec![lesson("Anglais", "10:00", LessonStatus::Absent)]),
            None,
        );
        history.expect(
            date!(2026 - 12 - 09),
            "Anglais",
            "10:00",
            None,
            Some("2026-12-01T10:00:00"),
        );
        let detection = detect(&history, date!(2026 - 12 - 09), DetectionConfig::default());
        assert!(!detection.unusual());
        assert_eq!(detection.expected, 1);
    }

    #[test]
    fn ignore_un_cours_annule() {
        let mut history = history_with_presence();
        history.record_day(
            date!(2026 - 12 - 09),
            day(vec![lesson("Anglais", "10:00", LessonStatus::Cancelled)]),
            None,
        );
        let detection = detect(&history, date!(2026 - 12 - 09), DetectionConfig::default());
        assert!(!detection.unusual());
        assert_eq!(detection.cancelled, 1);
    }

    #[test]
    fn ignore_un_emargement_non_ouvert() {
        let mut history = history_with_presence();
        history.record_day(
            date!(2026 - 12 - 09),
            day(vec![lesson("Anglais", "10:00", LessonStatus::NotOpen)]),
            None,
        );
        let detection = detect(&history, date!(2026 - 12 - 09), DetectionConfig::default());
        assert!(!detection.unusual());
        assert_eq!(detection.not_open, 1);
        assert_eq!(detection.daily.absences, 0);
    }

    #[test]
    fn exige_assez_de_reference() {
        let mut history = History::default();
        for weeks_ago in 1..=2 {
            history.record_day(
                wednesday(weeks_ago),
                day(vec![lesson("Anglais", "10:00", LessonStatus::Present)]),
                None,
            );
        }
        history.record_day(
            date!(2026 - 12 - 09),
            day(vec![lesson("Anglais", "10:00", LessonStatus::Absent)]),
            None,
        );
        let detection = detect(
            &history,
            date!(2026 - 12 - 09),
            DetectionConfig {
                daily_volume: false,
                ..DetectionConfig::default()
            },
        );
        assert!(!detection.unusual());
    }

    #[test]
    fn un_changement_d_horaire_cree_un_autre_cours() {
        let mut history = history_with_presence();
        history.record_day(
            date!(2026 - 12 - 09),
            day(vec![lesson("Anglais", "11:00", LessonStatus::Absent)]),
            None,
        );
        let detection = detect(
            &history,
            date!(2026 - 12 - 09),
            DetectionConfig {
                daily_volume: false,
                ..DetectionConfig::default()
            },
        );
        assert!(!detection.unusual());
    }

    #[test]
    fn le_volume_quotidien_utilise_mediane_plus_un() {
        let mut history = History::default();
        for weeks_ago in 1..=8 {
            history.record_day(
                wednesday(weeks_ago),
                day(vec![lesson("Anglais", "10:00", LessonStatus::Present)]),
                None,
            );
        }
        // Deux cours sans reference suffisante : seul le volume peut alerter.
        history.record_day(
            date!(2026 - 12 - 09),
            day(vec![
                lesson("Nouveau cours A", "10:00", LessonStatus::Absent),
                lesson("Nouveau cours B", "11:00", LessonStatus::Absent),
            ]),
            None,
        );
        let detection = detect(&history, date!(2026 - 12 - 09), DetectionConfig::default());
        assert!(detection.unusual());
        assert_eq!(detection.daily.median, 0);
        assert_eq!(detection.daily.absences, 2);
        assert_eq!(detection.findings.len(), 2);
        assert!(
            detection
                .findings
                .iter()
                .all(|finding| finding.reason == FindingReason::DailyVolume)
        );
    }

    #[test]
    fn une_seule_absence_ne_declenche_pas_le_volume_a_median_zero() {
        let mut history = history_with_presence();
        history.record_day(
            date!(2026 - 12 - 09),
            day(vec![lesson("Nouveau cours", "10:00", LessonStatus::Absent)]),
            None,
        );
        let detection = detect(&history, date!(2026 - 12 - 09), DetectionConfig::default());
        assert!(!detection.unusual());
        assert_eq!(detection.daily.median, 0);
        assert_eq!(detection.daily.absences, 1);
    }

    #[test]
    fn la_mediane_est_stable() {
        assert_eq!(median(&[]), 0);
        assert_eq!(median(&[0, 1, 2]), 1);
        assert_eq!(median(&[0, 1, 2, 3]), 1);
        assert_eq!(median(&[2, 2, 5, 5]), 3);
    }

    #[test]
    fn un_jour_sans_cours_ne_signale_rien() {
        let detection = detect(
            &History::default(),
            date!(2026 - 12 - 09),
            DetectionConfig::default(),
        );
        assert!(!detection.unusual());
        assert_eq!(detection.lessons, 0);
        assert_eq!(detection.daily.reference_days, 0);
    }

    #[test]
    fn lit_la_page_d_absences() {
        let page = r#"<div data-checkmate-absences-value="[{&quot;date&quot;:&quot;2026-12-09&quot;,&quot;start&quot;:&quot;10:00&quot;,&quot;end&quot;:&quot;11:00&quot;,&quot;course&quot;:&quot;Anglais&quot;,&quot;room&quot;:&quot;A04&quot;,&quot;status&quot;:&quot;absent&quot;},{&quot;start&quot;:&quot;08:30&quot;,&quot;end&quot;:&quot;09:30&quot;,&quot;course&quot;:&quot;Mathématiques&quot;,&quot;status&quot;:&quot;present&quot;}]"></div>"#;
        let lessons = parse_absences(page, date!(2026 - 12 - 09), ABSENCES_MARKER).expect("page");
        assert_eq!(lessons.len(), 2);
        assert_eq!(lessons[0].course, "Mathématiques");
        assert_eq!(lessons[0].status, LessonStatus::Present);
        assert_eq!(lessons[1].course, "Anglais");
        assert_eq!(lessons[1].status, LessonStatus::Absent);
        assert_eq!(lessons[1].room.as_deref(), Some("A04"));
    }

    #[test]
    fn lit_le_tableau_reel_des_absences() {
        let page = r#"<table id="studentsList" class="table table-borderless mt-2 align-middle" data-controller="student--checkbox-list">
            <thead><tr><th></th><th>Date de séance</th><th>Nature</th><th>Durée</th><th>Matière</th><th>Statut justificatif</th><th>Actions</th></tr></thead>
            <tbody>
              <tr class="border-top"><td></td><td><a href="/mes-cours/x/seances/y/emargement">04/12/2026 13:30 - 16:30</a></td><td>Absence</td><td>03h00</td><td>E22 ANGLAIS [B2]</td><td>Absence justifiée</td><td></td></tr>
              <tr class="border-bottom"></tr>
              <tr class="border-top"><td></td><td>09/12/2026 09:00 - 12:00</td><td>Absence</td><td>03h00</td><td>E194 MATHS [B2]</td><td>Absence non justifiée</td><td></td></tr>
              <tr class="border-bottom"></tr>
            </tbody>
        </table>"#;
        let justified =
            parse_absences(page, date!(2026 - 12 - 04), ABSENCES_MARKER).expect("tableau");
        assert_eq!(justified.len(), 1);
        assert_eq!(justified[0].course, "E22 ANGLAIS [B2]");
        assert_eq!(justified[0].start, "13:30");
        assert_eq!(justified[0].status, LessonStatus::Justified);
        assert!(!justified[0].is_absence());
        let unjustified =
            parse_absences(page, date!(2026 - 12 - 09), ABSENCES_MARKER).expect("tableau");
        assert_eq!(unjustified.len(), 1);
        assert_eq!(unjustified[0].status, LessonStatus::Absent);
        assert!(unjustified[0].is_absence());
        let empty = parse_absences(page, date!(2026 - 12 - 10), ABSENCES_MARKER).expect("tableau");
        assert_eq!(empty, Vec::<Lesson>::new());
    }

    #[test]
    fn accepte_un_objet_avec_lessons() {
        let page = r#"<div data-checkmate-absences-value="{&quot;date&quot;:&quot;2026-12-09&quot;,&quot;lessons&quot;:[{&quot;start&quot;:&quot;14:00&quot;,&quot;end&quot;:&quot;15:00&quot;,&quot;course&quot;:&quot;Histoire&quot;,&quot;absent&quot;:true}]}"></div>"#;
        let lessons = parse_absences(page, date!(2026 - 12 - 09), ABSENCES_MARKER).expect("page");
        assert_eq!(lessons.len(), 1);
        assert_eq!(lessons[0].status, LessonStatus::Absent);
    }

    #[test]
    fn filtre_les_cours_d_une_autre_date() {
        let page = r#"<div data-checkmate-absences-value="[{&quot;date&quot;:&quot;2026-12-08&quot;,&quot;start&quot;:&quot;10:00&quot;,&quot;course&quot;:&quot;Anglais&quot;,&quot;status&quot;:&quot;absent&quot;},{&quot;date&quot;:&quot;2026-12-09&quot;,&quot;start&quot;:&quot;10:00&quot;,&quot;course&quot;:&quot;Anglais&quot;,&quot;status&quot;:&quot;present&quot;}]"></div>"#;
        let lessons = parse_absences(page, date!(2026 - 12 - 09), ABSENCES_MARKER).expect("page");
        assert_eq!(lessons.len(), 1);
        assert_eq!(lessons[0].status, LessonStatus::Present);
    }

    #[test]
    fn refuse_une_page_sans_marqueur() {
        let error = parse_absences("<html></html>", date!(2026 - 12 - 09), ABSENCES_MARKER)
            .expect_err("marqueur");
        assert!(error.contains("marqueur"));
    }

    #[test]
    fn refuse_un_json_d_absences_invalide() {
        let page = r#"<div data-checkmate-absences-value="pas du json"></div>"#;
        assert!(parse_absences(page, date!(2026 - 12 - 09), ABSENCES_MARKER).is_err());
    }

    #[test]
    fn fusionne_le_calendrier_et_les_absences() {
        let day = vec![
            lesson("E194 MATHS", "09:00", LessonStatus::Present),
            lesson("E14 WINDOWS SERVER", "13:30", LessonStatus::NotOpen),
        ];
        let absences = vec![lesson("E194 MATHS [B2]", "09:00", LessonStatus::Justified)];
        let merged = merge_lessons(day, absences);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].course, "E194 MATHS [B2]");
        assert_eq!(merged[0].status, LessonStatus::Justified);
        assert_eq!(merged[1].status, LessonStatus::NotOpen);
    }

    fn moment(text: &str) -> PrimitiveDateTime {
        let pattern = format_description!("[year]-[month]-[day]T[hour]:[minute]:[second]");
        PrimitiveDateTime::parse(text, &pattern).expect("instant")
    }

    fn check_time() -> Time {
        Time::from_hms(19, 0, 0).expect("heure")
    }

    #[test]
    fn planifie_le_controle_du_soir() {
        assert_eq!(
            check_decision(false, check_time(), moment("2026-12-09T19:00:00"), None),
            CheckDecision::Disabled
        );
        assert!(matches!(
            check_decision(true, check_time(), moment("2026-12-09T18:59:00"), None),
            CheckDecision::Wait { .. }
        ));
        assert_eq!(
            check_decision(true, check_time(), moment("2026-12-09T19:00:00"), None),
            CheckDecision::Check {
                date: date!(2026 - 12 - 09)
            }
        );
    }

    #[test]
    fn rattrape_la_veille_une_seule_fois() {
        assert_eq!(
            check_decision(
                true,
                check_time(),
                moment("2026-12-09T08:00:00"),
                Some(date!(2026 - 12 - 09))
            ),
            CheckDecision::Wait {
                next: moment("2026-12-10T19:00:00"),
                seconds: 126_000.0
            }
        );
        assert_eq!(
            check_decision(
                true,
                check_time(),
                moment("2026-12-09T08:00:00"),
                Some(date!(2026 - 12 - 08))
            ),
            CheckDecision::Wait {
                next: moment("2026-12-09T19:00:00"),
                seconds: 39_600.0
            }
        );
        assert_eq!(
            check_decision(
                true,
                check_time(),
                moment("2026-12-09T08:00:00"),
                Some(date!(2026 - 12 - 07))
            ),
            CheckDecision::Check {
                date: date!(2026 - 12 - 08)
            }
        );
        assert_eq!(
            check_decision(
                true,
                check_time(),
                moment("2026-12-09T00:30:00"),
                Some(date!(2026 - 12 - 06))
            ),
            CheckDecision::Check {
                date: date!(2026 - 12 - 08)
            }
        );
    }

    #[test]
    fn attend_le_lendemain_apres_un_controle() {
        assert_eq!(
            check_decision(
                true,
                check_time(),
                moment("2026-12-09T20:00:00"),
                Some(date!(2026 - 12 - 09))
            ),
            CheckDecision::Wait {
                next: moment("2026-12-10T19:00:00"),
                seconds: 82_800.0
            }
        );
    }
}
