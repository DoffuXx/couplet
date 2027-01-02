//! The morning brief: what needs the person today, on one page. It comes from the inbox and
//! uses no Claude.

use std::cmp::Reverse;

use jiff::{Timestamp, ZonedDateTime};

use super::item::{Item, State};
use crate::clock;
use crate::text::truncate;

/// Items that the brief numbers. Nobody plans more than that before the first coffee.
const MAX_ASKS: usize = 5;
/// Items in each of the other parts.
const MAX_OTHERS: usize = 3;
/// Characters of a title, so that each line stays one line.
const MAX_TITLE: usize = 60;

/// Something that needs the person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub id: i64,
    pub name: String,
    /// What happened last. Empty when nothing did.
    pub news: String,
    /// The next step.
    pub next: String,
}

/// The brief.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Morning {
    /// Why it can be out of date. Empty when the last check worked.
    pub warning: String,
    /// How the day looks, in one line.
    pub title: String,
    /// What needs the person, the most pressing first.
    pub asks: Vec<Ask>,
    /// How many more there are.
    pub more: usize,
    /// Everything else: the title of a part and its lines.
    pub parts: Vec<(&'static str, Vec<String>)>,
}

/// Puts the brief together.
pub fn morning(items: &[Item], now: &ZonedDateTime) -> Morning {
    let at = now.timestamp();
    let name = |item: &Item| {
        truncate(format!("{} {}", item.reference, item.title).trim_start(), MAX_TITLE)
    };
    // What looks like a scam is no work for the morning. A session waits for its answer
    // wherever its item is.
    let is_asked = |it: &&Item| it.needs_action() || (!it.is_done() && it.session_asks_you());
    let mut asks: Vec<_> =
        items.iter().filter(is_asked).filter(|it| it.triage.warning.is_empty()).collect();
    asks.sort_by_key(|it| {
        (!it.session_asks_you(), !it.is_back(), it.triage.urgency, Reverse(it.asked_at()))
    });
    let count = asks.len();
    let title = match count {
        0 => "Nothing needs you".into(),
        1 => "1 item needs you".into(),
        _ => format!("{count} items need you"),
    };

    let mut waiting: Vec<_> = items
        .iter()
        .filter_map(|item| match item.state {
            State::Waiting { since } => Some((since, item)),
            _ => None,
        })
        .collect();
    waiting.sort_by_key(|(since, _)| *since);
    let waiting = waiting.iter().map(|(since, item)| {
        let who = Some(item.holder()).filter(|who| !who.is_empty()).unwrap_or("Somebody");
        let since = match clock::age(*since, at).as_str() {
            "now" => "since just now".into(),
            age => format!("for {age}"),
        };
        format!("{who} has {}, {since}", name(item))
    });

    let is_today =
        |until: Timestamp| until.to_zoned_datetime(now.time_zone().clone()).date() == now.date();
    let mut back: Vec<_> = items
        .iter()
        .filter_map(|item| match item.state {
            State::Snoozed { until } if is_today(until) => Some((until, item)),
            _ => None,
        })
        .collect();
    back.sort_by_key(|(until, _)| *until);
    let back = back.iter().map(|(until, item)| {
        let until = clock::moment(*until, now);
        format!("{}: {}", until.trim_start_matches("today "), name(item))
    });

    let ready = items.iter().filter(|it| !it.is_done() && it.session_is_your_turn()).map(name);
    // So that the numbers of the inbox and of this page agree.
    let scams = items.iter().filter(|it| it.needs_action() && !it.is_work());
    let scams = scams.map(|it| format!("Looks like a scam, so leave it alone: {}", name(it)));
    let quiet = items.iter().filter(|it| it.state == State::Open && !it.needs_me).count();
    let quiet = match quiet {
        0 => None,
        1 => Some("1 is only good to know".into()),
        count => Some(format!("{count} are only good to know")),
    };
    let parts = [
        ("Claude is ready", some_of(ready)),
        ("Comes back today", some_of(back)),
        ("You wait longest for", some_of(waiting)),
        ("Also in the inbox", some_of(scams.chain(quiet))),
    ];
    Morning {
        warning: String::new(),
        title,
        asks: asks
            .into_iter()
            .take(MAX_ASKS)
            .map(|item| {
                let due = match item.due.as_str() {
                    "" => String::new(),
                    due => format!(" (due {due})"),
                };
                let news = if item.session_waits() { "" } else { &item.note };
                Ask {
                    id: item.id,
                    name: name(item) + &due,
                    news: news.to_owned(),
                    next: item.next_step(),
                }
            })
            .collect(),
        more: count.saturating_sub(MAX_ASKS),
        parts: parts.into_iter().filter(|(_, lines)| !lines.is_empty()).collect(),
    }
}

/// The first lines, and how many more there are.
fn some_of(lines: impl Iterator<Item = String>) -> Vec<String> {
    let mut lines: Vec<_> = lines.collect();
    let more = lines.len().saturating_sub(MAX_OTHERS);
    lines.truncate(MAX_OTHERS);
    if more > 0 {
        lines.push(format!("and {more} more"));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::super::item::{Kind, Urgency};
    use super::*;

    #[test]
    fn the_brief_starts_with_what_presses_most() {
        let now: ZonedDateTime = "2026-03-04T08:30[UTC]".parse().expect("time");
        let at = |text: &str| -> Timestamp { text.parse().expect("time") };
        let item = |id: i64, title: &str| {
            let at = at("2026-03-01T08:00Z");
            Item { id, ..Item::new("a", title, title, Kind::Mention, at) }
        };
        let mut urgent = item(2, "Header");
        urgent.triage.urgency = Urgency::Now;
        urgent.due = "today".into();
        urgent.triage.next_step = "Merge it".into();
        let mut scam = item(3, "Password please");
        scam.triage.warning = "A scam".into();
        let mut back = item(4, "Call the printer");
        back.state = State::Snoozed { until: at("2026-03-04T14:00Z") };
        let mut later = item(5, "Taxes");
        later.state = State::Snoozed { until: at("2026-03-05T14:00Z") };
        let mut theirs = item(6, "Photo storage");
        theirs.state = State::Waiting { since: at("2026-03-02T08:30Z") };
        theirs.waits_on = "Tomasz".into();

        let brief = morning(&[item(1, "Footer"), urgent, scam, back, later, theirs], &now);
        assert_eq!(brief.title, "2 items need you");
        assert_eq!((brief.asks[0].id, brief.asks[0].next.as_str()), (2, "Merge it"));
        assert_eq!((brief.asks[0].name.as_str(), brief.more), ("Header (due today)", 0));
        assert_eq!(
            brief.parts,
            [
                ("Comes back today", vec!["14:00: Call the printer".to_owned()]),
                ("You wait longest for", vec!["Tomasz has Photo storage, for 2d".to_owned()]),
                (
                    "Also in the inbox",
                    vec!["Looks like a scam, so leave it alone: Password please".to_owned()]
                ),
            ]
        );
        assert_eq!(morning(&[], &now).title, "Nothing needs you");
    }
}
