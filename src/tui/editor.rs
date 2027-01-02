//! Edits replies and settings in the person's own editor.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;
use std::process::Command;

use jiff::Timestamp;

use crate::clock;
use crate::error::{AtPath, Error, Result};
use crate::inbox::Item;
use crate::paths::{Paths, create_private_dir, create_private_file};
use crate::text;

/// Everything from this line on is not part of the reply. Git uses the same mark.
const SCISSORS: &str = "# ------------------------ >8 ------------------------";

/// Opens the reply in the editor and returns what the person saved.
pub fn edit_reply(paths: &Paths, item: &Item) -> Result<String> {
    let draft = item.draft.as_ref().map_or("", |draft| &draft.text);
    let file = paths.reply_file(item.id, draft);
    // A file that is still there holds words from an editor that failed. The conversation
    // below them can be old by now.
    let reply = if file.exists() {
        reply_in(&fs::read_to_string(&file).at(&file)?)
    } else {
        create_private_dir(&paths.replies_dir())?;
        create_private_file(&file)?;
        draft.to_owned()
    };
    fs::write(&file, page(item, &reply, Timestamp::now())).at(&file)?;

    edit(&file, "Press e to go on with what you wrote")?;
    let saved = fs::read_to_string(&file).at(&file)?;
    let _ = fs::remove_file(&file);
    Ok(reply_in(&saved))
}

/// Opens a file in `$VISUAL` or `$EDITOR`, and waits until the person is done. When the
/// editor fails, `then` says how to go on.
pub fn edit(file: &Path, then: &str) -> Result<()> {
    let editor = editor();
    // The variable can hold flags, such as `code --wait`, so a shell has to split it.
    let status =
        Command::new("sh").args(["-c", &format!("{editor} \"$1\""), "sh"]).arg(file).status()?;
    match status.code() {
        Some(0) => Ok(()),
        // What a shell says about a program that is not there.
        Some(127) => {
            Err(Error::other(format!("`{editor}` was not found. Set $EDITOR to your editor")))
        }
        _ => Err(Error::other(format!("`{editor}` ended with an error. {then}"))),
    }
}

fn editor() -> String {
    ["VISUAL", "EDITOR"]
        .iter()
        .find_map(|name| std::env::var(name).ok().filter(|value| !value.trim().is_empty()))
        .unwrap_or_else(|| default_editor().into())
}

/// Whoever set no editor may not know how to leave vi, and nano says it on the screen.
fn default_editor() -> &'static str {
    let path = std::env::var_os("PATH").unwrap_or_default();
    if std::env::split_paths(&path).any(|dir| dir.join("nano").is_file()) { "nano" } else { "vi" }
}

/// The reply, and the conversation below it for a last look.
fn page(item: &Item, reply: &str, now: Timestamp) -> String {
    // Nobody who never saw nano knows what its `^X` means.
    let how = if editor().contains("nano") { " That is Ctrl+X, then Y, then Enter." } else { "" };
    let mut out = format!(
        "{reply}\n\n{SCISSORS}\n# Everything below this line is ignored. Save and close the editor to keep the reply.{how}\n\
         # Nothing is sent yet.\n#\n"
    );
    let _ = writeln!(out, "# {}", item.title);
    for message in &item.messages {
        let who = if message.mine { "You" } else { &message.from };
        let _ = writeln!(out, "#\n# {who}, {}:", clock::age(message.at, now));
        for line in message.text.lines() {
            let _ = writeln!(out, "#   {line}");
        }
    }
    out
}

fn reply_in(page: &str) -> String {
    text::sanitize(page.split(SCISSORS).next().unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inbox::{Kind, Message};

    #[test]
    fn the_conversation_never_ends_up_in_the_reply() {
        let mut item = Item::new("a", "1", "Title", Kind::Mention, Timestamp::UNIX_EPOCH);
        item.messages.push(Message {
            from: "Sam".into(),
            at: Timestamp::UNIX_EPOCH,
            text: "one\ntwo".into(),
            mine: false,
            asks_me: true,
        });
        let page = page(&item, "First\n\n# Second", Timestamp::UNIX_EPOCH);
        assert!(page.contains("#   two"));
        assert_eq!(reply_in(&page), "First\n\n# Second");
        assert_eq!(reply_in(&format!("\n\n{SCISSORS}\n# x")), "");
    }
}
