//! Ages, snooze times and clock ranges.

use jiff::civil::{Time, Weekday};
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
        _ => "%b %-d %H:%M",
    };
    local.strftime(format).to_string()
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
        let on = |date: jiff::civil::Date| {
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

/// Reads a moment that somebody typed: `45m`, `2h`, `3d`, `17:30`, `fri`, `fri 14:00`,
/// `tomorrow 8:00` or `2026-03-14`. A day without a time means its morning.
///
/// Nothing when it is no moment, or one that is over.
pub fn parse_moment(text: &str, now: &ZonedDateTime, morning: Time) -> Option<Timestamp> {
    let text = text.trim().to_lowercase();
    if let Some((at, unit)) = text.char_indices().next_back()
        && let Ok(count) = text[..at].trim().parse::<i64>()
        && count > 0
    {
        return match unit {
            'm' => now.checked_add(count.minutes()).ok(),
            'h' => now.checked_add(count.hours()).ok(),
            'd' => now
                .date()
                .checked_add(count.days())
                .ok()?
                .to_datetime(morning)
                .to_zoned_datetime(now.time_zone().clone())
                .ok(),
            _ => None,
        }
        .map(|at| at.timestamp());
    }
    let read_time = |text: &str| {
        let (hour, minute) = text.split_once(':')?;
        Time::new(hour.parse().ok()?, minute.parse().ok()?, 0, 0).ok()
    };
    let (day, time) = match text.split_once(' ') {
        Some((day, time)) => (day, Some(read_time(time.trim())?)),
        None => (text.as_str(), None),
    };
    let today = now.date();
    let on = |date: jiff::civil::Date, time: Time| {
        let at = date.to_datetime(time).to_zoned_datetime(now.time_zone().clone()).ok()?;
        (at.timestamp() > now.timestamp()).then(|| at.timestamp())
    };
    if time.is_none()
        && let Some(time) = read_time(day)
    {
        // A time that is over today means tomorrow.
        return on(today, time).or_else(|| on(today.tomorrow().ok()?, time));
    }
    let date = match day {
        "today" => today,
        "tomorrow" => today.tomorrow().ok()?,
        _ if let Some(weekday) = read_weekday(day) => {
            let days = match today.weekday().until(weekday) {
                0 => 7,
                days => days,
            };
            today.checked_add(i64::from(days).days()).ok()?
        }
        _ => day.parse().ok()?,
    };
    on(date, time.unwrap_or(morning))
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
    fn a_typed_moment_is_understood() {
        // A Wednesday.
        let now = at("2026-03-04T12:00[UTC]");
        let read = |text: &str| parse_moment(text, &now, MORNING).map(|at| moment(at, &now));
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
        ] {
            assert_eq!(read(text).as_deref(), Some(expected), "{text}");
        }
        for wrong in ["", "soon", "today 9:00", "fri 25:00", "0m", "-2h", "2025-01-01", "fr", "é"]
        {
            assert_eq!(read(wrong), None, "{wrong}");
        }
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
