//! Answers a question about the inbox, from what is in it.

use std::fmt::Write as _;

use jiff::ZonedDateTime;
use serde_json::{Value, json};

use super::Claude;
use super::brief;
use super::prompts::{self, Prompt};
use super::stream::Cancel;
use crate::error::{Error, Result};
use crate::inbox::{Item, RunKind, State};
use crate::text;

/// Characters of the inbox that go along. What is over comes last, so it is cut first.
const MAX_CHARS: usize = 60_000;
/// Items that an answer can lead to.
const MAX_ITEMS: usize = 5;

/// What Claude said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// The answer in words.
    pub text: String,
    /// The items that it is about.
    pub items: Vec<i64>,
}

impl Claude {
    /// Answers a question about these items. `before` is the last question and its answer, so
    /// "and who else?" works.
    ///
    /// Like a draft, this run has no tools at all.
    pub fn ask(
        &self,
        items: &[Item],
        question: &str,
        before: Option<&(String, String)>,
        cancel: &Cancel,
    ) -> Result<Answer> {
        let schema = json!({
            "type": "object",
            "properties": {
                "answer": { "type": "string" },
                "items": { "type": "array", "items": { "type": "integer" } },
            },
            "required": ["answer", "items"],
        });
        let system = prompts::system(&self.paths, &[Prompt::Ask, Prompt::AboutMe])?;
        let before = before.map_or_else(String::new, |(question, answer)| {
            format!("# What they asked before\n\n{question}\n\nYour answer:\n\n{answer}\n\n")
        });
        let prompt = format!(
            "{}\n\n# The inbox\n\n{}\n{before}# The question\n\n{question}\n",
            brief::WARNING,
            inbox(items, &ZonedDateTime::now())
        );
        let answer = self.write(RunKind::Question, &system, prompt, &schema, cancel)?;
        let words = text::sanitize(answer["answer"].as_str().unwrap_or_default());
        if words.is_empty() {
            return Err(Error::Claude("it gave no answer".into()));
        }
        let ids = answer["items"].as_array().into_iter().flatten().filter_map(Value::as_i64);
        // Only what exists, so no number leads nowhere.
        let ids = ids.filter(|id| items.iter().any(|item| item.id == *id)).take(MAX_ITEMS);
        Ok(Answer { text: words, items: ids.collect() })
    }
}

/// The items in words, what is open first and what is done last, as far as there is room.
fn inbox(items: &[Item], now: &ZonedDateTime) -> String {
    let rank = |item: &Item| match item.state {
        State::Open => 0,
        State::Waiting { .. } => 1,
        State::Snoozed { .. } => 2,
        State::Done { .. } => 3,
    };
    let mut items: Vec<_> = items.iter().collect();
    items.sort_by_key(|item| (rank(item), std::cmp::Reverse(item.asked_at())));
    let mut out = format!("It is {} now.\n", now.strftime("%A, %Y-%m-%d %H:%M"));
    for (index, item) in items.iter().enumerate() {
        let next = brief::digest(item, now);
        if out.len() + next.len() > MAX_CHARS {
            let left = items.len() - index;
            let _ = writeln!(out, "\n{left} older items are left out. Say so if it matters.");
            break;
        }
        out.push_str(&next);
    }
    out
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;

    use super::*;
    use crate::inbox::Kind;

    #[test]
    fn what_is_open_comes_first_and_the_rest_is_cut() {
        let now: ZonedDateTime = "2026-03-04T08:30[UTC]".parse().expect("time");
        let item = |id, title: &str, state| Item {
            id,
            state,
            ..Item::new("a", title, title, Kind::Mention, Timestamp::UNIX_EPOCH)
        };
        let done = State::Done { at: Timestamp::UNIX_EPOCH };
        let text = inbox(&[item(1, "Old", done), item(2, "Header", State::Open)], &now);
        assert!(text.starts_with("It is Wednesday, 2026-03-04 08:30 now.\n\n## [2] Header"));
        assert!(text.contains("## [1] Old"), "{text}");
        let many: Vec<_> = (0..900).map(|id| item(id, &"x".repeat(99), State::Open)).collect();
        let text = inbox(&many, &now);
        assert!(text.len() < MAX_CHARS + 100 && text.contains("older items are left out"));
    }
}
