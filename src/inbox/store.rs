//! Keeps the inbox in one `SQLite` file.
//!
//! Several processes use it at once: the terminal UI, the watcher, and the hooks of
//! every running session. Each change is therefore one short transaction that reads
//! the newest version of an item before it writes.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};

use super::item::{Item, State};
use super::journal::{ItemFile, Journal};
use super::merge::{Change, merge};
use crate::error::{Error, Result};
use crate::paths::create_private_file;

/// How the log line of a question about the inbox starts.
pub const ASKED: &str = "Asked about ";

/// Finished items that are still listed.
const DONE_LIMIT: i64 = 200;

/// Name in the settings of the folder with the Markdown files, and of what tells this inbox
/// apart from others in it.
const FILES_IN: &str = "files:folder";
const INBOX: &str = "files:inbox";

const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS items (
        id          INTEGER PRIMARY KEY,
        source      TEXT NOT NULL,
        external_id TEXT NOT NULL,
        session_id  TEXT UNIQUE,
        state       TEXT NOT NULL,
        active_at   INTEGER NOT NULL,
        body        TEXT NOT NULL,
        UNIQUE (source, external_id)
    ) STRICT;
    CREATE TABLE IF NOT EXISTS log (
        at      INTEGER NOT NULL,
        kind    TEXT NOT NULL,
        item_id INTEGER NOT NULL,
        name    TEXT NOT NULL,
        title   TEXT NOT NULL
    ) STRICT;
    CREATE TABLE IF NOT EXISTS sent (
        at      INTEGER NOT NULL,
        item_id INTEGER NOT NULL,
        target  TEXT NOT NULL,
        address TEXT NOT NULL,
        text    TEXT NOT NULL,
        url     TEXT NOT NULL
    ) STRICT;
    CREATE TABLE IF NOT EXISTS checks (
        at        INTEGER NOT NULL,
        is_whole  INTEGER NOT NULL,
        automatic INTEGER NOT NULL,
        seconds   REAL NOT NULL,
        cost_usd  REAL NOT NULL,
        error     TEXT
    ) STRICT;
    CREATE TABLE IF NOT EXISTS runs (
        at          INTEGER NOT NULL,
        kind        TEXT NOT NULL,
        input       INTEGER NOT NULL,
        output      INTEGER NOT NULL,
        cache_read  INTEGER NOT NULL,
        cache_write INTEGER NOT NULL,
        cost_usd    REAL NOT NULL
    ) STRICT;
    CREATE TABLE IF NOT EXISTS sources (
        name       TEXT PRIMARY KEY,
        read_until INTEGER,
        problem    TEXT
    ) STRICT;
    CREATE TABLE IF NOT EXISTS activity (
        id      INTEGER PRIMARY KEY,
        at      INTEGER NOT NULL,
        pid     INTEGER NOT NULL,
        kind    TEXT NOT NULL,
        app     TEXT NOT NULL,
        text    TEXT NOT NULL,
        seconds REAL,
        problem TEXT
    ) STRICT;
    CREATE TABLE IF NOT EXISTS settings (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    ) STRICT;
";

/// The inbox database.
#[derive(Debug)]
pub struct Store {
    pub(super) db: Connection,
    /// Keeps a Markdown file for each item, when the person wants that.
    journal: Option<Journal>,
    /// Why the last Markdown file could not be written.
    file_problem: RefCell<Option<String>>,
}

/// Something the person did or that got done, for the standup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogEntry {
    /// When.
    pub at: Timestamp,
    /// What.
    pub kind: LogKind,
    /// The item. It can be gone.
    pub item_id: i64,
    /// Reference of the item.
    pub name: String,
    /// Title of the item.
    pub title: String,
}

/// A reply that was posted. It is kept apart from its item, whose conversation gets shorter
/// with time, so it can still be shown what was said in the person's name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentReply {
    /// When.
    pub at: Timestamp,
    /// The item it belongs to.
    pub item_id: i64,
    /// Where it went, in words.
    pub target: String,
    /// The place in the app, as the app names it.
    pub address: String,
    /// The exact words.
    pub text: String,
    /// Link to the conversation. Can be empty.
    pub url: String,
}

