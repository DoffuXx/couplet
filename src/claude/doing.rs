//! What a run is doing right now, in words for the person who waits.
//!
//! The words come out of the stream of Claude Code. Most of them repeat text that a model
//! wrote or that came from an app, so they are cleaned like everything else from outside.

use serde_json::Value;

use crate::text;

/// Longest line of the log.
const MAX_CHARS: usize = 160;

/// Longest value of an argument.
const MAX_VALUE_CHARS: usize = 60;

/// Arguments that say nothing to a person.
const NOISE: [&str; 4] = ["workspace_id", "response_format", "needsMemberMap", "pagination"];

/// One thing that a run does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Doing {
    /// What it is busy with while it calls nothing.
    Phase(String),
    /// A call to an app.
    Call {
        /// Belongs to the answer with the same ID.
        id: String,
        /// Name of the app.
        app: String,
        /// The tool and its arguments.
        text: String,
    },
    /// The answer to a call.
    Answer {
        /// The call.
        id: String,
        /// Why it failed, if it did.
        problem: Option<String>,
    },
    /// Something that Claude said on the way.
    Words(String),
    /// What came of it.
    Result(String),
    /// The numbers of the items that it looks at from now on.
    Items(Vec<i64>),
}

/// Receives what a run does while it does it.
pub type Progress<'a> = &'a mut dyn FnMut(Doing);

impl Doing {
    /// What Claude said, or nothing when it said nothing.
    pub(super) fn words(said: &str) -> Option<Self> {
        let said = line(said);
        (!said.is_empty()).then_some(Self::Words(said))
    }

    /// The line for the bottom of the screen. Nothing when the last one is still true.
    pub fn headline(&self) -> Option<String> {
        match self {
            Self::Phase(text) => Some(text.clone()),
            Self::Call { app, text, .. } => Some(format!("{app}: {text}")),
            Self::Answer { .. } | Self::Words(_) | Self::Result(_) | Self::Items(_) => None,
        }
    }
}

/// `filter tasks, assignees me, order by updated` for a connector tool and its input.
pub(super) fn describe_call(tool: &str, input: &Value) -> String {
    let mut parts = vec![words_of(tool)];
    // The long ones come last, because they are what gets cut off.
    let (long, short): (Vec<_>, Vec<_>) =
        input.as_object().into_iter().flatten().partition(|(_, value)| value.is_object());
    for (name, value) in short.into_iter().chain(long) {
        if !NOISE.contains(&name.as_str()) {
            let value = value_of(value);
            if !value.is_empty() {
                parts.push(format!("{} {value}", words_of(name)));
            }
        }
    }
    line(&parts.join(", "))
}

/// What a session does with a tool of Claude Code, such as `Edits header.css`.
pub fn describe_work(tool: &str, input: &Value) -> String {
    let field = |name: &str| input[name].as_str().unwrap_or_default();
    let file = || {
        let path = [field("file_path"), field("notebook_path")].concat();
        path.rsplit('/').next().unwrap_or_default().to_owned()
    };
    let work = match tool {
        "Read" => format!("Reads {}", file()),
        "Edit" | "MultiEdit" | "NotebookEdit" => format!("Edits {}", file()),
        "Write" => format!("Writes {}", file()),
        "Bash" if !field("description").is_empty() => field("description").to_owned(),
        "Bash" => {
            program(field("command")).map_or("Runs a command".into(), |it| format!("Runs {it}"))
        }
        "Grep" | "Glob" => format!("Searches for {}", field("pattern")),
        "WebFetch" => format!("Reads {}", host(field("url")).unwrap_or("a page")),
        "WebSearch" => format!("Searches the web for {}", field("query")),
        "Agent" | "Task" => format!("Starts a helper: {}", field("description")),
        _ => match tool.strip_prefix("mcp__").and_then(|tool| tool.split_once("__")) {
            Some((server, tool)) => {
                let app = server.strip_prefix("claude_ai_").unwrap_or(server).replace('_', " ");
                let own = format!("{}_", app.to_lowercase());
                format!("{app}: {}", words_of(tool.strip_prefix(&own).unwrap_or(tool)))
            }
            None => format!("Uses {}", words_of(tool)),
        },
    };
    line(&work)
}

