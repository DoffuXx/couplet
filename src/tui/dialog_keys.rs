//! What the keys do inside a dialog.
//!
//! A dialog is taken out before its key is handled. It stays open only when the code
//! below puts it back.

use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use jiff::civil::Time;
use jiff::{Timestamp, ZonedDateTime};

use super::app::{App, Request, Side};
use super::dialog::{
    CommandsDialog, Confirm, Dialog, FolderDialog, Menu, Page, Purpose, SendChoice, SendDialog,
    SessionDialog, SessionField, SnoozeDialog, TextDialog, Then,
};
use super::keys::commands;
use super::line_editor::LineEditor;
use super::picks::skill_line;
use super::reports::RecapKey;
use super::screen;
use super::settings::SettingsDialog;
use super::undo::Undo;
use crate::clock::{self, Snooze};
use crate::commands::standup_text;
use crate::engine::Trigger;
use crate::error::Result;

/// How far a key moves in a list while the letters go into a text field. Vim users know
/// Ctrl+N and Ctrl+P from completion, and Ctrl+J and Ctrl+K from pickers.
pub(super) fn step_while_typing(key: KeyEvent) -> Option<isize> {
    let is_control = key.modifiers.contains(KeyModifiers::CONTROL);
    match key.code {
        KeyCode::Up => Some(-1),
        KeyCode::Down => Some(1),
        KeyCode::Char('p' | 'k') if is_control => Some(-1),
        KeyCode::Char('n' | 'j') if is_control => Some(1),
        _ => None,
    }
}

/// How long nobody can have read a question yet. Tests type faster than people.
const READ_FOR: Duration = Duration::from_millis(if cfg!(test) { 0 } else { 400 });

/// Lines that an arrow key scrolls.
const SCROLL: u16 = 3;

/// The moment that is typed for an item to come back: the number of a choice, or a time.
pub(super) fn snooze_until(
    text: &str,
    now: &ZonedDateTime,
    morning: Time,
) -> Result<Timestamp, &'static str> {
    let number = text.trim().parse::<usize>().ok();
    match number.and_then(|number| Snooze::ALL.get(number.checked_sub(1)?)) {
        Some(choice) => Ok(choice.until(now, morning)),
        None => clock::parse_moment(text, now, morning),
    }
}