/// What a log entry is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogKind {
    /// The person finished an item.
    Done,
    /// It was finished in its app. Who did that is not known.
    Closed,
    /// A reply was sent.
    Replied,
    /// A session was opened.
    Session,
    /// A linked pull request was merged.
    Merged,
    /// It came into the inbox for the first time.
    Arrived,
    /// A step of it was ticked.
    Step,
    /// The person gave it to somebody else.
    Handed,
}

impl LogKind {
    const ALL: [Self; 8] = [
        Self::Done,
        Self::Closed,
        Self::Replied,
        Self::Session,
        Self::Merged,
        Self::Arrived,
        Self::Step,
        Self::Handed,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Closed => "closed",
            Self::Replied => "replied",
            Self::Session => "session",
            Self::Merged => "merged",
            Self::Arrived => "arrived",
            Self::Step => "step",
            Self::Handed => "handed",
        }
    }
}

/// One finished check.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckRecord {
    /// When it started.
    pub at: Timestamp,
    /// It read every app and came to an end, well or not.
    pub is_whole: bool,
    /// Started by the timer or a webhook, not by a key press.
    pub automatic: bool,
    /// How long it took.
    pub seconds: f64,
    /// Claude Code's own estimate. On a subscription it is not a bill.
    pub cost_usd: f64,
    /// Why it failed, if it did.
    pub error: Option<String>,
}

impl CheckRecord {
    /// Whether the inbox may be out of date because of it.
    pub fn failed(&self) -> bool {
        self.error.is_some()
    }
}

/// What Claude read and wrote, counted in tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Tokens {
    /// Read for the first time.
    pub input: u64,
    /// Written by Claude.
    pub output: u64,
    /// Read again from what was kept of an earlier step. It costs about a tenth.
    pub cache_read: u64,
    /// Read for the first time, and kept for later steps.
    pub cache_write: u64,
}

impl Tokens {
    /// What was new. Without this, the same text would count again with every step.
    pub fn fresh(self) -> u64 {
        self.input + self.cache_write + self.output
    }
}

impl std::ops::AddAssign for Tokens {
    fn add_assign(&mut self, other: Self) {
        self.input += other.input;
        self.output += other.output;
        self.cache_read += other.cache_read;
        self.cache_write += other.cache_write;
    }
}

/// What a run of `claude -p` was for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RunKind {
    /// It read the apps.
    Check,
    /// It wrote or posted a reply.
    Reply,
    /// It answered a question about the inbox.
    Question,
    /// It learned a style or wrote the file of an app.
    #[default]
    Other,
}

impl RunKind {
    /// Every kind.
    pub const ALL: [Self; 4] = [Self::Check, Self::Reply, Self::Question, Self::Other];

    fn name(self) -> &'static str {
        match self {
            Self::Check => "check",
            Self::Reply => "reply",
            Self::Question => "question",
            Self::Other => "other",
        }
    }
}

/// One run of `claude -p` that ended, well or not.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RunRecord {
    /// When it ended.
    pub at: Timestamp,
    /// What for.
    pub kind: RunKind,
    /// How much it used.
    pub tokens: Tokens,
    /// Claude Code's own estimate. On a subscription it is not a bill.
    pub cost_usd: f64,
}

/// How a source did in the last check that included it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRecord {
    /// Connector name.
    pub name: String,
    /// Everything before this moment was read.
    pub read_until: Option<Timestamp>,
    /// What went wrong last time.
    pub problem: Option<String>,
}

/// What checks used since a moment.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Usage {
    /// All checks.
    pub checks: u32,
    /// Those that no key press started.
    pub automatic: u32,
    /// Sum of the estimates.
    pub cost_usd: f64,
}

impl Store {
    /// Opens the database and creates it when it is missing.
    pub fn open(path: &Path) -> Result<Self> {
        // Created here, because only the owner may read what other people wrote. Never for a
        // file that is in use: closing it would drop the locks that this process has on it,
        // and another program could then take the database for abandoned.
        if !path.exists() {
            create_private_file(path)?;
        }
        Self::prepare(Connection::open(path)?).map_err(|error| match error {
            Error::Store(cause) => Error::Database { path: path.into(), cause },
            other => other,
        })
    }

    /// A database that disappears with the process.
    #[cfg(test)]
    pub fn in_memory() -> Result<Self> {
        Self::prepare(Connection::open_in_memory()?)
    }

