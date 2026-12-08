//! Mise en forme des dates ISO produites par Python, sans dependance ni
//! horloge. Les dates de l'API sont locales et sans fuseau.

/// Date et heure deja analysees, sans fuseau.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalStamp {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl LocalStamp {
    /// Analyse une date ISO `AAAA-MM-JJTHH:MM:SS`, avec secondes
    /// optionnelles et suffixe `Z` ou decalage ignore.
    pub fn parse(value: &str) -> Option<Self> {
        let text = value.trim();
        if text.len() < 16 {
            return None;
        }
        let (date, rest) = text.split_once('T')?;
        let mut date_parts = date.split('-');
        let year = date_parts.next()?.parse().ok()?;
        let month = date_parts.next()?.parse().ok()?;
        let day = date_parts.next()?.parse().ok()?;
        if date_parts.next().is_some() {
            return None;
        }
        let time = rest
            .split(['Z', '+'])
            .next()
            .unwrap_or(rest)
            .trim_end_matches('Z');
        let mut time_parts = time.split(':');
        let hour = time_parts.next()?.parse().ok()?;
        let minute = time_parts.next()?.parse().ok()?;
        let second = time_parts
            .next()
            .and_then(|item| item.parse().ok())
            .unwrap_or(0);
        if !(1..=12).contains(&month)
            || !(1..=31).contains(&day)
            || hour > 23
            || minute > 59
            || second > 59
        {
            return None;
        }
        Some(Self {
            year,
            month,
            day,
            hour,
            minute,
            second,
        })
    }
}

/// `27/11/2026 a 14:05`, ou la valeur brute si elle n'est pas analysable.
pub fn date_time(value: &str) -> String {
    match LocalStamp::parse(value) {
        Some(stamp) => format!(
            "{:02}/{:02}/{} a {:02}:{:02}",
            stamp.day, stamp.month, stamp.year, stamp.hour, stamp.minute
        ),
        None => value.to_owned(),
    }
}

/// `27/11/2026`, ou la valeur brute si elle n'est pas analysable.
pub fn date(value: &str) -> String {
    match LocalStamp::parse(value) {
        Some(stamp) => format!("{:02}/{:02}/{}", stamp.day, stamp.month, stamp.year),
        None => value.to_owned(),
    }
}

/// `27/11`, ou la valeur brute si elle n'est pas analysable.
pub fn date_short(value: &str) -> String {
    match LocalStamp::parse(value) {
        Some(stamp) => format!("{:02}/{:02}", stamp.day, stamp.month),
        None => value.to_owned(),
    }
}

/// Duree lisible : `42 s`, `3 min`, `2 h 05`, `4 j`.
pub fn uptime(seconds: u64) -> String {
    if seconds < 60 {
        return format!("{seconds} s");
    }
    let minutes = seconds / 60;
    if minutes < 60 {
        return format!("{minutes} min");
    }
    let hours = minutes / 60;
    if hours < 24 {
        return format!("{hours} h {:02}", minutes % 60);
    }
    format!("{} j", hours / 24)
}

/// Delai lisible entre `now` et `next`, ou `None` si l'une des dates est illisible.
pub fn remaining(next: &str, now: &str) -> Option<String> {
    let next = primitive(LocalStamp::parse(next)?)?;
    let now = primitive(LocalStamp::parse(now)?)?;
    let seconds = (next - now).whole_seconds();
    if seconds <= 0 {
        return Some("maintenant".to_owned());
    }
    Some(uptime(u64::try_from(seconds).unwrap_or(0)))
}

/// `jeudi 4 decembre a 13:35`, ou la valeur brute si elle n'est pas analysable.
pub fn date_long(value: &str) -> String {
    let Some(stamp) = LocalStamp::parse(value) else {
        return value.to_owned();
    };
    let Some(date) = long_date(stamp) else {
        return value.to_owned();
    };
    format!(
        "{} {} {} a {:02}:{:02}",
        weekday_fr(date.weekday()),
        stamp.day,
        month_fr(date.month()),
        stamp.hour,
        stamp.minute
    )
}

fn long_date(stamp: LocalStamp) -> Option<time::Date> {
    let month = time::Month::try_from(stamp.month).ok()?;
    time::Date::from_calendar_date(stamp.year, month, stamp.day).ok()
}

fn weekday_fr(weekday: time::Weekday) -> &'static str {
    match weekday {
        time::Weekday::Monday => "lundi",
        time::Weekday::Tuesday => "mardi",
        time::Weekday::Wednesday => "mercredi",
        time::Weekday::Thursday => "jeudi",
        time::Weekday::Friday => "vendredi",
        time::Weekday::Saturday => "samedi",
        time::Weekday::Sunday => "dimanche",
    }
}

