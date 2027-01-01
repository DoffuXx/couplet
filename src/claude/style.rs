//! Learns how the person writes, from messages that they wrote themselves.

use std::collections::BTreeSet;

use serde_json::json;

use super::Claude;
use super::stream::Cancel;
use crate::error::{Error, Result};
use crate::inbox::{Item, RunKind, SentReply};
use crate::text;

/// Fewer messages would describe a mood and not a style.
const MIN_MESSAGES: usize = 5;
/// The newest messages that go along.
const MAX_MESSAGES: usize = 60;
/// Characters of each. A longer one shows nothing new.
const MAX_MESSAGE_CHARS: usize = 600;
/// Rules that are kept.
const MAX_LINES: usize = 8;

impl Claude {
    /// Describes the form of these messages in a few rules.
    pub fn learn_style(&self, messages: &[String], cancel: &Cancel) -> Result<Vec<String>> {
        let schema = json!({
            "type": "object",
            "properties": { "lines": { "type": "array", "items": { "type": "string" } } },
            "required": ["lines"],
        });
        let mut prompt = String::from("# What the user wrote\n");
        for message in messages {
            prompt.push_str("\n---\n");
            prompt.push_str(message);
            prompt.push('\n');
        }
        let system = include_str!("../../prompts/learn-style.md");
        let answer = self.write(RunKind::Other, system, prompt, &schema, cancel)?;
        let lines: Vec<_> = answer["lines"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|line| line.as_str())
            .map(|line| text::single_line(line).trim_start_matches("- ").to_owned())
            .filter(|line| !line.is_empty())
            .take(MAX_LINES)
            .collect();
        if lines.is_empty() {
            return Err(Error::Claude("it found no style in these messages".into()));
        }
        Ok(lines)
    }
}

/// What the person wrote in their apps, the newest first, and the apps. Replies that were
/// posted from here are left out, because Claude may have written them and would only learn
/// from itself.
pub fn own_messages(items: &[Item], sent: &[SentReply]) -> Result<(Vec<String>, BTreeSet<String>)> {
    let is_from_here = |text: &str| sent.iter().any(|sent| sent.text.trim() == text.trim());
    let mut messages: Vec<_> = items
        .iter()
        .flat_map(|item| item.messages.iter().map(|message| (&item.source, message)))
        .filter(|(_, it)| it.mine && !is_from_here(&it.text) && !text::has_secret(&it.text))
        .collect();
    messages.sort_by_key(|(_, message)| std::cmp::Reverse(message.at));
    messages.dedup_by(|(_, one), (_, other)| one.text == other.text);
    messages.truncate(MAX_MESSAGES);
    let count = messages.len();
    if count < MIN_MESSAGES {
        return Err(Error::other(format!(
            "It takes {MIN_MESSAGES} messages that you wrote in your apps, and there are {count} \
             so far. I, then my-style, lets you write it yourself"
        )));
    }
    let cut = |text: &str| text::truncate(&text::sanitize(text), MAX_MESSAGE_CHARS);
    let sources = messages.iter().map(|(source, _)| (*source).clone()).collect();
    Ok((messages.iter().map(|(_, message)| cut(&message.text)).collect(), sources))
}
