//! The questions of `couplet init`: which apps, with the tools they may use, and what Claude is
//! told. `Enter` always keeps what is there.

use std::io::{self, IsTerminal, Write as _};
use std::path::Path;

use toml_edit::Value;

use super::app::app;
use crate::claude::Prompt;
use crate::config::{Config, change_file};
use crate::connector::Connector;
use crate::error::Result;
use crate::paths::Paths;
use crate::tui::edit;
use crate::workspace::Workspace;

/// A line of the list of apps.
enum Choice<'a> {
    /// An app that has a file.
    Known { app: Box<Connector>, is_on: bool, is_connected: bool },
    /// A server of Claude Code that no file is for.
    New(&'a str),
}

/// Whether there is somebody to ask.
pub fn can_ask() -> bool {
    io::stdin().is_terminal() && io::stdout().is_terminal()
}

/// Asks everything.
pub fn ask(paths: &Paths, servers: &[(String, String)]) -> Result<()> {
    choose_apps(paths, servers)?;
    choose_prompts(paths)
}

fn choose_apps(paths: &Paths, servers: &[(String, String)]) -> Result<()> {
    loop {
        let sources = Config::load(&paths.config_file())?.check.sources;
        let choices = choices(&sources, &paths.connectors_dir(), servers)?;
        println!("\n1 of 2. Which apps should Couplet read?\n");
        for (index, choice) in choices.iter().enumerate() {
            println!("  {:>2}  {}", index + 1, line(choice));
        }
        println!("\nA number turns an app on or off. ? and a number shows the tools it may use.");
        let Some(answer) = read("Enter goes on: ")? else { return Ok(()) };
        let (wants_tools, number) = match answer.strip_prefix('?') {
            Some(number) => (true, number.trim()),
            None => (false, answer.as_str()),
        };
        match (pick(&choices, number), wants_tools) {
            (None, _) => println!("There is no app with the number {number}"),
            (Some(Choice::Known { app, .. }), true) => {
                println!("\n{}", app.permissions().join("\n"));
            }
            (Some(Choice::New(_)), true) => {
                println!("\nNobody knows yet. Choose it, and you see them before it is on");
            }
            (Some(Choice::Known { app, is_on, .. }), false) => {
                let mut sources = sources;
                if *is_on {
                    sources.retain(|source| *source != app.name);
                } else {
                    sources.push(app.name.clone());
                }
                turn_on(paths, &sources)?;
            }
            (Some(Choice::New(server)), false) => {
                println!("\nThis uses a little of your Claude limits.");
                // Without this app, the rest of the questions still make sense.
                if let Err(error) = Workspace::open(paths.clone()).and_then(|it| app(&it, server)) {
                    println!("That did not work: {error}");
                }
            }
        }
    }
}

/// Every app there is: what is connected first, then what Claude can add, then the rest.
fn choices<'a>(
    sources: &[String],
    dir: &Path,
    servers: &'a [(String, String)],
) -> Result<Vec<Choice<'a>>> {
    let known = Connector::load_all(&Connector::available(dir), dir)?;
    let new: Vec<_> = without_file(&known, servers).into_iter().map(Choice::New).collect();
    let mut known: Vec<_> = known
        .into_iter()
        .map(|app| Choice::Known {
            is_on: sources.contains(&app.name),
            is_connected: app.find_server(servers).is_some(),
            app: Box::new(app),
        })
        .collect();
    known.sort_by_key(|it| matches!(it, Choice::Known { is_connected: false, .. }));
    let connected =
        known.iter().filter(|it| matches!(it, Choice::Known { is_connected: true, .. })).count();
    known.splice(connected..connected, new);
    Ok(known)
}

/// The servers of Claude Code that Couplet has no file for.
pub fn without_file<'a>(known: &[Connector], servers: &'a [(String, String)]) -> Vec<&'a str> {
    let is_new = |name: &&str| {
        let servers = [((*name).to_owned(), String::new())];
        known.iter().all(|connector| connector.find_server(&servers).is_none())
    };
    servers.iter().map(|(name, _)| name.as_str()).filter(is_new).collect()
}

fn line(choice: &Choice) -> String {
    match choice {
        Choice::Known { app, is_on, is_connected } => {
            let mark = if *is_on { "[x]" } else { "[ ]" };
            let state = if *is_connected { "connected" } else { "not connected" };
            let posts = match &app.reply {
                Some(reply) => format!("posts with {}", reply.tool),
                None => "never posts".into(),
            };
            let tools = if app.read.len() == 1 { "tool" } else { "tools" };
            let line = format!(
                "{mark} {:<14} {state:<14} reads with {} {tools}, {posts}",
                app.label,
                app.read.len()
            );
            crate::text::for_screen(&line)
        }
        Choice::New(server) => {
            let name = server.strip_prefix("claude.ai ").unwrap_or(server);
            format!("[ ] {name:<14} {:<14} new: Claude writes the file for it", "connected")
        }
    }
}

fn choose_prompts(paths: &Paths) -> Result<()> {
    loop {
        println!("\n2 of 2. What should Claude be told?\n");
        for (index, prompt) in Prompt::ALL.into_iter().enumerate() {
            let state = if prompt.own_text(paths)?.is_some() { "yours" } else { "built in" };
            println!("  {:>2}  {:<10} {state:<10} {}", index + 1, prompt.name(), prompt.about());
        }
        println!(
            "\nA number opens one in your editor. Empty it there to get the built-in one back."
        );
        let Some(answer) = read("Enter keeps them: ")? else { return Ok(()) };
        let Some(prompt) = pick(&Prompt::ALL, &answer) else {
            println!("There is no prompt with the number {answer}");
            continue;
        };
        let result = prompt.start_edit(paths).and_then(|file| edit(&file, "Nothing is lost"));
        prompt.end_edit(paths)?;
        if let Err(error) = result {
            println!("{error}");
        }
    }
}

/// Turns on these apps and no others.
pub fn turn_on(paths: &Paths, sources: &[String]) -> Result<()> {
    let list = Value::Array(sources.iter().map(String::as_str).collect());
    change_file(&paths.config_file(), &[("check", "sources", list)])
}

/// What stands at a number that somebody typed.
fn pick<'a, T>(choices: &'a [T], number: &str) -> Option<&'a T> {
    choices.get(number.parse::<usize>().ok()?.checked_sub(1)?)
}

/// Reads one line. Nothing when it is empty, or when nobody will ever answer.
fn read(question: &str) -> Result<Option<String>> {
    print!("{question}");
    io::stdout().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    let answer = crate::text::single_line(answer.trim());
    Ok((!answer.is_empty()).then_some(answer))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_connected_comes_first() {
        let servers = ["claude.ai Slack", "gmail", "claude.ai Linear"];
        let servers = servers.map(|name| (name.to_owned(), "Connected".to_owned()));
        let list = choices(&["slack".into()], Path::new("/nowhere"), &servers).expect("apps");
        let lines: Vec<_> = list.iter().map(line).collect();
        assert!(lines[0].starts_with("[x] Slack") && lines[0].contains("posts with"), "{lines:?}");
        assert!(lines[1].starts_with("[ ] Gmail") && lines[1].contains("never posts"), "{lines:?}");
        assert!(lines[2].starts_with("[ ] Linear") && lines[2].contains("new:"), "{lines:?}");
        assert!(lines[3..].iter().all(|line| line.contains("not connected")), "{lines:?}");
        assert!(
            pick(&list, "0").is_none() && pick(&list, "x").is_none() && pick(&list, "9").is_none()
        );
        assert!(matches!(pick(&list, "3"), Some(Choice::New("claude.ai Linear"))));
    }
}
