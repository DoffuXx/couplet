//! Ages, snooze times and clock ranges.

use jiff::civil::{Date, Time, Weekday};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, ToSpan, ZonedDateTime};

/// Shortest readable age: `now`, `5m`, `3h`, `2d`, `4w`.
pub fn age(then: Timestamp, now: Timestamp) -> String {
    let minutes = now.duration_since(then).as_mins();
    match minutes {
        ..1 => "now".into(),
        1..60 => format!("{minutes}m"),
        60..1440 => format!("{}h", minutes / 60),
        1440..20160 => format!("{}d", minutes / 1440),
        _ => format!("{}w", minutes / 10080),
    }
}

/// An age as part of a sentence: `just now`, `5m ago`.
pub fn ago(then: Timestamp, now: Timestamp) -> String {
    match age(then, now).as_str() {
        "now" => "just now".into(),
        age => format!("{age} ago"),
    }
}

/// A moment in the reader's own time zone, such as `Tue 09:00` or `Jan 5 09:00`.
pub fn moment(at: Timestamp, now: &ZonedDateTime) -> String {
    let local = at.to_zoned_datetime(now.time_zone().clone());
    let days = (local.date() - now.date()).get_days();
    let format = match days {
        0 => "today %H:%M",
        1 => "tomorrow %H:%M",
        -6..7 => "%a %H:%M",
        // A slip such as `20 dec` on the 31st would hide an item for a year unnoticed.
        days if days.abs() > 180 => "%b %-d %Y",
        _ => "%b %-d %H:%M",
    };
    local.strftime(format).to_string()
}

/// A moment as a date and a time, whatever day it is: `Jan 5 09:00`. The year is there when it
/// could be another one than the last.
pub fn exact(at: Timestamp, now: &ZonedDateTime) -> String {
    let local = at.to_zoned_datetime(now.time_zone().clone());
    let is_near = now.timestamp().duration_since(at).abs() < SignedDuration::from_hours(24 * 300);
    let format = if is_near { "%b %-d %H:%M" } else { "%b %-d %Y %H:%M" };
    local.strftime(format).to_string()
}

/// When a day starts here.
pub fn start_of(day: Date, zone: &TimeZone) -> Timestamp {
    day.to_zoned_datetime(zone.clone())
        .map_or(Timestamp::UNIX_EPOCH, |midnight| midnight.timestamp())
}

/// The choices in the snooze dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Snooze {
    /// One hour from now.
    Hour,
    /// Three hours from now.
    ThreeHours,
    /// The next morning.
    Tomorrow,
    /// The next Monday morning.
    Monday,
}

impl Snooze {
    /// Every choice, in the order of the dialog.
    pub const ALL: [Self; 4] = [Self::Hour, Self::ThreeHours, Self::Tomorrow, Self::Monday];

    /// Name in the dialog.
    pub fn label(self) -> &'static str {
        match self {
            Self::Hour => "1 hour",
            Self::ThreeHours => "3 hours",
            Self::Tomorrow => "Tomorrow morning",
            Self::Monday => "Monday morning",
        }
    }

    /// When the item comes back.
    pub fn until(self, now: &ZonedDateTime, morning: Time) -> Timestamp {
        let on = |date: Date| {
            date.to_datetime(morning).to_zoned_datetime(now.time_zone().clone()).map_or_else(
                |_| now.timestamp() + SignedDuration::from_hours(24),
                |z| z.timestamp(),
            )
        };
        match self {
            Self::Hour => now.timestamp() + SignedDuration::from_hours(1),
            Self::ThreeHours => now.timestamp() + SignedDuration::from_hours(3),
            Self::Tomorrow => on(now.date().saturating_add(1.day())),
            Self::Monday => {
                let days = match now.date().weekday().until(Weekday::Monday) {
                    0 => 7,
                    days => days,
                };
                on(now.date().saturating_add(i64::from(days).days()))
            }
        }
    }
}

/// Reads a moment that somebody typed: `45m`, `2h`, `3d`, `1 week`, `17:30`, `fri`, `fri 14`,
/// `tomorrow 8:00`, `next week`, `15 jan` or `2026-03-14`. A day without a time means its
/// morning. When it is no moment to come back at, it says why.
pub fn parse_moment(
    text: &str,
    now: &ZonedDateTime,
    morning: Time,
) -> Result<Timestamp, &'static str> {
    let at = read_moment(&text.trim().to_lowercase(), now, morning)
        .ok_or("I can't read that. Try 3d, fri, 14:00 or 15 jan")?;
    if at > now.timestamp() { Ok(at) } else { Err("That is over already") }
}

