//! One Markdown file for each item, for people who want to read later what happened, or to
//! have it outside of this app. It is off until the settings name a folder.
//!
//! The folder can hold notes of the person. So a file says at its top which item it belongs to,
//! and nothing else is ever touched. A file only grows: every change adds a part with its date
//! and time. The database stays the only thing that Couplet reads.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read as _, Write as _};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::item::{Item, Message, PullState, State};
use crate::error::Result;
use crate::paths::create_private_dir;
use crate::text;

/// Longest name of a file, without its number.
const MAX_NAME_CHARS: usize = 50;
/// Files that are looked through. A folder with more is hardly one for notes.
const MAX_FILES: usize = 20_000;
/// Bytes at the start of a file that say whose it is.
const HEAD_BYTES: u64 = 1_000;
/// The folder is not looked through more often, however many items have no file yet.
const SCAN_EVERY: Duration = Duration::from_secs(1);
/// What is remembered about a file that holds words of the person.
const EDITED: &str = "edited";

/// The folder with the files.
#[derive(Debug)]
pub struct Journal {
    folder: PathBuf,
    /// Tells two inboxes apart that write into one folder.
    inbox: String,
    index: RefCell<Option<Index>>,
}

/// Where the files are. The person can move and rename them.
#[derive(Debug)]
struct Index {
    at: Instant,
    /// By the mark at the top.
    marked: HashMap<String, Vec<PathBuf>>,
    /// Those of version 0.5 have no mark. They are known by the number in their name and by
    /// the app that they name.
    old: Vec<(i64, String, PathBuf)>,
}

/// A file of an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemFile {
    pub path: PathBuf,
    /// Somebody else than Couplet wrote into it.
    pub has_own_words: bool,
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
    pub fn new(folder: PathBuf, inbox: String) -> Self {
        Self { folder, inbox, index: RefCell::default() }
    }

    /// Writes down what changed. `last` is what this returned for the file the last time: it
    /// tells whether somebody else wrote into it since. Nothing when there was nothing to write.
    pub(super) fn note(
        &self,
        before: Option<&Item>,
        after: &Item,
        last: Option<&str>,
    ) -> Result<Option<String>> {
        let known = self.files(after).into_iter().next();
        // An item that is older than its file starts with all of its conversation.
        let before = before.filter(|_| known.is_some());
        let entries = changes(before, after, Timestamp::now());
        if entries.is_empty() {
            return Ok(None);
        }
        let mut text =
            if known.is_some() { String::new() } else { head(after, &self.mark_of(after)) };
        for entry in &entries {
            write_entry(&mut text, entry, &TimeZone::system());
        }
        let Some(file) = known else {
            self.make_folder()?;
            let file = self.create(after, &text)?;
            if let Some(index) = self.index.borrow_mut().as_mut() {
                index.marked.entry(self.mark_of(after)).or_default().push(file);
            }
            return Ok(Some(text::fingerprint(&text)));
        };
        let old = fs::read_to_string(&file)?;
        OpenOptions::new().append(true).open(&file)?.write_all(text.as_bytes())?;
        let is_edited = last != Some(text::fingerprint(&old).as_str());
        Ok(Some(if is_edited { EDITED.into() } else { text::fingerprint(&(old + &text)) }))
    }

    /// The files of an item, wherever in the folder they are. More than one when the person
    /// copied one.
    pub(super) fn files(&self, item: &Item) -> Vec<PathBuf> {
        let mark = self.mark_of(item);
        let look = || {
            let index = self.index.borrow();
            let Some(index) = index.as_ref() else { return Vec::new() };
            let old = index.old.iter().filter(|(id, app, _)| *id == item.id && *app == item.source);
            let marked = index.marked.get(&mark).into_iter().flatten();
            marked.chain(old.map(|(.., path)| path)).cloned().collect::<Vec<_>>()
        };
        let found = look();
        // Another program can have moved one a moment ago.
        if !found.is_empty() && found.iter().all(|path| is_of(path, &mark, item)) {
            return found;
        }
        let is_fresh =
            self.index.borrow().as_ref().is_some_and(|index| index.at.elapsed() < SCAN_EVERY);
        if !is_fresh || !found.is_empty() {
            self.index.replace(Some(Index::read(&self.folder)));
        }
        look()
    }

    /// The same, and whether the person wrote into them. `last` is what [`Self::note`] said.
    pub(super) fn files_with(&self, item: &Item, last: Option<&str>) -> Vec<ItemFile> {
        let has_own_words = |path: &Path| {
            fs::read_to_string(path).is_ok_and(|it| last != Some(text::fingerprint(&it).as_str()))
        };
        self.files(item)
            .into_iter()
            .map(|path| ItemFile { has_own_words: has_own_words(&path), path })
            .collect()
    }

    /// The name under which the store remembers what [`Self::note`] said.
    pub(super) fn mark_of(&self, item: &Item) -> String {
        text::fingerprint(&format!("{}\n{}\n{}", self.inbox, item.source, item.external_id))
    }

    /// Whether files can be written there, for the doctor.
    pub fn test(folder: &Path) -> Result<()> {
        make_folder(folder)?;
        let file = folder.join(format!(".couplet-{}", uuid::Uuid::new_v4()));
        fs::write(&file, "")?;
        fs::remove_file(file)?;
        Ok(())
    }

    fn make_folder(&self) -> Result<()> {
        make_folder(&self.folder)
    }

    /// Makes a file under a name that is free. One that is there is somebody else's.
    fn create(&self, item: &Item, text: &str) -> Result<PathBuf> {
        let mut count = 1;
        loop {
            let path = self.folder.join(file_name(item, count));
            // Only the owner may read what other people wrote.
            match OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path) {
                Ok(mut file) => {
                    file.write_all(text.as_bytes())?;
                    return Ok(path);
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists && count < 100 => count += 1,
                Err(error) => return Err(error.into()),
            }
        }
    }
}

