//! One check: read every connector, and turn what is new into inbox items.
//!
//! All connectors share one run. That is the cheapest way, because the instructions are
//! paid for once, and Claude can see that a message and a task are about the same thing.

use std::collections::BTreeSet;

use jiff::{Timestamp, ZonedDateTime};
use serde_json::json;

use super::Claude;
use super::answer::{Answer, convert, health};
use super::doing::Progress;
use super::prompts::{self, Prompt};
use super::reading::{Reading, tools_of};
use super::recheck::Verdict;
use super::stream::Cancel;
use crate::connector::Connector;
use crate::error::{Error, Result};
use crate::inbox::{Item, RunKind};

pub(super) const SCHEMA: &str = include_str!("../../prompts/check.schema.json");

/// Steps a check may take. Reading three apps needs about fifteen.
const MAX_TURNS: &str = "40";

/// What to look for.
#[derive(Debug)]
pub struct CheckRequest<'a> {
    /// Where to look.
    pub sources: Vec<Source<'a>>,
    /// The time right now, in the person's time zone.
    pub now: ZonedDateTime,
    /// Items that are not finished, so Claude can say which ones are.
    pub known: &'a [Item],
    /// Statuses that mean that a task is over.
    pub finished: &'a [String],
    /// Read this one item completely instead of looking for new ones.
    pub focus: Option<&'a Item>,
    /// Estimated cost it may reach.
    pub max_usd: f64,
}

/// One place to look.
#[derive(Debug, Clone, Copy)]
pub struct Source<'a> {
    /// How.
    pub connector: &'a Connector,
    /// Only what happened after this moment. Each source has its own, because one that
    /// failed has to catch up later.
    pub since: Timestamp,
}

/// What a check found.
#[derive(Debug, Default)]
pub struct CheckOutcome {
    /// New and changed items.
    pub findings: Vec<Finding>,
    /// Known items that are finished in the other app.
    pub resolved: Vec<Verdict>,
    /// How each connector did.
    pub health: Vec<SourceHealth>,
    /// Claude Code's estimate of the cost in dollars.
    pub cost_usd: f64,
}

impl CheckOutcome {
    /// Adds what a second look at some of the sources found.
    pub fn add(&mut self, rest: Self) {
        self.health.retain(|old| !rest.health.iter().any(|new| new.source == old.source));
        self.health.extend(rest.health);
        self.findings.extend(rest.findings);
        self.resolved.extend(rest.resolved);
        self.cost_usd += rest.cost_usd;
    }
}

/// Something that a check found.
#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    /// The item.
    pub item: Item,
    /// Why it is finished already, if it is.
    pub finished: Option<String>,
}

/// How a connector did in a check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceHealth {
    /// Connector name.
    pub source: String,
    /// Why it was not read, or nothing when it was.
    pub problem: Option<String>,
    /// The name of its server, when it is not the one that was asked for.
    pub goes_by: Option<String>,
}

impl Claude {
    /// Reads the connectors.
    pub fn check(
        &self,
        request: &CheckRequest<'_>,
        cancel: &Cancel,
        on_progress: Progress<'_>,
    ) -> Result<CheckOutcome> {
        if request.sources.is_empty() {
            return Err(Error::other(
                "No app is on yet. Press I in the inbox to choose some, or run: couplet init",
            ));
        }
        let system = prompts::system(
            &self.paths,
            &[Prompt::Check, Prompt::Finished, Prompt::AboutMe, Prompt::MyStyle],
        )?;
        let reading = Reading {
            kind: RunKind::Check,
            connectors: request.sources.iter().map(|source| source.connector).collect(),
            system: &system,
            prompt: prompt(request)?,
            schema: SCHEMA,
            max_turns: MAX_TURNS,
            max_usd: request.max_usd,
            counts: "title",
            writing: &|count| match count {
                0 => "Writing down what it found".into(),
                count => format!("Writing down what it found, {count} so far"),
            },
        };
        let read = self.read(reading, cancel, on_progress)?;
        let answer: Answer = serde_json::from_value(read.answer)?;
        Ok(CheckOutcome {
            health: request
                .sources
                .iter()
                .map(|Source { connector, .. }| health(connector, &read.servers, &answer.sources))
                .collect(),
            findings: answer.items.into_iter().filter_map(|item| convert(item, request)).collect(),
            resolved: answer.resolved,
            cost_usd: read.cost_usd,
        })
    }
}

/// The part of the prompt that changes with every check.
fn prompt(request: &CheckRequest<'_>) -> Result<String> {
    use std::fmt::Write as _;

    let mut out = format!(
        "Now: {}\nFinished statuses: {}\n",
        request.now.strftime("%A %Y-%m-%dT%H:%M:%S%:z"),
        request.finished.join(", ")
    );
    if let Some(item) = request.focus {
        let _ = write!(
            out,
            "\nRead only this one item, completely and from its beginning, and return only this \
             item, also when it is finished: source \"{}\", id \"{}\". Ignore the start times.\n",
            item.source, item.external_id
        );
    }
    for Source { connector, since } in &request.sources {
        let _ = write!(
            out,
            "\n<source name=\"{}\">\nStart time: {since} (Unix {})\n{}\n\n{}\n</source>\n",
            connector.name,
            since.as_second(),
            tools_of(connector),
            connector.instructions.trim()
        );
    }
    let known: Vec<_> = request
        .known
        .iter()
        .filter(|item| request.sources.iter().any(|source| source.connector.name == item.source))
        .map(|item| {
            json!({
                "source": item.source,
                "id": item.external_id,
                "reference": item.reference,
                "newest_message": item.messages.last().map(|message| message.at),
            })
        })
        .collect();
    // From every app, because a message and a task can be about the same thing.
    let topics: BTreeSet<_> = request.known.iter().map(|item| item.triage.topic.as_str()).collect();
    let topics: Vec<_> = topics.into_iter().filter(|topic| !topic.is_empty()).collect();
    let _ = write!(out, "\nTopics in use: {}\n", serde_json::to_string(&topics)?);
    let _ = write!(out, "\nKnown items:\n{}\n", serde_json::to_string(&known)?);
    Ok(out)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub fn connectors() -> Vec<Connector> {
        let names = ["clickup", "slack", "circleback"].map(String::from);
        Connector::load_all(&names, std::path::Path::new("/nowhere")).expect("connectors")
    }

    fn sources(connectors: &[Connector]) -> Vec<Source<'_>> {
        let since = "2026-03-01T00:00:00Z".parse().expect("time");
        connectors.iter().map(|connector| Source { connector, since }).collect()
    }

    pub fn request(connectors: &[Connector]) -> CheckRequest<'_> {
        CheckRequest {
            sources: sources(connectors),
            now: "2026-03-02T09:30[Europe/Paris]".parse().expect("time"),
            known: &[],
            finished: &[],
            focus: None,
            max_usd: 0.5,
        }
    }
}
