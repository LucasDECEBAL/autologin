//! Detection CESAR a partir du calendrier HTTP.
//!
//! Port direct des fonctions de `http_session.py` : lecture des quatre attributs
//! du calendrier, parcours des lignes d'emargement, choix de la ligne ouverte et
//! construction du signal. Les erreurs reprennent les messages Python pour que
//! les diagnostics restent comparables.

use std::collections::BTreeMap;

use serde_json::{Map, Value};
use time::{Date, OffsetDateTime, UtcOffset};

use crate::absence::{Lesson, LessonStatus};
use crate::html;
use crate::signal::{SignalPayload, signal_key};

/// Attribut de la liste des cours.
pub const SCHEDULES_ATTRIBUTE: &str = "data-tui-calendar-event-lesson-schedules-value";
/// Attribut de l'etudiant connecte.
pub const STUDENT_ATTRIBUTE: &str = "data-tui-calendar-student-registration-value";
/// Attribut de la duree maximale d'emargement, en minutes.
pub const MAX_MINUTES_ATTRIBUTE: &str = "data-tui-calendar-max-time-attendance-value";
/// Attribut de l'heure serveur, en secondes.
pub const SERVER_NOW_ATTRIBUTE: &str = "data-tui-calendar-time-server-value";

const ATTRIBUTES: [&str; 4] = [
    SCHEDULES_ATTRIBUTE,
    STUDENT_ATTRIBUTE,
    MAX_MINUTES_ATTRIBUTE,
    SERVER_NOW_ATTRIBUTE,
];

/// Emargement detecte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttendanceSignal {
    pub key: String,
    pub label: String,
}

/// Reglages lus dans le calendrier.
#[derive(Debug, Clone)]
struct CalendarSettings {
    schedules: Vec<Value>,
    student_uuid: String,
    max_minutes: i64,
    server_now: i64,
}

/// Attributs du calendrier, avec les memes refus que `_parse_calendar`.
pub fn calendar_attributes(html: &str) -> Result<BTreeMap<String, String>, String> {
    let attributes = html::calendar_attributes(html)
        .ok_or_else(|| "calendrier CESAR absent de la réponse HTTP".to_owned())?;
    let incomplete = ATTRIBUTES
        .iter()
        .any(|name| attributes.get(*name).is_none_or(String::is_empty));
    if incomplete {
        return Err("attributs du calendrier CESAR incomplets".to_owned());
    }
    Ok(attributes)
}

/// Signal d'emargement, ou `None` si rien n'est ouvert.
pub fn calendar_signal(html: &str, today: Date) -> Result<Option<AttendanceSignal>, String> {
    let attributes = calendar_attributes(html)?;
    let settings = settings(&attributes)?;
    for course in &settings.schedules {
        if !course.is_object() {
            continue;
        }
        if let Some(line) = open_line(course, &settings)? {
            return Ok(Some(attendance_signal(course, line, today)));
        }
    }
    Ok(None)
}

/// Tous les cours d'une journee et le statut de la ligne de l'etudiant.
///
/// Le calendrier CESAR porte `startDate` et `endDate` en millisecondes et un
/// `attendanceSheet` imbrique. Une ligne signee donne une presence, une ligne
/// dont l'emargement est ferme (`signingOff` vrai) et non signee donne une
/// absence, et une ligne encore ouverte ou absente donne un emargement non
/// ouvert. Un cours annule est marque comme tel.
pub fn calendar_day(html: &str, day: Date) -> Result<Vec<Lesson>, String> {
    let attributes = calendar_attributes(html)?;
    let settings = settings(&attributes)?;
    let offset = OffsetDateTime::now_local()
        .unwrap_or_else(|_| OffsetDateTime::now_utc())
        .offset();
    let mut lessons = Vec::new();
    for course in &settings.schedules {
        let Some(start_ms) = course.get("startDate").and_then(Value::as_i64) else {
            continue;
        };
        let Some((start_date, start)) = local_time(start_ms, offset) else {
            continue;
        };
        if start_date != day {
            continue;
        }
        let end = course
            .get("endDate")
            .and_then(Value::as_i64)
            .and_then(|value| local_time(value, offset))
            .map_or_else(String::new, |(_, text)| text);
        let cancelled = course
            .get("cancelDesc")
            .is_some_and(|value| !value.is_null())
            || course
                .get("lessonStatus")
                .and_then(Value::as_str)
                .is_some_and(|status| status.to_lowercase().contains("annul"));
        let status = if cancelled {
            LessonStatus::Cancelled
        } else {
            line_status(course, &settings)?
        };
        let room = course
            .get("rooms")
            .and_then(Value::as_array)
            .and_then(|rooms| rooms.first())
            .and_then(|room| room.get("name"))
            .and_then(Value::as_str)
            .filter(|name| !name.trim().is_empty())
            .map(str::to_owned);
        lessons.push(Lesson {
            start,
            end,
            course: course_label(course),
            room,
            status,
        });
    }
    lessons.sort_by(|left, right| {
        left.start
            .cmp(&right.start)
            .then_with(|| left.course.cmp(&right.course))
    });
    Ok(lessons)
}

