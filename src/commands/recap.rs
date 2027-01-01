//! `couplet recap`: a month in one page of Markdown. It comes from what this app wrote down
//! while the month went by, and uses no Claude.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{self, Write as _};

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan, ZonedDateTime};

use super::usage::UsageReport;
use crate::cli::RecapArgs;
use crate::clock;
use crate::error::{Error, Result};
use crate::inbox::{Item, LogEntry, LogKind, State};
use crate::workspace::Workspace;

/// People that are named.
const MAX_PEOPLE: usize = 8;

/// The heading for finished items without a topic.
const NO_TOPIC: &str = "Everything else";

/// One item, with what happened to it in the month.
struct Worked {
    name: String,
    item: Option<Item>,
    /// When it was finished, if it was.
    done: Option<Date>,
    did: Vec<&'static str>,
}

/// Prints the recap of a month.
pub fn recap(workspace: &Workspace, args: &RecapArgs) -> Result<()> {
    let month = match args.month.as_deref() {
        None => this_month(),
        Some("last") => this_month().saturating_sub(1.month()),
        Some(month) => parse(month)?,
    };
    write!(io::stdout(), "{}", recap_text(workspace, month)?)?;
    Ok(())
}

/// The first day of this month.
pub fn this_month() -> Date {
    ZonedDateTime::now().date().first_of_month()
}

/// Reads a month such as `2026-12`.
fn parse(month: &str) -> Result<Date> {
    format!("{month}-01")
        .parse()
        .map_err(|_| Error::other(format!("`{month}` is no month. Write it like 2026-12, or last")))
}

/// The recap of the month that starts with this day.
pub fn recap_text(workspace: &Workspace, month: Date) -> Result<String> {
    let zone = TimeZone::system();
    let next = month.saturating_add(1.month());
    let [since, until] = [month, next].map(|day| clock::start_of(day, &zone));
    let log: Vec<_> =
        workspace.store.log_since(since)?.into_iter().filter(|entry| entry.at < until).collect();
    let mut items = BTreeMap::new();
    for entry in &log {
        if let Some(item) = workspace.store.item(entry.item_id)? {
            items.insert(entry.item_id, item);
        }
    }
    let last = next.saturating_sub(1.day()).min(ZonedDateTime::now().date());
    let usage = UsageReport::gather(workspace, month, last)?.summary();
    Ok(render(month, &log, &items, usage.as_deref(), &zone))
}

fn render(
    month: Date,
    log: &[LogEntry],
    items: &BTreeMap<i64, Item>,
    usage: Option<&str>,
    zone: &TimeZone,
) -> String {
    let mut out = format!("# {}\n\n", month.strftime("%B %Y"));
    if log.is_empty() {
        out.push_str("Nothing was written down in this month.\n");
        return out;
    }
    let day = |at: Timestamp| at.to_zoned_datetime(zone.clone()).date();
    let worked = worked(log, items, day);
    let finished = worked.values().filter(|it| it.done.is_some()).count();
    let count = |kind: LogKind| log.iter().filter(|entry| entry.kind == kind).count();
    let numbers = [
        (count(LogKind::Arrived), "came in", "came in"),
        (finished, "finished", "finished"),
        (count(LogKind::Replied), "reply sent", "replies sent"),
        (count(LogKind::Merged), "pull request merged", "pull requests merged"),
        (count(LogKind::Session), "Claude session", "Claude sessions"),
    ];
    for (count, one, many) in numbers.into_iter().filter(|(count, ..)| *count > 0) {
        let _ = writeln!(out, "- **{count}** {}", if count == 1 { one } else { many });
    }
    if let Some(usage) = usage {
        let _ = writeln!(out, "- {usage}");
    }
    let mut days = BTreeMap::<Date, usize>::new();
    worked.values().filter_map(|it| it.done).for_each(|day| *days.entry(day).or_default() += 1);
    // The first of two days that are equally busy.
    if let Some((day, count)) = days.iter().rev().max_by_key(|(_, count)| **count)
        && *count > 1
    {
        let _ = writeln!(out, "- Busiest day: {}, with {count} finished", day.strftime("%b %-d"));
    }

    let mut topics = BTreeMap::<&str, Vec<&Worked>>::new();
    for work in worked.values().filter(|it| it.done.is_some()) {
        let topic = work.item.as_ref().map_or("", |item| item.triage.topic.as_str());
        topics.entry(if topic.is_empty() { NO_TOPIC } else { topic }).or_default().push(work);
    }
    // What took most of the month first, and the rest last.
    let mut topics: Vec<_> = topics.into_iter().collect();
    topics.sort_by_key(|(topic, work)| (*topic == NO_TOPIC, std::cmp::Reverse(work.len())));
    if !topics.is_empty() {
        out.push_str("\n## Finished\n");
    }
    let has_topics = topics.iter().any(|(topic, _)| *topic != NO_TOPIC);
    for (topic, mut work) in topics {
        if has_topics {
            let _ = writeln!(out, "\n**{topic}**");
        }
        out.push('\n');
        work.sort_by_key(|it| it.done);
        for work in work {
            let day = work.done.map(|day| day.strftime("%b %-d").to_string()).unwrap_or_default();
            let _ = writeln!(out, "- {day} {}{}", work.name, in_brackets(&work.did));
        }
    }

    let is_going = |it: &&Worked| it.done.is_none() && !it.did.is_empty();
    let mut going = worked.values().filter(is_going).peekable();
    if going.peek().is_some() {
        out.push_str("\n## Worked on, and not finished\n\n");
    }
    for work in going {
        let now = match work.item.as_ref().map(|item| (&item.state, item.holder())) {
            Some((State::Waiting { .. }, holder)) if !holder.is_empty() => {
                format!(", {holder} has it")
            }
            Some((State::Done { .. }, _)) => ", finished since".into(),
            _ => String::new(),
        };
        let _ = writeln!(out, "- {}{}{now}", work.name, in_brackets(&work.did));
    }

    let mut people = BTreeMap::<&str, usize>::new();
    for item in worked.values().filter_map(|it| it.item.as_ref()) {
        if !item.from.is_empty() {
            *people.entry(&item.from).or_default() += 1;
        }
    }
    let mut people: Vec<_> = people.into_iter().collect();
    people.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    if !people.is_empty() {
        let named = people.iter().take(MAX_PEOPLE);
        let named: Vec<_> = named.map(|(name, count)| format!("{name} ({count})")).collect();
        let _ = writeln!(out, "\n## Who needed you\n\n{}", named.join(", "));
    }
    out
}

