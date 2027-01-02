//! Everything on the command line that is not the inbox itself.

mod add;
mod app;
mod ask;
mod brief;
mod doctor;
mod hook;
mod init;
mod list;
mod log;
mod profile;
mod recap;
mod schedule;
mod sessions;
mod standup;
mod usage;

use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::Duration;

use crate::claude::Cancel;
use crate::cli::PaneArgs;
use crate::engine::{self, Engine, News, Trigger};
use crate::error::{Error, Result};
use crate::process::end_signals;
use crate::session::{self, PaneOptions};
use crate::workspace::Workspace;

pub use add::add;
pub use app::app;
pub use ask::{ask, asked};
pub use brief::brief;
pub use doctor::doctor;
pub use hook::hook;
pub use init::{first_start, init};
pub use list::{list, status};
pub use log::{log, receipt};
pub use profile::profile;
pub use recap::{recap, recap_text, this_month};
pub use schedule::{run_morning, schedule, schedule_lines};
pub use sessions::{done, export, forget, next, prepare, prompt, tell, tidy};
pub use standup::{standup, standup_text};
pub use usage::{
    DAYS as USAGE_DAYS, FILLS as USAGE_FILLS, PARTS as USAGE_PARTS, UsageLine, UsageReport, short,
    usage, usage_report, usual_costs,
};

/// Time between two looks at a request to end.
const LOOK_EVERY: Duration = Duration::from_millis(200);

/// Reads the apps once. For a timer, a script or a shell.
pub fn check(workspace: &Workspace) -> Result<()> {
    let cancel = Cancel::on(end_signals()?);
    let report = engine::check(workspace, Trigger::Person, &cancel, &mut |doing| {
        if let Some(line) = doing.headline() {
            eprintln!("{line}");
        }
    })?;
    println!("{}", report.summary());
    for item in &report.needs_you {
        println!("  {}: {}", item.title, item.headline());
    }
    match report.problem() {
        Some(problem) => Err(Error::other(problem)),
        None => Ok(()),
    }
}

/// Runs the engine without a screen, and prints what it does.
pub fn watch(workspace: &Workspace) -> Result<()> {
    let is_ending = end_signals()?;
    let (events, news) = mpsc::channel();
    // Dropping the engine stops a check that is running.
    let _engine = Engine::start(workspace, events)?;
    let every =
        workspace.config.check.every.map(|every| format!("every {} minutes", every.as_mins()));
    let bell =
        workspace.config.webhook.as_ref().map(|webhook| format!("on a call to {}", webhook.listen));
    let when: Vec<_> = every.into_iter().chain(bell).collect();
    if when.is_empty() {
        println!("Watching. It wakes snoozed items and follows pull requests.");
        println!("It never checks your apps on its own. Set check.every in config.toml for that.");
    } else {
        println!("Watching. It checks your apps {}.", when.join(" and "));
    }
    while !is_ending.load(Ordering::Relaxed) {
        let Ok(event) = news.recv_timeout(LOOK_EVERY) else {
            continue;
        };
        match event {
            News::CheckProgress(_) => {}
            News::CheckFinished(Ok(report)) => println!("{}", report.summary()),
            News::Woke(items) => {
                for item in items {
                    println!("{}: {}", item.name(), item.note);
                }
            }
            News::CheckFinished(Err(error)) | News::Problem(error) => eprintln!("{error}"),
        }
    }
    Ok(())
}

/// Runs the session of an item. The new tmux pane calls this.
pub fn pane(workspace: &Workspace, args: &PaneArgs) -> Result<()> {
    let options = PaneOptions { mode: args.mode, remote_control: args.remote_control };
    session::run_in_pane(workspace.sessions(), args.item_id, options)
}
