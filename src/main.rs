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
            let Some(command) = command else {
                tui::run(workspace, &start, cli.popup)?;
                return Ok(ExitCode::SUCCESS);
            };
            match command {
                Command::Check => commands::check(&workspace)?,
                Command::Schedule(args) => commands::schedule(&workspace, &args)?,
                Command::Watch => commands::watch(&workspace)?,
                Command::List(args) => commands::list(&workspace, &args)?,
                Command::Add(args) => commands::add(&workspace, args)?,
                Command::Status => commands::status(&workspace)?,
                Command::Ask { question } => commands::ask(&workspace, &question.join(" "))?,
                Command::Brief => commands::brief(&workspace)?,
                Command::Morning => commands::run_morning(&workspace)?,
                Command::Recap(args) => commands::recap(&workspace, &args)?,
                Command::Usage(args) => commands::usage(&workspace, &args)?,
                Command::Standup(args) => commands::standup(&workspace, &args)?,
                Command::Log(args) => commands::log(&workspace, &args)?,
                Command::Next => commands::next(&workspace)?,
                Command::Tidy => commands::tidy(&workspace)?,
                Command::Forget(args) => commands::forget(&workspace, &args)?,
                Command::Export(args) => commands::export(&workspace, &args.folder)?,
                Command::Done(args) => commands::done(&workspace, &args.item.join(" "))?,
                Command::Prepare(args) => {
                    commands::prepare(&workspace, &args.item.join(" "))?;
                }
                Command::App { name } => commands::app(&workspace, &name.join(" "))?,
                Command::Prompt(args) => {
                    commands::prompt(&workspace, &args.item.join(" "))?;
                }
                Command::Tell(args) => {
                    commands::tell(&workspace, &args.item, &args.words.join(" "))?;
                }
                Command::Pane(args) => commands::pane(&workspace, &args)?,
                _ => unreachable!("handled above"),
            }
            if let Some(problem) = workspace.store.take_file_problem() {
                eprintln!("! {problem}");
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}
