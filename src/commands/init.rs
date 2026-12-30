//! Writes the settings file.

use crate::claude::write_prompts;
use crate::config::create_file;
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
    println!("The prompts are in {}.", paths.prompts_dir().display());
    println!(
        "
Next:
  1. couplet demo      shows everything with made-up data
  2. couplet doctor    looks for what is missing
  3. couplet           opens the inbox. Press r to read your apps, and , for the settings

For ~/.tmux.conf, if you like:
  bind i display-popup -E -w 90% -h 85% \"couplet --popup\"   # the inbox on top of anything
  bind I run-shell \"couplet next\"                          # to the session that waits for you"
    );
    Ok(())
}
