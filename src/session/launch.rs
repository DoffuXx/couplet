//! Opens and resumes the session of an item.

use std::ffi::OsString;
use std::io::{self, BufRead, Write};
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use jiff::Timestamp;
use serde_json::json;
use uuid::Uuid;

use super::hooks::ITEM_VARIABLE;
use super::{plugin, tmux};
use crate::claude::{Claude, Prompt, prompt_text};
use crate::config::{OpenIn, SessionMode};
use crate::error::{Error, Result};
use crate::inbox::{ActivityKind, Item, Session, SessionStatus, Store};
use crate::paths::Paths;
use crate::process::output_within;
use crate::text;

/// How a new session should start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchOptions {
    /// The project folder.
    pub folder: PathBuf,
    /// Work in an own git worktree, so two sessions never edit the same files.
    pub worktree: bool,
    /// Also reachable from the Claude app on a phone.
    pub remote_control: bool,
    /// Permission mode.
    pub mode: SessionMode,
    /// Pane or window.
    pub open_in: OpenIn,
    /// What the person tells Claude with the start. Without words, Claude gets the prompt for
    /// sessions.
    pub words: String,
}

impl LaunchOptions {
    /// What the program inside the pane has to know.
    pub fn for_pane(&self) -> PaneOptions {
        PaneOptions { mode: self.mode, remote_control: self.remote_control }
    }
}

/// The part of [`LaunchOptions`] that the program inside the pane still has to know. The
/// rest is saved with the session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaneOptions {
    /// Permission mode of a new session.
    pub mode: SessionMode,
    /// Also reachable from the Claude app on a phone.
    pub remote_control: bool,
}

/// What opening a session led to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opened {
    /// Its pane was still there, and is now in front.
    Focused,
    /// It runs in a new pane or window.
    InTmux,
    /// There is no tmux. The caller has to run it in this terminal.
    Here,
}

/// Opens sessions for items.
#[derive(Debug, Clone, Copy)]
pub struct Sessions<'a> {
    /// The binary.
    pub claude: &'a Claude,
    /// Where the plugin goes.
    pub paths: &'a Paths,
    /// Where the session ID is remembered.
    pub store: &'a Store,
}

impl Sessions<'_> {
    /// Goes to the session of an item, resumes it, or starts it.
    ///
    /// The ID is saved before anything starts. That is why one item can never get two
    /// sessions, however often the key is pressed.
    pub fn open(self, item: &Item, options: &LaunchOptions) -> Result<Opened> {
        let has_tmux = tmux::is_inside_tmux();
        let tag = tmux::Tag::new(self.paths, item.id);
        if has_tmux && tmux::focus_item(&tag)? {
            return Ok(Opened::Focused);
        }
        self.claude.version()?;
        let item = self.assign(item, options)?;
        if !has_tmux {
            return Ok(Opened::Here);
        }
        let folder = session_of(&item)?.folder.clone();
        check_folder(&folder)?;
        let program = std::env::current_exe()?;
        let mut command = vec![program.into_os_string(), "pane".into(), item.id.to_string().into()];
        command.extend(pane_flags(options.for_pane()));
        let name = text::slug(item.name(), 20);
        let name = if name.is_empty() { "couplet" } else { &name };
        tmux::open(options.open_in, &folder, name, &tag, &command)?;
        Ok(Opened::InTmux)
    }

    /// Whether the session of an item has a pane, so that words can go there.
    pub fn has_window(self, item: &Item) -> bool {
        tmux::is_inside_tmux()
            && tmux::has_pane(&tmux::Tag::new(self.paths, item.id)).unwrap_or(false)
    }

    /// Hands a line to an open session, without going there.
    ///
    /// Only when Claude finished its turn. A question for a permission has choices, and there
    /// Enter alone would say yes. Claude Code's own list of agents does not allow it either.
    pub fn tell(self, item: &Item, line: &str) -> Result<()> {
        if item.session.is_none() {
            return Err(Error::other("It has no session yet"));
        }
        if !item.session_is_your_turn() {
            return Err(Error::other(
                "Claude does not wait for words now. Press a in the inbox to look",
            ));
        }
        let tag = tmux::Tag::new(self.paths, item.id);
        if tmux::is_inside_tmux() && tmux::type_into(&tag, line)? {
            let words =
                if text::has_secret(line) { "something that looks like a password" } else { line };
            let words = format!("You: {}", text::truncate(&text::single_line(words), 200));
            self.store.add_activity(ActivityKind::Session, &item.short_name(), &words)?;
            return Ok(());
        }
        Err(Error::other("Its session has no window here. Press a to open it, then type there"))
    }

    /// Lets a new session prepare the work in the background. It can be opened later.
    pub fn prepare(self, item: &Item, options: &LaunchOptions) -> Result<()> {
        if item.session.is_some() {
            return Err(Error::other("This item already has a session. Press a to open it"));
        }
        self.claude.version()?;
        // Claude Code picks the ID of a background session. The first hook tells it to us
        // and replaces the one that is saved here.
        let item = self.assign(item, options)?;
        let plugin = plugin::install(self.paths)?;
        let mut args = vec![OsString::from("--bg"), self.first_message(&item)?.into()];
        args.extend(new_session_args(&item, options.for_pane(), self.claude, &plugin));
        let mut command = self.claude.command()?;
        let output = output_within(command.args(args).current_dir(&options.folder), START_WITHIN)?;
        if output.status.success() {
            return Ok(());
        }
        self.store.change(item.id, |item| item.session = None)?;
        let error = String::from_utf8_lossy(&output.stderr);
        Err(Error::Claude(text::truncate(&text::single_line(&error), 200)))
    }

    /// What a new session starts with: the words of the person, or the prompt for sessions.
    /// The prompt is remembered, because it is no work of the person.
    fn first_message(self, item: &Item) -> Result<String> {
        let words = take_words(self.store, item)?;
        if !words.is_empty() {
            return Ok(words);
        }
        let opening = prompt_text(self.paths, Prompt::Session)?;
        self.store.change(item.id, |item| {
            if let Some(session) = &mut item.session {
                session.opening.clone_from(&opening);
            }
        })?;
        Ok(opening)
    }

    /// Gives the item a session if it has none.
    fn assign(self, item: &Item, options: &LaunchOptions) -> Result<Item> {
        if item.session.is_none() {
            check_folder(&options.folder)?;
        }
        let changed = self.store.change(item.id, |item| {
            let worktree = options.worktree.then(|| worktree_name(item));
            // Another window may have been faster. Its session wins.
            let session = item.session.get_or_insert_with(|| {
                let id = Uuid::new_v4().to_string();
                Session { worktree, ..Session::new(id, options.folder.clone(), Timestamp::now()) }
            });
            if !options.words.is_empty() {
                session.next_words.clone_from(&options.words);
            }
        })?;
        changed.ok_or_else(|| Error::other("This item is gone"))
    }
}

