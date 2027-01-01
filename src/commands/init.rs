//! Writes the settings file, with the apps that this person has and the prompts they want.

use std::io::{self, IsTerminal};

use toml_edit::Value;

use super::app::add_app;
use crate::claude::Claude;
use crate::config::{Config, change_file, create_file};
use crate::connector::Connector;
use crate::error::Result;
use crate::paths::{Paths, create_private_dir};
use crate::text::join_words;
use crate::tui::{self, Choice};
use crate::workspace::Workspace;

/// Sets everything up, and says what comes next.
pub fn init(paths: &Paths) -> Result<()> {
    if !set_up(paths)? {
        println!("The apps stay as they were");
        return Ok(());
    }
    let couplet = paths.command();
    println!(
        "
Next:
  1. couplet demo: shows everything with made-up data
  2. {couplet} doctor: looks for what is missing
  3. {couplet}: opens the inbox. Press r to read your apps, and , for the settings

For ~/.tmux.conf, if you like:
  bind i display-popup -E -w 90% -h 85% \"{couplet} --popup\"   # the inbox on top of anything
  bind I run-shell \"{couplet} next\"                          # to the session that waits for you"
    );
    Ok(())
}

/// Sets everything up before the inbox opens for the first time, if there is somebody to ask.
/// Says whether to go on.
pub fn first_start(paths: &Paths) -> Result<bool> {
    if paths.config_file().exists() || !can_ask() {
        return Ok(true);
    }
    let is_done = set_up(paths)?;
    if !is_done {
        println!("Nothing is set up yet. `{}` asks again", paths.command());
    }
    Ok(is_done)
}

/// Whether there is somebody to ask.
fn can_ask() -> bool {
    io::stdin().is_terminal() && io::stdout().is_terminal()
}

/// Asks about the apps and the prompts, or takes what is connected where nobody can answer.
/// Says whether it was finished.
fn set_up(paths: &Paths) -> Result<bool> {
    for dir in [paths.connectors_dir(), paths.themes_dir(), paths.prompts_dir()] {
        create_private_dir(&dir)?;
    }
    let config = Config::load(&paths.config_file())?;
    if !can_ask() {
        return take_what_is_connected(paths, config).map(|()| true);
    }
    let old = config.check.sources.clone();
    let Some(Choice { off, on, new, servers }) = tui::set_up(paths, config)? else {
        return Ok(false);
    };
    create_settings(paths)?;
    // An app that was not listed is not the business of this list.
    let mut sources: Vec<_> = old.iter().filter(|name| !off.contains(name)).cloned().collect();
    sources.extend(on.into_iter().filter(|name| !old.contains(name)));
    if sources != old {
        turn_on(paths, &sources)?;
    }
    println!("{}", reads(&sources));
    for server in new {
        println!();
        // Without this app, the rest of the setup still makes sense.
        let added = Workspace::open(paths.clone()).and_then(|it| add_app(&it, &server, &servers));
        if let Err(error) = added {
            println!("{server} did not work: {error}");
        }
    }
    Ok(true)
}

/// Turns on the apps that Claude Code is connected to, unless somebody chose already.
fn take_what_is_connected(paths: &Paths, config: Config) -> Result<()> {
    create_settings(paths)?;
    println!("Looking for the apps that Claude Code is connected to. This can take a minute");
    let mut sources = config.check.sources.clone();
    let servers = match Claude::new(config.claude, paths.clone()).servers() {
        Ok(servers) => servers,
        Err(error) => {
            println!("  That did not work: {error}");
            println!("  Run `{} init` again later", paths.command());
            return Ok(());
        }
    };
    let dir = paths.connectors_dir();
    let known = Connector::load_all(&Connector::available(&dir), &dir)?;
    let is_connected = |app: &&Connector| app.find_server(&servers).is_some();
    let connected: Vec<_> = known.iter().filter(is_connected).map(|it| it.name.clone()).collect();
    if sources.is_empty() && !connected.is_empty() {
        turn_on(paths, &connected)?;
        sources.clone_from(&connected);
    }
    println!("  {}", reads(&sources));
    let missing: Vec<_> = sources.iter().filter(|name| !connected.contains(name)).collect();
    if !missing.is_empty() {
        let missing: Vec<_> = missing.into_iter().map(String::as_str).collect();
        println!("  Not connected yet: {}", join_words(&missing));
    }
    let known: Vec<_> = known.iter().collect();
    let new = Connector::without_file(&known, &servers);
    if let Some(first) = new.first() {
        println!("  Couplet has no file for: {}", new.join(", "));
        println!("  Claude writes one with: {} app \"{first}\"", paths.command());
    }
    Ok(())
}

/// Writes the settings file unless there is one.
fn create_settings(paths: &Paths) -> Result<()> {
    let file = paths.config_file();
    if create_file(&file)? {
        println!("Wrote {}. You can change every line later.", file.display());
    } else {
        println!("Your settings are at {}. The rest of them stays as it is.", file.display());
    }
    Ok(())
}

/// Turns on these apps and no others.
fn turn_on(paths: &Paths, sources: &[String]) -> Result<()> {
    let list = Value::Array(sources.iter().map(String::as_str).collect());
    change_file(&paths.config_file(), &[("check", "sources", list)])
}

fn reads(sources: &[String]) -> String {
    if sources.is_empty() {
        return "No app is on. Connect some at claude.ai/customize/connectors".into();
    }
    let sources: Vec<_> = sources.iter().map(String::as_str).collect();
    format!("Couplet reads {}", join_words(&sources))
}