/// What a note says about being reminded.
#[derive(Debug, PartialEq, Eq)]
pub enum Reminder<'a> {
    /// Nothing.
    None,
    /// The note without its moment, and the moment.
    At(&'a str, Timestamp),
    /// It ends with something that looks like a moment and is none, and this is why.
    Unclear(&'static str),
}

/// Reads the moment after the last ` @` of a note: `Call the printer @fri 14:00`. An `@` in
/// front of anything else, such as a name, is a part of the note.
pub fn read_reminder<'a>(note: &'a str, now: &ZonedDateTime, morning: Time) -> Reminder<'a> {
    let Some((title, when)) = note.rsplit_once(" @").filter(|(title, _)| !title.trim().is_empty())
    else {
        return Reminder::None;
    };
    let first = when.split_whitespace().next().unwrap_or_default();
    let is_like_a_time = |text: &str| {
        text.chars().any(|c| c.is_ascii_digit())
            && text.chars().all(|c| c.is_ascii_digit() || matches!(c, ':' | '.'))
    };
    match parse_moment(when, now, morning) {
        Ok(at) => Reminder::At(title.trim_end(), at),
        Err(why) if is_like_a_time(first) || parse_moment(first, now, morning).is_ok() => {
            Reminder::Unclear(why)
        }
        Err(_) => Reminder::None,
    }
}

/// The moment, which can be over.
fn read_moment(text: &str, now: &ZonedDateTime, morning: Time) -> Option<Timestamp> {
    let today = now.date();
    let on = |date: Date, time: Time| {
        date.to_datetime(time)
            .to_zoned_datetime(now.time_zone().clone())
            .ok()
            .map(|at| at.timestamp())
    };
    if let Some((count, unit)) = read_amount(text) {
        let days = match unit {
            "m" | "min" | "minutes" => {
                return Some(now.checked_add(count.minutes()).ok()?.timestamp());
            }
            "h" | "hour" | "hours" => {
                return Some(now.checked_add(count.hours()).ok()?.timestamp());
            }
            "d" | "day" | "days" => count,
            "w" | "week" | "weeks" => count.checked_mul(7)?,
            _ => return None,
        };
        return on(today.checked_add(days.days()).ok()?, morning);
    }
    if text == "next week" {
        return Some(Snooze::Monday.until(now, morning));
    }
    // `2 pm` is one word like `2pm`.
    let joined = text.replace(" am", "am").replace(" pm", "pm");
    let text = joined.as_str();
    let is_time = text.contains([':', '.']) || text == "noon" || read_half(text).is_some();
    if let Some(time) = read_time(text).filter(|_| is_time) {
        // A time that is over today means tomorrow.
        let at = on(today, time)?;
        return if at > now.timestamp() { Some(at) } else { on(today.tomorrow().ok()?, time) };
    }
    if let Some(date) = read_date(text, today) {
        return on(date, morning);
    }
    let (day, time) = text.rsplit_once(' ')?;
    on(read_date(day.trim(), today)?, read_time(time)?)
}

/// Reads `3d` or `2 weeks`.
fn read_amount(text: &str) -> Option<(i64, &str)> {
    let end = text.find(|c: char| !c.is_ascii_digit())?;
    let count = text[..end].parse().ok().filter(|count| *count > 0)?;
    let unit = text[end..].trim();
    ["m", "min", "minutes", "h", "hour", "hours", "d", "day", "days", "w", "week", "weeks"]
        .contains(&unit)
        .then_some((count, unit))
}

/// Splits `2pm` or `2:30pm` into its clock and whether it is after noon.
fn read_half(text: &str) -> Option<(&str, bool)> {
    let (clock, is_late) = match text.strip_suffix("pm") {
        Some(clock) => (clock, true),
        None => (text.strip_suffix("am")?, false),
    };
    clock.starts_with(|c: char| c.is_ascii_digit()).then_some((clock, is_late))
}

/// Reads `17:30`, `17.30`, `5pm`, `noon` or, after a day, `17`.
fn read_time(text: &str) -> Option<Time> {
    let text = if text == "noon" { "12" } else { text };
    let half = read_half(text);
    let clock = half.map_or(text, |(clock, _)| clock);
    let (hour, minute) = clock.split_once([':', '.']).unwrap_or((clock, "0"));
    let hour = hour.parse::<i8>().ok()?;
    let hour = match half {
        None => hour,
        Some((_, is_late)) if (1..=12).contains(&hour) => hour % 12 + if is_late { 12 } else { 0 },
        Some(_) => return None,
    };
    Time::new(hour, minute.parse().ok()?, 0, 0).ok()
}

