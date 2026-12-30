//! The one error type of the crate.
//!
//! Every variant is a sentence that the person at the keyboard can act on, because
//! most of them end up in the footer of the terminal UI.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// Shorthand used all over the crate.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Everything that can go wrong.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The `claude` binary is not installed or not on `PATH`.
    #[error(
        "`{0}` was not found. Install Claude Code, or set claude.command in config.toml to a \
             program or its path. An alias of your shell does not count"
    )]
    ClaudeMissing(String),

    /// The installed Claude Code lacks flags this app relies on.
    #[error("Claude Code {found} is too old, {needed} or newer is needed. Run: claude update")]
    ClaudeTooOld {
        /// Version that is installed.
        found: String,
        /// Oldest version that works.
        needed: String,
    },

    /// Claude Code runs, but nobody is signed in.
    #[error("Claude Code is not signed in. Run: claude auth login")]
    ClaudeSignedOut,

    /// The plan's usage limit was reached.
    #[error("Claude usage limit reached: {0}")]
    UsageLimit(String),

    /// A headless run took too long and was stopped.
    #[error("Claude took longer than {0} seconds and was stopped")]
    TimedOut(u64),

    /// The person cancelled a headless run.
    #[error("Cancelled")]
    Cancelled,

    /// A headless run cost more than the settings allow.
    #[error("The check reached claude.max_usd_per_check before it was done")]
    OverBudget,

    /// A headless run failed for any other reason.
    #[error("Claude failed: {0}")]
    Claude(String),

    /// The reply may or may not have reached the other side.
    #[error(
        "Could not confirm the reply was posted. Look at the conversation before you send again"
    )]
    SendUnconfirmed,

    /// Something was posted without the guard, so it may not be what the person saw.
    #[error("A reply was posted, but Couplet could not check its words. Look at the conversation")]
    SentPastGuard,

    /// A connector was called without the guard, so nobody knows whether it only read.
    #[error(
        "The guard of this check did not run, so nothing was taken over. Hooks may be turned off by your organisation"
    )]
    ReadPastGuard,

    /// Another process is already checking.
    #[error("Another check is already running")]
    CheckRunning,

    /// A file could not be read or written.
    #[error("{path}: {source}")]
    File {
        /// The file in question.
        path: PathBuf,
        /// What the system said.
        source: std::io::Error,
    },

    /// `config.toml` or a connector file has a mistake in it.
    #[error("{}: {message} (in {})", name_of(path), path.display())]
    Config {
        /// The file with the mistake.
        path: PathBuf,
        /// Where and what the mistake is.
        message: String,
    },

    /// The local database failed.
    #[error("Inbox database: {0}")]
    Store(#[from] rusqlite::Error),

    /// The inbox cannot be opened at all.
    #[error("{path} cannot be opened: {cause}. Move this file away to start with an empty inbox")]
    Database {
        /// The database.
        path: PathBuf,
        /// What `SQLite` said.
        cause: rusqlite::Error,
    },

    /// Data did not have the expected shape.
    #[error("Unexpected data: {0}")]
    Json(#[from] serde_json::Error),

    /// Terminal or process input and output failed.
    #[error(transparent)]
    Io(#[from] std::io::Error),

    /// A mistake with a plain explanation and no special handling.
    #[error("{0}")]
    Other(String),
}

impl Error {
    /// Whether the program that reads the output has stopped reading.
    pub fn is_broken_pipe(&self) -> bool {
        let kind = match self {
            Self::Io(error) => Some(error.kind()),
            Self::Json(error) => error.io_error_kind(),
            _ => None,
        };
        kind == Some(ErrorKind::BrokenPipe)
    }

    /// An error that only needs a sentence.
    pub fn other(message: impl Into<String>) -> Self {
        Self::Other(message.into())
    }
}

/// The last part of a path, which is what a narrow window has room for.
fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

/// A mistake in a TOML file in one line, with the place first.
pub fn toml_mistake(text: &str, error: &toml::de::Error) -> String {
    let what = error.message().trim();
    let Some(start) = error.span().map(|span| span.start) else {
        return what.to_owned();
    };
    let before = text.get(..start).unwrap_or(text);
    let number = before.matches('\n').count();
    let line = text.lines().nth(number).unwrap_or_default().trim();
    format!("line {}, `{line}`: {what}", number + 1)
}

/// Adds the file name to an I/O error.
pub trait AtPath<T> {
    /// Names the file that the operation was about.
    fn at(self, path: impl Into<PathBuf>) -> Result<T>;
}

impl<T> AtPath<T> for std::io::Result<T> {
    fn at(self, path: impl Into<PathBuf>) -> Result<T> {
        self.map_err(|source| Error::File { path: path.into(), source })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mistake_in_a_file_starts_with_its_place() {
        let text = "[a]\nb = 1\nb = 2\n";
        let error = toml::from_str::<toml::Table>(text).expect_err("b is there twice");
        let mistake = Error::Config {
            path: "/home/sam/config.toml".into(),
            message: toml_mistake(text, &error),
        };
        let shown = mistake.to_string();
        assert!(shown.starts_with("config.toml: line 3, `b = 2`: "), "{shown}");
        assert!(shown.ends_with("(in /home/sam/config.toml)"), "{shown}");
    }
}
