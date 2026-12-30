//! Commands about the sessions of all items.

use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use crate::error::{Error, Result};
use crate::inbox::{Item, Session, SessionStatus};
use crate::process::output_within;
use crate::session::{self, Tag};
use crate::text;
use crate::workspace::Workspace;

/// How long git may take.
const LIMIT: Duration = Duration::from_secs(30);

/// Goes to the pane of the next session that waits for the person.
pub fn next(workspace: &Workspace) -> Result<()> {
    if !session::is_inside_tmux() {
        return Err(Error::other("Going to a session needs tmux"));
    }
    let items = workspace.store.items()?;
    let asking = items.iter().filter(|item| item.session_asks_you());
    let ready = items.iter().filter(|item| item.session_is_your_turn());
    let tags: Vec<_> =
        asking.chain(ready).map(|item| Tag::new(&workspace.paths, item.id)).collect();
    if !session::focus_next(&tags)? {
        println!("No session waits for you");
    }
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

fn confirm(question: &str) -> Result<bool> {
    if !io::stdin().is_terminal() {
        println!("Run it in a terminal to remove them");
        return Ok(false);
    }
    print!("{question} [y/N] ");
    io::stdout().flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    Ok(matches!(answer.trim(), "y" | "Y" | "yes"))
}