fn local_time(milliseconds: i64, offset: UtcOffset) -> Option<(Date, String)> {
    let seconds = milliseconds.checked_div(1_000)?;
    let moment = OffsetDateTime::from_unix_timestamp(seconds)
        .ok()?
        .to_offset(offset);
    Some((
        moment.date(),
        format!("{:02}:{:02}", moment.hour(), moment.minute()),
    ))
}

fn line_status(course: &Value, settings: &CalendarSettings) -> Result<LessonStatus, String> {
    let mut lines = Vec::new();
    collect_lines(course, &mut lines);
    for line in lines {
        let registration = line_registration(line)?;
        if registration.is_none_or(|items| json_text(items.get("uuid")) != settings.student_uuid) {
            continue;
        }
        if line_signed(line) {
            return Ok(LessonStatus::Present);
        }
        if line.get("signingOff") == Some(&Value::Bool(true))
            && seconds_left(line, settings.max_minutes, settings.server_now)? <= 0
        {
            return Ok(LessonStatus::Absent);
        }
        return Ok(LessonStatus::NotOpen);
    }
    Ok(LessonStatus::NotOpen)
}

fn settings(attributes: &BTreeMap<String, String>) -> Result<CalendarSettings, String> {
    let schedules = parse_json(attributes, SCHEDULES_ATTRIBUTE, "des cours")?;
    let Value::Array(schedules) = schedules else {
        return Err("format de la liste des cours inattendu".to_owned());
    };
    let student = parse_json(attributes, STUDENT_ATTRIBUTE, "de l'etudiant")?;
    let student_uuid = match &student {
        Value::Object(items) => json_text(items.get("uuid")),
        _ => String::new(),
    };
    if student_uuid.is_empty() {
        return Err("identifiant etudiant absent du calendrier".to_owned());
    }
    let max_minutes = integer(attributes, MAX_MINUTES_ATTRIBUTE)?;
    let server_now = integer(attributes, SERVER_NOW_ATTRIBUTE)?;
    Ok(CalendarSettings {
        schedules,
        student_uuid,
        max_minutes,
        server_now,
    })
}

fn parse_json(
    attributes: &BTreeMap<String, String>,
    name: &str,
    description: &str,
) -> Result<Value, String> {
    let raw = attributes.get(name).map_or("", String::as_str);
    serde_json::from_str(raw).map_err(|_| format!("JSON {description} invalide"))
}

fn integer(attributes: &BTreeMap<String, String>, name: &str) -> Result<i64, String> {
    attributes
        .get(name)
        .map(|value| value.trim())
        .and_then(|value| value.parse::<i64>().ok())
        .ok_or_else(|| "horloge du calendrier CESAR invalide".to_owned())
}

fn collect_lines<'a>(node: &'a Value, lines: &mut Vec<&'a Map<String, Value>>) {
    match node {
        Value::Array(items) => {
            for item in items {
                collect_lines(item, lines);
            }
        }
        Value::Object(items) => {
            for (key, value) in items {
                if key == "attendanceSheetLines" {
                    if let Value::Array(rows) = value {
                        lines.extend(rows.iter().filter_map(Value::as_object));
                    }
                } else {
                    collect_lines(value, lines);
                }
            }
        }
        _ => {}
    }
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(items) => !items.is_empty(),
        Value::Number(number) => number.as_f64().is_some_and(|value| value != 0.0),
    }
}

