//! Writes the settings file, with the apps that this person has.

use toml_edit::Value;

use crate::claude::{Claude, write_prompts};
use crate::config::{Config, change_file, create_file};
use crate::connector::Connector;
use crate::error::Result;
use crate::paths::{Paths, create_private_dir};

/// Writes the settings file unless there is one, and says what comes next.
pub fn init(paths: &Paths) -> Result<()> {
    let file = paths.config_file();
    if create_file(&file)? {
        println!("Wrote {}. Every line is a default, so you can change it later.", file.display());
    } else {
        println!("Your settings are at {}. They stay as they are.", file.display());
    }
    for dir in [paths.connectors_dir(), paths.themes_dir()] {
        create_private_dir(&dir)?;
    }
    write_prompts(paths)?;
    println!("The prompts are in {}.\n", paths.prompts_dir().display());
    find_apps(paths)?;
    let couplet = match &paths.profile {
        Some(name) => format!("couplet -p {name}"),
        None => "couplet".into(),
    };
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

/// Turns on the apps that Claude Code is connected to, unless some were chosen already.
fn find_apps(paths: &Paths) -> Result<()> {
    let config = Config::load(&paths.config_file())?;
    println!("Looking for the apps that Claude Code is connected to");
    let servers = match Claude::new(config.claude, paths.clone()).servers() {
        Ok(servers) => servers,
        Err(error) => {
            println!("  That did not work: {error}");
            println!("  Run `couplet init` again later, or press I in the inbox to choose apps");
            return Ok(());
        }
    };
    let dir = paths.connectors_dir();
    let mut known = Connector::load_all(&Connector::available(&dir), &dir)?;
    known.retain(|connector| connector.find_server(&servers).is_some());
    let names: Vec<_> = known.iter().map(|connector| connector.name.as_str()).collect();
    if config.check.sources.is_empty() && !names.is_empty() {
        let sources = Value::Array(names.iter().copied().collect());
        change_file(&paths.config_file(), &[("check", "sources", sources)])?;
        println!("  On: {}. Press I in the inbox to turn one off", names.join(", "));
    } else if !config.check.sources.is_empty() {
        println!("  On, as you chose: {}", config.check.sources.join(", "));
        let is_missing = |name: &&String| !names.contains(&name.as_str());
        let missing: Vec<_> = config.check.sources.iter().filter(is_missing).cloned().collect();
        if !missing.is_empty() {
            println!("  Not connected yet: {}", missing.join(", "));
        }
    } else {
        println!("  None that Couplet knows. Add some at claude.ai/customize/connectors");
    }
    let is_new = |name: &&str| {
        let servers = [((*name).to_owned(), String::new())];
        known.iter().all(|connector| connector.find_server(&servers).is_none())
    };
    let others: Vec<_> = servers.iter().map(|(name, _)| name.as_str()).filter(is_new).collect();
    if !others.is_empty() {
        println!("  Couplet has no file for: {}", others.join(", "));
        println!("  Claude writes one with: couplet app \"{}\"", others[0]);
    }
    Ok(())
}
