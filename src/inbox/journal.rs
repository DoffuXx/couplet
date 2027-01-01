//! One Markdown file for each item, for people who want to read later what happened, or to
//! have it outside of this app. It is off until the settings name a folder.
//!
//! A file only ever grows: every change adds a part with its date and time. The database stays
//! the only thing that Couplet reads.

use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::item::{Item, Message, PullState, State};
use crate::paths::create_private_dir;
use crate::text;

/// Longest name of a file, without its number.
const MAX_NAME_CHARS: usize = 50;

/// The folder with the files.
#[derive(Debug, Clone)]
pub struct Journal {
    folder: PathBuf,
}

/// Something that happened to an item.
#[derive(Debug, PartialEq, Eq)]
struct Entry {
    at: Timestamp,
    title: String,
    /// Words of a person or of Claude. They are quoted.
    words: String,
}

impl Journal {
    /// Files go into this folder. It is made with the first one.
    pub fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    /// Writes down what changed. A file that can't be written must not stop the inbox, and
    /// `couplet doctor` tells about it.
    pub(super) fn note(&self, before: Option<&Item>, after: &Item) {
        let known = self.find(after.id);
        // An item that is older than its file starts with all of its conversation.
        let before = before.filter(|_| known.is_some());
        let entries = changes(before, after, Timestamp::now());
        if entries.is_empty() {
            return;
        }
        let mut text = if known.is_some() { String::new() } else { head(after) };
        for entry in &entries {
            write_entry(&mut text, entry, &TimeZone::system());
        }
        let _ = self.append(&known.unwrap_or_else(|| self.folder.join(file_name(after))), &text);
    }

    /// Writes down an item as it is, unless it has a file.
    pub(super) fn start(&self, item: &Item) {
        self.note(Some(item), item);
    }

    /// Deletes the file of an item.
    pub(super) fn forget(&self, id: i64) -> std::io::Result<()> {
        self.find(id).map_or(Ok(()), fs::remove_file)
    }

    /// Whether files can be written there, for the doctor.
    pub fn test(&self) -> crate::error::Result<()> {
        self.make_folder()?;
        let file = self.folder.join(format!(".couplet-{}", uuid::Uuid::new_v4()));
        fs::write(&file, "")?;
        fs::remove_file(file)?;
        Ok(())
    }

    /// One that is there already belongs to the person, so who can open it stays as it is.
    fn make_folder(&self) -> crate::error::Result<()> {
        if self.folder.is_dir() { Ok(()) } else { create_private_dir(&self.folder) }
    }

    fn append(&self, file: &Path, text: &str) -> crate::error::Result<()> {
        self.make_folder()?;
        // Only the owner may read what other people wrote.
        let mut file = OpenOptions::new().append(true).create(true).mode(0o600).open(file)?;
        file.write_all(text.as_bytes())?;
        Ok(())
    }

    /// The file of an item, whatever the item was called when the file was made.
    fn find(&self, id: i64) -> Option<PathBuf> {
        let start = format!("{id:04}-");
        fs::read_dir(&self.folder).ok()?.flatten().map(|file| file.path()).find(|file| {
            let name = file.file_name().and_then(|name| name.to_str()).unwrap_or_default();
            name.starts_with(&start) && file.extension().is_some_and(|end| end == "md")
        })
    }
}

/// `0012-web-142-sticky-header.md`. The number keeps two items with one title apart.
fn file_name(item: &Item) -> String {
    let name = text::slug(&format!("{} {}", item.reference, item.title), MAX_NAME_CHARS);
    format!("{:04}-{name}.md", item.id)
}

/// The start of a file: what the item is, and what Claude made of it.
fn head(item: &Item) -> String {
    let mut out = String::new();
    let title = text::single_line(&format!("{} {}", item.reference, item.title));
    let _ = writeln!(out, "# {}\n", title.trim());
    let facts = [
        ("App", &item.source),
        ("Place", &item.place),
        ("From", &item.from),
        ("Status", &item.status),
        ("Due", &item.due),
        ("Link", &item.url),
        ("Topic", &item.triage.topic),
        ("Why", &item.triage.why),
        ("Next", &item.triage.next_step),
    ];
    for (name, fact) in facts.into_iter().filter(|(_, fact)| !fact.is_empty()) {
        let _ = writeln!(out, "- {name}: {}", text::single_line(fact));
    }
    for step in &item.triage.steps {
        let _ = writeln!(out, "- [{}] {}", if step.done { 'x' } else { ' ' }, step.text);
    }
    out
}

fn write_entry(out: &mut String, entry: &Entry, zone: &TimeZone) {
    let at = entry.at.to_zoned_datetime(zone.clone()).strftime("%Y-%m-%d %H:%M");
    let _ = writeln!(out, "\n## {at} · {}", text::single_line(&entry.title));
    if !entry.words.is_empty() {
        out.push('\n');
    }
    for line in entry.words.lines() {
        // In a quote, a line of somebody else can't look like a part of this file.
        let _ = writeln!(out, "{}", format!("> {line}").trim_end());
    }
}

