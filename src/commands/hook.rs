//! What Claude Code calls while it runs.

use std::io::{self, Write};
use std::path::Path;
use std::process::ExitCode;

use crate::claude::{Policy, ToolCall};
use crate::cli::Hook;
use crate::config::Config;
use crate::engine;
use crate::error::Result;
use crate::inbox::SessionStatus;
use crate::paths::Paths;
use crate::session;

/// Answers a hook.
pub fn hook(hook: &Hook) -> Result<ExitCode> {
    match hook {
        Hook::Guard { policy } => guard(policy)?,
        Hook::Session { data_dir } => session(data_dir)?,
    }
    Ok(ExitCode::SUCCESS)
}

fn guard(policy: &Path) -> Result<()> {
    let call: ToolCall = serde_json::from_reader(io::stdin())?;
    let verdict = Policy::load(policy)?.decide(&call)?;
    writeln!(io::stdout(), "{}", verdict.to_json())?;
    Ok(())
}

fn session(data_dir: &Path) -> Result<()> {
    let paths = Paths { data_dir: data_dir.into(), ..Paths::discover()? };
    let report = session::report_hook(&paths, io::stdin())?;
    if let Some(answer) = report.answer {
        writeln!(io::stdout(), "{answer}")?;
    }
    if let Some(item) = report.waits
        && Config::load(&paths.config_file())?.notify
        && !session::is_pane_visible()
    {
        let session = item.session.as_ref();
        let asks = session.is_some_and(|session| session.status == SessionStatus::NeedsYou);
        let body = if asks { "Claude asks you something" } else { "Claude is done with its turn" };
        engine::notify(item.name(), body);
    }
    Ok(())
}
