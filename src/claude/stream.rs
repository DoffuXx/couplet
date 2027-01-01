//! Runs `claude -p` and follows what it reports, line by line.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::CommandExt;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use jiff::Timestamp;
use serde_json::{Value, json};

use super::Claude;
use crate::error::{Error, Result};
use crate::inbox::{RunKind, RunRecord, Store, Tokens};
use crate::paths::create_private_dir;
use crate::process::{stop, wait_until};
use crate::text;

/// Time between two looks at a request to stop.
const POLL: Duration = Duration::from_millis(100);

/// How long the binary may take to end after its result.
const LAST_WORDS: Duration = Duration::from_secs(3);

/// Stops a run from another thread.
#[derive(Debug, Clone, Default)]
pub struct Cancel(Arc<AtomicBool>);

impl Cancel {
    /// Stops the run when a flag is set, such as the one of a signal.
    pub fn on(flag: Arc<AtomicBool>) -> Self {
        Self(flag)
    }

    /// Asks the run to stop.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    /// Makes it ready for the next run.
    pub fn reset(&self) {
        self.0.store(false, Ordering::Relaxed);
    }

    /// Whether somebody asked it to stop.
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// One headless run.
#[derive(Debug, Default)]
pub(super) struct Run {
    /// What it is for, for the page about usage.
    pub kind: RunKind,
    /// Flags after the ones that every run has.
    pub args: Vec<String>,
    /// The command that decides about connector calls.
    pub guard: Option<Vec<String>>,
    /// The prompt. It goes through stdin, so nothing private shows in the process list.
    pub prompt: String,
}

/// An event in the stream that this app cares about.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum StreamEvent {
    /// The run started, with the state of every MCP server.
    Started { servers: Vec<(String, String)> },
    /// Claude starts to write the input of a tool.
    Writes { tool: String },
    /// The next part of that input.
    Written(String),
    /// Claude calls a tool.
    ToolCall { id: String, name: String, input: Value },
    /// A tool answered. With a reason when it failed.
    ToolAnswer { id: String, problem: Option<String> },
    /// Claude says or thinks something on the way.
    Says(String),
}

/// How a run ended.
#[derive(Debug, Clone, Default)]
pub(super) struct Outcome {
    /// The answer that fits the JSON schema, when one was asked for.
    pub answer: Option<Value>,
    /// Claude Code's estimate of the cost in dollars.
    pub cost_usd: f64,
}

impl Claude {
    /// Runs `claude -p` to its end.
    pub(super) fn run(
        &self,
        run: Run,
        cancel: &Cancel,
        mut on_event: impl FnMut(StreamEvent),
    ) -> Result<Outcome> {
        let folder = self.paths.headless_dir();
        create_private_dir(&folder)?;
        let mut child = self
            .command()?
            .args(["--print", "--output-format", "stream-json", "--verbose"])
            .args(["--permission-mode", "dontAsk", "--permission-prompts", "none"])
            .arg("--no-session-persistence")
            .args(["--settings", &settings(run.guard.as_deref()).to_string()])
            .args(&run.args)
            .current_dir(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()?;

        let kind = run.kind;
        let mut stdin = child.stdin.take().expect("stdin is piped");
        thread::spawn(move || stdin.write_all(run.prompt.as_bytes()));
        let stderr = child.stderr.take().expect("stderr is piped");
        let (complain, complaints) = mpsc::channel();
        thread::spawn(move || {
            let mut text = String::new();
            // Only the start matters, but the pipe has to be emptied to its end.
            let mut reader = BufReader::new(stderr);
            let _ = reader.by_ref().take(8192).read_to_string(&mut text);
            let _ = complain.send(text);
            let _ = std::io::copy(&mut reader, &mut std::io::sink());
        });
        let (sender, lines) = mpsc::channel();
        let stdout = child.stdout.take().expect("stdout is piped");
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(std::io::Result::ok) {
                if sender.send(line).is_err() {
                    break;
                }
            }
        });

        let timeout = self.config.timeout.unsigned_abs();
        let deadline = Instant::now() + timeout;
        let mut result = None;
        while result.is_none() {
            match lines.recv_timeout(POLL) {
                Ok(line) => match serde_json::from_str::<Value>(&line) {
                    Ok(message) if message["type"] == "result" => result = Some(message),
                    Ok(message) => events(&message).for_each(&mut on_event),
                    Err(_) => {}
                },
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
            if cancel.is_cancelled() {
                stop(&mut child);
                return Err(Error::Cancelled);
            }
            if Instant::now() > deadline {
                stop(&mut child);
                return Err(Error::TimedOut(timeout.as_secs()));
            }
        }
        // The result is the last thing that matters, so nobody waits long for the rest.
        if wait_until(&mut child, Instant::now() + LAST_WORDS)?.is_none() {
            stop(&mut child);
        }
        match result {
            Some(result) => {
                // A run that failed used something too. Counting must not fail it, though.
                let _ = Store::open(&self.paths.database())
                    .and_then(|store| store.record_run(&record(kind, &result)));
                finish(&result)
            }
            None => Err(explain(&complaints.recv_timeout(LAST_WORDS).unwrap_or_default())),
        }
    }
}

