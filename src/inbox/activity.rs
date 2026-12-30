//! The log of what Claude does for the inbox: checks, replies and sessions.
//!
//! It is in the database, so every window sees what any of them started, and so do the
//! sessions, which report from processes of their own.

use jiff::{SignedDuration, Timestamp};
use rusqlite::params;

use super::store::{Store, timestamp};
use crate::error::Result;
use crate::process::is_running;

/// Lines that are kept. That is a few days of work.
const KEPT: i64 = 2000;

/// A call that has no answer after this long never gets one. Its process may be another now.
const LONGEST_CALL: SignedDuration = SignedDuration::from_mins(10);

/// One line of the log.
#[derive(Debug, Clone, PartialEq)]
pub struct Activity {
    /// When.
    pub at: Timestamp,
    /// The process that did it, to notice when it was killed.
    pub pid: u32,
    /// What sort of line it is.
    pub kind: ActivityKind,
    /// The app or the item it is about. Can be empty.
    pub app: String,
    /// What happened.
    pub text: String,
    /// How long a call took. Nothing while it runs.
    pub seconds: Option<f64>,
    /// Why it failed.
    pub problem: Option<String>,
}

/// The sorts of lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityKind {
    /// Something started, such as a check.
    Start,
    /// A new phase of it.
    Phase,
    /// A call to an app.
    Call,
    /// Claude said something.
    Words,
    /// What came of it.
    Result,
    /// It did not work.
    Problem,
    /// A session uses a tool.
    Session,
}

impl ActivityKind {
    const ALL: [Self; 7] = [
        Self::Start,
        Self::Phase,
        Self::Call,
        Self::Words,
        Self::Result,
        Self::Problem,
        Self::Session,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Phase => "phase",
            Self::Call => "call",
            Self::Words => "words",
            Self::Result => "result",
            Self::Problem => "problem",
            Self::Session => "session",
        }
    }
}

impl Activity {
    /// Whether it is a call that has no answer yet.
    pub fn is_running(&self) -> bool {
        self.kind == ActivityKind::Call
            && self.seconds.is_none()
            && is_running(self.pid)
            && Timestamp::now().duration_since(self.at) < LONGEST_CALL
    }
}

impl Store {
    /// Adds a line and returns its number.
    pub fn add_activity(&self, kind: ActivityKind, app: &str, text: &str) -> Result<i64> {
        self.db.execute(
            "INSERT INTO activity (at, pid, kind, app, text) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![Timestamp::now().as_millisecond(), std::process::id(), kind.name(), app, text],
        )?;
        let id = self.db.last_insert_rowid();
        if kind == ActivityKind::Start {
            self.db.execute("DELETE FROM activity WHERE id <= ?1", [id - KEPT])?;
        }
        Ok(id)
    }

    /// Changes the text of a line.
    pub fn replace_activity(&self, id: i64, text: &str) -> Result<()> {
        self.db.execute("UPDATE activity SET text = ?2 WHERE id = ?1", params![id, text])?;
        Ok(())
    }

    /// Writes down how a call ended.
    pub fn end_activity(&self, id: i64, seconds: f64, problem: Option<&str>) -> Result<()> {
        self.db.execute(
            "UPDATE activity SET seconds = ?2, problem = ?3 WHERE id = ?1",
            params![id, seconds, problem],
        )?;
        Ok(())
    }

    /// The newest lines, oldest first, with their numbers.
    pub fn activity(&self, limit: usize) -> Result<Vec<(i64, Activity)>> {
        let mut query = self.db.prepare_cached(
            "SELECT id, at, kind, app, text, seconds, problem, pid FROM activity
             ORDER BY id DESC LIMIT ?1",
        )?;
        let mut rows = query.query([i64::try_from(limit).unwrap_or(i64::MAX)])?;
        let mut lines = Vec::new();
        while let Some(row) = rows.next()? {
            let kind: String = row.get(2)?;
            // A newer version may know more kinds than this one.
            if let Some(kind) = ActivityKind::ALL.into_iter().find(|known| known.name() == kind) {
                let mut line = Activity {
                    at: timestamp(row.get(1)?),
                    kind,
                    app: row.get(3)?,
                    text: row.get(4)?,
                    seconds: row.get(5)?,
                    problem: row.get(6)?,
                    pid: row.get(7)?,
                };
                // Nobody was left to write it down when the process was killed.
                if kind == ActivityKind::Call && line.seconds.is_none() && !line.is_running() {
                    line.problem = Some("stopped".into());
                }
                lines.push((row.get(0)?, line));
            }
        }
        lines.reverse();
        Ok(lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_runs_until_its_answer() {
        let store = Store::in_memory().expect("store");
        store.add_activity(ActivityKind::Start, "", "Check").expect("add");
        let call = store.add_activity(ActivityKind::Call, "Slack", "read thread").expect("add");
        let last = || store.activity(1).expect("read").remove(0).1;
        assert!(last().is_running());
        store.end_activity(call, 1.5, Some("No access")).expect("end");
        assert!(!last().is_running());
        assert_eq!(last().problem.as_deref(), Some("No access"));
        assert_eq!(store.activity(10).expect("read").len(), 2);

        store
            .db
            .execute("UPDATE activity SET pid = ?1, seconds = NULL, problem = NULL", [u32::MAX])
            .expect("kill");
        assert_eq!(last().problem.as_deref(), Some("stopped"));
    }
}