/// Runs the session of an item in this terminal until it ends.
///
/// This is what the new tmux pane runs. It exists so that an error message stays on
/// the screen instead of vanishing together with the pane.
pub fn run_in_pane(sessions: Sessions<'_>, item_id: i64, options: PaneOptions) -> Result<()> {
    let item = sessions
        .store
        .item(item_id)?
        .ok_or_else(|| Error::other(format!("There is no item {item_id}")))?;
    let session = session_of(&item)?;
    check_folder(&session.folder)?;
    let is_attached = runs_already(sessions.claude, &session.id);
    let args = if is_attached {
        // Claude Code refuses to attach when there are more flags.
        ["--resume", &session.id].map(OsString::from).to_vec()
    } else {
        session_args(sessions, &item, options)?
    };
    if !tmux::is_inside_tmux() {
        println!("Leave Claude with /exit, and you are back in the inbox.\n");
    }
    let mut child = sessions.claude.command()?.args(&args).current_dir(&session.folder).spawn()?;
    // A background session lives on without this pane, so its status is not ours to set.
    let report = |status, pid| {
        if is_attached {
            return Ok(());
        }
        let change = |item: &mut Item| {
            if let Some(session) = &mut item.session {
                (session.status, session.pid) = (status, pid);
                session.used_at = Timestamp::now();
            }
        };
        sessions.store.change(item_id, change).map(drop)
    };
    report(SessionStatus::Starting, Some(child.id()))?;
    let status = child.wait()?;
    report(SessionStatus::Closed, None)?;
    // Ctrl+C is a way to leave, not a mistake.
    if !status.success() && status.signal() != Some(SIGINT) {
        eprintln!("\nClaude Code ended with an error ({status}).");
        eprintln!("In a folder that is new to Claude Code, run `claude` there once and trust it.");
        eprint!("Press Enter to close. ");
        io::stderr().flush()?;
        // A pane that closes at once would hide the message.
        let _ = io::stdin().lock().read_line(&mut String::new());
    }
    Ok(())
}

/// The words that wait for the next start. They are gone afterwards, so Claude never gets the
/// same order twice.
fn take_words(store: &Store, item: &Item) -> Result<String> {
    let mut words = String::new();
    store.change(item.id, |item| {
        if let Some(session) = &mut item.session {
            words = std::mem::take(&mut session.next_words);
        }
    })?;
    Ok(words)
}

/// Whether the session runs already. Without a pane of its own, that is in the background.
fn runs_already(claude: &Claude, session_id: &str) -> bool {
    let sessions = claude.sessions().unwrap_or_default();
    sessions.iter().any(|other| other.session_id == session_id && other.pid.is_some())
}