impl App {
    pub(super) fn handle_dialog(&mut self, dialog: Dialog, key: KeyEvent) -> Result<()> {
        if key.code == KeyCode::Esc {
            match dialog {
                Dialog::Text(dialog) => self.keep_words(&dialog),
                Dialog::Settings(_) => return self.restore_look(),
                Dialog::Folder(dialog) if !dialog.others.is_empty() => {
                    self.say(format!("{} were not prepared", dialog.others.len() + 1));
                }
                _ => {}
            }
            return Ok(());
        }
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && key.code == KeyCode::Char('o')
            && let Dialog::Text(text) = &dialog
            && let Some(prompt) = text.purpose.prompt()
        {
            // The words in the field stay, and what is asked next uses the new prompt.
            self.request = Some(Request::EditPrompt(prompt));
            self.dialog = Some(dialog);
            return Ok(());
        }
        match dialog {
            Dialog::Page { page: Page::Help, .. } if key.code == KeyCode::Char('/') => {
                self.dialog = Some(Dialog::Commands(CommandsDialog::default()));
                Ok(())
            }
            // A number goes to the item that it stands for.
            Dialog::Page { page: Page::Brief, .. }
                if let KeyCode::Char(sign @ '1'..='9') = key.code =>
            {
                match self.brief.asks.get(sign as usize - '1' as usize).map(|ask| ask.id) {
                    Some(id) => {
                        self.go_to(id);
                        (self.side, self.step_at) = (Side::Details, None);
                    }
                    None => self.dialog = Some(dialog),
                }
                Ok(())
            }
            Dialog::Page { page: Page::Style, scroll } => {
                if key.code == KeyCode::Enter {
                    if self.style.is_some() && self.sizes.dialog_page > 0 {
                        return self.keep_style();
                    }
                    self.dialog = Some(dialog);
                    return Ok(());
                }
                self.scroll_page(Page::Style, scroll, key);
                Ok(())
            }
            Dialog::Page { page: Page::Standup, .. } if key.code == KeyCode::Char('y') => {
                screen::copy(&standup_text(&self.workspace, None, true)?)?;
                self.say("Copied, with links");
                Ok(())
            }
            Dialog::Page { page: Page::Recap, .. } if let Some(does) = RecapKey::read(key) => {
                self.dialog = Some(dialog);
                self.turn_recap(does)
            }
            // Whoever watches a check may have seen enough.
            Dialog::Page { page: Page::Activity, .. } if key.code == KeyCode::Char('r') => {
                self.dialog = Some(dialog);
                self.check(Trigger::Person)
            }
            Dialog::Page { page, scroll } => {
                self.scroll_page(page, scroll, key);
                Ok(())
            }
            Dialog::Settings(dialog) => self.handle_settings(dialog, key),
            Dialog::Apps(dialog) => self.handle_apps(dialog, key),
            Dialog::Tabs(dialog) => self.handle_tabs(dialog, key),
            Dialog::Snooze(dialog) => self.handle_snooze(dialog, key),
            Dialog::Send(dialog) => self.handle_send(dialog, key),
            Dialog::Session(dialog) => self.handle_session(dialog, key),
            Dialog::Folder(dialog) => self.handle_folder(dialog, key),
            Dialog::Text(dialog) if dialog.purpose == Purpose::Ask => {
                self.handle_asking(dialog, key)
            }
            Dialog::Text(dialog) => self.handle_text(dialog, key),
            Dialog::Commands(dialog) => self.handle_commands(dialog, key),
            Dialog::Notice { text, keys } => {
                if matches!(key.code, KeyCode::Char(sign) if keys.contains(sign)) {
                    return self.keys.action(key).map_or(Ok(()), |action| self.act(action));
                }
                // Whoever types a sentence has not seen it yet, and ends it with Enter.
                let text = if keys.is_empty() { text } else { format!("{text}. Press Esc first") };
                self.dialog = Some(Dialog::notice(text));
                Ok(())
            }
            Dialog::Confirm(what) => match key.code {
                KeyCode::Char('y') => self.do_confirmed(&what),
                KeyCode::Char('n') => Ok(()),
                _ => {
                    self.dialog = Some(Dialog::Confirm(what));
                    Ok(())
                }
            },
        }
    }

