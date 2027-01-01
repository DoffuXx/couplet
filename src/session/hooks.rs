//! What a running session reports about itself.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::claude::{brief, describe_work};
use crate::config::Config;
use crate::error::Result;
use crate::inbox::{ActivityKind, Draft, DraftOrigin, Item, LogKind, SessionStatus, Store};
use crate::paths::Paths;
use crate::process::output_within;
use crate::text;

/// Length of the last answer that the inbox shows.
const LAST_WORDS_CHARS: usize = 600;

/// How long git may take. Claude Code waits for this hook.
const GIT_LIMIT: Duration = Duration::from_secs(2);

/// The fields of a hook event that matter here.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Event {
    session_id: String,
    hook_event_name: String,
    source: String,
    notification_type: String,
    last_assistant_message: String,
    prompt: String,
    cwd: PathBuf,
    tool_name: String,
    tool_input: Value,
}

/// What came of an event.
#[derive(Debug, Default, PartialEq)]
pub struct Report {
    /// JSON for Claude Code, when there is something to tell Claude.
    pub answer: Option<Value>,
    /// The item, when its session just started to wait for the person.
    pub waits: Option<Item>,
}

/// Environment variable that names the item in every session this app starts.
pub(super) const ITEM_VARIABLE: &str = "COUPLET_ITEM";

/// Reads one event from Claude Code and updates the item it belongs to.
pub fn report(paths: &Paths, input: impl Read) -> Result<Report> {
    let event: Event = serde_json::from_reader(input)?;
    // A mistake in the settings must not stop a session.
    let config = Config::load(&paths.config_file()).unwrap_or_default();
    let store = Store::open(&paths.database())?.with_journal(config.markdown_folder());
    let item_id = std::env::var(ITEM_VARIABLE).ok().and_then(|id| id.parse().ok());
    handle(&store, &event, item_id)
}

/// Finds the item of a session.
///
/// A session gets an ID that is new to us when Claude Code picks it in the background,
/// after `/clear`, and after `/resume` with another conversation. The item follows it.
fn item_of(store: &Store, event: &Event, item_id: Option<i64>) -> Result<Option<Item>> {
    let known = store.item_of_session(&event.session_id)?;
    match item_id {
        Some(id) if known.is_none() && event.hook_event_name == "SessionStart" => {
            store.change(id, |item| {
                if let Some(session) = &mut item.session {
                    session.id.clone_from(&event.session_id);
                }
            })
        }
        _ => Ok(known),
    }
}

fn handle(store: &Store, event: &Event, item_id: Option<i64>) -> Result<Report> {
    // Sessions that the user started from inside this one are none of our business.
    let Some(item) = item_of(store, event, item_id)? else {
        return Ok(Report::default());
    };
    let before = item.session.as_ref().map(|session| session.status);
    if event.hook_event_name == "PreToolUse" {
        note_work(store, &item, event)?;
        return Ok(Report::default());
    }
    let status = next_status(event, before);
    if status == before && event.hook_event_name == "PostToolUse" {
        return Ok(Report::default());
    }

    let told_until = item.session.as_ref().map(|session| session.told_until).unwrap_or_default();
    let newest = item.newest();
    let context = match event.hook_event_name.as_str() {
        // Also after a resume, a clear and a compaction, when Claude knows less than before.
        "SessionStart" => Some(brief::render(&item)),
        "UserPromptSubmit" => brief::news(&item, told_until),
        _ => None,
    };
    let is_turn_over = event.hook_event_name == "Stop";
    let (words, reply) = brief::split_reply(&event.last_assistant_message);
    // Opening a session is not work yet. Saying something in it is.
    let opening = item.session.as_ref().map(|session| session.opening.trim()).unwrap_or_default();
    let is_ours = !opening.is_empty() && event.prompt.trim() == opening;
    let is_work = event.hook_event_name == "UserPromptSubmit" && !is_ours;
    let log: &[LogKind] = if is_work { &[LogKind::Session] } else { &[] };
    // Asked before the database is locked, because git can take a moment.
    let uncommitted = if is_turn_over { changes_in(&event.cwd) } else { None };
    let changed = store.change_and_log(item.id, log, |item| {
        if let Some(text) = reply.filter(|_| is_turn_over) {
            let is_their_own = |draft: &Draft| draft.origin == DraftOrigin::You;
            if item.draft.as_ref().is_some_and(is_their_own) || item.sending_since.is_some() {
                item.note = "Claude wrote a reply too. Yours was kept".into();
            } else {
                item.draft =
                    Some(Draft { text, origin: DraftOrigin::Session, knows_until: told_until });
            }
        }
        if let Some(session) = &mut item.session {
            session.status = status.unwrap_or(session.status);
            if event.hook_event_name != "Notification" {
                session.doing.clear();
            }
            if is_work {
                session.used_at = Timestamp::now();
            }
            if context.is_some() {
                session.told_until = newest;
            }
            if is_turn_over {
                session.last_words = text::truncate(&text::sanitize(&words), LAST_WORDS_CHARS);
                session.changes = uncommitted.unwrap_or_default();
            }
        }
    })?;
    let waits = status == Some(SessionStatus::NeedsYou) || is_turn_over;
    let answer = context.map(|text| {
        json!({
            "hookSpecificOutput": {
                "hookEventName": event.hook_event_name,
                "additionalContext": text,
            }
        })
    });
    Ok(Report { answer, waits: changed.filter(|_| waits && before != status) })
}

