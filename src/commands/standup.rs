//! Prints what was done and what is next. It comes from the local log and uses no Claude.

use std::fmt::Write as _;
use std::io::{self, Write as _};

use jiff::civil::Weekday;
use jiff::{ToSpan, ZonedDateTime};

use crate::cli::StandupArgs;
use crate::clock;
use crate::engine::items_of_now;
use crate::error::Result;
use crate::inbox::{Item, LogEntry, LogKind, PullState, State, Urgency};
use crate::workspace::Workspace;

/// What happened to an item that is finished, by the person or in its app.
const DONE: &str = "done";
pub(super) const CLOSED: &str = "closed in its app";

/// Items in the part about what is next.
const MAX_NEXT: usize = 5;

/// Prints the standup as Markdown, ready to paste.
pub fn standup(workspace: &Workspace, args: &StandupArgs) -> Result<()> {
    write!(io::stdout(), "{}", standup_text(workspace, args.days, args.links)?)?;
    Ok(())
}

/// The standup. Without a number of days, it goes back to the last working day.
pub fn standup_text(workspace: &Workspace, days: Option<u16>, has_links: bool) -> Result<String> {
    let now = ZonedDateTime::now();
    let days = days.unwrap_or_else(|| days_back(now.date().weekday()));
    let first = now.date().saturating_sub(i64::from(days).days());
    let since = clock::start_of(first, now.time_zone());
    let log = workspace.store.log_since(since)?;
    let text = render(&log, &items_of_now(workspace)?, has_links);
    Ok(if text.is_empty() { "Nothing to tell yet\n".into() } else { text })
}

/// Back to the last working day. On Monday that is Friday.
fn days_back(today: Weekday) -> u16 {
    match today {
        Weekday::Monday => 3,
        Weekday::Sunday => 2,
        _ => 1,
    }
}

/// One bullet for each item, in the part where it stands now: what is still open is not done,
/// however much was done for it.
fn render(log: &[LogEntry], items: &[Item], has_links: bool) -> String {
    let mut worked: Vec<(&LogEntry, Vec<&str>)> = Vec::new();
    for entry in log {
        let what = match entry.kind {
            LogKind::Done => DONE,
            LogKind::Closed => CLOSED,
            LogKind::Replied => "replied",
            LogKind::Session | LogKind::Step => "worked on it",
            LogKind::Merged => "merged",
            LogKind::Handed => "handed over",
            // Nothing that the person did.
            LogKind::Arrived => continue,
        };
        match worked.iter_mut().find(|(known, _)| known.item_id == entry.item_id) {
            Some((_, kinds)) if kinds.contains(&what) => {}
            Some((_, kinds)) => kinds.push(what),
            None => worked.push((entry, vec![what])),
        }
    }
    // Only for what is open. When it was done in between, that is not so any more.
    let did = |item: &Item| {
        let kinds = worked.iter().find(|(entry, _)| entry.item_id == item.id);
        let kinds = kinds.into_iter().flat_map(|(_, kinds)| kinds).copied();
        kinds.filter(|kind| ![DONE, CLOSED].contains(kind)).collect::<Vec<_>>().join(", ")
    };
    let public = || items.iter().filter(|item| item.is_public());
    let is_left = |item: &&Item| item.is_work();
    let is_waiting = |item: &&Item| matches!(item.state, State::Waiting { .. });

    let done = worked.iter().filter_map(|(entry, kinds)| {
        match items.iter().find(|item| item.id == entry.item_id) {
            Some(item) if is_left(&item) || is_waiting(&item) || !item.is_public() => None,
            // Somebody else finished what was only good to know here.
            Some(item) if !item.needs_me && kinds.iter().all(|kind| *kind == CLOSED) => None,
            Some(item) => Some(bullet(item, has_links, &kinds.join(", "))),
            // An old one that is no longer listed.
            None => Some(format!("{} ({})", label(&entry.name, &entry.title), kinds.join(", "))),
        }
    });
    let mut next: Vec<_> = public().filter(is_left).collect();
    // What was worked on is always told. Of the rest, only what presses most.
    next.sort_by_key(|item| {
        (did(item).is_empty(), item.triage.urgency, std::cmp::Reverse(item.active_at))
    });
    let count = next.iter().filter(|item| !did(item).is_empty()).count().max(MAX_NEXT);
    let next = next.into_iter().take(count).map(|item| {
        let did = did(item);
        let is_urgent = did.is_empty() && item.triage.urgency == Urgency::Now;
        bullet(item, has_links, if is_urgent { "urgent" } else { &did })
    });
    let waiting = public().filter(is_waiting).map(|item| {
        let line = bullet(item, has_links, &did(item));
        if item.holder().is_empty() { line } else { format!("{line}, {} has it", item.holder()) }
    });

    let mut out = String::new();
    section(&mut out, "Done", done);
    section(&mut out, "Next", next);
    section(&mut out, "Waiting for others", waiting);
    out
}

