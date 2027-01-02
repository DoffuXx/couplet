//! Commands about the sessions of all items.

use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use jiff::Timestamp;

use crate::claude::{Prompt, brief, prompt_text};
use crate::cli::ForgetArgs;
use crate::config::OpenIn;
use crate::error::{Error, Result};
use crate::inbox::{Item, LogKind, Session, SessionStatus, State, find};
use crate::process::output_within;
use crate::session;
use crate::text;
use crate::workspace::Workspace;

/// How long git may take.
const LIMIT: Duration = Duration::from_secs(30);

/// Goes to the next session that waits for the person, and opens it when it has no pane yet.
pub fn next(workspace: &Workspace) -> Result<()> {
    if !session::is_inside_tmux() {
        return Err(Error::other("Going to a session needs tmux"));
    }
    // From a tmux key, a pane would squeeze whatever is in front.
    if workspace.open_next_session(None, OpenIn::Window)?.is_none() {
        println!("No session waits for you");
    }
    Ok(())
}

/// Finishes an item, the same as `d`.
pub fn done(workspace: &Workspace, name: &str) -> Result<()> {
    let mut items = workspace.store.items()?;
    items.retain(|item| !item.is_done());
    let item = find(&items, name)?;
    let left = item.left_running().map(|left| format!(", though {left}")).unwrap_or_default();
    workspace.store.change_and_log(item.id, &[LogKind::Done], |item| {
        item.state = State::Done { at: Timestamp::now() };
        item.note.clear();
    })?;
    println!("✓ Done: {}{left}", item.short_name());
    Ok(())
}

/// Lets Claude prepare an item in the background, the same as `b`.
pub fn prepare(workspace: &Workspace, name: &str) -> Result<()> {
    let items = workspace.store.items()?;
    let item = find(&items, name)?;
    let folder = workspace.known_folder(item)?.ok_or_else(|| {
        Error::other("Nobody knows its folder yet. Press b on it in the inbox once")
    })?;
    let options = workspace.launch_options(item, folder);
    workspace.sessions().prepare(item, &options)?;
    println!("Claude prepares {} in the background", item.short_name());
    Ok(())
}

/// Hands a line to the open session of an item, the same as `T`.
pub fn tell(workspace: &Workspace, name: &str, line: &str) -> Result<()> {
    let items = workspace.store.items()?;
    let item = find(&items, name)?;
    workspace.sessions().tell(item, &text::single_line(line))?;
    println!("Told Claude in {}", item.short_name());
    Ok(())
}

/// Prints what a new session of an item gets.
pub fn prompt(workspace: &Workspace, name: &str) -> Result<()> {
    let items = workspace.store.items()?;
    let item = find(&items, name)?;
    let first = prompt_text(&workspace.paths, Prompt::Session)?;
    println!("{first}\n\n{}", brief::render(item).trim_end());
    Ok(())
}

/// Deletes an item and everything that is written down about it, after a question.
pub fn forget(workspace: &Workspace, args: &ForgetArgs) -> Result<()> {
    let name = args.item.join(" ");
    let items = workspace.store.items()?;
    let chosen: Vec<_> = if args.all {
        let words: Vec<_> = name.split_whitespace().map(str::to_lowercase).collect();
        items.iter().filter(|item| item.has_words(&words)).collect()
    } else {
        vec![find(&items, &name)?]
    };
    let is_open = |item: &&&Item| {
        item.session.as_ref().is_some_and(|session| session.status != SessionStatus::Closed)
    };
    if let Some(item) = chosen.iter().find(is_open) {
        let text = format!("the session of {} is still open. Close it first", item.name());
        return Err(Error::other(text));
    }
    let Some(first) = chosen.first() else {
        return Err(Error::other(format!("nothing here has the words {name}")));
    };
    for item in &chosen {
        println!("{}", format!("{} {}", item.reference, item.title).trim());
        println!(
            "  {} messages, the reply, and what was written down about it",
            item.messages.len()
        );
        for file in workspace.store.files_of(item) {
            let own = if file.has_own_words { ", with what you wrote into it" } else { "" };
            let does = if args.keep_files { "It stays" } else { "It goes too" };
            println!("  {}{own}. {does}", file.path.display());
        }
        if item.session.is_some() {
            println!("  Its Claude session stays in Claude Code. Delete it there");
        }
        if item.state == State::Open && workspace.connector_of(item).is_some() {
            println!("  It is still open here, so a check can bring it back");
        }
    }
    println!(
        "\nOf replies that you sent, `couplet log --sent` keeps when and where, without words"
    );
    let question = match chosen.len() {
        1 => format!("Delete {} here for good?", first.short_name()),
        count => format!("Delete these {count} here for good?"),
    };
    if confirm(&question)? {
        for item in &chosen {
            workspace.store.forget(item, !args.keep_files)?;
        }
        println!("✓ Deleted");
    }
    Ok(())
}

