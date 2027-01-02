//! The command line.

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};
use clap_complete::engine::{ArgValueCandidates, CompletionCandidate};

use crate::paths::Paths;

/// A terminal inbox for work that needs you.
///
/// Without a command, the inbox opens.
#[derive(Debug, Parser)]
#[command(version, about, disable_help_subcommand = true)]
pub struct Cli {
    /// Close the inbox as soon as a session was opened. Made for a tmux popup.
    #[arg(long)]
    pub popup: bool,
    /// Go back to a session: the one of an item such as WEB-142, or choose it from the list
    #[arg(short, long, value_name = "ITEM", conflicts_with = "go_on")]
    #[arg(num_args = 0..=1, default_missing_value = "")]
    pub resume: Option<String>,
    /// Go straight back to the session that you used last
    #[arg(short = 'c', long = "continue")]
    pub go_on: bool,
    /// Use the settings and the inbox of this profile
    #[arg(short, long, value_name = "NAME", global = true, add = ArgValueCandidates::new(profiles))]
    pub profile: Option<String>,
    /// What to do instead of opening the inbox.
    #[command(subcommand)]
    pub command: Option<Command>,
}

/// The names of the profiles, for the shell to complete.
fn profiles() -> Vec<CompletionCandidate> {
    let names = Paths::base().map(|paths| paths.profiles()).unwrap_or_default();
    names.into_iter().filter_map(|paths| paths.profile).map(CompletionCandidate::new).collect()
}

impl Cli {
    /// The flag of the inbox that was given together with a command, where it means nothing.
    pub fn stray_flag(&self) -> Option<&'static str> {
        let flags = [
            ("--popup", self.popup),
            ("--resume", self.resume.is_some()),
            ("--continue", self.go_on),
        ];
        let stray = flags.into_iter().find(|(_, is_given)| *is_given);
        stray.filter(|_| self.command.is_some()).map(|(flag, _)| flag)
    }

    /// Where the inbox opens.
    pub fn start(&self) -> Start {
        match (&self.resume, self.go_on) {
            (Some(name), _) if name.is_empty() => Start::Sessions,
            (Some(name), _) => Start::Session(name.clone()),
            (None, true) => Start::LastSession,
            (None, false) => Start::Inbox,
        }
    }
}

/// Where the inbox opens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Start {
    /// As always.
    Inbox,
    /// In the list of sessions.
    Sessions,
    /// In the session that was used last.
    LastSession,
    /// In the session of the item that these words name.
    Session(String),
}

/// Everything besides the inbox itself.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// Try the app with made-up data. Nothing is read, sent or used up
    Demo,
    /// Write the settings file and say what to do next
    Init,
    /// Look for everything the app needs, and say what is missing
    Doctor,
    /// Let Claude write the file for an app that Couplet does not know yet, such as Asana
    App {
        /// The app, as `claude mcp list` names it.
        #[arg(required = true)]
        name: Vec<String>,
    },
    /// List the profiles, or make and share one. Each has settings and an inbox of its own
    Profile {
        /// What to do instead of listing them.
        #[command(subcommand)]
        action: Option<ProfileAction>,
    },
    /// Read your apps once and say what is new
    Check,
    /// Keep the inbox up to date while it is closed
    Watch,
    /// Print the inbox
    List(ListArgs),
    /// Add an item, by hand or from a script
    Add(AddArgs),
    /// Print the counts for a status line, such as `◆1 ●2 !2 5`
    Status,
    /// Ask Claude about your inbox, such as: couplet ask what did I promise Aisha
    Ask {
        /// The question.
        #[arg(required = true)]
        question: Vec<String>,
    },
    /// Print the morning brief: what needs you today, what comes back, who has something of yours
    Brief,
    /// Read your apps once, then print the brief and show it as a notification
    Morning,
    /// Do that every day at a time, such as `08:30`. `off` ends it
    Schedule(ScheduleArgs),
    /// Print a month as Markdown: what you finished, for whom, and what it took
    Recap(RecapArgs),
    /// Print how many tokens Claude used, by day and by what for
    Usage(UsageArgs),
    /// Print what you did, what waits and what is next
    Standup(StandupArgs),
    /// Print what Claude did for the inbox, step by step
    Log(LogArgs),
    /// Go to the next Claude session that waits for you. Made for a tmux key
    Next,
    /// Print what changed in each version
    Changelog,
    /// Remove the worktrees of finished items, after a question
    Tidy,
    /// Delete an item with its messages, replies and log, after a question
    Forget(ForgetArgs),
    /// Write every item into a folder as Markdown, also what is finished
    Export(ExportArgs),
    /// Mark an item as done, the same as `d`
    Done(ItemArgs),
    /// Let Claude prepare an item in the background, the same as `b`
    Prepare(ItemArgs),
    /// Print what Claude gets about an item, word for word, the same as `P`
    Prompt(ItemArgs),
    /// Tell the open session of an item the next thing, the same as `T`
    Tell(TellArgs),
    /// Runs the session of one item inside its pane
    #[command(hide = true)]
    Pane(PaneArgs),
    /// Called by Claude Code
    #[command(hide = true, subcommand)]
    Hook(Hook),
    /// Plays the part of the `claude` binary in the demo
    #[command(hide = true, disable_help_flag = true)]
    DemoClaude {
        /// The flags that `claude` would get.
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<String>,
    },
}

/// What `couplet profile` can do.
#[derive(Debug, Subcommand)]
pub enum ProfileAction {
    /// Make a profile, empty or from a folder that somebody shared
    New {
        /// Its name.
        name: String,
        /// A folder that `couplet profile share` wrote.
        #[arg(long, value_name = "FOLDER")]
        from: Option<PathBuf>,
    },
    /// Write apps, prompts and statuses into a folder, for others. Nothing about you goes in
    Share {
        /// A new folder.
        folder: PathBuf,
    },
}

