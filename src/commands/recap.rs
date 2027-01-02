//! `couplet recap`: a month in one page of Markdown. It comes from what this app wrote down
//! while the month went by, and uses no Claude.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::{self, Write as _};

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan, ZonedDateTime};

use super::standup::CLOSED;
use super::usage::UsageReport;
use crate::cli::RecapArgs;
use crate::clock;
use crate::error::{Error, Result};
use crate::inbox::{Item, Kind, LogEntry, LogKind, OwnTab, OwnTabs, State};
use crate::workspace::Workspace;

/// People that are named.
const MAX_PEOPLE: usize = 8;

/// The heading for finished items without a topic.
const NO_TOPIC: &str = "Other work";

/// What the log says about an item that somebody else got.
const HANDED: &str = "handed over";

/// What happened in one month.
#[derive(Default)]
struct Month {
    log: Vec<LogEntry>,
    /// Those of the log that are still there.
    items: BTreeMap<i64, Item>,
    tabs: OwnTabs,
    /// What Claude used. Not for a single tab, because nobody could split it.
    usage: Option<String>,
}

/// One item, with what happened to it in the month.
struct Worked<'a> {
    name: String,
    item: Option<&'a Item>,
    /// The first day that the person did something for it.
    since: Option<Date>,
    /// When it was finished, if it was.
    done: Option<Date>,
    did: Vec<&'static str>,
}

/// The part of the page that a finished item belongs to.
#[derive(PartialEq, Eq, Clone, Copy)]
enum Part {
    Yours,
    /// A note is nobody else's business, so it can be left out when the page goes to somebody.
    Note,
    /// It was only good to know.
    Others,
}

impl Worked<'_> {
    fn part(&self) -> Part {
        match self.item {
            Some(item) if item.kind == Kind::Note => Part::Note,
            Some(item) if !item.needs_me && self.did.iter().all(|did| *did == CLOSED) => {
                Part::Others
            }
            _ => Part::Yours,
        }
    }

    /// `- Dec 25 to Dec 27: WEB-104 Voucher field (replied)`
    fn line(&self) -> String {
        let day = |day: Date| day.strftime("%b %-d").to_string();
        let when = match (self.since, self.done) {
            (Some(since), Some(done)) if since < done => {
                format!("{} to {}: ", day(since), day(done))
            }
            (_, Some(done)) => format!("{}: ", day(done)),
            (_, None) => String::new(),
        };
        format!("- {when}{}{}", self.name, in_brackets(&self.did))
    }
}

/// Prints the recap of a month.
pub fn recap(workspace: &Workspace, args: &RecapArgs) -> Result<()> {
    let month = match args.month.as_deref() {
        None => this_month(),
        Some("last") => this_month().saturating_sub(1.month()),
        Some(month) => parse(month)?,
    };
    write!(
        io::stdout(),
        "{}",
        recap_text(workspace, month, args.tab.as_deref(), args.for_others)?
    )?;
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

/// The recap of the month that starts with this day, for everything or for one own tab. When
/// somebody else reads it, it leaves out notes and what is about Claude.
pub fn recap_text(
    workspace: &Workspace,
    month: Date,
    tab: Option<&str>,
    is_for_others: bool,
) -> Result<String> {
    let zone = TimeZone::system();
    let next = month.saturating_add(1.month());
    let [since, until] = [month, next].map(|day| clock::start_of(day, &zone));
    let tabs = workspace.store.own_tabs()?;
    let tab = tab.map(|name| find_tab(&tabs, name)).transpose()?;
    let mut log = workspace.store.log_since(since)?;
    log.retain(|entry| {
        entry.at < until
            && tab.is_none_or(|tab| tab.items.contains(&entry.item_id))
            && !(is_for_others && entry.kind == LogKind::Session)
    });
    let mut items = BTreeMap::new();
    for entry in &log {
        if let Some(item) = workspace.store.item(entry.item_id)? {
            items.insert(entry.item_id, item);
        }
    }
    if is_for_others {
        log.retain(|it| items.get(&it.item_id).is_none_or(|item| item.kind != Kind::Note));
    }
    let last = next.saturating_sub(1.day()).min(ZonedDateTime::now().date());
    let usage = match tab {
        _ if is_for_others => None,
        Some(_) => None,
        None => UsageReport::gather(workspace, month, last)?.summary(),
    };
    let mut title = month.strftime("%B %Y").to_string();
    if let Some(tab) = tab {
        let _ = write!(title, ", {}", tab.name);
    }
    Ok(render(&title, &Month { log, items, tabs, usage }, &zone))
}

fn find_tab<'a>(tabs: &'a OwnTabs, name: &str) -> Result<&'a OwnTab> {
    let is_named = |tab: &&OwnTab| tab.name.to_lowercase() == name.to_lowercase();
    tabs.tabs.iter().find(is_named).ok_or_else(|| {
        let names: Vec<_> = tabs.tabs.iter().map(|tab| tab.name.as_str()).collect();
        let names = if names.is_empty() { "none yet".into() } else { names.join(", ") };
        Error::other(format!("there is no tab {name}. Your own tabs: {names}"))
    })
}