/// The program that a command starts. The rest of a command can hold a password, and this ends
/// up on the screen and in the log.
fn program(command: &str) -> Option<&str> {
    let name = command.split_whitespace().next()?.rsplit('/').next()?;
    let is_plain = |c: char| c.is_ascii_alphanumeric() || "-_.+".contains(c);
    (!name.is_empty() && name.chars().all(is_plain)).then_some(name)
}

/// The host of a web page. The rest of an address can hold a key or a password too.
fn host(url: &str) -> Option<&str> {
    let (_, rest) = url.split_once("://")?;
    let host = rest.split(['/', '\\', '?', '#']).next()?.rsplit('@').next()?;
    (!host.is_empty()).then_some(host)
}

/// A line of the log.
fn line(value: &str) -> String {
    text::truncate(&text::single_line(value), MAX_CHARS)
}

/// `get_task_comments` and `SearchActionItems` as words.
fn words_of(name: &str) -> String {
    let mut words = String::new();
    let mut was_small = false;
    for c in name.chars() {
        if c == '_' || c == '-' || (was_small && c.is_uppercase()) {
            words.push(' ');
        }
        if c != '_' && c != '-' {
            words.extend(c.to_lowercase());
        }
        was_small = c.is_lowercase();
    }
    words
}

/// A value as somebody would write it down.
fn value_of(value: &Value) -> String {
    let words = match value {
        Value::Null => String::new(),
        Value::String(text) => text.clone(),
        Value::Array(values) => values.iter().map(value_of).collect::<Vec<_>>().join(" "),
        Value::Bool(_) | Value::Number(_) | Value::Object(_) => value.to_string(),
    };
    text::truncate(&text::single_line(&words), MAX_VALUE_CHARS)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn calls_read_like_a_sentence() {
        let input = json!({ "assignees": ["me"], "order_by": "updated", "workspace_id": "9" });
        assert_eq!(
            describe_call("filter_tasks", &input),
            "filter tasks, assignees me, order by updated"
        );
        let input = json!({ "body": { "sql": "SELECT 1" }, "model": "cql" });
        let expected = r#"execute, model cql, body {"sql":"SELECT 1"}"#;
        assert_eq!(describe_call("execute", &input), expected);
        assert_eq!(describe_call("SearchActionItems", &json!({})), "search action items");
    }

    #[test]
    fn work_names_what_it_is_about() {
        let work = |tool, input: Value| describe_work(tool, &input);
        assert_eq!(
            work("Edit", json!({ "file_path": "/shop/css/header.css" })),
            "Edits header.css"
        );
        assert_eq!(
            work("Bash", json!({ "command": "ls", "description": "List files" })),
            "List files"
        );
        assert_eq!(
            work("mcp__claude_ai_ClickUp__clickup_get_task", json!({})),
            "ClickUp: get task"
        );
        assert_eq!(work("Mystery", Value::Null), "Uses mystery");
    }

    #[test]
    fn a_command_keeps_its_secrets() {
        let runs = |command| describe_work("Bash", &json!({ "command": command }));
        assert_eq!(runs("/usr/bin/curl -u sam:hunter2 example.com"), "Runs curl");
        for command in ["TOKEN=\"a b\" deploy", "$(cat key)", ""] {
            assert_eq!(runs(command), "Runs a command", "{command}");
        }
        let reads = |url: &str| describe_work("WebFetch", &json!({ "url": url }));
        for end in ["", "/a?token=1", "?key=hunter2", "#hunter2"] {
            assert_eq!(reads(&format!("https://sam:pw@example.com{end}")), "Reads example.com");
        }
        assert_eq!(reads("example.com?key=hunter2"), "Reads a page");
    }

    #[test]
    fn nothing_in_a_line_can_move_the_cursor() {
        assert_eq!(Doing::words("a\u{1b}[2J\nb"), Some(Doing::Words("a[2J b".into())));
        assert_eq!(Doing::words(" \n"), None);
    }
}