/// What is not committed in a folder, as `3 files, +40 -2`. Nothing when that is not known or
/// when there is nothing. New files count too, though git knows no lines of them.
fn changes_in(folder: &Path) -> Option<String> {
    let git = |args: &[&str]| {
        let mut command = Command::new("git");
        command.arg("-C").arg(folder).args(args);
        let output = output_within(&mut command, GIT_LIMIT).ok()?;
        output.status.success().then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    };
    if !folder.is_absolute() {
        return None;
    }
    let files = git(&["status", "--porcelain"])?.lines().count();
    let numbers = git(&["diff", "HEAD", "--numstat"]).unwrap_or_default();
    let sum = |column: usize| {
        numbers
            .lines()
            .filter_map(|line| line.split('\t').nth(column)?.parse::<usize>().ok())
            .sum::<usize>()
    };
    let word = if files == 1 { "file" } else { "files" };
    (files > 0).then(|| format!("{files} {word}, +{} -{}", sum(0), sum(1)))
}

/// Shows which tool a session uses. This report is not waited for, so it can come late, when
/// the turn is already over.
fn note_work(store: &Store, item: &Item, event: &Event) -> Result<()> {
    let is_at_work = |status| matches!(status, SessionStatus::Working | SessionStatus::NeedsYou);
    if !item.session.as_ref().is_some_and(|session| is_at_work(session.status)) {
        return Ok(());
    }
    let work = describe_work(&event.tool_name, &event.tool_input);
    store.add_activity(ActivityKind::Session, &item.short_name(), &work)?;
    store.change(item.id, |item| {
        if let Some(session) = item.session.as_mut().filter(|it| is_at_work(it.status)) {
            session.doing = work;
        }
    })?;
    Ok(())
}