fn render(title: &str, month: &Month, zone: &TimeZone) -> String {
    let mut out = format!("# {title}\n\n");
    if month.log.is_empty() {
        out.push_str("Nothing was written down in this month.\n");
        return out;
    }
    let worked = worked(month, |at| at.to_zoned_datetime(zone.clone()).date());
    let done = |part| worked.values().filter(move |it| it.done.is_some() && it.part() == part);
    let finished = done(Part::Yours).count() + done(Part::Note).count();
    let was_handed = |it: &&Worked<'_>| it.did.contains(&HANDED);
    let handed = worked.values().filter(was_handed).count();
    let count = |kind: LogKind| month.log.iter().filter(|entry| entry.kind == kind).count();
    let numbers = [
        (count(LogKind::Arrived), "new task came in", "new tasks came in"),
        (finished, "finished", "finished"),
        (count(LogKind::Replied), "reply sent", "replies sent"),
        (handed, "handed to somebody else", "handed to somebody else"),
        (count(LogKind::Merged), "pull request merged", "pull requests merged"),
        (count(LogKind::Session), "Claude session", "Claude sessions"),
    ];
    for (count, one, many) in numbers.into_iter().filter(|(count, ..)| *count > 0) {
        let _ = writeln!(out, "- **{count}** {}", if count == 1 { one } else { many });
    }
    let mut days = BTreeMap::<Date, usize>::new();
    let done_by_you = done(Part::Yours).chain(done(Part::Note));
    done_by_you.filter_map(|it| it.done).for_each(|day| *days.entry(day).or_default() += 1);
    // The first of two days that are equally busy.
    if let Some((day, count)) = days.iter().rev().max_by_key(|(_, count)| **count)
        && *count > 1
    {
        let _ = writeln!(out, "- Busiest day: {}, with {count} finished", day.strftime("%b %-d"));
    }

    push_finished(&mut out, &worked, done(Part::Yours).collect(), month);
    let list = |out: &mut String, title: &str, mut work: Vec<&Worked<'_>>| {
        if !work.is_empty() {
            let _ = writeln!(out, "\n## {title}\n");
            work.sort_by_key(|it| it.done);
            for it in work {
                let _ = writeln!(out, "{}{}", it.line(), now(it));
            }
        }
    };
    let going = || worked.values().filter(|it| it.done.is_none() && !it.did.is_empty());
    list(&mut out, "Worked on, and not finished", going().filter(|it| !was_handed(it)).collect());
    list(&mut out, "Handed to others", going().filter(was_handed).collect());
    list(&mut out, "Your own notes", done(Part::Note).collect());
    list(&mut out, "Finished by others", done(Part::Others).collect());

    let mut people = BTreeMap::<&str, usize>::new();
    for item in worked.values().filter_map(|it| it.item).filter(|item| !item.from.is_empty()) {
        *people.entry(&item.from).or_default() += 1;
    }
    let mut people: Vec<_> = people.into_iter().collect();
    people.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
    if !people.is_empty() {
        let named = people.iter().take(MAX_PEOPLE);
        let named: Vec<_> = named.map(|(name, count)| format!("{name} ({count})")).collect();
        let _ = writeln!(out, "\n## Who needed you\n\n{}", named.join(", "));
    }
    if let Some(usage) = &month.usage {
        let _ = writeln!(out, "\n## What Claude used\n\n{usage}");
    }
    out
}

