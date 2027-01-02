//! `couplet brief`: the morning brief as plain lines, for a shell that just opened.

use std::io::{self, Write};

use jiff::ZonedDateTime;

use crate::engine::brief_of_now;
use crate::error::Result;
use crate::workspace::Workspace;

/// Prints the brief.
pub fn brief(workspace: &Workspace) -> Result<()> {
    let brief = brief_of_now(workspace, &ZonedDateTime::now())?;
    let mut out = io::stdout().lock();
    if !brief.warning.is_empty() {
        writeln!(out, "! {}\n", brief.warning)?;
    }
    writeln!(out, "{}", brief.title)?;
    for (index, ask) in brief.asks.iter().enumerate() {
        writeln!(out, "  {}. {}", index + 1, ask.name)?;
        for line in [&ask.news, &ask.next].into_iter().filter(|line| !line.is_empty()) {
            writeln!(out, "     {line}")?;
        }
    }
    if brief.more > 0 {
        writeln!(out, "  and {} more", brief.more)?;
    }
    for (title, lines) in &brief.parts {
        writeln!(out, "\n{title}")?;
        for line in lines {
            writeln!(out, "  {line}")?;
        }
    }
    Ok(())
}
