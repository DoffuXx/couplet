//! A run that reads connectors, and nothing else.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::Claude;
use super::doing::{Doing, Progress, describe_call};
use super::guard::Policy;
use super::stream::{Cancel, Run, StreamEvent};
use crate::connector::Connector;
use crate::error::{Error, Result};
use crate::inbox::RunKind;
use crate::paths::create_private_dir;

/// The tool that Claude Code offers for an answer with a schema.
const ANSWER_TOOL: &str = "StructuredOutput";

/// What to read, and in which form to answer.
pub(super) struct Reading<'a> {
    /// What it is for, for the page about usage.
    pub kind: RunKind,
    /// The apps. Only their read tools can be called.
    pub connectors: Vec<&'a Connector>,
    /// The system prompt.
    pub system: &'a str,
    /// The prompt.
    pub prompt: String,
    /// The JSON schema of the answer.
    pub schema: &'a str,
    /// Steps it may take.
    pub max_turns: &'a str,
    /// Estimated cost it may reach.
    pub max_usd: f64,
    /// A field that every entry of the answer has once, to count them while they are
    /// written.
    pub counts: &'a str,
    /// Says how many entries are written.
    pub writing: &'a dyn Fn(usize) -> String,
}

/// What came of it.
pub(super) struct Read {
    /// The answer, in the form of the schema.
    pub answer: Value,
    /// The state of every MCP server.
    pub servers: Vec<(String, String)>,
    /// Claude Code's estimate of the cost in dollars.
    pub cost_usd: f64,
}

impl Claude {
    /// Lets Claude read, behind the guard.
    pub(super) fn read(
        &self,
        reading: Reading<'_>,
        cancel: &Cancel,
        on_progress: Progress<'_>,
    ) -> Result<Read> {
        self.version()?;
        let folder = self.paths.headless_dir();
        create_private_dir(&folder)?;
        let connectors = &reading.connectors;
        let tools: BTreeMap<_, _> = connectors
            .iter()
            .flat_map(|connector| {
                let name = |tool: &str| connector.full_tool_name(tool);
                connector.read.iter().map(move |read| (name(&read.tool), read.clone()))
            })
            .collect();
        let allowed = tools.keys().cloned().collect::<Vec<_>>().join(",");
        let tally = folder.join(format!("tally-{}", uuid::Uuid::new_v4()));
        let policy_file = Policy::Read { tools, tally: tally.clone() }.save(&folder)?;

        let run = Run {
            kind: reading.kind,
            guard: Some(policy_file.command()?),
            prompt: reading.prompt,
            args: [
                "--model",
                &self.config.check_model,
                "--system-prompt",
                reading.system,
                "--max-turns",
                reading.max_turns,
                "--max-budget-usd",
                &reading.max_usd.to_string(),
                "--tools",
                "ToolSearch",
                "--allowedTools",
                &allowed,
                "--json-schema",
                reading.schema,
                // The answer takes longer than all the reading, and only the parts of it
                // say how far it is.
                "--include-partial-messages",
            ]
            .map(str::to_owned)
            .to_vec(),
        };

        on_progress(Doing::Phase("Starting Claude".into()));
        let mut listener = Listener {
            connectors,
            marker: format!("\"{}\"", reading.counts),
            writing: reading.writing,
            on_progress,
            servers: Vec::new(),
            called: BTreeMap::new(),
            answered: BTreeSet::new(),
            written: None,
        };
        let outcome = self.run(run, cancel, |event| listener.hear(event));
        let guarded = std::fs::read_to_string(&tally).unwrap_or_default();
        let _ = std::fs::remove_file(&tally);
        let guarded: BTreeSet<_> = guarded.lines().map(str::to_owned).collect();
        if !listener.answered.is_subset(&guarded) {
            return Err(Error::ReadPastGuard);
        }
        let outcome = outcome?;
        let answer = outcome
            .answer
            .ok_or_else(|| Error::Claude("the check ended without a result".into()))?;
        Ok(Read { answer, servers: listener.servers, cost_usd: outcome.cost_usd })
    }
}

/// Follows the stream of a run, and tells what it means.
struct Listener<'a> {
    connectors: &'a [&'a Connector],
    /// Stands once in every entry of the answer.
    marker: String,
    writing: &'a dyn Fn(usize) -> String,
    on_progress: Progress<'a>,
    servers: Vec<(String, String)>,
    /// Calls to an app that have no answer yet, and the name of the app's server.
    called: BTreeMap<String, Option<String>>,
    /// Calls that brought something back. One that failed read nothing.
    answered: BTreeSet<String>,
    /// The answer as far as it is written.
    written: Option<String>,
}

