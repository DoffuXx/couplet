//! The few tmux commands this app needs.
//!
//! Text from other people never becomes a tmux argument: tmux runs `#(…)` in many
//! places as a shell command. Only numbers, slugs and paths get here.

use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use crate::config::OpenIn;
use crate::error::{Error, Result};
use crate::paths::Paths;
use crate::process::output_within;

/// Pane option that holds a [`Tag`]. It survives everything but the pane itself.
const TAG_OPTION: &str = "@couplet_item";

/// How long tmux may take to answer.
const LIMIT: Duration = Duration::from_secs(5);

/// Columns a terminal needs before a pane fits beside the inbox.
const WIDE_ENOUGH: u16 = 170;

/// Variables that a new pane needs. It gets the others from the tmux server, which may
/// be older than the shell the inbox was started in.
const PASSED_ON: [&str; 2] = [crate::paths::HOME_VARIABLE, "CLAUDE_CONFIG_DIR"];

/// Says which item of which inbox a pane belongs to. The demo and the real inbox can
/// share a tmux server, and both have an item 1.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag(String);

impl Tag {
    /// The tag of an item.
    pub fn new(paths: &Paths, item_id: i64) -> Self {
        Self(format!("{item_id} {}", paths.data_dir.display()))
    }
}

/// A tmux pane and what is known about it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Pane {
    id: String,
    tty: String,
    /// Missing in panes that this app did not open.
    tag: Option<Tag>,
}

/// Finds out whether this process runs inside tmux.
pub fn is_inside_tmux() -> bool {
    std::env::var_os("TMUX").is_some_and(|value| !value.is_empty())
}

/// Opens a command in a new pane or window and marks it with the item's tag.
pub(super) fn open(
    place: OpenIn,
    folder: &Path,
    name: &str,
    tag: &Tag,
    command: &[OsString],
) -> Result<()> {
    let place = resolve(place);
    let mut args: Vec<OsString> = match place {
        OpenIn::Below => ["split-window", "-v"].map(OsString::from).to_vec(),
        OpenIn::Window => ["new-window", "-n", name].map(OsString::from).to_vec(),
        OpenIn::Right | OpenIn::Auto => ["split-window", "-h"].map(OsString::from).to_vec(),
    };
    args.extend(["-P", "-F", "#{pane_id}", "-c"].map(OsString::from));
    // tmux expands formats in the folder too, and `##` is a plain `#`.
    args.push(folder.to_string_lossy().replace('#', "##").into());
    for name in PASSED_ON {
        if let Some(value) = std::env::var_os(name) {
            let mut variable = OsString::from(name);
            variable.push("=");
            variable.push(value);
            args.extend(["-e".into(), variable]);
        }
    }
    // Also when there is none, because the tmux server may know another one.
    let profile = std::env::var(crate::paths::PROFILE_VARIABLE).unwrap_or_default();
    args.push("-e".into());
    args.push(format!("{}={profile}", crate::paths::PROFILE_VARIABLE).into());
    // With more than one word after `--`, tmux starts the program without a shell.
    args.push("--".into());
    args.extend_from_slice(command);
    let pane = run(&args)?;
    run(["set-option", "-p", "-t", pane.trim(), TAG_OPTION, &tag.0])?;
    // Only a help, and an older tmux knows no `-d`.
    let _ = show_way_back(place);
    Ok(())
}

/// Goes to the pane of an item. Says `false` when there is none.
pub(super) fn focus_item(tag: &Tag) -> Result<bool> {
    match panes()?.into_iter().find(|pane| pane.tag.as_ref() == Some(tag)) {
        Some(pane) => focus(&pane.id).map(|()| true),
        None => Ok(false),
    }
}

/// Whether an item has a pane.
pub(super) fn has_pane(tag: &Tag) -> Result<bool> {
    Ok(panes()?.iter().any(|pane| pane.tag.as_ref() == Some(tag)))
}

/// The tag of the pane that is in front, when it is one of ours.
pub fn current_tag() -> Result<Option<Tag>> {
    let current = run(["display-message", "-p", "#{pane_id}"])?;
    Ok(panes()?.into_iter().find(|pane| pane.id == current.trim()).and_then(|pane| pane.tag))
}

/// Says for a moment how to get back to the pane that this one was opened from. Whoever never
/// used tmux on purpose would look for it in vain.
fn show_way_back(place: OpenIn) -> Result<()> {
    let prefix = run(["show-options", "-gqv", "prefix"])?;
    let key = if place == OpenIn::Window { "l" } else { ";" };
    let prefix = prefix.trim().replace("C-", "Ctrl+");
    run(["display-message", "-d", "6000", &format!("Back to the inbox: {prefix}, then {key}")])
        .map(drop)
}

