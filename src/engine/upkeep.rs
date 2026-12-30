//! Keeps the inbox honest: wakes items whose time has come, and notices sessions that
//! ended without saying so.

use std::fs;
use std::time::Duration;

use jiff::{SignedDuration, Timestamp};

use crate::config::Config;
use crate::error::Result;
use crate::inbox::{Item, SessionStatus, State};
use crate::paths::Paths;
use crate::process::is_running;
use crate::workspace::Workspace;

/// A session that was just opened may not be listed yet.
const GRACE: SignedDuration = SignedDuration::from_mins(1);

/// Every run without a person has ended by then.
const RUN_IS_OVER: Duration = Duration::from_hours(24);

/// Nobody goes on with a reply that was left in an editor this long ago.
const WORDS_ARE_OLD: Duration = Duration::from_hours(24 * 30);

/// Brings back items that were snoozed or got no reply.
pub(super) fn wake(workspace: &Workspace, now: Timestamp) -> Result<Vec<Item>> {
    let days = workspace.config.follow_up_days;
    let mut woke = Vec::new();
    for item in workspace.store.items()? {
        if reason_to_wake(&item, days, now).is_none() {
            continue;
        }
        let mut is_awake = false;
        let item = workspace.store.change(item.id, |item| {
            // It may have changed since the list was read.
            if let Some(reason) = reason_to_wake(item, days, now) {
                item.state = State::Open;
                item.note = reason;
                item.unread = true;
                is_awake = true;
            }
        })?;
        woke.extend(item.filter(|_| is_awake));
    }
    Ok(woke)
}

fn reason_to_wake(item: &Item, follow_up_days: u16, now: Timestamp) -> Option<String> {
    match item.state {
        State::Snoozed { until } if until <= now => Some("Snooze is over".into()),
        State::Waiting { since } if follow_up_days > 0 => {
            let days = now.duration_since(since).as_hours() / 24;
            (days >= i64::from(follow_up_days)).then(|| match days {
                1 => "No reply for a day".into(),
                _ => format!("No reply for {days} days"),
            })
        }
        _ => None,
    }
}

/// Marks sessions as closed when their process is gone.
pub(super) fn close_dead_sessions(workspace: &Workspace, now: Timestamp) -> Result<()> {
    let items = workspace.store.items()?;
    let open: Vec<_> = items
        .iter()
        .filter_map(|item| Some((item.id, item.session.as_ref()?)))
        .filter(|(_, session)| session.status != SessionStatus::Closed)
        .collect();
    let has_unknown = open.iter().any(|(_, session)| session.pid.is_none());
    // Background sessions have no process of ours. Claude Code knows them.
    let listed = if has_unknown { workspace.claude.sessions().ok() } else { None };
    for (id, session) in open {
        let is_alive = match (session.pid, &listed) {
            (Some(pid), _) => is_running(pid),
            (None, Some(listed)) => {
                now.duration_since(session.opened_at) < GRACE
                    || listed.iter().any(|other| other.session_id == session.id)
            }
            (None, None) => true,
        };
        if !is_alive {
            let seen = session.clone();
            workspace.store.change(id, |item| {
                // It may have been opened again since the list was read.
                if let Some(session) = item.session.as_mut().filter(|session| **session == seen) {
                    session.status = SessionStatus::Closed;
                    session.pid = None;
                }
            })?;
        }
    }
    Ok(())
}

/// How long a reply can be on its way. After that, its window must be gone.
pub fn lost_after(config: &Config) -> SignedDuration {
    config.claude.timeout + GRACE
}

/// Removes what is left of runs and editors that were killed. The files can hold the words
/// of a reply.
pub(super) fn remove_old_files(paths: &Paths) {
    for (dir, keep) in [(paths.headless_dir(), RUN_IS_OVER), (paths.replies_dir(), WORDS_ARE_OLD)] {
        for file in fs::read_dir(dir).into_iter().flatten().flatten() {
            let changed = file.metadata().and_then(|data| data.modified()).ok();
            let age = changed.and_then(|at| at.elapsed().ok());
            if age.is_some_and(|age| age > keep) {
                let _ = fs::remove_file(file.path());
            }
        }
    }
}

/// Gives a reply back that was on its way when its inbox was killed.
pub(super) fn release_lost_replies(workspace: &Workspace, now: Timestamp) -> Result<()> {
    let limit = lost_after(&workspace.config);
    let is_lost =
        |item: &Item| item.sending_since.is_some_and(|since| now.duration_since(since) > limit);
    for item in workspace.store.items()?.into_iter().filter(is_lost) {
        workspace.store.change(item.id, |item| {
            if is_lost(item) {
                item.lose_reply();
            }
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inbox::Kind;

    fn hours(hours: i64) -> Timestamp {
        Timestamp::UNIX_EPOCH + SignedDuration::from_hours(hours)
    }

    #[test]
    fn items_wake_when_their_time_has_come() {
        let mut item = Item::new("a", "1", "x", Kind::Mention, hours(0));
        assert_eq!(reason_to_wake(&item, 3, hours(999)), None);
        item.state = State::Snoozed { until: hours(5) };
        assert_eq!(reason_to_wake(&item, 3, hours(4)), None);
        assert!(reason_to_wake(&item, 0, hours(5)).is_some());
        item.state = State::Waiting { since: hours(0) };
        assert_eq!(reason_to_wake(&item, 3, hours(71)), None);
        assert_eq!(reason_to_wake(&item, 3, hours(72)).as_deref(), Some("No reply for 3 days"));
        assert_eq!(reason_to_wake(&item, 0, hours(9999)), None, "0 turns it off");
    }
}
