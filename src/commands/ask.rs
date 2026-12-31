//! `couplet ask`: a question about the inbox, answered in the shell.

use std::io::{self, Write};

use crate::claude::Cancel;
use crate::engine::{Recorder, items_of_now};
use crate::error::{Error, Result};
use crate::inbox::ASKED;
use crate::text;
use crate::workspace::Workspace;

/// The line in the log that says what went to Claude.
pub fn asked(question: &str, count: usize) -> String {
    let items = if count == 1 { "1 item".into() } else { format!("{count} items") };
    format!("{ASKED}{items}: {}", text::truncate(&text::single_line(question), 200))
}

/// Asks Claude and prints the answer.
pub fn ask(workspace: &Workspace, question: &str) -> Result<()> {
    if text::has_secret(question) {
        return Err(Error::other("That looks like a password, so Claude was not asked"));
    }
    let items = items_of_now(workspace)?;
    let recorder = Recorder::start(&workspace.store, &asked(question, items.len()));
    let result = workspace.claude.ask(&items, question, None, &Cancel::default());
    recorder.finish(&result, |_| "Answered".into());
    let answer = result?;
    let mut out = io::stdout().lock();
    writeln!(out, "{}", answer.text)?;
    for item in items.iter().filter(|item| answer.items.contains(&item.id)) {
        writeln!(out, "  {} {}", item.reference, item.title)?;
    }
    Ok(())
}