fn nested_object<'a>(
    parent: &'a Map<String, Value>,
    key: &str,
    message: &str,
) -> Result<Option<&'a Map<String, Value>>, String> {
    match parent.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) if !truthy(value) => Ok(None),
        Some(Value::Object(items)) => Ok(Some(items)),
        Some(_) => Err(message.to_owned()),
    }
}

fn line_registration(line: &Map<String, Value>) -> Result<Option<&Map<String, Value>>, String> {
    let subscription = nested_object(
        line,
        "planningGroupSubscription",
        "inscription CESAR invalide",
    )?;
    let Some(subscription) = subscription else {
        return Ok(None);
    };
    nested_object(
        subscription,
        "studentRegistration",
        "inscription etudiant CESAR invalide",
    )
}

fn line_signed(line: &Map<String, Value>) -> bool {
    let signature = line
        .get("signature")
        .and_then(Value::as_object)
        .and_then(|items| items.get("signed"))
        == Some(&Value::Bool(true));
    signature || line.get("attendanceWithoutSignature") == Some(&Value::Bool(true))
}

fn seconds_left(
    line: &Map<String, Value>,
    max_minutes: i64,
    server_now: i64,
) -> Result<i64, String> {
    let created_at = line
        .get("createdAt")
        .and_then(Value::as_i64)
        .ok_or_else(|| "date d'emargement CESAR invalide".to_owned())?;
    let difference =
        i128::from(created_at) + i128::from(max_minutes) * 60_000 - i128::from(server_now) * 1_000;
    // Le reste est toujours un multiple exact de 1000 : pas d'arrondi bancaire.
    i64::try_from(difference / 1_000).map_err(|_| "date d'emargement CESAR invalide".to_owned())
}

fn open_line<'a>(
    course: &'a Value,
    settings: &CalendarSettings,
) -> Result<Option<&'a Map<String, Value>>, String> {
    let mut lines = Vec::new();
    collect_lines(course, &mut lines);
    for line in lines {
        let registration = line_registration(line)?;
        let matches =
            registration.is_some_and(|items| json_text(items.get("uuid")) == settings.student_uuid);
        if !matches {
            continue;
        }
        if line_signed(line) || line.get("signingOff") != Some(&Value::Bool(true)) {
            continue;
        }
        if seconds_left(line, settings.max_minutes, settings.server_now)? > 0 {
            return Ok(Some(line));
        }
    }
    Ok(None)
}

fn course_label(course: &Value) -> String {
    if let Some(description) = course
        .get("description")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        return description.to_owned();
    }
    if let Some(subject) = course.get("schoolSubject").and_then(Value::as_object) {
        for key in ["label", "name", "title", "shortName"] {
            if let Some(value) = subject
                .get(key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|text| !text.is_empty())
            {
                return value.to_owned();
            }
        }
    }
    "Emargement ouvert".to_owned()
}

fn attendance_signal(course: &Value, line: &Map<String, Value>, today: Date) -> AttendanceSignal {
    let label = course_label(course);
    let payload = SignalPayload {
        course_uuid: course.get("uuid").map_or_else(String::new, json_string),
        line_uuid: line.get("uuid").map_or_else(String::new, json_string),
        label: label.clone(),
        row: line.get("createdAt").map_or_else(String::new, json_string),
        action: String::new(),
    };
    AttendanceSignal {
        key: signal_key(&payload, today),
        label,
    }
}

fn json_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => json_text(Some(other)),
    }
}