    fn prepare(db: Connection) -> Result<Self> {
        db.busy_timeout(Duration::from_secs(5))?;
        db.pragma_update(None, "journal_mode", "WAL")?;
        // What is changed or deleted would otherwise stay readable in the free parts of the file.
        db.pragma_update(None, "secure_delete", true)?;
        db.execute_batch(SCHEMA)?;
        Ok(Self { db, journal: None, file_problem: RefCell::default() })
    }

    /// The same database, which also keeps Markdown files in this folder.
    #[must_use]
    pub fn with_journal(self, folder: Option<PathBuf>) -> Self {
        if let Some(folder) = &folder {
            // For whoever turns the files off and deletes an item later.
            let _ = self.remember(FILES_IN, &folder.to_string_lossy());
        }
        Self { journal: folder.map(|folder| self.journal_in(folder)), ..self }
    }

    fn journal_in(&self, folder: PathBuf) -> Journal {
        let inbox = self.setting(INBOX).ok().flatten().unwrap_or_else(|| {
            let inbox = uuid::Uuid::new_v4().simple().to_string();
            let _ = self.remember(INBOX, &inbox);
            inbox
        });
        Journal::new(folder, inbox)
    }

    /// Makes a Markdown file in any folder for each item that has none there, also for what is
    /// finished. Returns how many there are now.
    pub fn export(&self, folder: PathBuf) -> Result<usize> {
        let journal = self.journal_in(folder);
        let items = self.items()?;
        for item in &items {
            journal.note(Some(item), item, None)?;
        }
        Ok(items.len())
    }

    /// The Markdown files of an item, also when they are turned off by now.
    pub fn files_of(&self, item: &Item) -> Vec<ItemFile> {
        let last_folder = || Some(PathBuf::from(self.setting(FILES_IN).ok()??));
        let old = match &self.journal {
            Some(_) => None,
            None => last_folder().map(|folder| self.journal_in(folder)),
        };
        let Some(journal) = self.journal.as_ref().or(old.as_ref()) else { return Vec::new() };
        let last = self.setting(&file_key(&journal.mark_of(item))).ok().flatten();
        journal.files_with(item, last.as_deref())
    }

    /// Why the last Markdown file could not be written. It is told once.
    pub fn take_file_problem(&self) -> Option<String> {
        self.file_problem.take()
    }

    /// Starts the Markdown files of what is open, for whoever just turned them on.
    pub fn start_journal(&self) -> Result<()> {
        if let Some(journal) = &self.journal {
            let items = self.items()?;
            for item in items.iter().filter(|item| !item.is_done()) {
                self.note_in(journal, Some(item), item);
            }
        }
        Ok(())
    }

    fn note(&self, before: Option<&Item>, after: &Item) {
        if let Some(journal) = &self.journal {
            self.note_in(journal, before, after);
        }
    }

    /// A file that can't be written must not stop the inbox.
    fn note_in(&self, journal: &Journal, before: Option<&Item>, after: &Item) {
        let key = file_key(&journal.mark_of(after));
        let last = self.setting(&key).ok().flatten();
        let written = journal
            .note(before, after, last.as_deref())
            .and_then(|written| written.map_or(Ok(()), |written| self.remember(&key, &written)));
        if let Err(error) = written {
            let name = after.short_name();
            let problem = format!("The Markdown file of {name} could not be written: {error}");
            self.file_problem.replace(Some(problem));
        }
    }

    /// A number that changes when another connection wrote something.
    pub fn version(&self) -> Result<i64> {
        Ok(self.db.query_row("PRAGMA data_version", [], |row| row.get(0))?)
    }

    /// Every item that is not finished, and the latest finished ones.
    pub fn items(&self) -> Result<Vec<Item>> {
        let mut query = self.db.prepare_cached(
            "SELECT id, body FROM items WHERE state != 'done'
             UNION ALL
             SELECT * FROM (
                 SELECT id, body FROM items WHERE state = 'done'
                 ORDER BY active_at DESC LIMIT ?1
             )",
        )?;
        let mut items = Vec::new();
        for item in query.query_map([DONE_LIMIT], read_item)? {
            // One broken row must not hide all the others. `couplet doctor` finds it.
            items.extend(item?);
        }
        Ok(items)
    }