/// Flags of `couplet list`.
#[derive(Debug, Args)]
pub struct ListArgs {
    /// Print everything as JSON.
    #[arg(long)]
    pub json: bool,
}

/// Flags of `couplet add`.
#[derive(Debug, Args)]
pub struct AddArgs {
    /// The title.
    #[arg(required_unless_present = "json")]
    pub title: Vec<String>,
    /// A link that belongs to it.
    #[arg(long, value_name = "LINK")]
    pub url: Option<String>,
    /// Read items as JSON from stdin. docs/CONNECTORS.md lists the fields.
    #[arg(long, conflicts_with_all = ["title", "url"])]
    pub json: bool,
}

/// Flags of `couplet log`.
#[derive(Debug, Args)]
pub struct LogArgs {
    /// Go on, and print what happens from now on.
    #[arg(short, long)]
    pub follow: bool,
    /// Print the replies that were posted instead: when, where and the exact words.
    #[arg(long, conflicts_with = "follow")]
    pub sent: bool,
    /// How many of the last lines to print.
    #[arg(short = 'n', long, default_value_t = 50, value_name = "COUNT")]
    pub lines: usize,
}

/// What commands about one item need.
#[derive(Debug, Args)]
pub struct ItemArgs {
    /// The item: its name such as WEB-142, or words of its title.
    #[arg(required = true)]
    pub item: Vec<String>,
}

/// What `couplet forget` needs.
#[derive(Debug, Args)]
pub struct ForgetArgs {
    /// The item: its name such as WEB-142, or words of its title.
    #[arg(required = true)]
    pub item: Vec<String>,
    /// Every item that has these words anywhere, such as everything about one topic or person.
    #[arg(long)]
    pub all: bool,
    /// Leave the Markdown files where they are.
    #[arg(long)]
    pub keep_files: bool,
}

/// What `couplet export` needs.
#[derive(Debug, Args)]
pub struct ExportArgs {
    /// The folder. It is made when it is missing, and nothing in it is changed.
    pub folder: PathBuf,
}

/// What `couplet tell` needs.
#[derive(Debug, Args)]
pub struct TellArgs {
    /// The item: its name such as WEB-142, or words of its title in quotes.
    pub item: String,
    /// What Claude should do next.
    #[arg(required = true)]
    pub words: Vec<String>,
}

/// Flags of `couplet schedule`.
#[derive(Debug, Args)]
pub struct ScheduleArgs {
    /// The time, such as 08:30, or off. Without one, it says what is set and what it found.
    pub at: Option<String>,
    /// Which days. Without this, every day.
    pub days: Option<Days>,
}

/// The days of `couplet schedule`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
pub enum Days {
    /// Every day.
    #[default]
    #[value(name = "every-day")]
    Every,
    /// Monday to Friday.
    #[value(alias = "mon-fri")]
    Weekdays,
}

/// Flags of `couplet recap`.
#[derive(Debug, Args)]
pub struct RecapArgs {
    /// The month, such as 2026-12, or last. The default is this month.
    pub month: Option<String>,
    /// Only what is in this tab of your own, such as the one of a client.
    #[arg(long)]
    pub tab: Option<String>,
    /// For a manager or a client: without your own notes, and without what is about Claude.
    #[arg(long)]
    pub for_others: bool,
}

/// Flags of `couplet usage`.
#[derive(Debug, Args)]
pub struct UsageArgs {
    /// How many days, with today.
    #[arg(long, default_value_t = crate::commands::USAGE_DAYS, value_parser = clap::value_parser!(u16).range(1..=366))]
    pub days: u16,
}

/// Flags of `couplet standup`.
#[derive(Debug, Args)]
pub struct StandupArgs {
    /// How many days to look back. 0 is only today. The default covers the last working day.
    #[arg(long)]
    pub days: Option<u16>,
    /// Make each title a Markdown link.
    #[arg(long)]
    pub links: bool,
}

/// Flags of the hidden `couplet pane`.
#[derive(Debug, Args)]
pub struct PaneArgs {
    /// The item.
    pub item_id: i64,
    /// Permission mode of a new session.
    #[arg(long, value_enum)]
    pub mode: crate::config::SessionMode,
    /// Also reachable from the Claude app.
    #[arg(long)]
    pub remote_control: bool,
}

/// What Claude Code calls.
#[derive(Debug, Subcommand)]
pub enum Hook {
    /// Decides about one connector call.
    Guard {
        /// The policy of this run.
        policy: PathBuf,
    },
    /// Takes note of what a session is doing.
    Session {
        /// Where the inbox is.
        #[arg(long)]
        data_dir: PathBuf,
        /// Where its settings are. Missing in a session from before there were profiles.
        #[arg(long)]
        config_dir: Option<PathBuf>,
    },
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn the_command_line_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn resuming_works_like_in_claude_code() {
        let start = |args: &[&str]| {
            let args = ["couplet"].iter().chain(args);
            Cli::try_parse_from(args).map(|cli| cli.start()).ok()
        };
        assert_eq!(start(&[]), Some(Start::Inbox));
        assert_eq!(start(&["--resume"]), Some(Start::Sessions));
        assert_eq!(start(&["-r", "WEB-142"]), Some(Start::Session("WEB-142".into())));
        assert_eq!(start(&["-c"]), Some(Start::LastSession));
        assert_eq!(start(&["-c", "-r"]), None);
    }
}
