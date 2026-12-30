//! Prints what was done and what is next. It comes from the local log and uses no Claude.

use std::fmt::Write as _;
use std::io::{self, Write as _};

use jiff::civil::Weekday;
use jiff::{Timestamp, ToSpan, ZonedDateTime};

use crate::cli::StandupArgs;
use crate::error::Result;
use crate::inbox::{Item, LogEntry, LogKind, State, Urgency};
use crate::workspace::Workspace;

/// Items in the part about what is next.
const MAX_NEXT: usize = 5;

/// Prints the standup as Markdown, ready to paste.
pub fn standup(workspace: &Workspace, args: &StandupArgs) -> Result<()> {
    let now = ZonedDateTime::now();
    let days = args.days.unwrap_or_else(|| days_back(now.date().weekday()));
    let since = now
        .date()
        .saturating_sub(i64::from(days).days())
        .to_zoned_datetime(now.time_zone().clone())
        .map_or(Timestamp::UNIX_EPOCH, |midnight| midnight.timestamp());
    let log = workspace.store.log_since(since)?;
    let text = render(&log, &workspace.store.items()?);
    write!(io::stdout(), "{}", if text.is_empty() { "Nothing to tell yet\n" } else { &text })?;
    Ok(())
}

/// Back to the last working day. On Monday that is Friday.
fn days_back(today: Weekday) -> u16 {
    match today {
        Weekday::Monday => 3,
        Weekday::Sunday => 2,
        _ => 1,
    }
}

fn render(log: &[LogEntry], items: &[Item]) -> String {
    let mut done: Vec<(String, Vec<&str>)> = Vec::new();
    for entry in log {
        let line = label(&entry.name, &entry.title);
        let what = match entry.kind {
            LogKind::Done => "done",
            LogKind::Closed => "closed in the app",
            LogKind::Replied => "replied",
            LogKind::Session => "worked on it",
            LogKind::Merged => "merged",
        };
        match done.iter_mut().find(|(known, _)| *known == line) {
            Some((_, kinds)) if kinds.contains(&what) => {}
            Some((_, kinds)) => kinds.push(what),
            None => done.push((line, vec![what])),
        }
    }
    let done = done.into_iter().map(|(line, kinds)| format!("{line} ({})", kinds.join(", ")));

    let public = || items.iter().filter(|item| item.is_public());
    let mut next: Vec<_> = public().filter(|item| item.needs_action()).collect();
    next.sort_by_key(|item| (item.triage.urgency, std::cmp::Reverse(item.active_at)));
    let next = next.into_iter().take(MAX_NEXT).map(|item| {
        let mark = if item.triage.urgency == Urgency::Now { " (urgent)" } else { "" };
        format!("{}{mark}", label(&item.reference, &item.title))
    });
    let waiting = public()
        .filter(|item| matches!(item.state, State::Waiting { .. }))
        .map(|item| label(&item.reference, &item.title));

    let mut out = String::new();
    section(&mut out, "Done", done);
    section(&mut out, "Next", next);
    section(&mut out, "Waiting for others", waiting);
    out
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
    use super::*;
    use crate::inbox::Kind;

    #[test]
    fn one_line_per_item_and_no_empty_parts() {
        let entry = |kind| LogEntry {
            at: Timestamp::UNIX_EPOCH,
            kind,
            name: "WEB-1".into(),
            title: "Header".into(),
        };
        let log = [entry(LogKind::Session), entry(LogKind::Replied), entry(LogKind::Replied)];
        let mut item = Item::new("a", "2", "Footer", Kind::Mention, Timestamp::UNIX_EPOCH);
        item.triage.urgency = Urgency::Now;
        assert_eq!(
            render(&log, &[item]),
            "**Done**\n- WEB-1 Header (worked on it, replied)\n\n**Next**\n- Footer (urgent)\n"
        );
    }
}
