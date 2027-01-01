//! The second half of a check: is what the inbox still shows really still open?
//!
//! The first half only sees what changed. A thread that ended with a thank you, or a task
//! that somebody else finished, may never show up there again.

use jiff::ZonedDateTime;
use serde::Deserialize;
use serde_json::json;

use super::Claude;
use super::doing::Progress;
use super::prompts::{self, Prompt};
use super::reading::{Reading, tools_of};
use super::stream::Cancel;
use crate::connector::Connector;
use crate::error::Result;
use crate::inbox::{Item, RunKind};

const SCHEMA: &str = include_str!("../../prompts/recheck.schema.json");

/// Steps it may take. Loading the tools, one round of calls and the answer need four.
const MAX_TURNS: &str = "15";

/// What to look at again.
#[derive(Debug)]
pub struct RecheckRequest<'a> {
    /// The apps that the items come from.
    pub connectors: Vec<&'a Connector>,
    /// The items.
    pub items: &'a [Item],
    /// Statuses that mean that a task is over.
    pub finished: &'a [String],
    /// The time right now.
    pub now: &'a ZonedDateTime,
    /// What is left of the budget of the check.
    pub max_usd: f64,
}

/// How an item stands in its app.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
#[serde(default)]
pub struct Verdict {
    /// Connector name.
    pub source: String,
    /// The subject's ID.
    pub id: String,
    /// Its status there, for apps that have one.
    pub status: String,
    /// Nobody has to do anything about it any more.
    pub finished: bool,
    /// Why, in a few words.
    pub reason: String,
}

#[derive(Debug, Deserialize)]
struct Answer {
    items: Vec<Verdict>,
}

impl Claude {
    /// Looks at known items again. Returns a verdict for each one that could be read, and
    /// the estimated cost.
    pub fn recheck(
        &self,
        request: &RecheckRequest<'_>,
        cancel: &Cancel,
        on_progress: Progress<'_>,
    ) -> Result<(Vec<Verdict>, f64)> {
        let total = request.items.len();
        let system = prompts::system(&self.paths, &[Prompt::Recheck, Prompt::Finished])?;
        let reading = Reading {
            kind: RunKind::Check,
            connectors: request.connectors.clone(),
            system: &system,
            prompt: prompt(request)?,
            schema: SCHEMA,
            max_turns: MAX_TURNS,
            max_usd: request.max_usd,
            counts: "id",
            writing: &|count| format!("Looking at older items again, {count} of {total}"),
        };
        let read = self.read(reading, cancel, on_progress)?;
        let answer: Answer = serde_json::from_value(read.answer)?;
        Ok((answer.items, read.cost_usd))
    }
}

fn prompt(request: &RecheckRequest<'_>) -> Result<String> {
    use std::fmt::Write as _;

    let mut out = format!(
        "Now: {}\nFinished statuses: {}\n",
        request.now.strftime("%A %Y-%m-%dT%H:%M:%S%:z"),
        request.finished.join(", ")
    );
    for connector in &request.connectors {
        let _ = write!(
            out,
            "\n<source name=\"{}\">\n{}\n\n{}\n</source>\n",
            connector.name,
            tools_of(connector),
            connector.recheck.trim()
        );
    }
    let items: Vec<_> = request
        .items
        .iter()
        .map(|item| {
            json!({
                "source": item.source,
                "id": item.external_id,
                "title": item.title,
                "asked_at": item.open_question().map(|question| question.at),
            })
        })
        .collect();
    let _ = write!(out, "\nItems:\n{}\n", serde_json::to_string(&items)?);
    Ok(out)
}
