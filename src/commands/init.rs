//! Writes the settings file, with the apps that this person has and the prompts they want.

use super::setup;
use crate::claude::Claude;
use crate::config::{Config, create_file};
use crate::connector::Connector;
use crate::error::Result;
use crate::paths::{Paths, create_private_dir};

/// Sets everything up, and says what comes next.
pub fn init(paths: &Paths) -> Result<()> {
    set_up(paths)?;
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
pub fn first_start(paths: &Paths) -> Result<()> {
    if paths.config_file().exists() || !setup::can_ask() {
        return Ok(());
    }
    println!("Welcome to Couplet. Two questions, and Enter keeps what is suggested.\n");
    set_up(paths)
}

/// Writes the settings file unless there is one, and asks about the apps and the prompts.
fn set_up(paths: &Paths) -> Result<()> {
    let file = paths.config_file();
    if create_file(&file)? {
        println!("Wrote {}. You can change every line later.", file.display());
    } else {
        println!("Your settings are at {}. The rest of them stays as it is.", file.display());
    }
    for dir in [paths.connectors_dir(), paths.themes_dir(), paths.prompts_dir()] {
        create_private_dir(&dir)?;
    }

    println!("Looking for the apps that Claude Code is connected to");
    let config = Config::load(&file)?;
    let servers = Claude::new(config.claude, paths.clone()).servers().unwrap_or_else(|error| {
        println!("  That did not work: {error}");
        println!("  Run `{} init` again later", paths.command());
        Vec::new()
    });
    let dir = paths.connectors_dir();
    let known = Connector::load_all(&Connector::available(&dir), &dir)?;
    let is_connected = |app: &&Connector| app.find_server(&servers).is_some();
    let connected: Vec<_> = known.iter().filter(is_connected).map(|it| it.name.clone()).collect();
    // Somebody who chose already is only asked.
    if config.check.sources.is_empty() && !connected.is_empty() {
        setup::turn_on(paths, &connected)?;
    }
    if setup::can_ask() {
        return setup::ask(paths, &servers);
    }

    let on = Config::load(&file)?.check.sources;
    if on.is_empty() {
        println!("  None that Couplet knows. Add some at claude.ai/customize/connectors");
    } else {
        println!("  On: {}. Press I in the inbox to turn one off", on.join(", "));
    }
    let missing: Vec<_> = on.into_iter().filter(|name| !connected.contains(name)).collect();
    if !missing.is_empty() {
        println!("  Not connected yet: {}", missing.join(", "));
    }
    let new = setup::without_file(&known, &servers);
    if let Some(first) = new.first() {
        println!("  Couplet has no file for: {}", new.join(", "));
        println!("  Claude writes one with: {} app \"{first}\"", paths.command());
    }
    Ok(())
}