    /// The numbers of items that cannot be read.
    pub fn broken_items(&self) -> Result<Vec<i64>> {
        let mut query = self.db.prepare("SELECT id, body FROM items")?;
        let rows = query.query_map([], |row| Ok((row.get(0)?, read_item(row)?.is_err())))?;
        let rows = rows.collect::<rusqlite::Result<Vec<(i64, bool)>>>()?;
        Ok(rows.into_iter().filter(|(_, is_broken)| *is_broken).map(|(id, _)| id).collect())
    }

    /// One item by its local number.
    pub fn item(&self, id: i64) -> Result<Option<Item>> {
        find(&self.db, "id = ?1", params![id])
    }

    /// The item that a session belongs to.
    pub fn item_of_session(&self, session_id: &str) -> Result<Option<Item>> {
        find(&self.db, "session_id = ?1", params![session_id])
    }

    /// The item for a subject in another app.
    pub fn find(&self, source: &str, external_id: &str) -> Result<Option<Item>> {
        find(&self.db, "source = ?1 AND external_id = ?2", params![source, external_id])
    }

    /// Changes the newest version of an item and returns the result.
    pub fn change(&self, id: i64, edit: impl FnOnce(&mut Item)) -> Result<Option<Item>> {
        self.change_and_log(id, &[], edit)
    }

    /// Changes an item and writes down what got done with it.
    pub fn change_and_log(
        &self,
        id: i64,
        done: &[LogKind],
        edit: impl FnOnce(&mut Item),
    ) -> Result<Option<Item>> {
        let transaction = self.begin()?;
        let Some(mut item) = find(&transaction, "id = ?1", params![id])? else {
            return Ok(None);
        };
        let before = self.journal.as_ref().map(|_| item.clone());
        edit(&mut item);
        write(&transaction, &mut item)?;
        for kind in done {
            log(&transaction, *kind, &item, Timestamp::now())?;
        }
        transaction.commit()?;
        self.note(before.as_ref(), &item);
        Ok(Some(item))
    }

    /// Removes an item that was added by mistake. A file with words of the person stays.
    pub fn remove(&self, id: i64) -> Result<()> {
        let item = self.item(id)?;
        let files = item.as_ref().map(|item| self.files_of(item)).unwrap_or_default();
        self.db.execute("DELETE FROM items WHERE id = ?1", [id])?;
        self.db.execute("DELETE FROM log WHERE item_id = ?1", [id])?;
        for file in files.iter().filter(|file| !file.has_own_words) {
            fs::remove_file(&file.path)?;
        }
        Ok(())
    }

