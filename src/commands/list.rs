//! Prints the inbox for people, scripts and status lines.

use std::io::{self, Write};

use jiff::Timestamp;

use crate::cli::ListArgs;
use crate::clock;
use crate::engine::items_of_now;
use crate::error::Result;
use crate::inbox::{Item, State, Urgency};
use crate::text::clip;
use crate::workspace::Workspace;

/// Prints the open items, the most urgent first.
pub fn list(workspace: &Workspace, args: &ListArgs) -> Result<()> {
    let mut items = items_of_now(workspace)?;
    let mut out = io::stdout().lock();
    if args.json {
        serde_json::to_writer_pretty(&mut out, &items)?;
        writeln!(out)?;
        return Ok(());
    }
    items.retain(|item| item.state == State::Open);
    items.sort_by_key(|item| {
        (!item.needs_me, item.triage.urgency, std::cmp::Reverse(item.active_at))
    });
    for item in &items {
        let age = clock::age(item.active_at, Timestamp::now());
        let session = item.session.as_ref().map(|session| session.status.label());
        let session = session.map(|status| format!("  [Claude: {status}]")).unwrap_or_default();
        let reference = clip(&item.reference, 12);
        writeln!(out, "{age:>4}  {reference:<12}  {}{session}", item.title)?;
    }
    if items.is_empty() {
        writeln!(out, "Nothing needs you")?;
    }
    Ok(())
}

/// Prints the counts, short enough for a tmux status line. Prints nothing when nothing
/// waits, so the line stays clean.
pub fn status(workspace: &Workspace) -> Result<()> {
    writeln!(io::stdout(), "{}", summary(&items_of_now(workspace)?))?;
    Ok(())
}

/// Only digits and marks, because tmux runs commands it finds in names and texts.
fn summary(items: &[Item]) -> String {
    let count = |mark: &str, is_counted: &dyn Fn(&&Item) -> bool| {
        let count = items.iter().filter(is_counted).count();
        (count > 0).then(|| format!("{mark}{count}"))
    };
    // Each item counts once, so the numbers add up.
    let is_left = |item: &&Item| item.needs_action() && !item.session_waits();
    [
        count("◆", &|item| item.session_asks_you() && !item.is_done()),
        count("●", &|item| item.session_is_your_turn() && !item.is_done()),
        count("!", &|item| is_left(item) && item.triage.urgency == Urgency::Now),
        count("", &|item| is_left(item) && item.triage.urgency != Urgency::Now),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inbox::Kind;

    #[test]
    fn the_status_line_is_short() {
        assert_eq!(summary(&[]), "");
        let item = |urgency| {
            let mut item = Item::new("a", "1", "#(rm -rf x)", Kind::Mention, Timestamp::UNIX_EPOCH);
            item.triage.urgency = urgency;
            item
        };
        assert_eq!(
            summary(&[item(Urgency::Now), item(Urgency::Later), item(Urgency::Today)]),
            "!1 2"
        );
    }
}