/// Types a line into the pane of an item, as if the person had done it there. Says `false`
/// when it has no pane.
///
/// Only for the person's own words. `-l` sends them as letters, so none of them is a key.
pub(super) fn type_into(tag: &Tag, line: &str) -> Result<bool> {
    let Some(pane) = panes()?.into_iter().find(|pane| pane.tag.as_ref() == Some(tag)) else {
        return Ok(false);
    };
    // Something half typed there must not become the start of this line. In Claude Code,
    // Ctrl+U removes it and Ctrl+Y brings it back.
    run(["send-keys", "-t", &pane.id, "C-u"])?;
    run(["send-keys", "-t", &pane.id, "-l", "--", line])?;
    run(["send-keys", "-t", &pane.id, "Enter"])?;
    Ok(true)
}

/// Closes every pane of one inbox. Only the demo does that, because its sessions make no
/// sense without it.
pub fn close_all(paths: &Paths) -> Result<()> {
    let end = format!(" {}", paths.data_dir.display());
    for pane in
        panes()?.iter().filter(|pane| pane.tag.as_ref().is_some_and(|it| it.0.ends_with(&end)))
    {
        run(["kill-pane", "-t", &pane.id])?;
    }
    Ok(())
}

/// Whether the person is looking at the pane that this process runs in.
pub fn is_pane_visible() -> bool {
    let Ok(pane) = std::env::var("TMUX_PANE") else {
        return false;
    };
    let format = "#{&&:#{window_active},#{session_attached}}";
    run(["display-message", "-p", "-t", &pane, format]).is_ok_and(|answer| answer.trim() == "1")
}

/// Goes to the pane that a process runs in. Says `false` when it is not in tmux.
pub fn focus_process(pid: u32) -> Result<bool> {
    let tty =
        output_within(Command::new("ps").args(["-o", "tty=", "-p", &pid.to_string()]), LIMIT)?;
    let tty = String::from_utf8_lossy(&tty.stdout).trim().to_owned();
    let has_tty = !tty.is_empty() && !tty.starts_with('?');
    match panes()?.into_iter().find(|pane| has_tty && pane.tty.ends_with(&format!("/{tty}"))) {
        Some(pane) => focus(&pane.id).map(|()| true),
        None => Ok(false),
    }
}

/// One pane fits beside the inbox. More would only squeeze it, so they get a window.
fn resolve(place: OpenIn) -> OpenIn {
    if place != OpenIn::Auto {
        return place;
    }
    let size =
        run(["display-message", "-p", "#{window_width} #{window_panes}"]).unwrap_or_default();
    let mut numbers = size.split_whitespace().map(str::parse::<u16>);
    match (numbers.next(), numbers.next()) {
        (Some(Ok(width)), Some(Ok(1))) if width >= WIDE_ENOUGH => OpenIn::Right,
        _ => OpenIn::Window,
    }
}

fn focus(pane: &str) -> Result<()> {
    run(["switch-client", "-t", pane])
        .or_else(|_| run(["select-window", "-t", pane]))
        .and_then(|_| run(["select-pane", "-t", pane]))
        .map(drop)
}

fn panes() -> Result<Vec<Pane>> {
    let format = format!("#{{pane_id}} #{{pane_tty}} #{{{TAG_OPTION}}}");
    Ok(parse_panes(&run(["list-panes", "-a", "-F", &format])?))
}

fn parse_panes(text: &str) -> Vec<Pane> {
    text.lines()
        .filter_map(|line| {
            let mut parts = line.splitn(3, ' ');
            Some(Pane {
                id: parts.next().filter(|id| !id.is_empty())?.to_owned(),
                tty: parts.next()?.to_owned(),
                tag: parts.next().filter(|tag| !tag.is_empty()).map(|tag| Tag(tag.to_owned())),
            })
        })
        .collect()
}

fn run<I: IntoIterator<Item = S>, S: AsRef<OsStr>>(args: I) -> Result<String> {
    let output = output_within(Command::new("tmux").args(args), LIMIT)?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let error = String::from_utf8_lossy(&output.stderr);
        Err(Error::other(format!("tmux: {}", error.trim())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panes_without_an_item_are_understood() {
        let panes = parse_panes("%1 /dev/pts/3 \n%2 /dev/pts/4 17 /my data\n\n");
        let tag = Tag::new(&Paths::inside("/my data"), 17);
        assert_eq!(panes.iter().map(|pane| &pane.tag).collect::<Vec<_>>(), [&None, &Some(tag)]);
    }
}