fn month_fr(month: time::Month) -> &'static str {
    match month {
        time::Month::January => "janvier",
        time::Month::February => "fevrier",
        time::Month::March => "mars",
        time::Month::April => "avril",
        time::Month::May => "mai",
        time::Month::June => "juin",
        time::Month::July => "juillet",
        time::Month::August => "aout",
        time::Month::September => "septembre",
        time::Month::October => "octobre",
        time::Month::November => "novembre",
        time::Month::December => "decembre",
    }
}

/// Age en secondes de `at` par rapport a `now`, negatif si `at` est futur.
pub fn age_seconds(at: &str, now: &str) -> Option<i64> {
    let at = primitive(LocalStamp::parse(at)?)?;
    let now = primitive(LocalStamp::parse(now)?)?;
    Some((now - at).whole_seconds())
}

fn primitive(stamp: LocalStamp) -> Option<time::PrimitiveDateTime> {
    let month = time::Month::try_from(stamp.month).ok()?;
    let date = time::Date::from_calendar_date(stamp.year, month, stamp.day).ok()?;
    let time = time::Time::from_hms(stamp.hour, stamp.minute, stamp.second).ok()?;
    Some(time::PrimitiveDateTime::new(date, time))
}

#[cfg(test)]
mod tests {
    use super::{LocalStamp, date, date_short, date_time, remaining, uptime};

    #[test]
    fn analyse_une_date_complete() {
        let stamp = LocalStamp::parse("2026-11-27T14:05:09").unwrap();
        assert_eq!(stamp.year, 2026);
        assert_eq!(stamp.hour, 14);
        assert_eq!(stamp.second, 9);
    }

    #[test]
    fn accepte_un_suffixe_de_fuseau() {
        assert_eq!(LocalStamp::parse("2026-11-27T14:05:00Z").unwrap().minute, 5);
        assert_eq!(
            LocalStamp::parse("2026-11-27T14:05:00+01:00").unwrap().hour,
            14
        );
    }

    #[test]
    fn refuse_une_date_invalide() {
        assert!(LocalStamp::parse("hier").is_none());
        assert!(LocalStamp::parse("2026-13-01T00:00:00").is_none());
        assert!(LocalStamp::parse("2026-11-27 14:05").is_none());
    }

    #[test]
    fn affiche_la_date_francaise() {
        assert_eq!(date_time("2026-11-27T14:05:00"), "27/11/2026 a 14:05");
        assert_eq!(date("2026-11-27T14:05:00"), "27/11/2026");
        assert_eq!(date_short("2026-11-27T14:05:00"), "27/11");
        assert_eq!(date("inconnue"), "inconnue");
    }

    #[test]
    fn affiche_une_duree_courte() {
        assert_eq!(uptime(0), "0 s");
        assert_eq!(uptime(59), "59 s");
        assert_eq!(uptime(60), "1 min");
        assert_eq!(uptime(3_600), "1 h 00");
        assert_eq!(uptime(90_000), "1 j");
    }

    #[test]
    fn calcule_le_delai_jusqu_au_prochain_creneau() {
        assert_eq!(
            remaining("2026-11-27T15:05:00", "2026-11-27T14:05:00").as_deref(),
            Some("1 h 00")
        );
        assert_eq!(
            remaining("2026-11-27T14:05:00", "2026-11-27T14:05:00").as_deref(),
            Some("maintenant")
        );
        assert_eq!(
            remaining("2026-11-20T14:05:00", "2026-11-27T14:05:00").as_deref(),
            Some("maintenant")
        );
        assert_eq!(remaining("illisible", "2026-11-27T14:05:00"), None);
    }

    #[test]
    fn affiche_une_date_longue_francaise() {
        assert_eq!(
            super::date_long("2026-12-04T13:35:00"),
            "vendredi 4 decembre a 13:35"
        );
        assert_eq!(
            super::date_long("2026-12-07T09:00:00"),
            "lundi 7 decembre a 09:00"
        );
        assert_eq!(super::date_long("inconnue"), "inconnue");
    }

    #[test]
    fn calcule_l_age_d_un_evenement() {
        assert_eq!(
            super::age_seconds("2026-11-27T13:05:00", "2026-11-27T14:05:00"),
            Some(3_600)
        );
        assert_eq!(
            super::age_seconds("2026-11-27T15:05:00", "2026-11-27T14:05:00"),
            Some(-3_600)
        );
        assert_eq!(super::age_seconds("illisible", "2026-11-27T14:05:00"), None);
    }
}