/// `WEB-142 Sticky header, in review, #88 approved (replied)`
fn bullet(item: &Item, has_links: bool, did: &str) -> String {
    let title = if has_links && !item.url.is_empty() {
        // A bracket in a title would end the link early.
        format!("[{}]({})", item.title.replace(['[', ']'], ""), item.url)
    } else {
        item.title.clone()
    };
    let mut line = label(&item.reference, &title);
    if !item.status.is_empty() {
        let _ = write!(line, ", {}", item.status);
    }
    if let Some(pull) = item.pull_requests.last().filter(|it| it.state != PullState::Unknown) {
        let _ = write!(line, ", {} {}", pull.label(), pull.state.label());
    }
    if !did.is_empty() {
        let _ = write!(line, " ({did})");
    }
    line
}

fn section(out: &mut String, title: &str, lines: impl Iterator<Item = String>) {
    let mut lines = lines.peekable();
    if lines.peek().is_none() {
        return;
    }
    if !out.is_empty() {
        out.push('\n');
    }
    let _ = writeln!(out, "**{title}**");
    for line in lines {
        let _ = writeln!(out, "- {line}");
    }
}

fn label(reference: &str, title: &str) -> String {
    if reference.is_empty() { title.to_owned() } else { format!("{reference} {title}") }
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;

    use super::*;
    use crate::inbox::Kind;

    fn item(id: i64, title: &str) -> Item {
        let kind = Kind::Mention;
        Item { id, ..Item::new("a", title, title, kind, Timestamp::UNIX_EPOCH) }
    }

    fn entry(item_id: i64, kind: LogKind) -> LogEntry {
        let (name, title) = ("WEB-1".into(), "Header".into());
        LogEntry { at: Timestamp::UNIX_EPOCH, kind, item_id, name, title }
    }

    #[test]
    fn one_line_per_item_and_no_empty_parts() {
        let log = [LogKind::Session, LogKind::Replied, LogKind::Replied].map(|it| entry(1, it));
        let mut footer = item(2, "Footer");
        footer.triage.urgency = Urgency::Now;
        assert_eq!(
            render(&log, &[footer], false),
            "**Done**\n- WEB-1 Header (worked on it, replied)\n\n**Next**\n- Footer (urgent)\n"
        );
    }

    #[test]
    fn what_is_still_open_is_told_once_with_its_status() {
        let mut header = item(1, "Header");
        header.reference = "WEB-1".into();
        header.status = "in review".into();
        header.url = "https://example.com/1".into();
        let log = [entry(1, LogKind::Replied)];
        assert_eq!(
            render(&log, &[header.clone()], true),
            "**Next**\n- WEB-1 [Header](https://example.com/1), in review (replied)\n"
        );
        header.wait_for("Jonas", None, Timestamp::UNIX_EPOCH);
        assert_eq!(
            render(&log, &[header], false),
            "**Waiting for others**\n- WEB-1 Header, in review (replied), Jonas has it\n"
        );
    }
}
