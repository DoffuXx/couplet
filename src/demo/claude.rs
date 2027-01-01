//! A stand-in for the `claude` binary, only for the demo and the tests.

use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, Read, Write};
use std::os::unix::process::CommandExt;
use std::process::{Command, ExitCode, Stdio};
use std::thread;
use std::time::Duration;

use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};

use crate::error::Result;
use crate::inbox::Store;
use crate::paths::Paths;
use crate::session;

const FIRST: &str = include_str!("../../demo/first.json");
const LATER: &str = include_str!("../../demo/later.json");

/// Pause between two steps, so there is something to see.
const PAUSE: Duration = Duration::from_millis(600);

/// The servers that a real run would list.
const SERVERS: [&str; 4] =
    ["claude.ai ClickUp", "claude.ai Slack", "claude.ai Circleback", "claude.ai Asana"];

/// Answers the way `claude` would.
pub fn play(args: &[String]) -> Result<ExitCode> {
    let has = |flag: &str| args.iter().any(|arg| arg == flag);
    let value = |flag: &str| {
        args.iter()
            .position(|arg| arg == flag)
            .and_then(|at| args.get(at + 1))
            .map_or("", String::as_str)
    };
    let command: Vec<_> = args.iter().take(2).map(String::as_str).collect();
    match command.as_slice() {
        ["--version", ..] => println!("2.1.999 (Couplet demo)"),
        ["agents", ..] => println!("{}", agents()?),
        ["auth", "status"] => println!("{}", json!({ "loggedIn": true })),
        ["mcp", "list"] => SERVERS.iter().for_each(|name| println!("{name}: demo - ✔ Connected")),
        ["plugin", "list"] => println!("[]"),
        ["--bg", prompt, ..] => background(prompt, value("--name"), value("--settings"))?,
        ["--work", id, ..] => work(id, args.get(2).map_or("", String::as_str))?,
        _ if has("--print") => {
            let mut prompt = String::new();
            io::stdin().read_to_string(&mut prompt)?;
            match value("--json-schema") {
                "" => post(value("--allowedTools"), value("--settings"))?,
                schema if schema.contains("\"resolved\"") => check(&prompt, value("--settings"))?,
                schema if schema.contains("\"answer\"") => answer(&prompt)?,
                schema if schema.contains("\"lines\"") => style()?,
                schema if schema.contains("\"file\"") => write_app(value("--settings"))?,
                schema if schema.contains("\"finished\"") => recheck(&prompt, value("--settings"))?,
                _ => draft(&prompt)?,
            }
        }
        _ => {
            let id = [value("--session-id"), value("--resume")].concat();
            talk(&id, value("--name"), &args[0])?;
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// Reads the made-up apps. The first check finds the team's day, later ones an update.
fn check(prompt: &str, settings: &str) -> Result<()> {
    let is_first = prompt.trim_end().ends_with("[]") && !prompt.contains("Read only this one item");
    // The very first check fills the inbox before the demo opens, so nobody has to wait.
    let pause = if is_first { Duration::ZERO } else { PAUSE };
    read_apps(
        &[
            ("mcp__claude_ai_ClickUp__clickup_filter_tasks", json!({ "assignees": ["me"] })),
            ("mcp__claude_ai_ClickUp__clickup_get_task_comments", json!({ "task_id": "demo142" })),
            (
                "mcp__claude_ai_Slack__slack_search_public_and_private",
                json!({ "keywords": ["<@U0DEMO>"], "sort": "timestamp" }),
            ),
            ("mcp__claude_ai_Circleback__SearchActionItems", json!({ "status": "PENDING" })),
        ],
        settings,
        pause,
    )?;
    let mut answer: Value = serde_json::from_str(if is_first { FIRST } else { LATER })?;
    let now = Timestamp::now();
    for item in answer["items"].as_array_mut().into_iter().flatten() {
        write_part("\"title\"")?;
        thread::sleep(pause);
        for message in item["messages"].as_array_mut().into_iter().flatten() {
            let minutes: i64 = message["at"]
                .as_str()
                .and_then(|at| at.trim_end_matches('m').parse().ok())
                .unwrap_or(0);
            message["at"] = (now + SignedDuration::from_mins(minutes)).to_string().into();
        }
    }
    finish(&answer)
}

/// Looks at older items again. One of them was finished in the meantime.
fn recheck(prompt: &str, settings: &str) -> Result<()> {
    let items = prompt.rsplit("\nItems:\n").next().unwrap_or_default();
    let items: Vec<Value> = serde_json::from_str(items.trim())?;
    read_apps(
        &[
            ("mcp__claude_ai_ClickUp__clickup_get_task", json!({ "task_id": "demo120" })),
            (
                "mcp__claude_ai_Slack__slack_read_thread",
                json!({ "channel_id": "C0DEMO1", "limit": 100 }),
            ),
        ],
        settings,
        PAUSE,
    )?;
    let verdicts: Vec<_> = items
        .iter()
        .map(|item| {
            let is_over = item["id"] == "demo120";
            json!({
                "source": item["source"], "id": item["id"], "finished": is_over,
                "status": if is_over { "deployed" } else { "" },
                "reason": if is_over { "Deployed this morning" } else { "" },
            })
        })
        .collect();
    for _ in &verdicts {
        write_part("\"id\"")?;
        thread::sleep(PAUSE / 4);
    }
    finish(&json!({ "items": verdicts }))
}

/// Starts like the real binary, and calls tools that only the guard hears about.
fn read_apps(calls: &[(&str, Value)], settings: &str, pause: Duration) -> Result<()> {
    emit(&json!({
        "type": "system", "subtype": "init",
        "mcp_servers": SERVERS.map(|name| json!({ "name": name, "status": "connected" })),
    }))?;
    emit(&tool_call("t0", "ToolSearch", &json!({})))?;
    for (index, (tool, input)) in calls.iter().enumerate() {
        thread::sleep(pause);
        let id = format!("t{}", index + 1);
        emit(&tool_call(&id, tool, input))?;
        let is_allowed = ask_guard(&id, tool, settings)?;
        thread::sleep(pause);
        emit(&tool_answer(&id, is_allowed))?;
    }
    emit(&json!({ "type": "stream_event", "event": {
        "type": "content_block_start",
        "content_block": { "type": "tool_use", "name": "StructuredOutput" },
    } }))
}

/// Writes a part of the answer.
fn write_part(part: &str) -> Result<()> {
    emit(&json!({ "type": "stream_event", "event": {
        "type": "content_block_delta",
        "delta": { "type": "input_json_delta", "partial_json": part },
    } }))
}

/// Finds the items that share a word with the question. The real Claude reads them.
fn answer(prompt: &str) -> Result<()> {
    thread::sleep(PAUSE * 3);
    let (inbox, question) = prompt.rsplit_once("# The question").unwrap_or((prompt, ""));
    let question = question.to_lowercase();
    let words: Vec<_> =
        question.split(|c: char| !c.is_alphanumeric()).filter(|word| word.len() > 4).collect();
    let mut found: Vec<(usize, i64, &str)> = inbox
        .split("\n## [")
        .skip(1)
        .filter_map(|item| {
            let (id, rest) = item.split_once("] ")?;
            let lower = rest.to_lowercase();
            let hits = words.iter().filter(|word| lower.contains(**word)).count();
            let item = (hits, id.parse().ok()?, rest.lines().next()?);
            (hits > 0).then_some(item)
        })
        .collect();
    found.sort_by_key(|(hits, ..)| std::cmp::Reverse(*hits));
    found.truncate(3);
    let names: Vec<_> = found.iter().map(|(_, _, name)| format!("- {name}")).collect();
    let text = if names.is_empty() {
        "Nothing in your inbox is about that. (This is the demo, so only words are compared.)"
            .into()
    } else {
        format!(
            "These fit your question. (This is the demo, so only words are compared.)\n{}",
            names.join("\n")
        )
    };
    let ids: Vec<_> = found.iter().map(|(_, id, _)| id).collect();
    finish(&json!({ "answer": text, "items": ids }))
}

/// Writes the file for one more app.
fn write_app(settings: &str) -> Result<()> {
    read_apps(&[], settings, PAUSE)?;
    finish(&json!({ "file": include_str!("../../demo/asana.toml") }))
}

/// Says how the person in the demo writes.
fn style() -> Result<()> {
    thread::sleep(PAUSE * 3);
    finish(&json!({ "lines": [
        "No greeting and no sign-off. Starts with the point.",
        "Small letters at the start, and mostly one sentence.",
        "Asks with a real question, and says please.",
    ] }))
}

/// Turns the last words of the prompt into a sentence.
fn draft(prompt: &str) -> Result<()> {
    thread::sleep(PAUSE * 2);
    let wish = prompt.trim_end().rsplit("\n\n").next().unwrap_or_default().trim();
    let mut letters = wish.chars();
    let start: String =
        letters.next().map(|first| first.to_uppercase().collect()).unwrap_or_default();
    let end = if wish.ends_with(['.', '!', '?']) { "" } else { "." };
    finish(&json!({ "reply": format!("{start}{}{end}", letters.as_str()) }))
}

/// Says that a reply was posted. Nothing leaves this machine, but the guard is asked just
/// like the real binary would ask it.
fn post(tool: &str, settings: &str) -> Result<()> {
    thread::sleep(PAUSE);
    emit(&tool_call("t1", tool, &json!({})))?;
    let is_allowed = ask_guard("t1", tool, settings)?;
    thread::sleep(PAUSE);
    emit(&tool_answer("t1", is_allowed))?;
    finish(&Value::Null)
}

/// Runs the hook from the settings.
fn ask_guard(id: &str, tool: &str, settings: &str) -> Result<bool> {
    let settings: Value = serde_json::from_str(settings)?;
    let hook = &settings["hooks"]["PreToolUse"][0]["hooks"][0];
    let args = hook["args"].as_array().into_iter().flatten().filter_map(Value::as_str);
    let mut guard = Command::new(hook["command"].as_str().unwrap_or_default())
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    if let Some(stdin) = guard.stdin.take() {
        serde_json::to_writer(
            stdin,
            &json!({ "tool_use_id": id, "tool_name": tool, "tool_input": {} }),
        )?;
    }
    let answer: Value = serde_json::from_slice(&guard.wait_with_output()?.stdout)?;
    Ok(answer["hookSpecificOutput"]["permissionDecision"] == "allow")
}

fn tool_call(id: &str, name: &str, input: &Value) -> Value {
    json!({
        "type": "assistant",
        "message": { "content": [{ "type": "tool_use", "id": id, "name": name, "input": input }] },
    })
}

fn tool_answer(id: &str, is_allowed: bool) -> Value {
    json!({
        "type": "user",
        "message": { "content": [
            { "type": "tool_result", "tool_use_id": id, "is_error": !is_allowed },
        ] },
    })
}

fn finish(answer: &Value) -> Result<()> {
    emit(&json!({
        "type": "result", "subtype": "success", "is_error": false, "result": "",
        "structured_output": answer, "total_cost_usd": 0.02,
        "usage": {
            "input_tokens": 900, "output_tokens": 1_100,
            "cache_creation_input_tokens": 9_000, "cache_read_input_tokens": 52_000,
        },
    }))
}

fn emit(message: &Value) -> Result<()> {
    writeln!(io::stdout(), "{message}")?;
    Ok(())
}

/// Lists the sessions of the demo, and one that somebody started elsewhere.
fn agents() -> Result<Value> {
    let paths = Paths::discover()?;
    let started = fs::read_to_string(paths.data_dir.join("background")).unwrap_or_default();
    let mut agents = vec![
        json!({ "sessionId": "elsewhere", "cwd": "/home/you/code/dotfiles", "name": "tidy up tmux.conf",
                "kind": "interactive", "status": "idle" }),
        json!({ "sessionId": "0c0a7000-0000-4000-8000-000000000138", "cwd": paths.data_dir.join("bike-shop"),
                "name": "WEB-138 Product photos load too late", "kind": "background", "status": "waiting" }),
    ];
    agents.extend(started.lines().map(|id| {
        json!({ "id": &id[..8], "sessionId": id, "cwd": paths.data_dir, "kind": "background", "status": "idle" })
    }));
    Ok(agents.into())
}

/// Starts a session in the background. It goes on in a process of its own.
fn background(prompt: &str, name: &str, settings: &str) -> Result<()> {
    let settings: Value = serde_json::from_str(settings)?;
    let variables = settings["env"].as_object().into_iter().flatten();
    let id = uuid::Uuid::new_v4().to_string();
    let file = Paths::discover()?.data_dir.join("background");
    writeln!(OpenOptions::new().create(true).append(true).open(file)?, "{id}")?;
    Command::new(std::env::current_exe()?)
        .args(["demo-claude", "--", "--work", &id, prompt])
        .envs(variables.filter_map(|(name, value)| Some((name, value.as_str()?))))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()?;
    println!("backgrounded · {} · {name}", &id[..8]);
    Ok(())
}

/// Does the work of a background session: it thinks for a moment, and has a first answer.
fn work(id: &str, prompt: &str) -> Result<()> {
    let paths = Paths::discover()?;
    report(&paths, id, "SessionStart", "", "")?;
    report(&paths, id, "UserPromptSubmit", prompt, "")?;
    for (tool, input) in [
        ("Read", json!({ "file_path": "css/header.css" })),
        ("Grep", json!({ "pattern": "z-index" })),
        ("Read", json!({ "file_path": "js/menu.js" })),
    ] {
        thread::sleep(PAUSE);
        report_work(&paths, id, tool, &input)?;
    }
    thread::sleep(PAUSE * 2);
    let answer = "I read the task and looked at the code. I know where to start. Shall I go on?";
    report(&paths, id, "Stop", "", answer)
}

/// Tells the inbox what a session does, the way a hook of the real one would.
fn report(paths: &Paths, id: &str, event: &str, prompt: &str, words: &str) -> Result<()> {
    let event = json!({
        "session_id": id, "hook_event_name": event, "prompt": prompt, "last_assistant_message": words,
    });
    session::report_hook(paths, event.to_string().as_bytes()).map(drop)
}

/// Tells the inbox which tool a session uses.
fn report_work(paths: &Paths, id: &str, tool: &str, input: &Value) -> Result<()> {
    let event = json!({
        "session_id": id, "hook_event_name": "PreToolUse", "tool_name": tool, "tool_input": input,
    });
    session::report_hook(paths, event.to_string().as_bytes()).map(drop)
}

/// A conversation with nobody, that reports what it does like a real session.
fn talk(id: &str, name: &str, first: &str) -> Result<()> {
    let paths = Paths::discover()?;
    let report = |event: &str, words: &str| report(&paths, id, event, "", words);
    report("SessionStart", "")?;
    let item = Store::open(&paths.database())?.item_of_session(id)?;
    let last_words = item.and_then(|item| item.session).map_or(String::new(), |it| it.last_words);
    if last_words.contains("May I") {
        // The real one shows its question again too, and still waits for the answer.
        report("PermissionRequest", "")?;
    }
    println!("\x1b[1m{}\x1b[0m\n", if name.is_empty() { "Resumed session" } else { name });
    println!(
        "This is the demo, so no Claude is running here. In the real app, Claude Code opens in"
    );
    println!("this pane with the task, and the same session comes back whenever you press a.\n");
    if !first.starts_with("--") {
        println!("\x1b[2m> {first}\x1b[0m\n");
    }
    if !last_words.is_empty() {
        println!("{last_words}\n");
    }
    println!("Type something to see the inbox follow along, or exit to close.");
    loop {
        print!("\n> ");
        io::stdout().flush()?;
        let mut line = String::new();
        if io::stdin().lock().read_line(&mut line)? == 0 || ["exit", "/exit"].contains(&line.trim())
        {
            break;
        }
        report("UserPromptSubmit", "")?;
        report_work(&paths, id, "Edit", &json!({ "file_path": "css/header.css" }))?;
        thread::sleep(PAUSE * 4);
        let answer = "I looked at it. The next step is ready when you are.";
        println!("{answer}");
        report("Stop", answer)?;
    }
    report("SessionEnd", "")?;
    Ok(())
}