/// One that is there already belongs to the person, so who can open it stays as it is.
fn make_folder(folder: &Path) -> Result<()> {
    if folder.is_dir() { Ok(()) } else { create_private_dir(folder) }
}

impl Index {
    /// Looks through the folder and those in it. Hidden ones are for programs.
    fn read(folder: &Path) -> Self {
        let mut index = Self { at: Instant::now(), marked: HashMap::new(), old: Vec::new() };
        let mut folders = vec![folder.to_owned()];
        let mut count = 0;
        while let Some(folder) = folders.pop() {
            let Ok(entries) = fs::read_dir(&folder) else { continue };
            for entry in entries.flatten() {
                let (path, name) = (entry.path(), entry.file_name());
                let Ok(kind) = entry.file_type() else { continue };
                if name.to_string_lossy().starts_with('.') {
                    continue;
                }
                if kind.is_dir() {
                    folders.push(path);
                } else if kind.is_file() && path.extension().is_some_and(|end| end == "md") {
                    count += 1;
                    if count > MAX_FILES {
                        return index;
                    }
                    index.add(path);
                }
            }
        }
        index.marked.values_mut().for_each(|paths| paths.sort());
        index
    }

    fn add(&mut self, path: PathBuf) {
        let top = top_of(&path);
        if let Some(mark) = mark_in(&top) {
            self.marked.entry(mark.to_owned()).or_default().push(path);
        } else if let Some((id, app)) = old_owner(&path, &top) {
            self.old.push((id, app, path));
        }
    }
}

/// The start of a file, or nothing when it can't be read.
fn top_of(path: &Path) -> String {
    let mut top = Vec::new();
    let read = File::open(path).and_then(|file| file.take(HEAD_BYTES).read_to_end(&mut top));
    read.map(|_| String::from_utf8_lossy(&top).into_owned()).unwrap_or_default()
}

/// The mark in the properties at the top, which other programs can have added to.
fn mark_in(top: &str) -> Option<&str> {
    let (properties, _) = top.strip_prefix("---\n")?.split_once("\n---")?;
    properties.lines().find_map(|line| line.strip_prefix(MARK)).map(str::trim)
}

/// The item and the app of a file that version 0.5 made.
fn old_owner(path: &Path, top: &str) -> Option<(i64, String)> {
    let (id, _) = path.file_name()?.to_str()?.split_once('-')?;
    let app = top.strip_prefix("# ")?.split_once("\n\n- App: ")?.1.lines().next()?;
    Some((id.parse().ok().filter(|_| id.len() >= 4)?, app.to_owned()))
}

fn is_of(path: &Path, mark: &str, item: &Item) -> bool {
    let top = top_of(path);
    match mark_in(&top) {
        Some(found) => found == mark,
        None => old_owner(path, &top) == Some((item.id, item.source.clone())),
    }
}

