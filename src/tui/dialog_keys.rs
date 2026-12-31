//! What the keys do inside a dialog.
//!
//! A dialog is taken out before its key is handled. It stays open only when the code
//! below puts it back.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::app::{App, Request};
use super::dialog::{
    CommandsDialog, Dialog, FolderDialog, Menu, Page, Purpose, SendChoice, SendDialog,
    SessionDialog, SessionField, SnoozeDialog, TextDialog, Then,
};
use super::keys::commands;
use super::line_editor::LineEditor;
use super::settings::SettingsDialog;
use crate::clock::{self, Snooze};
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

/// Lines that one key press scrolls.
const SCROLL: u16 = 3;

impl App {
    pub(super) fn handle_dialog(&mut self, dialog: Dialog, key: KeyEvent) -> Result<()> {
        if key.code == KeyCode::Esc {
            match dialog {
                Dialog::Text(dialog) => self.keep_words(&dialog),
                Dialog::Settings(_) => return self.restore_look(),
                _ => {}
            }
            return Ok(());
        }
        match dialog {
            Dialog::Page { page: Page::Help, .. } if key.code == KeyCode::Char('/') => {
                self.dialog = Some(Dialog::Commands(CommandsDialog::default()));
                Ok(())
            }
            // Whoever watches a check may have seen enough.
            Dialog::Page { page: Page::Activity, .. } if key.code == KeyCode::Char('r') => {
                self.dialog = Some(dialog);
                self.check(Trigger::Person)
            }
            Dialog::Page { page, scroll } => {
                let end = self.sizes.dialog_scroll_end;
                let scroll = self.jumped(key).or_else(|| self.scrolled(scroll.min(end), key));
                if let Some(scroll) = scroll {
                    // At its end, the log goes on by itself.
                    let is_following = page == Page::Activity && scroll == end;
                    let scroll = if is_following { Page::END } else { scroll };
                    self.dialog = Some(Dialog::Page { page, scroll });
                }
                Ok(())
            }
            Dialog::Settings(dialog) => self.handle_settings(dialog, key),
            Dialog::Apps(dialog) => self.handle_apps(dialog, key),
            Dialog::Snooze(dialog) => self.handle_snooze(dialog, key),
            Dialog::Send(dialog) => self.handle_send(dialog, key),
            Dialog::Session(dialog) => self.handle_session(dialog, key),
            Dialog::Folder(dialog) => self.handle_folder(dialog, key),
            Dialog::Text(dialog) => self.handle_text(dialog, key),
            Dialog::Commands(dialog) => self.handle_commands(dialog, key),
            Dialog::Notice(text) => {
                // Whoever types a sentence has not seen it yet.
                if key.code != KeyCode::Enter {
                    self.dialog = Some(Dialog::Notice(text));
                }
                Ok(())
            }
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
        match key.code {
            KeyCode::PageDown | KeyCode::Down | KeyCode::Char('j' | ' ') => Some(scroll + step),
            KeyCode::Char('d' | 'f') if is_control => Some(scroll + step),
            KeyCode::PageUp | KeyCode::Up | KeyCode::Char('k') => Some(scroll.saturating_sub(step)),
            KeyCode::Char('u' | 'b') if is_control => Some(scroll.saturating_sub(step)),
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
        if let Some(typed) = &mut dialog.typed {
            if key.code != KeyCode::Enter {
                typed.handle(key);
            } else if let Some(until) =
                clock::parse_moment(typed.text(), &self.now, self.workspace.config.morning)
            {
                return self.snooze(dialog.items, until);
            }
            self.dialog = Some(Dialog::Snooze(dialog));
            return Ok(());
        }
        match Menu::read(key, dialog.choice, Snooze::ALL.len() + 1) {
            Some(Menu::Take(choice)) if choice == Snooze::ALL.len() => {
                (dialog.choice, dialog.typed) = (choice, Some(LineEditor::default()));
            }
            Some(Menu::Take(choice)) => {
                return self.snooze(
                    dialog.items,
                    Snooze::ALL[choice].until(&self.now, self.workspace.config.morning),
                );
            }
            Some(Menu::Mark(choice)) => dialog.choice = choice,
            None => {}
        }
        self.dialog = Some(Dialog::Snooze(dialog));
        Ok(())
    }

    fn handle_send(&mut self, mut dialog: Box<SendDialog>, key: KeyEvent) -> Result<()> {
        match Menu::read(key, dialog.choice, SendChoice::ALL.len()) {
            // Only Enter sends. A number is too easy to press by accident.
            Some(Menu::Take(choice)) if key.code != KeyCode::Enter => dialog.choice = choice,
            Some(Menu::Mark(choice)) => dialog.choice = choice,
            Some(Menu::Take(choice)) => match SendChoice::ALL[choice] {
                SendChoice::Edit => {
                    self.request = Some(Request::Edit(dialog.item_id));
                    return Ok(());
                }
                // Nobody approves words that were not on the screen.
                _ if self.sizes.dialog_page == 0 => {}
                _ if dialog.scroll < self.sizes.dialog_scroll_end => {
                    dialog.scroll += SCROLL.min(self.sizes.dialog_page);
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
                    return self.go_on(&item, options, dialog.then);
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

    /// Esc closes a text field, but a sentence is too much to type twice.
    fn keep_words(&mut self, dialog: &TextDialog) {
        let words = dialog.editor.text().trim();
        if !words.is_empty() {
            self.kept_words.insert(dialog.purpose, words.to_owned());
            let key = match dialog.purpose {
                Purpose::Note => "n",
                Purpose::Wish(_) => "w",
                Purpose::NewApp => "I, then New app,",
                Purpose::Tell(_) => "T",
            };
            self.say(format!("{key} brings your words back"));
        }
    }

    fn handle_text(&mut self, mut dialog: TextDialog, key: KeyEvent) -> Result<()> {
        if key.code != KeyCode::Enter {
            dialog.editor.handle(key);
            self.dialog = Some(Dialog::Text(dialog));
            return Ok(());
        }
        match (dialog.editor.text().trim(), dialog.purpose) {
            ("", _) => Ok(()),
            (title, Purpose::Note) => self.add_note(title),
            (name, Purpose::NewApp) => self.new_app(name),
            (line, Purpose::Tell(item_id)) => self.tell_claude(item_id, line),
            (wish, Purpose::Wish(item_id)) => self.write_wish(item_id, wish),
        }
    }
}