/// Reads `today`, `tomorrow`, `fri`, `15 jan`, `jan 15` or `2026-01-15`.
fn read_date(text: &str, today: Date) -> Option<Date> {
    match text {
        "today" => return Some(today),
        "tomorrow" | "tom" => return today.tomorrow().ok(),
        _ => {}
    }
    if let Some(weekday) = text.strip_prefix("next ").and_then(read_weekday) {
        // The one of the week that starts on Monday, whatever day it is.
        let monday = today.nth_weekday(1, Weekday::Monday).ok()?;
        let days = Weekday::Monday.until(weekday);
        return monday.checked_add(i64::from(days).days()).ok();
    }
    if let Some(weekday) = read_weekday(text) {
        let days = match today.weekday().until(weekday) {
            0 => 7,
            days => days,
        };
        return today.checked_add(i64::from(days).days()).ok();
    }
    let Some((one, other)) = text.split_once(' ') else {
        return text.parse().ok();
    };
    let (day, month) =
        if let Ok(day) = one.parse() { (day, other) } else { (other.parse().ok()?, one) };
    let month = read_month(month.trim())?;
    let date = Date::new(today.year(), month, day).ok()?;
    // A date that is over means the one next year.
    if date < today { Date::new(today.year().checked_add(1)?, month, day).ok() } else { Some(date) }
}

/// Whether a word names a month: `jan` or `january`.
pub fn is_month(text: &str) -> bool {
    read_month(text).is_some()
}

/// Reads `jan` or `january`.
fn read_month(text: &str) -> Option<i8> {
    const NAMES: [&str; 12] = [
        "january",
        "february",
        "march",
        "april",
        "may",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    let place = NAMES.iter().position(|name| text.len() >= 3 && name.starts_with(text))?;
    i8::try_from(place + 1).ok()
}

/// Reads `fri` or `friday`.
fn read_weekday(text: &str) -> Option<Weekday> {
    const NAMES: [(&str, Weekday); 7] = [
        ("monday", Weekday::Monday),
        ("tuesday", Weekday::Tuesday),
        ("wednesday", Weekday::Wednesday),
        ("thursday", Weekday::Thursday),
        ("friday", Weekday::Friday),
        ("saturday", Weekday::Saturday),
        ("sunday", Weekday::Sunday),
    ];
    let is_name = text.len() >= 3;
    NAMES.into_iter().find(|(name, _)| is_name && name.starts_with(text)).map(|(_, day)| day)
}

/// A daily range such as `08:00-19:00`. It may run past midnight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hours {
    from: Time,
    to: Time,
}

impl Hours {
    /// Reads `08:00-19:00`.
    pub fn parse(text: &str) -> Option<Self> {
        let (from, to) = text.split_once('-')?;
        let time = |part: &str| Time::strptime("%H:%M", part.trim()).ok();
        let (from, to) = (time(from)?, time(to)?);
        // The same time twice could mean always or never.
        (from != to).then_some(Self { from, to })
    }

    /// Whether the clock is inside the range.
    pub fn contains(self, time: Time) -> bool {
        if self.from <= self.to {
            self.from <= time && time < self.to
        } else {
            time >= self.from || time < self.to
        }
    }
}