/// The arguments for `claude`, depending on whether the conversation exists already.
fn session_args(
    sessions: Sessions<'_>,
    item: &Item,
    options: PaneOptions,
) -> Result<Vec<OsString>> {
    let session = session_of(item)?;
    let plugin = plugin::install(sessions.paths)?;
    let mut args: Vec<OsString> = Vec::new();
    if sessions.claude.has_conversation(&session.id) {
        let words = take_words(sessions.store, item)?;
        args.extend(Some(words).filter(|words| !words.is_empty()).map(OsString::from));
        args.extend(["--resume", &session.id].map(OsString::from));
        args.extend(shared_args(item, options.remote_control, &plugin));
    } else {
        args.push(sessions.first_message(item)?.into());
        args.extend(["--session-id", &session.id].map(OsString::from));
        args.extend(new_session_args(item, options, sessions.claude, &plugin));
    }
    Ok(args)
}

/// Flags that only a new session needs. A resumed one remembers its model and mode.
fn new_session_args(
    item: &Item,
    options: PaneOptions,
    claude: &Claude,
    plugin: &Path,
) -> Vec<OsString> {
    let label = session_name(item);
    let mut args =
        ["--name", &label, "--permission-mode", options.mode.flag()].map(OsString::from).to_vec();
    if let Some(model) = &claude.config().session_model {
        args.extend(["--model", model].map(OsString::from));
    }
    args.extend(shared_args(item, options.remote_control, plugin));
    args
}

/// Flags that Claude Code forgets, so every start needs them.
///
/// Without its worktree, a resumed session would go on in the main checkout.
fn shared_args(item: &Item, remote_control: bool, plugin: &Path) -> Vec<OsString> {
    // The hooks read this, so they know the item even when the session gets another ID.
    let settings = json!({ "env": { ITEM_VARIABLE: item.id.to_string() } });
    let mut args = vec![OsString::from("--plugin-dir"), plugin.into()];
    args.extend(["--settings".into(), settings.to_string().into()]);
    if let Some(worktree) = item.session.as_ref().and_then(|it| it.worktree.as_deref()) {
        args.extend(["--worktree", worktree].map(OsString::from));
    }
    if remote_control {
        args.extend(["--remote-control".into(), session_name(item).into()]);
    }
    args
}

/// The number of the signal behind Ctrl+C. It is the same on Linux and macOS.
const SIGINT: i32 = 2;

/// How long Claude Code may take to start a background session.
const START_WITHIN: Duration = Duration::from_secs(30);

/// The reference and the start of the title, such as `WEB-142 Sticky header`.
fn session_name(item: &Item) -> String {
    let name = format!("{} {}", item.reference, item.title);
    text::truncate(name.trim().trim_start_matches('-'), 60)
}

/// A folder and branch name for the worktree. The number keeps two items about the same
/// ticket apart.
fn worktree_name(item: &Item) -> String {
    match text::slug(item.name(), 40) {
        slug if slug.is_empty() => format!("item-{}", item.id),
        slug => format!("{slug}-{}", item.id),
    }
}

/// [`PaneOptions`] as the flags of `couplet pane`.
fn pane_flags(options: PaneOptions) -> Vec<OsString> {
    let mut flags = vec![OsString::from("--mode"), options.mode.flag().into()];
    if options.remote_control {
        flags.push("--remote-control".into());
    }
    flags
}

fn session_of(item: &Item) -> Result<&Session> {
    item.session.as_ref().ok_or_else(|| Error::other(format!("{} has no session", item.name())))
}

fn check_folder(folder: &Path) -> Result<()> {
    if folder.is_dir() {
        Ok(())
    } else {
        Err(Error::other(format!("The folder {} does not exist", folder.display())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ClaudeConfig;
    use crate::inbox::Kind;

    #[test]
    fn a_new_session_gets_every_flag() {
        let mut item = Item::new("a", "1", "Sticky header", Kind::Mention, Timestamp::UNIX_EPOCH);
        item.reference = "WEB-142".into();
        item.session = Some(Session {
            worktree: Some(worktree_name(&item)),
            ..Session::new("s".into(), "/shop".into(), Timestamp::UNIX_EPOCH)
        });
        let paths = Paths::inside("/data");
        let claude = Claude::new(ClaudeConfig::default(), paths);
        let args = new_session_args(
            &item,
            PaneOptions { mode: SessionMode::Plan, remote_control: true },
            &claude,
            Path::new("/data/plugin"),
        );
        assert_eq!(
            args,
            [
                "--name",
                "WEB-142 Sticky header",
                "--permission-mode",
                "plan",
                "--plugin-dir",
                "/data/plugin",
                "--settings",
                r#"{"env":{"COUPLET_ITEM":"0"}}"#,
                "--worktree",
                "web-142-0",
                "--remote-control",
                "WEB-142 Sticky header",
            ]
        );
    }

    #[test]
    fn a_title_cannot_become_a_flag() {
        let item = Item::new("a", "1", "--dangerously x", Kind::Mention, Timestamp::UNIX_EPOCH);
        assert_eq!(session_name(&item), "dangerously x");
        assert_eq!(worktree_name(&item), "dangerously-x-0");
        let item = Item { id: 7, title: "日本".into(), ..item };
        assert_eq!(worktree_name(&item), "item-7");
    }
}