/// What differs between two versions of an item, oldest first. Without an older one, that is
/// how it came in, and its conversation.
fn changes(before: Option<&Item>, after: &Item, now: Timestamp) -> Vec<Entry> {
    let entry = |title: String| Entry { at: now, title, words: String::new() };
    let mut entries: Vec<_> = after
        .messages
        .iter()
        .filter(|message| !before.is_some_and(|it| has_message(it, message)))
        .map(|message| {
            let who = if message.mine { "You" } else { message.from.as_str() };
            Entry {
                at: message.at,
                title: format!("{who} wrote"),
                words: text::sanitize(&message.text),
            }
        })
        .collect();
    entries.sort_by_key(|entry| entry.at);

    let Some(before) = before else {
        entries.push(entry(format!("In the inbox: {}", after.headline())));
        if after.state != State::Open {
            entries.push(entry(state(after)));
        }
        return entries;
    };
    if before.status != after.status && !after.status.is_empty() {
        entries.push(entry(format!("Status: {}", after.status)));
    }
    for pull in after.pull_requests.iter().filter(|pull| pull.state != PullState::Unknown) {
        let old = before.pull_requests.iter().find(|old| old.url == pull.url);
        if old.is_none_or(|old| old.state != pull.state) {
            entries.push(entry(format!("Pull request {} {}", pull.label(), pull.state.label())));
        }
    }
    for step in after.triage.steps.iter().filter(|step| step.done) {
        if before.triage.steps.iter().any(|old| old.text == step.text && !old.done) {
            entries.push(entry(format!("Step done: {}", step.text)));
        }
    }
    match (&before.session, &after.session) {
        (None, Some(session)) => {
            let folder = session.folder.display();
            entries.push(entry(format!("Claude session started in {folder}")));
        }
        (Some(old), Some(new))
            if old.last_words != new.last_words && !new.last_words.is_empty() =>
        {
            let words = text::sanitize(&new.last_words);
            entries.push(Entry { at: now, title: "Claude said".into(), words });
        }
        _ => {}
    }
    if before.state != after.state {
        entries.push(entry(state(after)));
    }
    entries
}

/// Whether a message was there before. Its time can change a little when the app names it.
fn has_message(item: &Item, message: &Message) -> bool {
    item.messages.iter().any(|known| known.text == message.text && known.mine == message.mine)
}

/// Where an item went, and why.
fn state(item: &Item) -> String {
    let day = |at: Timestamp| at.to_zoned_datetime(TimeZone::system()).strftime("%Y-%m-%d %H:%M");
    let state = match item.state {
        State::Open => "Open again".into(),
        State::Waiting { .. } if item.holder().is_empty() => "Waits for an answer".into(),
        State::Waiting { .. } => format!("Waits for {}", item.holder()),
        State::Snoozed { until } => format!("Put away until {}", day(until)),
        State::Done { .. } => "Done".into(),
    };
    if item.note.is_empty() { state } else { format!("{state}: {}", item.note) }
}

#[cfg(test)]
mod tests {
    use super::super::item::{Kind, Step};
    use super::super::store::Store;
    use super::*;

    fn message(text: &str, mine: bool) -> Message {
        let (from, at) = ("Sam".into(), Timestamp::UNIX_EPOCH);
        Message { from, at, text: text.into(), mine, asks_me: false }
    }

    fn header() -> Item {
        let at = Timestamp::UNIX_EPOCH;
        let mut item = Item::new("clickup", "1", "Sticky header", Kind::Mention, at);
        (item.reference, item.from) = ("WEB-142".into(), "Sam".into());
        item.messages = vec![message("Can you?\n# Look", false)];
        item
    }

    #[test]
    fn a_file_grows_with_what_happens_and_goes_with_its_item() {
        let dir = tempfile::tempdir().expect("dir");
        let store = Store::in_memory().expect("store").with_journal(Some(dir.path().into()));
        let (item, _) = store.merge(header()).expect("merge");
        let edit = |it: &mut Item| it.state = State::Done { at: Timestamp::now() };
        // Another name must not start another file.
        store.change(item.id, |it| it.title = "Header".into()).expect("change");
        store.change(item.id, edit).expect("change");

        let file = dir.path().join("0001-web-142-sticky-header.md");
        let text = fs::read_to_string(&file).expect("file");
        assert!(text.starts_with("# WEB-142 Sticky header\n\n- App: clickup\n- From: Sam\n"));
        assert!(text.contains("· Sam wrote\n\n> Can you?\n> # Look\n"), "{text}");
        assert!(text.trim_end().ends_with("· Done"), "{text}");
        assert_eq!(fs::read_dir(dir.path()).expect("dir").count(), 1);

        store.forget(&item).expect("forget");
        assert!(!file.exists());
    }

    #[test]
    fn only_what_changed_is_written_down() {
        let now = Timestamp::UNIX_EPOCH;
        let mut before = header();
        before.triage.steps = vec![Step { text: "Fix it".into(), done: false }];
        assert_eq!(changes(Some(&before), &before, now), []);
        let mut after = before.clone();
        after.messages.push(message("On it", true));
        after.triage.steps[0].done = true;
        after.status = "in review".into();
        after.wait_for("Jonas", None, now);
        let changes = changes(Some(&before), &after, now);
        let titles: Vec<_> = changes.iter().map(|it| it.title.as_str()).collect();
        assert_eq!(titles[..3], ["You wrote", "Status: in review", "Step done: Fix it"]);
        assert!(titles[3].starts_with("Waits for Jonas"));
    }
}