impl Listener<'_> {
    fn is_listed(&self, server: &str) -> bool {
        self.servers.iter().any(|(name, _)| name == server)
    }

    fn hear(&mut self, event: StreamEvent) {
        match event {
            StreamEvent::Started { servers } => {
                self.servers = servers;
                (self.on_progress)(Doing::Phase("Finding your apps".into()));
            }
            StreamEvent::Writes { tool } => {
                self.written = (tool == ANSWER_TOOL).then(String::new);
                if self.written.is_some() {
                    (self.on_progress)(Doing::Phase((self.writing)(0)));
                }
            }
            StreamEvent::Written(part) => {
                let Some(written) = &mut self.written else { return };
                let before = written.matches(&self.marker).count();
                written.push_str(&part);
                let count = written.matches(&self.marker).count();
                if count > before {
                    (self.on_progress)(Doing::Phase((self.writing)(count)));
                }
            }
            StreamEvent::ToolCall { id, name, input } => {
                if name.starts_with("mcp__") {
                    let connector =
                        self.connectors.iter().find(|it| name.starts_with(&it.full_tool_name("")));
                    let server = connector.map(|it| it.server_name().to_owned());
                    self.called.insert(id.clone(), server);
                }
                if let Some((app, tool)) = app_of(&name, self.connectors) {
                    let text = describe_call(&tool, &input);
                    (self.on_progress)(Doing::Call { id, app, text });
                }
            }
            StreamEvent::ToolAnswer { id, problem } => {
                if let Some(server) = self.called.remove(&id)
                    && problem.is_none()
                {
                    self.answered.insert(id.clone());
                    // The list from the start misses a server that took longer to connect.
                    if let Some(server) = server.filter(|it| !self.is_listed(it)) {
                        self.servers.push((server, "connected".into()));
                    }
                }
                (self.on_progress)(Doing::Answer { id, problem });
            }
            StreamEvent::Says(words) => {
                if let Some(words) = Doing::words(&words) {
                    (self.on_progress)(words);
                }
            }
        }
    }
}

/// The app that a tool belongs to, and the tool's name without the app's.
fn app_of(tool: &str, connectors: &[&Connector]) -> Option<(String, String)> {
    connectors.iter().find_map(|connector| {
        let short = tool.strip_prefix(&connector.full_tool_name(""))?;
        let short = short.strip_prefix(&format!("{}_", connector.name)).unwrap_or(short);
        Some((connector.label.clone(), short.to_owned()))
    })
}

/// Tells Claude which tools it has for an app, and how to load them.
pub(super) fn tools_of(connector: &Connector) -> String {
    let tools: Vec<_> =
        connector.read.iter().map(|read| connector.full_tool_name(&read.tool)).collect();
    format!("Tools, load them in one ToolSearch call with \"select:{}\".", tools.join(","))
}

#[cfg(test)]
mod tests {
    use super::super::check::tests::connectors;
    use super::*;

    #[test]
    fn a_tool_is_known_by_its_app() {
        let connectors = connectors();
        let connectors: Vec<_> = connectors.iter().collect();
        let tool = "mcp__claude_ai_ClickUp__clickup_get_task_comments";
        let expected = ("ClickUp".to_owned(), "get_task_comments".to_owned());
        assert_eq!(app_of(tool, &connectors), Some(expected));
        assert_eq!(app_of("ToolSearch", &connectors), None);
    }

    #[test]
    fn it_says_what_happens_and_remembers_what_was_read() {
        let connectors = connectors();
        let connectors: Vec<_> = connectors.iter().collect();
        let mut said = Vec::new();
        let mut on_progress = |doing: Doing| said.extend(doing.headline());
        let mut listener = Listener {
            connectors: &connectors,
            marker: "\"title\"".into(),
            writing: &|count| format!("Writing {count}"),
            on_progress: &mut on_progress,
            servers: Vec::new(),
            called: BTreeMap::new(),
            answered: BTreeSet::new(),
            written: None,
        };
        let call = |id: &str| StreamEvent::ToolCall {
            id: id.into(),
            name: "mcp__claude_ai_Slack__slack_read_thread".into(),
            input: serde_json::json!({ "limit": 5 }),
        };
        let answer = |id: &str, problem: Option<&str>| StreamEvent::ToolAnswer {
            id: id.into(),
            problem: problem.map(str::to_owned),
        };
        for event in [
            call("1"),
            call("2"),
            answer("1", None),
            answer("2", Some("No such tool")),
            StreamEvent::Written("\"title\" of something else".into()),
            StreamEvent::Writes { tool: ANSWER_TOOL.into() },
            StreamEvent::Written("{\"tit".into()),
            StreamEvent::Written("le\": \"a\"".into()),
        ] {
            listener.hear(event);
        }
        assert_eq!(listener.answered.iter().collect::<Vec<_>>(), ["1"]);
        let read = "Slack: read thread, limit 5";
        assert_eq!(said, [read, read, "Writing 0", "Writing 1"]);
    }
}
