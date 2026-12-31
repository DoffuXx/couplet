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
        Hook::Session { data_dir, config_dir } => session(data_dir, config_dir.as_deref())?,
    }
    Ok(ExitCode::SUCCESS)
}

fn guard(policy: &Path) -> Result<()> {
    let call: ToolCall = serde_json::from_reader(io::stdin())?;
    let verdict = Policy::load(policy)?.decide(&call)?;
    writeln!(io::stdout(), "{}", verdict.to_json())?;
    Ok(())
}

fn session(data_dir: &Path, config_dir: Option<&Path>) -> Result<()> {
    let mut paths = Paths { data_dir: data_dir.into(), ..Paths::base()? };
    if let Some(dir) = config_dir {
        dir.clone_into(&mut paths.config_dir);
    }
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