    /// A question about the inbox. Letters are for the next one, so the field stays until Esc.
    fn handle_asking(&mut self, mut dialog: TextDialog, key: KeyEvent) -> Result<()> {
        let is_empty = dialog.editor.text().trim().is_empty();
        let end = self.sizes.dialog_scroll_end;
        let page = self.sizes.dialog_page.saturating_sub(1).max(1);
        let mut result = Ok(());
        match key.code {
            KeyCode::Enter if is_empty => {}
            // A number alone is an item. "2 days ago" is the start of a question.
            KeyCode::Enter if let Some(id) = self.answer_item(dialog.editor.text()) => {
                self.go_to(id);
                (self.side, self.step_at) = (Side::Details, None);
                self.save_words(Purpose::Ask, "");
                return Ok(());
            }
            KeyCode::Enter => {
                result = self.ask_claude(dialog.editor.text().trim());
                if result.is_ok() {
                    self.save_words(Purpose::Ask, "");
                    (dialog.editor, dialog.scroll) = (LineEditor::default(), 0);
                }
            }
            KeyCode::Up => dialog.scroll = dialog.scroll.min(end).saturating_sub(1),
            KeyCode::Down => dialog.scroll = (dialog.scroll + 1).min(end),
            KeyCode::PageUp => dialog.scroll = dialog.scroll.min(end).saturating_sub(page),
            KeyCode::PageDown => dialog.scroll = (dialog.scroll + page).min(end),
            KeyCode::Char(way @ ('p' | 'n')) if key.modifiers.contains(KeyModifiers::CONTROL) => {
                self.turn_answers(way == 'p');
                dialog.scroll = 0;
            }
            KeyCode::Char('y') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                result = self.copy_answer();
            }
            KeyCode::Char('x') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                if let Some(question) = self.stop_asking() {
                    dialog.editor = LineEditor::new(&question);
                }
            }
            _ => {
                dialog.editor.handle(key);
            }
        }
        self.dialog = Some(Dialog::Text(dialog));
        result
    }

    /// Scrolls a page. Any other key closes it.
    fn scroll_page(&mut self, page: Page, scroll: u16, key: KeyEvent) {
        let end = self.sizes.dialog_scroll_end;
        let scroll = self.jumped(key).or_else(|| self.scrolled(scroll.min(end), key));
        if let Some(scroll) = scroll {
            // At its end, the log goes on by itself.
            let is_following = page == Page::Activity && scroll == end;
            let scroll = if is_following { Page::END } else { scroll };
            self.dialog = Some(Dialog::Page { page, scroll });
        }
    }

    fn handle_commands(&mut self, mut dialog: CommandsDialog, key: KeyEvent) -> Result<()> {
        let found = commands(dialog.filter.text());
        match key.code {
            _ if let Some(step) = step_while_typing(key) => {
                let last = found.len().saturating_sub(1);
                dialog.choice = dialog.choice.saturating_add_signed(step).min(last);
            }
            KeyCode::Enter => {
                if let Some(binding) = found.get(dialog.choice) {
                    return self.act(binding.action());
                }
            }
            _ => {
                if dialog.filter.handle(key) {
                    dialog.choice = 0;
                }
            }
        }
        self.dialog = Some(Dialog::Commands(dialog));
        Ok(())
    }

    /// The new first line after a key that scrolls, or nothing for any other key.
    fn scrolled(&self, scroll: u16, key: KeyEvent) -> Option<u16> {
        let is_control = key.modifiers.contains(KeyModifiers::CONTROL);
        // No line may be skipped, however few fit.
        let step = SCROLL.min(self.sizes.dialog_page).max(1);
        let page = self.sizes.dialog_page.saturating_sub(1).max(1);
        match key.code {
            KeyCode::Char('d' | 'f') if is_control => Some(scroll + page),
            KeyCode::Char('u' | 'b') if is_control => Some(scroll.saturating_sub(page)),
            KeyCode::PageDown | KeyCode::Char(' ') => Some(scroll + page),
            KeyCode::PageUp => Some(scroll.saturating_sub(page)),
            KeyCode::Down | KeyCode::Char('j') => Some(scroll + step),
            KeyCode::Up | KeyCode::Char('k') => Some(scroll.saturating_sub(step)),
            _ => None,
        }
        .map(|scroll| scroll.min(self.sizes.dialog_scroll_end))
    }

    /// The first line after a key that goes to the start or the end of a page.
    fn jumped(&self, key: KeyEvent) -> Option<u16> {
        match key.code {
            KeyCode::Home | KeyCode::Char('g') => Some(0),
            KeyCode::End | KeyCode::Char('G') => Some(self.sizes.dialog_scroll_end),
            _ => None,
        }
    }

    fn handle_settings(&mut self, mut dialog: Box<SettingsDialog>, key: KeyEvent) -> Result<()> {
        match key.code {
            KeyCode::Up | KeyCode::BackTab | KeyCode::Char('k') => dialog.move_by(-1),
            KeyCode::Down | KeyCode::Tab | KeyCode::Char('j') => dialog.move_by(1),
            KeyCode::Left | KeyCode::Char('h') => dialog.change_by(-1),
            KeyCode::Right | KeyCode::Char('l' | ' ') => dialog.change_by(1),
            KeyCode::Char('e') => return self.edit_settings(dialog),
            KeyCode::Enter => return self.save_settings(dialog),
            _ => {}
        }
        // A theme file with a mistake must not close the dialog.
        let look = self.try_look(&dialog.look);
        self.dialog = Some(Dialog::Settings(dialog));
        look
    }

    fn handle_snooze(&mut self, mut dialog: SnoozeDialog, key: KeyEvent) -> Result<()> {
        let morning = self.workspace.config.morning;
        if let Some(typed) = &mut dialog.typed {
            if key.code != KeyCode::Enter {
                typed.handle(key);
            } else if let Ok(until) = snooze_until(typed.text(), &self.now, morning) {
                return self.snooze(dialog.items, until);
            }
            self.dialog = Some(Dialog::Snooze(dialog));
            return Ok(());
        }
        match (key.code, Menu::read(key, dialog.choice, Snooze::ALL.len() + 1)) {
            (KeyCode::Enter, _) if dialog.choice < Snooze::ALL.len() => {
                let until = Snooze::ALL[dialog.choice].until(&self.now, morning);
                return self.snooze(dialog.items, until);
            }
            (_, Some(Menu::Mark(choice))) => dialog.choice = choice,
            // Whoever types `3d` or `fri` means a time. If the 3 took a choice, the d would
            // finish the next item.
            (KeyCode::Char(first), _) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                let is_field = first.to_digit(10) == u32::try_from(Snooze::ALL.len() + 1).ok();
                let start = if is_field { String::new() } else { first.to_string() };
                dialog.typed = Some(LineEditor::new(&start));
            }
            (KeyCode::Enter, _) => dialog.typed = Some(LineEditor::default()),
            _ => {}
        }
        self.dialog = Some(Dialog::Snooze(dialog));
        Ok(())
    }

    fn handle_send(&mut self, mut dialog: Box<SendDialog>, key: KeyEvent) -> Result<()> {
        dialog.alert = None;
        let choices = dialog.choices();
        match Menu::read(key, dialog.choice, choices.len()) {
            // Only Enter sends. A number is too easy to press by accident.
            Some(Menu::Take(choice)) if key.code != KeyCode::Enter => dialog.choice = choice,
            Some(Menu::Mark(choice)) => dialog.choice = choice,
            Some(Menu::Take(choice)) => match choices[choice] {
                SendChoice::Edit => {
                    self.request = Some(Request::EditToSend(dialog.item_id));
                    return Ok(());
                }
                // Nobody approves words that were not on the screen.
                _ if self.sizes.dialog_page == 0 => {}
                _ if dialog.scroll < self.sizes.dialog_scroll_end => {
                    dialog.scroll += SCROLL.min(self.sizes.dialog_page);
                }
                // The second half of a double press has read nothing.
                _ if dialog.opened.elapsed() < READ_FOR => {
                    dialog.alert =
                        Some("That was quick. Read where it goes, and press Enter again");
                }
                then => return self.send(dialog, then),
            },
            None => dialog.scroll = self.scrolled(dialog.scroll, key).unwrap_or(dialog.scroll),
        }
        self.dialog = Some(Dialog::Send(dialog));
        Ok(())
    }

    fn handle_session(&mut self, mut dialog: SessionDialog, key: KeyEvent) -> Result<()> {
        match key.code {
            KeyCode::Up | KeyCode::BackTab | KeyCode::Char('k') => dialog.move_by(-1),
            KeyCode::Down | KeyCode::Tab | KeyCode::Char('j') => dialog.move_by(1),
            KeyCode::Left | KeyCode::Right | KeyCode::Char('h' | 'l' | ' ')
                if dialog.field == SessionField::Folder =>
            {
                self.ask_folder(dialog.item_id, dialog.options, Then::ShowOptions);
                return Ok(());
            }
            KeyCode::Left | KeyCode::Char('h') => dialog.change_by(-1),
            KeyCode::Right | KeyCode::Char('l' | ' ') => dialog.change_by(1),
            KeyCode::Enter | KeyCode::Char('b') => {
                let then = if key.code == KeyCode::Enter { Then::Open } else { Then::Prepare };
                return match self.item_by_id(dialog.item_id).cloned() {
                    Some(item) => self.go_on(&item, dialog.options, then),
                    None => Ok(()),
                };
            }
            _ => {}
        }
        self.dialog = Some(Dialog::Session(dialog));
        Ok(())
    }

    fn handle_folder(&mut self, mut dialog: FolderDialog, key: KeyEvent) -> Result<()> {
        let last = dialog.matches().len().saturating_sub(1);
        match key.code {
            _ if let Some(step) = step_while_typing(key) => {
                dialog.choice = dialog.choice.saturating_add_signed(step).min(last);
            }
            KeyCode::Enter => {
                let item = self.item_by_id(dialog.item_id).cloned();
                if let (Some(folder), Some(item)) = (dialog.picked(), item) {
                    let mut options = self.workspace.launch_options(&item, folder);
                    options.mode = dialog.options.mode;
                    options.open_in = dialog.options.open_in;
                    options.remote_control = dialog.options.remote_control;
                    options.words = dialog.options.words;
                    self.go_on(&item, options, dialog.then)?;
                    return self.prepare_in(&dialog.others, &item, dialog.then);
                }
            }
            _ => {
                if dialog.filter.handle(key) {
                    dialog.choice = 0;
                }
            }
        }
        self.dialog = Some(Dialog::Folder(dialog));
        Ok(())
    }

    fn do_confirmed(&mut self, what: &Confirm) -> Result<()> {
        match what {
            Confirm::Finish(_) | Confirm::OpenAgain(_) => self.finish_chosen(),
            Confirm::Mute(_) => self.mute(),
            Confirm::LearnStyle(..) => self.learn_style(),
            Confirm::Forget(id, name) => {
                if let Some(item) = self.workspace.store.item(*id)? {
                    self.workspace.store.forget(&item)?;
                    self.keep_steps(|step| !step.is_about(item.id));
                    self.drop_from_tabs(item.id)?;
                    // A question or its answer can hold words of any item.
                    self.asked = None;
                    self.kept_words.remove(&Purpose::Ask);
                    self.save_words(Purpose::Ask, "");
                    self.kept_words.remove(&Purpose::Wish(item.id));
                    self.kept_words.remove(&Purpose::Tell(item.id));
                    self.remember(Undo::Forgotten(name.clone()));
                    self.say(format!("Deleted {name}"));
                }
                self.reload()
            }
        }
    }

    /// Esc closes a text field, but a sentence is too much to type twice.
    fn keep_words(&mut self, dialog: &TextDialog) {
        let words = dialog.editor.text().trim();
        let is_name = matches!(
            dialog.purpose,
            Purpose::NewTab | Purpose::RenameTab(_) | Purpose::TabWords(_)
        );
        if words.is_empty() || is_name {
            // A name is typed again in no time. Everything else was emptied on purpose, maybe after the safety net took the words.
            self.kept_words.remove(&dialog.purpose);
            self.save_words(dialog.purpose, "");
        } else {
            self.kept_words.insert(dialog.purpose, words.to_owned());
            self.save_words(dialog.purpose, words);
            let key = match dialog.purpose {
                Purpose::Note => "n",
                Purpose::Wish(_) => "w",
                Purpose::NewApp => "I, then New app,",
                Purpose::Tell(_) => "T, then Up",
                Purpose::HandOver(_) => "M",
                Purpose::Topic(_) => ":topic",
                Purpose::Remember => ":remember",
                Purpose::Ask => "Q",
                Purpose::NewTab | Purpose::RenameTab(_) | Purpose::TabWords(_) => "F",
            };
            self.say(format!("{key} brings your words back"));
        }
    }

    /// The quick reply above or below the one in the field. Nothing when the person has typed
    /// words of their own, or when there is none.
    fn quick_reply(&self, dialog: &TextDialog, key: KeyEvent) -> Option<String> {
        let Purpose::Wish(id) = dialog.purpose else { return None };
        let replies = self.item_by_id(id)?.quick_replies();
        let place = replies.iter().position(|reply| reply == dialog.editor.text());
        let next = match (step_while_typing(key)?, place) {
            (1, Some(place)) => (place + 1).min(replies.len() - 1),
            (_, Some(place)) => place.saturating_sub(1),
            (1, None) if dialog.editor.text().is_empty() => 0,
            _ => return None,
        };
        replies.get(next).cloned()
    }

    fn handle_text(&mut self, mut dialog: TextDialog, key: KeyEvent) -> Result<()> {
        if let (KeyCode::Tab, Purpose::Wish(id)) = (key.code, dialog.purpose)
            && !dialog.editor.text().trim().is_empty()
        {
            self.save_words(dialog.purpose, "");
            return self.use_own_words(id, dialog.editor.text().trim());
        }
        if key.code != KeyCode::Enter {
            let is_empty = dialog.editor.text().is_empty();
            if self.handle_picks(&mut dialog, key) {
            } else if let Some(reply) = self.quick_reply(&dialog, key) {
                dialog.editor = LineEditor::new(&reply);
            } else if key.code == KeyCode::Up && is_empty {
                if let Some(words) = self.kept_words.remove(&dialog.purpose) {
                    dialog.editor = LineEditor::new(&words);
                }
            } else if dialog.editor.handle(key) {
                dialog.choice = None;
                if let (Purpose::Tell(id), "/") = (dialog.purpose, dialog.editor.text()) {
                    self.find_skills(id);
                }
            }
            self.dialog = Some(Dialog::Text(dialog));
            return Ok(());
        }
        let picked = self.picked(&dialog);
        if picked.is_none() && dialog.editor.text() == "/" {
            self.dialog = Some(Dialog::Text(dialog));
            return Ok(());
        }
        if matches!(dialog.purpose, Purpose::HandOver(_)) && !dialog.editor.text().trim().is_empty()
        {
            // The line below the field says what is wrong with it.
            let Ok(given) = self.read_hand_over(dialog.editor.text()) else {
                self.dialog = Some(Dialog::Text(dialog));
                return Ok(());
            };
            self.save_words(dialog.purpose, "");
            return self.hand_over(dialog.items, &given);
        }
        self.save_words(dialog.purpose, "");
        if let Some(name) = picked {
            let Purpose::Tell(id) = dialog.purpose else {
                return self.set_topic(dialog.items, &name);
            };
            let line = self.item_by_id(id).map(|item| skill_line(&name, item));
            return line.map_or(Ok(()), |line| self.tell_claude(id, &line));
        }
        match (dialog.editor.text().trim(), dialog.purpose) {
            (topic, Purpose::Topic(_)) => self.set_topic(dialog.items, topic),
            (words, Purpose::TabWords(index)) => self.fill_tab(index, words),
            ("", _) | (_, Purpose::HandOver(_) | Purpose::Ask) => Ok(()),
            (words, Purpose::Remember) => self.remember_about_me(words),
            (title, Purpose::Note) => self.add_note(title),
            (name, Purpose::NewApp) => self.new_app(name),
            (name, Purpose::NewTab) => self.new_tab(name),
            (name, Purpose::RenameTab(index)) => self.rename_tab(index, name),
            (line, Purpose::Tell(item_id)) => self.tell_claude(item_id, line),
            (wish, Purpose::Wish(item_id)) => self.write_wish(item_id, wish),
        }
    }
}
