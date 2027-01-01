//! `couplet app`: Claude writes the file for an app that Couplet does not know yet.

use std::fs;

use super::sessions::confirm;
use crate::claude::{Cancel, Servers};
use crate::config::change_file;
use crate::connector::Connector;
use crate::engine::Recorder;
use crate::error::{AtPath, Error, Result};
use crate::paths::{create_private_dir, create_private_file};
use crate::process::end_signals;
use crate::workspace::Workspace;

/// Lets Claude write the file, shows what it allows, and turns it on after a question.
pub fn app(workspace: &Workspace, wanted: &str) -> Result<()> {
    add_app(workspace, wanted, &workspace.claude.servers()?)
}

/// The same, for somebody who knows the servers already.
pub fn add_app(workspace: &Workspace, wanted: &str, servers: &Servers) -> Result<()> {
    let name = crate::text::slug(wanted.strip_prefix("claude.ai ").unwrap_or(wanted), 30);
    if Connector::available(&workspace.paths.connectors_dir()).contains(&name) {
        return Err(Error::other(format!(
            "There is a file for {name} already. Press I in the inbox to turn it on"
        )));
    }
    let server = Connector::server_for(wanted, servers).ok_or_else(|| {
        let names: Vec<_> = servers.iter().map(|(name, _)| name.as_str()).collect();
        Error::other(format!(
            "Claude Code has no server for {wanted}. It has: {}. Add one at \
             claude.ai/customize/connectors",
            names.join(", ")
        ))
    })?;

    println!("Claude looks at the tools of {server}, and calls none of them");
    let recorder = Recorder::start(&workspace.store, &format!("Writing the file for {server}"));
    let result = workspace.claude.write_app(server, &Cancel::on(end_signals()?), &mut |doing| {
        if let Some(line) = doing.headline() {
            eprintln!("{line}");
        }
    });
    recorder.finish(&result, |_| "Nothing is on before you say so".into());
    let text = result?;

    let dir = workspace.paths.connectors_dir();
    create_private_dir(&dir)?;
    let file = dir.join(format!("{name}.toml"));
    create_private_file(&file)?;
    fs::write(&file, &text).at(&file)?;
    let written = format!("Wrote {}", file.display());
    let connector = Connector::load_all(std::slice::from_ref(&name), &dir)
        .map_err(|error| Error::other(format!("{written}, and it needs a fix: {error}")))?;
    println!("\n{written}\n");
    for line in connector.iter().flat_map(Connector::permissions) {
        println!("  {line}");
    }
    println!();
    if confirm("Read it with every check from now on?")? {
        let sources = &workspace.config.check.sources;
        let sources = sources.iter().chain([&name]).map(String::as_str).collect();
        let settings = [("check", "sources", toml_edit::Value::Array(sources))];
        change_file(&workspace.paths.config_file(), &settings)?;
        println!("It is on. Press r in the inbox to read it");
    } else {
        println!("It is off. Press I in the inbox to change the file or to turn it on");
    }
    Ok(())
}