    /// Removes an item and everything that is written down about it. Of a reply that was
    /// posted, only the words go: that something was said in the person's name stays on record.
    /// Its Markdown files go too, unless the person wants to keep them.
    pub fn forget(&self, item: &Item, with_files: bool) -> Result<()> {
        for file in self.files_of(item).iter().filter(|_| with_files) {
            fs::remove_file(&file.path)?;
        }
        let transaction = self.begin()?;
        transaction.execute("DELETE FROM log WHERE item_id = ?1", [item.id])?;
        transaction.execute("UPDATE sent SET text = '' WHERE item_id = ?1", [item.id])?;
        transaction.execute("DELETE FROM items WHERE id = ?1", [item.id])?;
        transaction.execute("DELETE FROM settings WHERE key LIKE 'words:%:' || ?1", [item.id])?;
        transaction.execute(
            "DELETE FROM activity WHERE app = ?1 OR instr(text, ?1) > 0",
            [item.short_name()],
        )?;
        // A question about the inbox can hold words of any item.
        transaction.execute("DELETE FROM settings WHERE key = 'words:ask'", [])?;
        transaction.execute(
            "UPDATE activity SET text = ?1 || 'your inbox (you deleted the words)'
             WHERE text LIKE ?1 || '%'",
            [ASKED],
        )?;
        transaction.commit()?;
        // Older versions of the item can still be in the free parts of the file and in the log
        // of SQLite. This writes the file again without them, and empties the log.
        self.db.execute_batch("VACUUM")?;
        let is_busy: bool =
            self.db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))?;
        if is_busy {
            return Err(Error::other(
                "It is deleted, but the file is in use, so old text can still be in it. Close \
                 Couplet everywhere, and it goes",
            ));
        }
        Ok(())
    }

    /// Writes down a reply that was posted.
    pub fn record_sent(&self, reply: &SentReply) -> Result<()> {
        self.db.execute(
            "INSERT INTO sent (at, item_id, target, address, text, url)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                reply.at.as_millisecond(),
                reply.item_id,
                reply.target,
                reply.address,
                reply.text,
                reply.url
            ],
        )?;
        Ok(())
    }

    /// The newest replies that were posted, oldest first.
    pub fn sent(&self, limit: usize) -> Result<Vec<SentReply>> {
        let mut query = self.db.prepare(
            "SELECT at, item_id, target, address, text, url FROM sent
             ORDER BY rowid DESC LIMIT ?1",
        )?;
        let rows = query.query_map([i64::try_from(limit).unwrap_or(i64::MAX)], |row| {
            Ok(SentReply {
                at: timestamp(row.get(0)?),
                item_id: row.get(1)?,
                target: row.get(2)?,
                address: row.get(3)?,
                text: row.get(4)?,
                url: row.get(5)?,
            })
        })?;
        let mut sent = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        sent.reverse();
        Ok(sent)
    }

    /// Adds what a check found, or updates what is already there.
    pub fn merge(&self, found: Item) -> Result<(Item, Change)> {
        let transaction = self.begin()?;
        let known = find(
            &transaction,
            "source = ?1 AND external_id = ?2",
            params![found.source, found.external_id],
        )?;
        let before = known.clone();
        let (mut item, change) = merge(known, found);
        if matches!(change, Change::New | Change::Reopened | Change::News) {
            item.arrived_at = Some(Timestamp::now());
        }
        write(&transaction, &mut item)?;
        if change == Change::New {
            log(&transaction, LogKind::Arrived, &item, Timestamp::now())?;
        }
        transaction.commit()?;
        self.note(before.as_ref(), &item);
        Ok((item, change))
    }

    /// Writes down something that got done at another moment.
    pub fn log(&self, kind: LogKind, item: &Item, at: Timestamp) -> Result<()> {
        log(&self.db, kind, item, at)
    }

    /// Takes back the newest entry of a kind for an item. Says whether there was one.
    pub fn unlog(&self, kind: LogKind, item_id: i64) -> Result<bool> {
        let gone = self.db.execute(
            "DELETE FROM log WHERE rowid = (
                 SELECT max(rowid) FROM log WHERE kind = ?1 AND item_id = ?2
             )",
            params![kind.name(), item_id],
        )?;
        Ok(gone > 0)
    }

    /// The log since a moment, oldest first.
    pub fn log_since(&self, since: Timestamp) -> Result<Vec<LogEntry>> {
        let mut query = self.db.prepare(
            "SELECT at, kind, item_id, name, title FROM log WHERE at >= ?1 ORDER BY at, rowid",
        )?;
        let mut rows = query.query([since.as_millisecond()])?;
        let mut entries = Vec::new();
        while let Some(row) = rows.next()? {
            let kind: String = row.get(1)?;
            // A newer version may know more kinds than this one.
            if let Some(kind) = LogKind::ALL.into_iter().find(|known| known.name() == kind) {
                entries.push(LogEntry {
                    at: timestamp(row.get(0)?),
                    kind,
                    item_id: row.get(2)?,
                    name: row.get(3)?,
                    title: row.get(4)?,
                });
            }
        }
        Ok(entries)
    }

    /// Writes down a finished check.
    pub fn record_check(&self, check: &CheckRecord) -> Result<()> {
        self.db.execute(
            "INSERT INTO checks (at, is_whole, automatic, seconds, cost_usd, error)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                check.at.as_millisecond(),
                check.is_whole,
                check.automatic,
                check.seconds,
                check.cost_usd,
                check.error
            ],
        )?;
        Ok(())
    }

    /// The newest check of everything, whether it worked or not.
    pub fn last_check(&self) -> Result<Option<CheckRecord>> {
        Ok(self
            .db
            .query_row(
                "SELECT at, is_whole, automatic, seconds, cost_usd, error
                 FROM checks WHERE is_whole ORDER BY rowid DESC LIMIT 1",
                [],
                |row| {
                    Ok(CheckRecord {
                        at: timestamp(row.get(0)?),
                        is_whole: row.get(1)?,
                        automatic: row.get(2)?,
                        seconds: row.get(3)?,
                        cost_usd: row.get(4)?,
                        error: row.get(5)?,
                    })
                },
            )
            .optional()?)
    }

    /// How far each source was read, and what went wrong with it last time.
    pub fn sources(&self) -> Result<Vec<SourceRecord>> {
        let mut query = self.db.prepare("SELECT name, read_until, problem FROM sources")?;
        let rows = query.query_map([], |row| {
            Ok(SourceRecord {
                name: row.get(0)?,
                read_until: row.get::<_, Option<i64>>(1)?.map(timestamp),
                problem: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Writes down how a source did. Without a time, it keeps its old one, so the next
    /// check looks again from there.
    pub fn record_source(&self, source: &SourceRecord) -> Result<()> {
        self.db.execute(
            "INSERT INTO sources (name, read_until, problem) VALUES (?1, ?2, ?3)
             ON CONFLICT (name) DO UPDATE SET
                 read_until = coalesce(excluded.read_until, read_until),
                 problem = excluded.problem",
            params![source.name, source.read_until.map(Timestamp::as_millisecond), source.problem],
        )?;
        Ok(())
    }

    /// Writes down what a run used.
    pub fn record_run(&self, run: &RunRecord) -> Result<()> {
        let count = |tokens: u64| i64::try_from(tokens).unwrap_or(i64::MAX);
        self.db.execute(
            "INSERT INTO runs (at, kind, input, output, cache_read, cache_write, cost_usd)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                run.at.as_millisecond(),
                run.kind.name(),
                count(run.tokens.input),
                count(run.tokens.output),
                count(run.tokens.cache_read),
                count(run.tokens.cache_write),
                run.cost_usd
            ],
        )?;
        Ok(())
    }

    /// What was run since a moment, oldest first.
    pub fn runs_since(&self, since: Timestamp) -> Result<Vec<RunRecord>> {
        let mut query = self.db.prepare(
            "SELECT at, kind, input, output, cache_read, cache_write, cost_usd FROM runs
             WHERE at >= ?1 ORDER BY at",
        )?;
        let rows = query.query_map([since.as_millisecond()], |row| {
            let kind: String = row.get(1)?;
            let count = |at| Ok::<_, rusqlite::Error>(row.get::<_, i64>(at)?.unsigned_abs());
            Ok(RunRecord {
                at: timestamp(row.get(0)?),
                // A newer version may know more kinds than this one.
                kind: RunKind::ALL.into_iter().find(|it| it.name() == kind).unwrap_or_default(),
                tokens: Tokens {
                    input: count(2)?,
                    output: count(3)?,
                    cache_read: count(4)?,
                    cache_write: count(5)?,
                },
                cost_usd: row.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Every item that has a session.
    pub fn items_with_session(&self) -> Result<Vec<Item>> {
        let mut query =
            self.db.prepare("SELECT id, body FROM items WHERE session_id IS NOT NULL")?;
        let mut items = Vec::new();
        for item in query.query_map([], read_item)? {
            items.extend(item?);
        }
        Ok(items)
    }

    /// What checks used since a moment.
    pub fn usage_since(&self, since: Timestamp) -> Result<Usage> {
        Ok(self.db.query_row(
            "SELECT count(*), coalesce(sum(automatic), 0), coalesce(sum(cost_usd), 0.0)
             FROM checks WHERE at >= ?1",
            [since.as_millisecond()],
            |row| Ok(Usage { checks: row.get(0)?, automatic: row.get(1)?, cost_usd: row.get(2)? }),
        )?)
    }

    /// A remembered value.
    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .db
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |row| row.get(0))
            .optional()?)
    }

    /// Remembers a value.
    pub fn remember(&self, key: &str, value: &str) -> Result<()> {
        self.db.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            [key, value],
        )?;
        Ok(())
    }

    /// Forgets a remembered value.
    pub fn drop_setting(&self, key: &str) -> Result<()> {
        self.db.execute("DELETE FROM settings WHERE key = ?1", [key])?;
        Ok(())
    }

    /// Starts a transaction that takes the write lock at once, so two writers queue up.
    fn begin(&self) -> Result<rusqlite::Transaction<'_>> {
        Ok(rusqlite::Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)?)
    }
}

/// What looks like a scam stays out of it, because nobody wants to report on that.
fn log(db: &Connection, kind: LogKind, item: &Item, at: Timestamp) -> Result<()> {
    if !item.triage.warning.is_empty() {
        return Ok(());
    }
    db.execute(
        "INSERT INTO log (at, kind, item_id, name, title) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![at.as_millisecond(), kind.name(), item.id, item.reference, item.title],
    )?;
    Ok(())
}

/// Name in the settings of what was last written into a Markdown file.
fn file_key(mark: &str) -> String {
    format!("file:{mark}")
}

/// Finds one item by a condition.
fn find(db: &Connection, condition: &str, values: &[&dyn rusqlite::ToSql]) -> Result<Option<Item>> {
    let query = format!("SELECT id, body FROM items WHERE {condition}");
    match db.query_row(&query, values, read_item).optional()? {
        Some(item) => Ok(Some(item?)),
        None => Ok(None),
    }
}

/// Inserts an item without a number, or replaces the one it has.
fn write(db: &Connection, item: &mut Item) -> Result<()> {
    let id = (item.id != 0).then_some(item.id);
    db.execute(
        "INSERT INTO items (id, source, external_id, session_id, state, active_at, body)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (id) DO UPDATE SET
             session_id = excluded.session_id,
             state = excluded.state,
             active_at = excluded.active_at,
             body = excluded.body",
        params![
            id,
            item.source,
            item.external_id,
            item.session.as_ref().map(|session| &session.id),
            item.state.name(),
            last_change(item).as_millisecond(),
            serde_json::to_string(item)?,
        ],
    )?;
    if id.is_none() {
        item.id = db.last_insert_rowid();
    }
    Ok(())
}

/// Finished items sort by when they were finished.
fn last_change(item: &Item) -> Timestamp {
    match item.state {
        State::Done { at } => at,
        _ => item.active_at,
    }
}

fn read_item(row: &Row<'_>) -> rusqlite::Result<serde_json::Result<Item>> {
    let id = row.get(0)?;
    let body: String = row.get(1)?;
    Ok(serde_json::from_str::<Item>(&body).map(|item| Item { id, ..item }))
}

pub(super) fn timestamp(millisecond: i64) -> Timestamp {
    Timestamp::from_millisecond(millisecond).unwrap_or(Timestamp::UNIX_EPOCH)
}

#[cfg(test)]
mod tests {
    use super::super::item::{Kind, Session};
    use super::*;

    fn found(external_id: &str) -> Item {
        Item::new("clickup", external_id, "Header", Kind::Assigned, Timestamp::UNIX_EPOCH)
    }

    #[test]
    fn the_same_subject_is_stored_once() {
        let store = Store::in_memory().expect("store");
        let (first, change) = store.merge(found("1")).expect("merge");
        assert_eq!(change, Change::New);
        let (second, change) = store.merge(found("1")).expect("merge");
        assert_eq!((second.id, change), (first.id, Change::Unchanged));
        store.merge(found("2")).expect("merge");
        assert_eq!(store.items().expect("items").len(), 2);
    }

    #[test]
    fn an_item_is_found_by_its_session() {
        let store = Store::in_memory().expect("store");
        let (item, _) = store.merge(found("1")).expect("merge");
        store
            .change(item.id, |item| {
                item.session =
                    Some(Session::new("abc".into(), "/work".into(), Timestamp::UNIX_EPOCH));
            })
            .expect("change");
        let owner = store.item_of_session("abc").expect("query").expect("item");
        assert_eq!(owner.id, item.id);
        assert!(store.item_of_session("other").expect("query").is_none());
    }

    #[test]
    fn a_broken_row_does_not_hide_the_others() {
        let store = Store::in_memory().expect("store");
        let (broken, _) = store.merge(found("1")).expect("merge");
        store.merge(found("2")).expect("merge");
        store.db.execute("UPDATE items SET body = '{' WHERE id = ?1", [broken.id]).expect("break");
        assert_eq!(store.items().expect("items").len(), 1);
        assert_eq!(store.broken_items().expect("broken"), [broken.id]);
    }

    #[test]
    fn changing_a_missing_item_is_not_an_error() {
        let store = Store::in_memory().expect("store");
        assert!(store.change(9, |_| panic!("no item to change")).expect("change").is_none());
    }

    #[test]
    fn the_log_can_be_taken_back() {
        let store = Store::in_memory().expect("store");
        let item = found("1");
        let now = Timestamp::from_second(50).expect("time");
        store.log(LogKind::Done, &item, now).expect("log");
        store.log(LogKind::Replied, &item, now).expect("log");
        store.unlog(LogKind::Done, item.id).expect("unlog");
        let kinds: Vec<_> = store
            .log_since(Timestamp::UNIX_EPOCH)
            .expect("log")
            .iter()
            .map(|entry| entry.kind)
            .collect();
        assert_eq!(kinds, [LogKind::Replied]);
    }

    #[test]
    fn what_is_forgotten_is_gone_everywhere() {
        let store = Store::in_memory().expect("store");
        let (item, _) = store.merge(found("1")).expect("merge");
        let (other, _) = store.merge(found("2")).expect("merge");
        for item in [&item, &other] {
            store.log(LogKind::Done, item, Timestamp::UNIX_EPOCH).expect("log");
            let reply = SentReply {
                at: Timestamp::UNIX_EPOCH,
                item_id: item.id,
                target: "ClickUp".into(),
                address: "1".into(),
                text: "ok".into(),
                url: String::new(),
            };
            store.record_sent(&reply).expect("record");
        }
        let asked = format!("{ASKED}2 items: what about the budget?");
        store.add_activity(super::super::ActivityKind::Start, "", &asked).expect("activity");
        store.forget(&item, true).expect("forget");
        let activity = store.activity(10).expect("activity");
        assert!(activity.iter().all(|(_, it)| !it.text.contains("budget")), "{activity:?}");
        assert_eq!(store.items().expect("items").len(), 1);
        let log = store.log_since(Timestamp::UNIX_EPOCH).expect("log");
        assert!(!log.is_empty() && log.iter().all(|entry| entry.item_id == other.id), "{log:?}");
        let sent = store.sent(10).expect("sent");
        let words: Vec<_> = sent.iter().map(|it| (it.item_id, it.text.as_str())).collect();
        assert_eq!(words, [(item.id, ""), (other.id, "ok")], "that it was sent stays");
    }

    #[test]
    fn what_is_forgotten_is_not_in_the_file_either() {
        let dir = tempfile::tempdir().expect("a folder");
        let store = Store::open(&dir.path().join("inbox.db")).expect("store");
        let (item, _) = store.merge(found("1")).expect("merge");
        // Longer each time, so SQLite moves it and leaves the old place behind.
        for times in [1, 200, 3000] {
            let title = "hunter2 ".repeat(times);
            store.change(item.id, |item| item.title = title).expect("change");
        }
        store.forget(&item, true).expect("forget");
        for file in std::fs::read_dir(dir.path()).expect("files") {
            let path = file.expect("a file").path();
            let bytes = std::fs::read(&path).expect("bytes");
            assert!(!bytes.windows(7).any(|it| it == b"hunter2"), "{}", path.display());
        }
    }

    #[test]
    fn a_source_that_failed_catches_up_later() {
        let store = Store::in_memory().expect("store");
        let good = SourceRecord {
            name: "slack".into(),
            read_until: Some(Timestamp::from_second(10).expect("time")),
            problem: None,
        };
        let failed =
            SourceRecord { read_until: None, problem: Some("offline".into()), ..good.clone() };
        store.record_source(&good).expect("record");
        store.record_source(&failed).expect("record");
        let expected = SourceRecord { read_until: good.read_until, ..failed };
        assert_eq!(store.sources().expect("sources"), [expected]);
        store.record_source(&good).expect("record");
        assert_eq!(store.sources().expect("sources"), [good]);
    }

    #[test]
    fn usage_counts_failed_checks_too() {
        let store = Store::in_memory().expect("store");
        let check = |second, error: Option<&str>| CheckRecord {
            is_whole: true,
            at: Timestamp::from_second(second).expect("time"),
            automatic: error.is_some(),
            seconds: 1.0,
            cost_usd: 0.5,
            error: error.map(str::to_owned),
        };
        store.record_check(&check(10, None)).expect("record");
        store.record_check(&check(20, Some("offline"))).expect("record");
        assert_eq!(store.last_check().expect("query"), Some(check(20, Some("offline"))));
        let usage = store.usage_since(Timestamp::UNIX_EPOCH).expect("usage");
        assert_eq!((usage.checks, usage.automatic, usage.cost_usd), (2, 1, 1.0));
    }
}
