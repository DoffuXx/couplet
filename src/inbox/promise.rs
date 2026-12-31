//! Finds the time that a reply promises, so that the item can come back before it.

use jiff::civil::Time;
use jiff::{SignedDuration, Timestamp, ZonedDateTime};

use crate::clock;

/// How long before a promised time the person is reminded. At the time itself, it is too late.
const BEFORE: SignedDuration = SignedDuration::from_mins(30);

/// What starts a promise. Only a hint for the choice that is marked, so English is enough.
const MINE: [&str; 7] =
    ["i'll", "i will", "we'll", "we will", "you'll get", "you'll have", "you will get"];
/// What makes it something else.
const NOT: [&str; 5] = ["can't", "cannot", "won't", " not ", "n't "];
/// The time is over, or no time that this can read.
const OTHER: [&str; 7] = ["yesterday", "since", "ago", "last", "was", "were", "been"];
/// A time of another place would need the time zone of the person.
const ZONES: [&str; 9] = ["utc", "gmt", "cet", "cest", "est", "edt", "pst", "pdt", "bst"];
const DAYS: [&str; 9] = [
    "today",
    "tomorrow",
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
];

/// A time that a reply names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Promise {
    /// When to remind the person.
    pub remind_at: Timestamp,
    /// It reads like a promise of theirs, and not like any other time.
    pub is_mine: bool,
}

/// The first promise in a reply, or else the first time that is still to come.
pub fn promise(text: &str, now: &ZonedDateTime, morning: Time) -> Option<Promise> {
    let text = text.to_lowercase().replace('’', "'").replace(". ", "\n").replace(" but ", "\n");
    let found: Vec<_> =
        text.split(['!', '?', '\n']).filter_map(|it| read(it, now, morning)).collect();
    found.iter().find(|it| it.is_mine).or(found.first()).copied()
}

/// Reads one sentence. When a part of its time makes no sense, there is none: a wrong day is
/// worse than no reminder.
fn read(sentence: &str, now: &ZonedDateTime, morning: Time) -> Option<Promise> {
    let mut words: Vec<String> = Vec::new();
    for word in sentence.split_whitespace() {
        let word = word.trim_matches(|c: char| !c.is_alphanumeric());
        let is_number = |it: &String| it.starts_with(|c: char| c.is_ascii_digit());
        match words.last_mut() {
            // `9:30 am` is one time.
            Some(last) if matches!(word, "am" | "pm") && is_number(last) => last.push_str(word),
            _ => words.push(word.to_owned()),
        }
    }
    let has = |list: &[&str]| words.iter().any(|word| list.contains(&word.as_str()));
    if has(&OTHER) || has(&ZONES) || sentence.contains("end of") {
        return None;
    }

    let times: Vec<_> = (0..words.len()).filter(|at| is_time(&words[*at])).collect();
    let is_deadline =
        |at: &&usize| **at > 0 && matches!(words[**at - 1].as_str(), "by" | "before" | "until");
    let time = times.iter().find(is_deadline).or(times.first()).map(|at| words[*at].as_str());
    // "5pm London time" is another 5pm.
    let after = times.first().map_or(&[][..], |at| &words[at + 1..words.len().min(at + 3)]);
    if after.iter().any(|word| word == "time") {
        return None;
    }
    let day = words.iter().find(|word| DAYS.contains(&word.as_str())).cloned();
    let date = words.windows(2).find_map(|pair| {
        let day = |word: &str| {
            let number = word.trim_end_matches(char::is_alphabetic);
            number.parse::<u8>().ok().filter(|_| word.len() <= 4).map(|_| number.to_owned())
        };
        let (number, month) = match (day(&pair[0]), day(&pair[1])) {
            (Some(number), None) => (number, &pair[1]),
            (None, Some(number)) => (number, &pair[0]),
            _ => return None,
        };
        clock::is_month(month).then(|| format!("{number} {month}"))
    });
    if let (Some(date), Some(day)) = (&date, &day) {
        let at = clock::parse_moment(date, now, morning).ok()?;
        let weekday = at.to_zoned_datetime(now.time_zone().clone()).strftime("%A").to_string();
        if day.ends_with("day") && *day != "today" && *day != weekday.to_lowercase() {
            return None;
        }
    }
    let moment = match (date.or(day), time) {
        (Some(day), Some(time)) => format!("{day} {time}"),
        (Some(day), None) => day,
        (None, time) => time?.to_owned(),
    };
    let at = clock::parse_moment(&moment, now, morning).ok()?;
    let has_room = at.duration_since(now.timestamp()) > BEFORE * 2;
    Some(Promise {
        remind_at: if time.is_some() && has_room { at - BEFORE } else { at },
        is_mine: MINE.iter().any(|it| sentence.contains(it))
            && !NOT.iter().any(|it| sentence.contains(it)),
    })
}

/// Whether a word can only be a time: `noon`, `17:30` or `5pm`. A wrong one such as `25:00`
/// counts too.
fn is_time(word: &str) -> bool {
    let is_clock = |it: &str| {
        it.starts_with(|c: char| c.is_ascii_digit())
            && it.chars().all(|c| c.is_ascii_digit() || matches!(c, ':' | '.'))
    };
    let half = word.strip_suffix("pm").or_else(|| word.strip_suffix("am"));
    word == "noon" || half.is_some_and(is_clock) || word.contains(':') && is_clock(word)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_promise_of_mine_is_marked_and_a_wrong_day_is_none() {
        // A Wednesday.
        let now: ZonedDateTime = "2026-03-04T10:00[UTC]".parse().expect("time");
        let read = |text| {
            let found = promise(text, &now, Time::constant(9, 0, 0, 0))?;
            Some((clock::moment(found.remind_at, &now), found.is_mine))
        };
        for (text, at, is_mine) in [
            ("I'll check the code and tell you by noon.", "today 11:30", true),
            ("I will have it by noon on Monday", "Mon 11:30", true),
            ("You’ll get it on 5 March at 10:00", "tomorrow 09:30", true),
            ("I'll do it by 9:30 am tomorrow", "tomorrow 09:00", true),
            ("Yes, 15:00 is fine, I'll have it on staging by 20:00", "today 19:30", true),
            ("The sale ends Friday. I'll send it tomorrow.", "tomorrow 09:00", true),
            ("I'll do it by 10:20", "today 10:20", true),
            ("Not by noon, but I'll tell you by 15:00 tomorrow", "tomorrow 14:30", true),
            ("I won't make it today, but I'll have it by Friday", "Fri 09:00", true),
            ("I'll do it on thursday 5 march by noon", "tomorrow 11:30", true),
            ("I can't do it by 20:00, sorry", "today 19:30", false),
            ("Please send me the list by 20:00", "today 19:30", false),
        ] {
            assert_eq!(read(text), Some((at.to_owned(), is_mine)), "{text}");
        }
        for text in [
            "The voucher wins",
            "Fixed since yesterday at 21:00",
            "It was live by 9:00 this morning",
            "I'll have it on 31 february by noon",
            "I'll do it friday by 25:00",
            "I'll send it by 5pm CET",
            "I'll send it by 5pm London time",
            "I'll do it by monday 5 march 15:00",
            "I'll do it by end of day tomorrow",
            "Tom sat in 3 days",
        ] {
            assert_eq!(read(text), None, "{text}");
        }
    }
}