/// What a run used, from its last message.
fn record(kind: RunKind, result: &Value) -> RunRecord {
    // By model, this also covers the small helpers of a run.
    let models = result["modelUsage"].as_object().into_iter().flatten().map(|(_, usage)| {
        let count = |name: &str| usage[name].as_u64().unwrap_or_default();
        Tokens {
            input: count("inputTokens"),
            output: count("outputTokens"),
            cache_read: count("cacheReadInputTokens"),
            cache_write: count("cacheCreationInputTokens"),
        }
    });
    let mut tokens = Tokens::default();
    models.for_each(|of_model| tokens += of_model);
    if tokens == Tokens::default() {
        tokens = read_tokens(&result["usage"]);
    }
    let cost_usd = result["total_cost_usd"].as_f64().unwrap_or_default();
    RunRecord { at: Timestamp::now(), kind, tokens, cost_usd }
}

/// The counts as Claude's API names them.
pub(super) fn read_tokens(usage: &Value) -> Tokens {
    let count = |name: &str| usage[name].as_u64().unwrap_or_default();
    Tokens {
        input: count("input_tokens"),
        output: count("output_tokens"),
        cache_read: count("cache_read_input_tokens"),
        cache_write: count("cache_creation_input_tokens"),
    }
}

/// Reads the last message of a run.
fn finish(result: &Value) -> Result<Outcome> {
    let text = result["result"].as_str().unwrap_or_default();
    if result["is_error"] == true {
        return Err(match result["subtype"].as_str() {
            Some("error_max_budget_usd") => Error::OverBudget,
            Some("error_max_turns") => Error::Claude("it needed too many steps".into()),
            _ => explain(text),
        });
    }
    Ok(Outcome {
        answer: result.get("structured_output").filter(|answer| !answer.is_null()).cloned(),
        cost_usd: result["total_cost_usd"].as_f64().unwrap_or_default(),
    })
}

/// Picks the events out of one message of the stream.
fn events(message: &Value) -> impl Iterator<Item = StreamEvent> {
    let mut found = Vec::new();
    let blocks = || message["message"]["content"].as_array().into_iter().flatten();
    let string = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    match message["type"].as_str() {
        Some("system") if message["subtype"] == "init" => {
            let servers = message["mcp_servers"].as_array().into_iter().flatten();
            found.push(StreamEvent::Started {
                servers: servers
                    .map(|server| (string(&server["name"]), string(&server["status"])))
                    .collect(),
            });
        }
        // Only runs that ask for them get these parts.
        Some("stream_event") => {
            let event = &message["event"];
            let part = &event["delta"]["partial_json"];
            if event["content_block"]["type"] == "tool_use" {
                found.push(StreamEvent::Writes { tool: string(&event["content_block"]["name"]) });
            } else if part.is_string() {
                found.push(StreamEvent::Written(string(part)));
            }
        }
        Some("assistant") => found.extend(blocks().filter_map(|block| {
            Some(match block["type"].as_str()? {
                "tool_use" => StreamEvent::ToolCall {
                    id: string(&block["id"]),
                    name: string(&block["name"]),
                    input: block["input"].clone(),
                },
                "text" => StreamEvent::Says(string(&block["text"])),
                "thinking" => StreamEvent::Says(string(&block["thinking"])),
                _ => return None,
            })
        })),
        Some("user") => {
            found.extend(blocks().filter(|block| block["type"] == "tool_result").map(|block| {
                StreamEvent::ToolAnswer {
                    id: string(&block["tool_use_id"]),
                    problem: (block["is_error"] == true).then(|| problem_of(&block["content"])),
                }
            }));
        }
        _ => {}
    }
    found.into_iter()
}

/// The start of an error that a tool gave, which is a text or a list of texts.
fn problem_of(content: &Value) -> String {
    let blocks = content.as_array().into_iter().flatten();
    let texts = blocks.map(|block| &block["text"]).chain([content]).filter_map(Value::as_str);
    let problem = texts.collect::<Vec<_>>().join(" ").replace("<tool_use_error>", "");
    let problem = problem.replace("</tool_use_error>", "");
    // The guard speaks through a hook, and nobody has to know its name.
    let problem = problem.split_once("hook error: ").map_or(problem.as_str(), |(_, why)| why);
    text::truncate(&text::single_line(problem), 160)
}