/// What was finished, by own tab, and by topic for what is in none.
fn push_finished(
    out: &mut String,
    worked: &BTreeMap<i64, Worked<'_>>,
    done: Vec<&Worked<'_>>,
    month: &Month,
) {
    let heading = |work: &Worked<'_>| {
        let item = work.item?;
        // A page about one tab would say its name on every line.
        let is_one_tab = worked.keys().all(|id| month.tabs.of(*id) == month.tabs.of(item.id));
        let tab = month.tabs.of(item.id).filter(|_| !is_one_tab);
        let topic = Some(item.triage.topic.clone()).filter(|topic| !topic.is_empty());
        tab.map(|tab| tab.name.clone()).or(topic)
    };
    let mut groups = BTreeMap::<String, Vec<&Worked<'_>>>::new();
    for work in done {
        groups.entry(heading(work).unwrap_or_else(|| NO_TOPIC.into())).or_default().push(work);
    }
    // What took most of the month first, and the rest last.
    let mut groups: Vec<_> = groups.into_iter().collect();
    groups.sort_by_key(|(name, work)| (name == NO_TOPIC, std::cmp::Reverse(work.len())));
    if !groups.is_empty() {
        out.push_str("\n## Finished\n");
    }
    let has_names = groups.iter().any(|(name, _)| name != NO_TOPIC);
    for (name, mut work) in groups {
        if has_names {
            let _ = writeln!(out, "\n**{name}**");
        }
        out.push('\n');
        work.sort_by_key(|it| it.done);
        for it in work {
            let _ = writeln!(out, "{}", it.line());
        }
    }
}

/// Where an item that was not finished in the month stands now.
fn now(work: &Worked<'_>) -> String {
    match work.item.map(|item| (&item.state, item.holder())) {
        _ if work.done.is_some() => String::new(),
        Some((State::Waiting { .. }, holder)) if !holder.is_empty() => format!(", {holder} has it"),
        Some((State::Done { .. }, _)) => ", finished later".into(),
        _ => String::new(),
    }
}

/// Every item of the log, by its number, so the oldest comes first.
fn worked(month: &Month, day: impl Fn(Timestamp) -> Date) -> BTreeMap<i64, Worked<'_>> {
    let mut worked = BTreeMap::<i64, Worked<'_>>::new();
    for entry in &month.log {
        let item = month.items.get(&entry.item_id);
        let work = worked.entry(entry.item_id).or_insert_with(|| Worked {
            name: format!("{} {}", entry.name, entry.title).trim().to_owned(),
            item,
            since: None,
            done: None,
            did: Vec::new(),
        });
        // One that was opened again since is not finished.
        let is_open = item.is_some_and(|item| !item.is_done());
        let did = match entry.kind {
            LogKind::Arrived => continue,
            LogKind::Done | LogKind::Closed if is_open => continue,
            LogKind::Done => {
                work.done = Some(day(entry.at));
                continue;
            }
            LogKind::Closed => {
                work.done = Some(day(entry.at));
                CLOSED
            }
            LogKind::Replied => "replied",
            LogKind::Session => "with Claude",
            LogKind::Step => "worked on its steps",
            LogKind::Merged => "merged",
            LogKind::Handed => HANDED,
        };
        if entry.kind != LogKind::Closed {
            work.since.get_or_insert_with(|| day(entry.at));
        }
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
        for id in [1, 2, 5] {
            let mut item = Item::new("a", "1", "Header", Kind::Mention, at(0));
            item.from = "Sam".into();
            (item.triage.topic, item.needs_me) = ("Mobile menu".into(), true);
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
        let mut note = Item::new("note", "4", "Call", Kind::Note, at(0));
        note.state = State::Done { at: at(3) };
        items.insert(4, note);
        let handed = items.get_mut(&5).expect("an item");
        handed.wait_for("Jonas", None, at(2));
        let more = [entry(4, LogKind::Done, 3), entry(5, LogKind::Handed, 2)];
        let log = [&log[..], &more].concat();
        let tabs = OwnTabs::default();
        let usage = Some("12k new tokens".into());
        let month = Month { log, items, tabs, usage };
        assert_eq!(
            render("January 1970", &month, &TimeZone::UTC),
            "# January 1970\n\n- **1** new task came in\n- **3** finished\n- **1** reply sent\n\
             - **1** handed to somebody else\n\
             - **1** Claude session\n- Busiest day: Jan 4, with 3 finished\n\n\
             ## Finished\n\n**Mobile menu**\n\n- Jan 2 to Jan 4: WEB-1 Header (replied)\n\n\
             **Other work**\n\n- Jan 4: WEB-3 Header (closed in its app)\n\n\
             ## Worked on, and not finished\n\n- WEB-2 Header (with Claude)\n\n\
             ## Handed to others\n\n- WEB-5 Header (handed over), Jonas has it\n\n\
             ## Your own notes\n\n- Jan 4: WEB-4 Header\n\n\
             ## Who needed you\n\nSam (3)\n\n## What Claude used\n\n12k new tokens\n"
        );
        let empty = render("January 1970", &Month::default(), &TimeZone::UTC);
        assert_eq!(empty, "# January 1970\n\nNothing was written down in this month.\n");
    }

    #[test]
    fn a_month_is_read_as_year_and_month() {
        assert_eq!(parse("2026-12").expect("month"), jiff::civil::date(2026, 12, 1));
        assert!(parse("december").is_err());
    }
}