fn json_text(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(true)) => "true".to_owned(),
        Some(Value::Bool(false)) => "false".to_owned(),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::date;

    fn page(schedules: &str, student: &str, max: &str, now: &str) -> String {
        let escape = |value: &str| value.replace('"', "&quot;");
        format!(
            r#"<div data-tui-calendar-event-lesson-schedules-value="{}"
                data-tui-calendar-student-registration-value="{}"
                data-tui-calendar-max-time-attendance-value="{}"
                data-tui-calendar-time-server-value="{}"></div>"#,
            escape(schedules),
            escape(student),
            max,
            now
        )
    }

    fn open_page() -> String {
        page(
            r#"[{"uuid":"cours","description":"Maths","attendanceSheetLines":[{"uuid":"ligne","createdAt":1700000000000,"signingOff":true,"signature":{"signed":false},"planningGroupSubscription":{"studentRegistration":{"uuid":"etudiant"}}}]}]"#,
            r#"{"uuid":"etudiant"}"#,
            "60",
            "1700000030",
        )
    }

    #[test]
    fn detecte_une_ligne_ouverte() {
        let signal = calendar_signal(&open_page(), date!(2026 - 11 - 16))
            .expect("calendrier")
            .expect("signal");
        assert_eq!(signal.label, "Maths");
        assert_eq!(signal.key.len(), 16);
        assert!(signal.key.chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn ignore_les_lignes_fermees() {
        // 60 minutes ecoulees : plus rien a signer.
        let expired = page(
            r#"[{"uuid":"cours","description":"Maths","attendanceSheetLines":[{"uuid":"ligne","createdAt":1700000000000,"signingOff":true,"planningGroupSubscription":{"studentRegistration":{"uuid":"etudiant"}}}]}]"#,
            r#"{"uuid":"etudiant"}"#,
            "60",
            "1700004000",
        );
        assert_eq!(calendar_signal(&expired, date!(2026 - 11 - 16)), Ok(None));
        // Deja signee.
        let signed = page(
            r#"[{"uuid":"cours","attendanceSheetLines":[{"uuid":"ligne","createdAt":1700000000000,"signingOff":true,"signature":{"signed":true},"planningGroupSubscription":{"studentRegistration":{"uuid":"etudiant"}}}]}]"#,
            r#"{"uuid":"etudiant"}"#,
            "60",
            "1700000030",
        );
        assert_eq!(calendar_signal(&signed, date!(2026 - 11 - 16)), Ok(None));
    }

    #[test]
    fn refuse_les_pages_inattendues() {
        assert_eq!(
            calendar_signal("<html></html>", date!(2026 - 11 - 16)),
            Err("calendrier CESAR absent de la réponse HTTP".to_owned())
        );
        let incomplete = page("[]", r#"{"uuid":"e"}"#, "60", "");
        assert_eq!(
            calendar_signal(&incomplete, date!(2026 - 11 - 16)),
            Err("attributs du calendrier CESAR incomplets".to_owned())
        );
        let bad_json = page("pas du json", r#"{"uuid":"e"}"#, "60", "1");
        assert_eq!(
            calendar_signal(&bad_json, date!(2026 - 11 - 16)),
            Err("JSON des cours invalide".to_owned())
        );
        let no_student = page("[]", r"{}", "60", "1");
        assert_eq!(
            calendar_signal(&no_student, date!(2026 - 11 - 16)),
            Err("identifiant etudiant absent du calendrier".to_owned())
        );
    }

    #[test]
    fn lit_les_cours_du_jour_et_leurs_statuts() {
        let offset = OffsetDateTime::now_local()
            .unwrap_or_else(|_| OffsetDateTime::now_utc())
            .offset();
        let start = time::macros::datetime!(2026 - 12 - 09 09:00).assume_offset(offset);
        let start_ms = start.unix_timestamp() * 1_000;
        let end_ms = (start.unix_timestamp() + 3 * 3_600) * 1_000;
        let day = start.date();
        let schedules = serde_json::json!([
            {
                "uuid": "c1",
                "startDate": start_ms,
                "endDate": end_ms,
                "lessonStatus": "Actif",
                "description": "",
                "schoolSubject": {"name": "E14 WINDOWS SERVER"},
                "rooms": [{"name": "Salle 10"}],
                "attendanceSheet": {"attendanceSheetLines": [{
                    "uuid": "l1",
                    "signingOff": true,
                    "signature": {"signed": true},
                    "attendanceWithoutSignature": false,
                    "planningGroupSubscription": {"studentRegistration": {"uuid": "e"}}
                }]}
            },
            {
                "uuid": "c2",
                "startDate": start_ms + 4 * 3_600_000,
                "endDate": end_ms + 4 * 3_600_000,
                "lessonStatus": "Actif",
                "schoolSubject": {"name": "E194 MATHS"},
                "attendanceSheet": {"attendanceSheetLines": []}
            },
            {
                "uuid": "c3",
                "startDate": start_ms + 8 * 3_600_000,
                "endDate": end_ms + 8 * 3_600_000,
                "lessonStatus": "Annulé",
                "cancelDesc": "Formateur absent",
                "schoolSubject": {"name": "Anglais"}
            }
        ])
        .to_string();
        let html = page(&schedules, r#"{"uuid":"e"}"#, "60", "1700000030");
        let lessons = calendar_day(&html, day).expect("calendrier");
        assert_eq!(lessons.len(), 3);
        assert_eq!(lessons[0].course, "E14 WINDOWS SERVER");
        assert_eq!(lessons[0].start, "09:00");
        assert_eq!(lessons[0].room.as_deref(), Some("Salle 10"));
        assert_eq!(lessons[0].status, LessonStatus::Present);
        assert_eq!(lessons[1].status, LessonStatus::NotOpen);
        assert_eq!(lessons[2].status, LessonStatus::Cancelled);
    }

    #[test]
    fn un_emargement_encore_ouvert_reste_non_ouvert() {
        let offset = OffsetDateTime::now_local()
            .unwrap_or_else(|_| OffsetDateTime::now_utc())
            .offset();
        let start = time::macros::datetime!(2026 - 12 - 09 09:00).assume_offset(offset);
        let start_ms = start.unix_timestamp() * 1_000;
        let day = start.date();
        let schedules = serde_json::json!([{
            "uuid": "c1",
            "startDate": start_ms,
            "endDate": start_ms + 3_600_000,
            "lessonStatus": "Actif",
            "schoolSubject": {"name": "Maths"},
            "attendanceSheet": {"attendanceSheetLines": [{
                "uuid": "l1",
                "createdAt": 1_700_000_000_000_i64,
                "signingOff": true,
                "signature": {"signed": false},
                "planningGroupSubscription": {"studentRegistration": {"uuid": "e"}}
            }]}
        }])
        .to_string();
        let open = page(&schedules, r#"{"uuid":"e"}"#, "60", "1700000030");
        let lessons = calendar_day(&open, day).expect("calendrier");
        assert_eq!(lessons[0].status, LessonStatus::NotOpen);
        let closed = page(&schedules, r#"{"uuid":"e"}"#, "60", "1700004000");
        let lessons = calendar_day(&closed, day).expect("calendrier");
        assert_eq!(lessons[0].status, LessonStatus::Absent);
    }

    #[test]
    fn replie_sur_le_libelle_du_cours() {
        let subject = page(
            r#"[{"uuid":"c","schoolSubject":{"shortName":"Histoire"},"attendanceSheetLines":[{"uuid":"l","createdAt":1700000000000,"signingOff":true,"planningGroupSubscription":{"studentRegistration":{"uuid":"e"}}}]}]"#,
            r#"{"uuid":"e"}"#,
            "60",
            "1700000030",
        );
        assert_eq!(
            calendar_signal(&subject, date!(2026 - 11 - 16))
                .expect("calendrier")
                .map(|signal| signal.label),
            Some("Histoire".to_owned())
        );
        let none = page(
            r#"[{"uuid":"c","attendanceSheetLines":[{"uuid":"l","createdAt":1700000000000,"signingOff":true,"planningGroupSubscription":{"studentRegistration":{"uuid":"e"}}}]}]"#,
            r#"{"uuid":"e"}"#,
            "60",
            "1700000030",
        );
        assert_eq!(
            calendar_signal(&none, date!(2026 - 11 - 16))
                .expect("calendrier")
                .map(|signal| signal.label),
            Some("Emargement ouvert".to_owned())
        );
    }
}
