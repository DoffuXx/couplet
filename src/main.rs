//! Couplet is a terminal inbox for work that needs you.
//!
//! It reads your work apps through the connectors of Claude Code, lets
//! Claude break each item down, and gives each one its own Claude Code session in tmux.
//!
//! Where to start reading:
//!
//! - [`inbox`] holds the items, the rules for how they change, and the database.
//! - [`connector`] describes the apps. They are data, not code.
//! - [`claude`] runs the binary for everything that gives an answer and ends.
//! - [`session`] opens the sessions that a person works in, and follows them.
//! - [`engine`] does what is due without a key press.
//! - [`tui`] is the screen, [`commands`] is everything else on the command line.

mod claude;
mod cli;
mod clock;
mod commands;
mod config;
mod connector;
mod demo;
mod engine;
mod error;
mod inbox;
mod paths;
mod process;
mod session;
mod text;
mod tui;
mod workspace;

use std::io::Write as _;
use std::os::unix::process::CommandExt;
use std::process::ExitCode;

use clap::{CommandFactory as _, Parser};

use cli::{Cli, Command};
use error::{Error, Result};
use paths::{PROFILE_VARIABLE, Paths};
use workspace::Workspace;

/// What changed in each version, for the screen and the command line.
const CHANGE_LOG: &str = include_str!("../CHANGELOG.md");

fn main() -> ExitCode {
    // The shell asks for the ends of words this way. It answers and ends the program.
    clap_complete::CompleteEnv::with_factory(Cli::command).complete();
    match run(Cli::parse()) {
        Ok(code) => code,
        // As in `couplet list | head`: whoever reads this has seen enough.
        Err(error) if error.is_broken_pipe() => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("couplet: {}", text::single_line(&error.to_string()));
            ExitCode::FAILURE
        }
    }
}

/// Starts over as this profile. Everything that this process starts then belongs to it too.
fn switch_to(profile: &str) -> Result<ExitCode> {
    let mut again = std::process::Command::new(std::env::current_exe()?);
    again.args(std::env::args_os().skip(1)).env(PROFILE_VARIABLE, profile);
    // It only comes back when it did not work.
    Err(again.exec().into())
}

fn run(cli: Cli) -> Result<ExitCode> {
    if let Some(profile) = &cli.profile
        && std::env::var(PROFILE_VARIABLE).ok().as_ref() != Some(profile)
    {
        return switch_to(profile);
    }
    if let Some(flag) = cli.stray_flag() {
        return Err(Error::other(format!("{flag} is for the inbox, and not for a command")));
    }
    let start = cli.start();
    // The first ones have to work without a workspace.
    match cli.command {
        Some(Command::Hook(hook)) => return commands::hook(&hook),
        Some(Command::DemoClaude { args }) => return demo::play_claude(&args),
        Some(Command::Demo) => return demo::run(),
        Some(Command::Changelog) => std::io::stdout().write_all(CHANGE_LOG.as_bytes())?,
        Some(Command::Init) => commands::init(&Paths::discover()?)?,
        Some(Command::Doctor) => return commands::doctor(Paths::discover()?),
        Some(Command::Schedule(args)) => commands::schedule(&Paths::discover()?, &args)?,
        Some(Command::Profile { action }) => commands::profile(action.as_ref())?,
        command => {
            let paths = Paths::discover()?;
            if command.is_none() && !cli.popup {
                // Whoever left the setup is asked again at the next start.
                if !commands::first_start(&paths)? {
                    return Ok(ExitCode::SUCCESS);
                }
            }
            let workspace = Workspace::open(paths)?;
            match command {
                None => tui::run(workspace, &start, cli.popup)?,
                Some(Command::Check) => commands::check(&workspace)?,
                Some(Command::Watch) => commands::watch(&workspace)?,
                Some(Command::List(args)) => commands::list(&workspace, &args)?,
                Some(Command::Add(args)) => commands::add(&workspace, args)?,
                Some(Command::Status) => commands::status(&workspace)?,
                Some(Command::Ask { question }) => commands::ask(&workspace, &question.join(" "))?,
                Some(Command::Brief) => commands::brief(&workspace)?,
                Some(Command::Morning) => commands::run_morning(&workspace)?,
                Some(Command::Recap(args)) => commands::recap(&workspace, &args)?,
                Some(Command::Usage(args)) => commands::usage(&workspace, &args)?,
                Some(Command::Standup(args)) => commands::standup(&workspace, &args)?,
                Some(Command::Log(args)) => commands::log(&workspace, &args)?,
                Some(Command::Next) => commands::next(&workspace)?,
                Some(Command::Tidy) => commands::tidy(&workspace)?,
                Some(Command::Forget(args)) => commands::forget(&workspace, &args.item.join(" "))?,
                Some(Command::Done(args)) => commands::done(&workspace, &args.item.join(" "))?,
                Some(Command::Prepare(args)) => {
                    commands::prepare(&workspace, &args.item.join(" "))?;
                }
                Some(Command::App { name }) => commands::app(&workspace, &name.join(" "))?,
                Some(Command::Prompt(args)) => {
                    commands::prompt(&workspace, &args.item.join(" "))?;
                }
                Some(Command::Tell(args)) => {
                    commands::tell(&workspace, &args.item, &args.words.join(" "))?;
                }
                Some(Command::Pane(args)) => commands::pane(&workspace, &args)?,
                Some(_) => unreachable!("handled above"),
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}