/// The status after an event, or the old one when the event says nothing about it.
fn next_status(event: &Event, before: Option<SessionStatus>) -> Option<SessionStatus> {
    match event.hook_event_name.as_str() {
        "SessionStart" if event.source != "compact" => Some(SessionStatus::YourTurn),
        "UserPromptSubmit" => Some(SessionStatus::Working),
        // A tool that ran means that the question was answered. This report is not waited
        // for, so it can come late, when the turn is already over.
        "PostToolUse" if before == Some(SessionStatus::NeedsYou) => Some(SessionStatus::Working),
        "PermissionRequest" => Some(SessionStatus::NeedsYou),
        "Notification" => match event.notification_type.as_str() {
            "permission_prompt" | "elicitation_dialog" => Some(SessionStatus::NeedsYou),
            _ => before,
        },
        "Stop" => Some(SessionStatus::YourTurn),
        "SessionEnd" => Some(SessionStatus::Closed),
        _ => before,
    }
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;

    use super::*;
    use crate::inbox::{Kind, Message, Session};

    fn at(second: i64) -> Timestamp {
        Timestamp::from_second(second).expect("time")
    }

    /// An item whose session knows everything until second 10, and one message at `news`.
    fn setup(news: i64) -> Store {
        let store = Store::in_memory().expect("store");
        let mut item = Item::new("slack", "1", "Title", Kind::Mention, at(0));
        item.messages.push(Message {
            from: "Sam".into(),
            at: at(news),
            text: "hello".into(),
            mine: false,
            asks_me: true,
        });
        item.session = Some(Session {
            told_until: at(10),
            ..Session::new("s1".into(), "/work".into(), at(10))
        });
        store.merge(item).expect("merge");
        store
    }

    fn event(name: &str) -> Event {
        Event { session_id: "s1".into(), hook_event_name: name.into(), ..Event::default() }
    }

    fn status(store: &Store) -> SessionStatus {
        let item = store.item_of_session("s1").expect("query").expect("item");
        item.session.expect("session").status
    }

    #[test]
    fn a_session_goes_through_its_states() {
        let store = setup(1);
        for (name, expected, asks) in [
            ("SessionStart", SessionStatus::YourTurn, false),
            ("UserPromptSubmit", SessionStatus::Working, false),
            ("PermissionRequest", SessionStatus::NeedsYou, true),
            ("PermissionRequest", SessionStatus::NeedsYou, false),
            ("PostToolUse", SessionStatus::Working, false),
            ("Stop", SessionStatus::YourTurn, true),
            ("SessionEnd", SessionStatus::Closed, false),
        ] {
            let report = handle(&store, &event(name), None).expect("report");
            assert_eq!((status(&store), report.waits.is_some()), (expected, asks), "{name}");
        }
    }

    #[test]
    fn the_tool_that_claude_uses_shows_until_the_turn_is_over() {
        let store = setup(1);
        let edit = Event {
            tool_name: "Edit".into(),
            tool_input: json!({ "file_path": "/shop/header.css" }),
            ..event("PreToolUse")
        };
        let doing = || {
            let item = store.item_of_session("s1").expect("query").expect("item");
            item.session.expect("session").doing
        };
        handle(&store, &event("UserPromptSubmit"), None).expect("report");
        handle(&store, &edit, None).expect("report");
        assert_eq!(doing(), "Edits header.css");
        handle(&store, &event("Stop"), None).expect("report");
        assert_eq!(doing(), "");
        handle(&store, &edit, None).expect("report");
        assert_eq!(doing(), "", "a late report changes nothing");
        assert_eq!(store.activity(10).expect("log").len(), 1);
    }

    #[test]
    fn what_a_session_left_uncommitted_is_counted() {
        let dir = tempfile::tempdir().expect("a folder");
        let git = |args: &[&str]| {
            let who = ["-c", "user.name=a", "-c", "user.email=a@example.com"];
            let mut command = Command::new("git");
            command.arg("-C").arg(dir.path()).args(who).args(args);
            assert!(command.output().expect("git runs").status.success(), "{args:?}");
        };
        git(&["init", "-q"]);
        assert_eq!(changes_in(dir.path()), None);
        std::fs::write(dir.path().join("a"), "1\n2\n").expect("written");
        git(&["add", "a"]);
        git(&["commit", "-qm", "a"]);
        std::fs::write(dir.path().join("a"), "1\n3\n4\n").expect("written");
        std::fs::write(dir.path().join("b"), "new\n").expect("written");
        assert_eq!(changes_in(dir.path()).as_deref(), Some("2 files, +2 -1"));
        assert_eq!(changes_in(Path::new("")), None);
    }

    #[test]
    fn a_session_starts_with_the_whole_item() {
        let store = setup(1);
        let answer = handle(&store, &event("SessionStart"), None).expect("report").answer;
        let output = &answer.expect("answer")["hookSpecificOutput"];
        assert_eq!(output["hookEventName"], "SessionStart");
        assert!(output["additionalContext"].as_str().is_some_and(|text| text.contains("# Title")));
    }

    #[test]
    fn claude_hears_about_new_messages_once() {
        let store = setup(15);
        let prompt = event("UserPromptSubmit");
        let first = handle(&store, &prompt, None).expect("report");
        let text = first.answer.expect("news").to_string();
        assert!(text.contains("> hello"), "{text}");
        let second = handle(&store, &prompt, None).expect("report");
        assert_eq!(second.answer, None);

        // Written at 16, but only found by a check after Claude heard the news above.
        let mut late = store.item_of_session("s1").expect("query").expect("item");
        late.messages.push(Message { at: at(16), text: "late".into(), ..late.messages[0].clone() });
        store.change(late.id, |item| item.messages = late.messages).expect("change");
        let third = handle(&store, &prompt, None).expect("report");
        assert!(third.answer.expect("news").to_string().contains("> late"));
    }

    #[test]
    fn a_reply_from_the_session_lands_in_the_inbox() {
        let store = setup(1);
        let words = "Done.\n\n```reply\nIt is live.\n```";
        let stop = Event { last_assistant_message: words.into(), ..event("Stop") };
        let report = handle(&store, &stop, None).expect("report");
        let draft = report.waits.expect("item").draft.expect("draft");
        assert_eq!((draft.text.as_str(), draft.origin), ("It is live.", DraftOrigin::Session));
    }

    #[test]
    fn an_item_follows_its_session_to_a_new_id() {
        let store = setup(1);
        let id = store.item_of_session("s1").expect("query").expect("item").id;
        let clear = Event { session_id: "s2".into(), ..event("SessionStart") };
        let report = handle(&store, &clear, Some(id)).expect("report");
        assert!(report.answer.is_some(), "after /clear, Claude needs the item again");
        assert_eq!(store.item_of_session("s2").expect("query").map(|item| item.id), Some(id));
    }

    #[test]
    fn only_real_prompts_count_as_work() {
        let store = setup(1);
        let item = store.item_of_session("s1").expect("query").expect("item");
        let opening = |item: &mut Item| {
            item.session.as_mut().expect("a session").opening = "Look at it".into();
        };
        store.change(item.id, opening).expect("changed");
        for prompt in ["Look at it", "Go on"] {
            let event = Event { prompt: prompt.into(), ..event("UserPromptSubmit") };
            handle(&store, &event, None).expect("report");
        }
        let log = store.log_since(Timestamp::UNIX_EPOCH).expect("log");
        assert_eq!(log.iter().filter(|entry| entry.kind == LogKind::Session).count(), 1);
    }

    #[test]
    fn unknown_sessions_are_ignored() {
        let store = setup(1);
        let stranger = Event { session_id: "other".into(), ..event("Stop") };
        assert_eq!(handle(&store, &stranger, None).expect("report"), Report::default());
        assert_eq!(status(&store), SessionStatus::Starting);
    }
}