/// Reads `15m`, `2h` or `90s`. Nobody needs more than 9999 of them.
pub fn parse_duration(text: &str) -> Option<SignedDuration> {
    let text = text.trim();
    let unit = text.chars().last()?;
    let amount: i64 = text[..text.len() - unit.len_utf8()].trim().parse().ok()?;
    let seconds = match unit {
        's' => 1,
        'm' => 60,
        'h' => 3600,
        _ => return None,
    };
    (1..=9999).contains(&amount).then(|| SignedDuration::from_secs(amount * seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> ZonedDateTime {
        text.parse().expect("test time")
    }

    #[test]
    fn ages_use_the_largest_fitting_unit() {
        let now = at("2026-03-04T12:00[UTC]").timestamp();
        let ago = |minutes| age(now - SignedDuration::from_mins(minutes), now);
        assert_eq!(
            [ago(0), ago(59), ago(60), ago(1440), ago(20160)],
            ["now", "59m", "1h", "1d", "2w"]
        );
        assert_eq!(age(now + SignedDuration::from_mins(5), now), "now", "clocks can disagree");
    }

    #[test]
    fn a_date_has_its_year_only_when_it_could_be_another_one() {
        let now = at("2027-01-01T12:00[UTC]");
        let date = |text: &str| exact(at(text).timestamp(), &now);
        assert_eq!(date("2026-12-30T09:05[UTC]"), "Dec 30 09:05");
        assert_eq!(date("2026-01-30T09:05[UTC]"), "Jan 30 2026 09:05");
    }

    const MORNING: Time = Time::constant(9, 0, 0, 0);

    #[test]
    fn monday_on_a_monday_means_next_week() {
        let monday = at("2026-03-02T08:00[Europe/Paris]");
        assert_eq!(moment(Snooze::Monday.until(&monday, MORNING), &monday), "Mar 9 09:00");
    }

    #[test]
    fn tomorrow_is_a_local_morning() {
        let evening = at("2026-03-28T23:30[Europe/Paris]");
        // The clocks change that night, and nine is still nine.
        assert_eq!(moment(Snooze::Tomorrow.until(&evening, MORNING), &evening), "tomorrow 09:00");
    }

    #[test]
    fn a_note_can_end_with_a_moment() {
        let now = at("2026-03-04T12:00[UTC]");
        let read = |note| read_reminder(note, &now, MORNING);
        assert!(matches!(read("Call the printer @fri 14:00"), Reminder::At("Call the printer", _)));
        for note in ["Call @32 jan", "Call @fri 25:00", "Call @25:00", "Call @fri 14:00 mum"] {
            assert!(matches!(read(note), Reminder::Unclear(_)), "{note}");
        }
        for note in ["Ask @jonas", "Mail bob@fri.com", "Icons @2x", "@fri", "Read @types/node"] {
            assert_eq!(read(note), Reminder::None, "{note}");
        }
    }

    #[test]
    fn a_typed_moment_is_understood() {
        // A Wednesday.
        let now = at("2026-03-04T12:00[UTC]");
        let read = |text: &str| parse_moment(text, &now, MORNING).map(|at| moment(at, &now)).ok();
        for (text, expected) in [
            ("45m", "today 12:45"),
            ("2h", "today 14:00"),
            ("2d", "Fri 09:00"),
            ("17:30", "today 17:30"),
            ("8:00", "tomorrow 08:00"),
            ("Fri", "Fri 09:00"),
            ("thu 14:00", "tomorrow 14:00"),
            ("wednesday", "Mar 11 09:00"),
            ("tomorrow 8:15", "tomorrow 08:15"),
            ("2026-03-14 10:00", "Mar 14 10:00"),
            ("14.30", "today 14:30"),
            ("2pm", "today 14:00"),
            ("fri 9:30 am", "Fri 09:30"),
            ("fri noon", "Fri 12:00"),
            ("next wed", "Mar 11 09:00"),
            ("next mon 14:00", "Mon 14:00"),
            ("tomorrow 8", "tomorrow 08:00"),
            ("1w", "Mar 11 09:00"),
            ("2 weeks", "Mar 18 09:00"),
            ("next week", "Mon 09:00"),
            ("15 mar", "Mar 15 09:00"),
            ("april 2 14", "Apr 2 14:00"),
            ("3 mar", "Mar 3 2027"),
        ] {
            assert_eq!(read(text).as_deref(), Some(expected), "{text}");
        }
        for wrong in [
            "",
            "soon",
            "today 9:00",
            "fri 25:00",
            "0m",
            "-2h",
            "2025-01-01",
            "fr",
            "é",
            "5",
            "31 feb",
        ] {
            assert_eq!(read(wrong), None, "{wrong}");
        }
        assert_eq!(parse_moment("today 9:00", &now, MORNING), Err("That is over already"));
    }

    #[test]
    fn hours_can_cross_midnight() {
        let night = Hours::parse("22:00-06:00").expect("valid range");
        assert!(night.contains(Time::constant(23, 0, 0, 0)));
        assert!(night.contains(Time::constant(5, 59, 0, 0)));
        assert!(!night.contains(Time::constant(12, 0, 0, 0)));
        assert!(Hours::parse("25:00-26:00").is_none());
        assert!(Hours::parse("08:00-08:00").is_none(), "always or never?");
    }

    #[test]
    fn durations_need_a_unit() {
        assert_eq!(parse_duration("15m"), Some(SignedDuration::from_mins(15)));
        for wrong in ["15", "m", "-5m", "0m", "15 parsecs", "5é", ""] {
            assert_eq!(parse_duration(wrong), None, "{wrong}");
        }
    }
}