/// The name of the mark.
const MARK: &str = "couplet:";

/// `0012-web-142-sticky-header.md`, and the second one with that name `…-2.md`.
fn file_name(item: &Item, count: usize) -> String {
    let name = text::slug(&format!("{} {}", item.reference, item.title), MAX_NAME_CHARS);
    let end = if count > 1 { format!("-{count}") } else { String::new() };
    format!("{:04}-{name}{end}.md", item.id)
}

/// The start of a file: whose it is, what the item is, and what Claude made of it.
fn head(item: &Item, mark: &str) -> String {
    let mut out = format!("---\n{MARK} {mark}\n---\n\n");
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
        let headline = after.headline();
        let why = if headline.is_empty() { String::new() } else { format!(": {headline}") };
        entries.push(entry(format!("In the inbox{why}")));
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
    for step in after.triage.steps.iter().filter(|step| !step.done) {
        if before.triage.steps.iter().any(|old| old.text == step.text && old.done) {
            entries.push(entry(format!("Step open again: {}", step.text)));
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
    // `Waits for Mina: You wait for Mina` says it twice.
    let is_told = !item.holder().is_empty() && item.note.ends_with(item.holder());
    if item.note.is_empty() || is_told { state } else { format!("{state}: {}", item.note) }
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
        let (top, rest) = text.split_once("\n---\n\n").expect("properties");
        assert!(top.starts_with("---\ncouplet: "), "{text}");
        assert!(rest.starts_with("# WEB-142 Sticky header\n\n- App: clickup\n- From: Sam\n"));
        assert!(text.contains("· Sam wrote\n\n> Can you?\n> # Look\n"), "{text}");
        assert!(text.trim_end().ends_with("· Done"), "{text}");
        assert_eq!(fs::read_dir(dir.path()).expect("dir").count(), 1);

        store.forget(&item, true).expect("forget");
        assert!(!file.exists());
    }

    #[test]
    fn notes_of_the_person_are_never_touched() {
        let dir = tempfile::tempdir().expect("dir");
        let store = Store::in_memory().expect("store").with_journal(Some(dir.path().into()));
        // The name that Couplet would take, and one that only looks like it.
        let own =
            ["0001-web-142-sticky-header.md", "0001-interview.md"].map(|it| dir.path().join(it));
        for file in &own {
            fs::write(file, "# Mine\n\n- App: none\n").expect("write");
        }
        let (item, _) = store.merge(header()).expect("merge");
        let [file] = &store.files_of(&item)[..] else { panic!("one file") };
        assert!(file.path.ends_with("0001-web-142-sticky-header-2.md"), "{file:?}");

        // It is found wherever it goes, and keeps what was written into it.
        let moved = dir.path().join("Projects/Header.md");
        fs::create_dir(dir.path().join("Projects")).expect("folder");
        fs::rename(&file.path, &moved).expect("move");
        assert!(!store.files_of(&item)[0].has_own_words);
        let text = fs::read_to_string(&moved).expect("file") + "\nMy own thought\n";
        fs::write(&moved, text).expect("write");
        store.change(item.id, |it| it.status = "in review".into()).expect("change");
        store.change(item.id, |it| it.status = "done".into()).expect("change");
        assert_eq!(store.files_of(&item), [ItemFile { path: moved.clone(), has_own_words: true }]);
        let text = fs::read_to_string(&moved).expect("file");
        assert!(text.contains("My own thought\n") && text.contains("Status: done"), "{text}");

        store.forget(&item, false).expect("forget");
        assert!(moved.exists());
        for file in own {
            assert_eq!(fs::read_to_string(file).expect("file"), "# Mine\n\n- App: none\n");
        }
    }

    #[test]
    fn a_file_of_the_first_version_goes_on() {
        let dir = tempfile::tempdir().expect("dir");
        let file = dir.path().join("0001-web-142-sticky-header.md");
        fs::write(&file, "# WEB-142 Sticky header\n\n- App: clickup\n").expect("write");
        let store = Store::in_memory().expect("store").with_journal(Some(dir.path().into()));
        let (item, _) = store.merge(header()).expect("merge");
        // Nobody knows who wrote into it, so it counts as the person's own.
        assert_eq!(store.files_of(&item), [ItemFile { path: file, has_own_words: true }]);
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
