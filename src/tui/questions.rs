//! Questions to Claude that are not about one item: about the inbox, and about how the person
//! writes. Neither of them changes an item.

use std::time::Instant;

use super::app::{App, Asked};
use super::dialog::{Confirm, Dialog, Page, Purpose};
use super::line_editor::LineEditor;
use super::screen;
use super::undo::Undo;
use crate::claude::{Answer, keep_style, own_messages};
use crate::engine::items_of_now;
use crate::error::{Error, Result};
use crate::text;

/// Replies from here that are looked through, so Claude doesn't learn from itself.
const MAX_SENT: usize = 1000;

impl App {
    /// Asks Claude about the inbox. The question before goes along, so "and who else?" works.
    pub(super) fn ask_claude(&mut self, question: &str) -> Result<()> {
        if text::has_secret(question) {
            return Err(Error::other("That looks like a password, so Claude was not asked"));
        }
        // A new question goes to the end, wherever in the earlier ones the person was.
        let before = self.asked.as_ref();
        let before = before.and_then(|it| Some((it.question.clone(), it.answer.clone()?)));
        self.asked_before.extend(self.asked.take().filter(|asked| asked.answer.is_some()));
        self.asked_before.extend(self.asked_after.drain(..).rev());
        let items = items_of_now(&self.workspace)?;
        let (question, at) = (question.to_owned(), Instant::now());
        self.jobs.ask(&self.workspace, items, question.clone(), at, before)?;
        // What was wrong with the question before is no longer true.
        self.toast = None;
        self.asked = Some(Asked { at, question, answer: None, items: Vec::new(), is_new: false });
        Ok(())
    }

    /// The item that a number under the answer stands for.
    pub(super) fn answer_item(&self, number: &str) -> Option<i64> {
        let place = number.trim().parse::<usize>().ok()?.checked_sub(1)?;
        self.asked.as_ref()?.items.get(place).copied()
    }

    /// Shows the question before the one that is shown, or after it.
    pub(super) fn turn_answers(&mut self, is_back: bool) {
        let is_waiting = self.asked.as_ref().is_some_and(|asked| asked.answer.is_none());
        let (from, to) = if is_back {
            (&mut self.asked_before, &mut self.asked_after)
        } else {
            (&mut self.asked_after, &mut self.asked_before)
        };
        if !is_waiting && let Some(asked) = from.pop() {
            to.extend(self.asked.replace(asked));
        }
    }

    /// Copies the answer that is shown.
    pub(super) fn copy_answer(&mut self) -> Result<()> {
        if let Some(answer) = self.asked.as_ref().and_then(|asked| asked.answer.as_ref()) {
            screen::copy(answer)?;
            self.say("Copied the answer");
        }
        Ok(())
    }

    /// Stops the question that Claude is answering, and gives it back.
    pub(super) fn stop_asking(&mut self) -> Option<String> {
        let asked = self.asked.take_if(|asked| asked.answer.is_none())?;
        self.jobs.stop_asking();
        Some(asked.question)
    }

    pub(super) fn finish_answer(&mut self, at: Instant, result: Result<Answer>) -> Result<()> {
        // Only the last question still matters.
        let Some(asked) = self.asked.as_mut().filter(|asked| asked.at == at) else {
            return Ok(());
        };
        let field = match &mut self.dialog {
            Some(Dialog::Text(dialog)) if dialog.purpose == Purpose::Ask => Some(dialog),
            _ => None,
        };
        match result {
            Ok(answer) => {
                asked.answer = Some(answer.text);
                asked.items = answer.items;
                asked.is_new = field.is_none();
                Ok(())
            }
            Err(error) => {
                // The words go back into the field, so nobody has to type them again.
                let question = std::mem::take(&mut asked.question);
                self.asked = None;
                match field {
                    Some(dialog) if dialog.editor.text().is_empty() => {
                        dialog.editor = LineEditor::new(&question);
                    }
                    _ => {
                        self.kept_words.insert(Purpose::Ask, question);
                    }
                }
                Err(error)
            }
        }
    }

    /// Asks before Claude reads what the person wrote, or shows what it found.
    pub(super) fn ask_learn_style(&mut self) {
        if self.style.is_some() || self.is_learning_style {
            self.dialog = Some(Dialog::Page { page: Page::Style, scroll: 0 });
            return;
        }
        // Too long for the line at the bottom, and it says what to do instead.
        self.dialog = Some(match self.own_messages() {
            Ok((messages, apps)) => {
                Dialog::Confirm(Confirm::LearnStyle(messages.len(), apps.join(" and ")))
            }
            Err(error) => Dialog::notice(error.to_string()),
        });
    }

    /// Lets Claude look at how the person writes.
    pub(super) fn learn_style(&mut self) -> Result<()> {
        let (messages, _) = self.own_messages()?;
        self.jobs.learn_style(&self.workspace, messages)?;
        self.is_learning_style = true;
        self.dialog = Some(Dialog::Page { page: Page::Style, scroll: 0 });
        Ok(())
    }

    /// What the person wrote, and in which apps.
    fn own_messages(&self) -> Result<(Vec<String>, Vec<String>)> {
        let store = &self.workspace.store;
        let (messages, sources) = own_messages(&store.items()?, &store.sent(MAX_SENT)?)?;
        let connectors = &self.workspace.connectors;
        let label = |source: &String| {
            let connector = connectors.iter().find(|it| it.name == *source);
            connector.map_or_else(|| source.clone(), |it| it.label.clone())
        };
        Ok((messages, sources.iter().map(label).collect()))
    }

    pub(super) fn finish_style(&mut self, result: Result<Vec<String>>) -> Result<()> {
        self.is_learning_style = false;
        let is_open = matches!(self.dialog, Some(Dialog::Page { page: Page::Style, .. }));
        if is_open && result.is_err() {
            self.dialog = None;
        }
        self.style = Some(result?);
        if !is_open {
            self.say("Claude looked at how you write. :learn-style shows it");
        }
        Ok(())
    }

    /// Keeps the style that is on the screen.
    pub(super) fn keep_style(&mut self) -> Result<()> {
        let Some(lines) = self.style.take() else { return Ok(()) };
        let before = keep_style(&self.workspace.paths, &lines)?;
        self.remember(Undo::Style(before));
        self.say("Replies sound like you from now on. Press u to undo");
        Ok(())
    }
}