/// Finds the cause in what Claude Code printed.
pub(super) fn explain(message: &str) -> Error {
    let line = text::truncate(&text::single_line(message), 200);
    let lower = line.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|word| lower.contains(word));
    if has(&["not logged in", "/login", "auth login", "invalid api key", "oauth token has expired"])
    {
        Error::ClaudeSignedOut
    } else if has(&["usage limit", "session limit", "weekly limit", "hit your"]) {
        Error::UsageLimit(line)
    } else if line.is_empty() {
        Error::Claude("it stopped without an answer".into())
    } else {
        Error::Claude(line)
    }
}

/// Settings for a run that nobody watches.
///
/// Every connector call goes through the guard first, when there is one. Reading files
/// is denied, because Claude Code would otherwise replace `@/some/file` in a message
/// from somebody else with the contents of that file.
fn settings(guard: Option<&[String]>) -> Value {
    let mut settings = json!({
        // The person may have turned hooks off for themselves. The guard is one.
        "disableAllHooks": false,
        "permissions": { "deny": ["Read"] },
    });
    if let Some((command, args)) = guard.and_then(<[String]>::split_first) {
        let hook = json!({
            "type": "command",
            "command": command,
            "args": args,
            "timeout": 10,
            "onFailure": "block",
        });
        settings["hooks"] = json!({ "PreToolUse": [{ "matcher": "mcp__.*", "hooks": [hook] }] });
    }
    settings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_counted_over_all_models_of_a_run() {
        let model = json!({"inputTokens": 1, "outputTokens": 2, "cacheReadInputTokens": 3,
            "cacheCreationInputTokens": 4, "costUSD": 0.1});
        let usage = json!({"input_tokens": 7, "output_tokens": 1});
        let both = json!({"modelUsage": {"one": model, "two": model}, "usage": usage,
            "total_cost_usd": 0.2});
        let tokens = Tokens { input: 2, output: 4, cache_read: 6, cache_write: 8 };
        assert_eq!(record(RunKind::Check, &both).tokens, tokens);
        // Older versions of Claude Code only have the sum.
        let tokens = Tokens { input: 7, output: 1, ..Tokens::default() };
        assert_eq!(record(RunKind::Check, &json!({ "usage": usage })).tokens, tokens);
    }

    #[test]
    fn events_come_out_of_real_messages() {
        let init = json!({"type": "system", "subtype": "init", "mcp_servers":
            [{"name": "claude.ai Slack", "status": "needs-auth"}]});
        let servers = vec![("claude.ai Slack".into(), "needs-auth".into())];
        assert_eq!(events(&init).collect::<Vec<_>>(), [StreamEvent::Started { servers }]);

        let call = json!({"type": "assistant", "message": {"content": [
            {"type": "text", "text": "Looking"},
            {"type": "tool_use", "id": "t1", "name": "mcp__x__y", "input": {}}]}});
        let expected = [
            StreamEvent::Says("Looking".into()),
            StreamEvent::ToolCall { id: "t1".into(), name: "mcp__x__y".into(), input: json!({}) },
        ];
        assert_eq!(events(&call).collect::<Vec<_>>(), expected);

        let start = json!({"type": "stream_event", "event": {"type": "content_block_start",
            "content_block": {"type": "tool_use", "id": "t2", "name": "StructuredOutput"}}});
        let part = json!({"type": "stream_event", "event": {"type": "content_block_delta",
            "delta": {"type": "input_json_delta", "partial_json": "{\"it"}}});
        let writes = StreamEvent::Writes { tool: "StructuredOutput".into() };
        assert_eq!(events(&start).collect::<Vec<_>>(), [writes]);
        assert_eq!(events(&part).collect::<Vec<_>>(), [StreamEvent::Written("{\"it".into())]);

        let answer = json!({"type": "user", "message": {"content": [
            {"type": "tool_result", "tool_use_id": "t1", "is_error": true,
             "content": [{"type": "text", "text": "No\naccess"}]}]}});
        let problem = Some("No access".into());
        let expected = StreamEvent::ToolAnswer { id: "t1".into(), problem };
        assert_eq!(events(&answer).collect::<Vec<_>>(), [expected]);

        assert_eq!(events(&json!({"type": "user", "message": {"content": "hi"}})).count(), 0);
    }

    #[test]
    fn failures_get_a_cause() {
        assert!(matches!(explain("Not logged in · Please run /login"), Error::ClaudeSignedOut));
        assert!(matches!(explain("You've hit your session limit"), Error::UsageLimit(_)));
        assert!(matches!(explain(""), Error::Claude(_)));
        let budget = json!({"type": "result", "subtype": "error_max_budget_usd", "is_error": true});
        assert!(finish(&budget).expect_err("an error").to_string().contains("max_usd_per_check"));
    }
}