/// Every item of the log, by its number, so the oldest comes first.
fn worked(
    log: &[LogEntry],
    items: &BTreeMap<i64, Item>,
    day: impl Fn(Timestamp) -> Date,
) -> BTreeMap<i64, Worked> {
    let mut worked = BTreeMap::<i64, Worked>::new();
    for entry in log {
        let item = items.get(&entry.item_id);
        let work = worked.entry(entry.item_id).or_insert_with(|| Worked {
            name: format!("{} {}", entry.name, entry.title).trim().to_owned(),
            item: item.cloned(),
            done: None,
            did: Vec::new(),
        });
        let did = match entry.kind {
            LogKind::Arrived => continue,
            LogKind::Done | LogKind::Closed => {
                // One that was opened again since is not finished.
                let is_open = item.is_some_and(|item| !item.is_done());
                work.done = (!is_open).then(|| day(entry.at));
                continue;
            }
            LogKind::Replied => "replied",
            LogKind::Session => "with Claude",
            LogKind::Merged => "merged",
        };
        if !work.did.contains(&did) {
            work.did.push(did);
        }
    }
    worked
}

fn in_brackets(words: &[&str]) -> String {
    if words.is_empty() { String::new() } else { format!(" ({})", words.join(", ")) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inbox::Kind;

    #[test]
    fn a_month_tells_what_was_finished_what_goes_on_and_for_whom() {
        let at = |day: i64| Timestamp::UNIX_EPOCH + jiff::SignedDuration::from_hours(24 * day);
        let entry = |item_id, kind, day| LogEntry {
            at: at(day),
            kind,
            item_id,
            name: format!("WEB-{item_id}"),
            title: "Header".into(),
        };
        let mut items = BTreeMap::new();
        for id in 1..=2 {
            let mut item = Item::new("a", "1", "Header", Kind::Mention, at(0));
            item.from = "Sam".into();
            item.triage.topic = "Mobile menu".into();
            if id == 1 {
                item.state = State::Done { at: at(3) };
            }
            items.insert(id, item);
        }
        let log = [
            entry(1, LogKind::Arrived, 0),
            entry(1, LogKind::Replied, 1),
            entry(2, LogKind::Session, 2),
            entry(1, LogKind::Done, 3),
            // Its item is gone for good.
            entry(3, LogKind::Closed, 3),
        ];
        let month = jiff::civil::date(1970, 1, 1);
        let text = render(month, &log, &items, Some("12k new tokens"), &TimeZone::UTC);
        assert_eq!(
            text,
            "# January 1970\n\n- **1** came in\n- **2** finished\n- **1** reply sent\n\
             - **1** Claude session\n- 12k new tokens\n- Busiest day: Jan 4, with 2 finished\n\n\
             ## Finished\n\n**Mobile menu**\n\n- Jan 4 WEB-1 Header (replied)\n\n\
             **Everything else**\n\n- Jan 4 WEB-3 Header\n\n\
             ## Worked on, and not finished\n\n- WEB-2 Header (with Claude)\n\n\
             ## Who needed you\n\nSam (2)\n"
        );
        let empty = render(month, &[], &items, None, &TimeZone::UTC);
        assert_eq!(empty, "# January 1970\n\nNothing was written down in this month.\n");
    }

    #[test]
    fn a_month_is_read_as_year_and_month() {
        assert_eq!(parse("2026-12").expect("month"), jiff::civil::date(2026, 12, 1));
        assert!(parse("december").is_err());
    }
}