/// Writes every item into a folder, for whoever wants to read it without Couplet.
pub fn export(workspace: &Workspace, folder: &Path) -> Result<()> {
    let count = workspace.store.export(folder.to_owned())?;
    let items = if count == 1 { "1 item is" } else { &format!("{count} items are") };
    println!("✓ {items} in {}, one Markdown file for each", folder.display());
    println!("`couplet list --json` has the same for a program");
    Ok(())
}

/// A worktree that nobody needs any more.
#[derive(Debug)]
struct Leftover {
    /// The item it belongs to, in a few words.
    name: String,
    /// The checkout it came from.
    project: PathBuf,
    folder: PathBuf,
    branch: String,
    /// Folders in it that git ignores, such as `node_modules/`. They go too.
    ignored: Vec<String>,
}

/// Removes the worktrees of finished items, after a question.
///
/// Whatever could hold work is kept: changes, commits that are on no branch, files that
/// git ignores, and folders that another item works in. Nothing here uses force.
pub fn tidy(workspace: &Workspace) -> Result<()> {
    let items = workspace.store.items()?;
    let mut leftovers = Vec::new();
    for item in items.iter().filter(|item| item.is_done()) {
        let session = item.session.as_ref();
        let Some(folder) = session.and_then(Session::worktree_folder).filter(|it| it.is_dir())
        else {
            continue;
        };
        match look(item, folder, &items) {
            Ok(leftover) => leftovers.push(leftover),
            Err(reason) => println!("· {}: kept, {reason}", item.short_name()),
        }
    }
    if leftovers.is_empty() {
        println!("Nothing to tidy");
        return Ok(());
    }
    for leftover in &leftovers {
        let ignored = match leftover.ignored.as_slice() {
            [] => String::new(),
            folders => format!(", with {}", folders.join(" ")),
        };
        println!("  {}: {}{ignored}", leftover.name, leftover.folder.display());
    }
    if !confirm("Remove these worktrees?")? {
        return Ok(());
    }
    for leftover in &leftovers {
        match remove(leftover) {
            Ok(done) => println!("✓ {}: {done}", leftover.name),
            Err(reason) => println!("· {}: kept, {reason}", leftover.name),
        }
    }
    Ok(())
}

/// Checks that a worktree holds nothing that would get lost. Says why it stays otherwise.
fn look(item: &Item, folder: PathBuf, items: &[Item]) -> Result<Leftover> {
    let session = item.session.as_ref().ok_or_else(|| Error::other("it has no session"))?;
    if session.status != SessionStatus::Closed {
        return Err(Error::other("its session is still open"));
    }
    let is_shared = items.iter().any(|other| {
        let theirs = other.session.as_ref().and_then(Session::worktree_folder);
        other.id != item.id && !other.is_done() && theirs.as_ref() == Some(&folder)
    });
    if is_shared {
        return Err(Error::other("another item works there"));
    }
    // A commit that no branch leads to would be deleted by git after a while.
    if git(&folder, &["for-each-ref", "--count=1", "--contains", "HEAD", "refs"])?.is_empty() {
        return Err(Error::other("it has commits that are on no branch"));
    }
    let status = git(&folder, &["status", "--porcelain", "--ignored"])?;
    if status.lines().any(|line| !line.starts_with("!! ")) {
        return Err(Error::other("it has changes that are not committed"));
    }
    let ignored: Vec<_> = status.lines().filter_map(|line| line.strip_prefix("!! ")).collect();
    let (folders, files): (Vec<&str>, Vec<&str>) =
        ignored.into_iter().partition(|path| path.ends_with('/'));
    if !files.is_empty() {
        let files = text::truncate(&text::single_line(&files.join(" ")), 80);
        return Err(Error::other(format!("git ignores files in it: {files}")));
    }
    Ok(Leftover {
        name: item.short_name(),
        project: session.folder.clone(),
        folder,
        branch: format!("worktree-{}", session.worktree.as_deref().unwrap_or_default()),
        ignored: folders.into_iter().map(text::single_line).collect(),
    })
}

/// Lets git remove a worktree and its branch. Git refuses when there are changes, and
/// keeps a branch that is not merged.
fn remove(leftover: &Leftover) -> Result<String> {
    let path = leftover.folder.to_string_lossy();
    git(&leftover.project, &["worktree", "remove", "--", &path])?;
    Ok(match git(&leftover.project, &["branch", "--delete", "--", &leftover.branch]) {
        Ok(_) => "worktree and branch removed".into(),
        Err(_) => format!("worktree removed, branch {} kept", leftover.branch),
    })
}

fn git(folder: &Path, args: &[&str]) -> Result<String> {
    let output = output_within(Command::new("git").arg("-C").arg(folder).args(args), LIMIT)?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(Error::other(text::single_line(&String::from_utf8_lossy(&output.stderr))))
    }
}

/// Asks for a yes in the terminal.
pub fn confirm(question: &str) -> Result<bool> {
    if !io::stdin().is_terminal() {
        return Err(Error::other("Nobody could answer that question. Run it in a terminal"));
    }
    print!("{question} [y/N] ");
    io::stdout().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    Ok(matches!(answer.trim(), "y" | "Y" | "yes"))
}
