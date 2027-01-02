//! A small text field.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::text;

/// Text with a cursor.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LineEditor {
    text: String,
    /// Byte offset, always between two characters.
    cursor: usize,
}

impl LineEditor {
    /// A field with text in it and the cursor at the end.
    pub fn new(text: &str) -> Self {
        Self { text: text.to_owned(), cursor: text.len() }
    }

    /// The text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The text before and after the cursor.
    pub fn split(&self) -> (&str, &str) {
        self.text.split_at(self.cursor)
    }

    /// Inserts text, such as a paste, on one line.
    pub fn insert(&mut self, text: &str) {
        let text = text::sanitize(text).replace('\n', " ");
        self.text.insert_str(self.cursor, &text);
        self.cursor += text.len();
    }

    /// Handles a key. Says `false` when the key means nothing here.
    pub fn handle(&mut self, key: KeyEvent) -> bool {
        if key.modifiers.contains(KeyModifiers::ALT) {
            return self.handle_word(key.code);
        }
        let is_control = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('a') if is_control => self.cursor = 0,
            KeyCode::Char('e') if is_control => self.cursor = self.text.len(),
            KeyCode::Char('u') if is_control => self.remove_back_to(0),
            KeyCode::Char('w') if is_control => self.remove_back_to(self.word_start()),
            KeyCode::Char('k') if is_control => self.text.truncate(self.cursor),
            KeyCode::Left if is_control => self.cursor = self.word_start(),
            KeyCode::Right if is_control => self.cursor = self.word_end(),
            KeyCode::Char(c) if !is_control => {
                self.text.insert(self.cursor, c);
                self.cursor += c.len_utf8();
            }
            KeyCode::Backspace => self.remove_back_to(self.previous()),
            KeyCode::Delete if self.cursor < self.text.len() => {
                self.text.remove(self.cursor);
            }
            KeyCode::Left => self.cursor = self.previous(),
            KeyCode::Right => self.cursor = self.next(),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.text.len(),
            _ => return false,
        }
        true
    }

    /// Handles a key that was pressed with Alt. As in a shell, these work on whole words.
    fn handle_word(&mut self, code: KeyCode) -> bool {
        match code {
            KeyCode::Backspace => self.remove_back_to(self.word_start()),
            KeyCode::Char('d') => {
                self.text.drain(self.cursor..self.word_end());
            }
            KeyCode::Char('b') | KeyCode::Left => self.cursor = self.word_start(),
            KeyCode::Char('f') | KeyCode::Right => self.cursor = self.word_end(),
            _ => return false,
        }
        true
    }

    fn remove_back_to(&mut self, start: usize) {
        self.text.drain(start..self.cursor);
        self.cursor = start;
    }

    fn previous(&self) -> usize {
        self.split().0.char_indices().next_back().map_or(0, |(at, _)| at)
    }

    fn next(&self) -> usize {
        self.cursor + self.split().1.chars().next().map_or(0, char::len_utf8)
    }

    fn word_start(&self) -> usize {
        let before = self.split().0.trim_end();
        before.rfind(' ').map_or(0, |space| space + 1)
    }

    fn word_end(&self) -> usize {
        let after = self.split().1;
        let gap = after.len() - after.trim_start().len();
        after[gap..].find(' ').map_or(self.text.len(), |space| self.cursor + gap + space)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(editor: &mut LineEditor, code: KeyCode, modifiers: KeyModifiers) {
        editor.handle(KeyEvent::new(code, modifiers));
    }

    #[test]
    fn editing_works_with_wide_characters() {
        let mut editor = LineEditor::new("é日");
        press(&mut editor, KeyCode::Left, KeyModifiers::NONE);
        press(&mut editor, KeyCode::Char('x'), KeyModifiers::NONE);
        assert_eq!(editor.split(), ("éx", "日"));
        press(&mut editor, KeyCode::Delete, KeyModifiers::NONE);
        press(&mut editor, KeyCode::Delete, KeyModifiers::NONE);
        press(&mut editor, KeyCode::Backspace, KeyModifiers::NONE);
        press(&mut editor, KeyCode::Backspace, KeyModifiers::NONE);
        press(&mut editor, KeyCode::Backspace, KeyModifiers::NONE);
        assert_eq!(editor.text(), "");
    }

    #[test]
    fn alt_works_on_words() {
        let mut editor = LineEditor::new("say it  now");
        press(&mut editor, KeyCode::Char('b'), KeyModifiers::ALT);
        assert_eq!(editor.split(), ("say it  ", "now"));
        press(&mut editor, KeyCode::Backspace, KeyModifiers::ALT);
        assert_eq!(editor.split(), ("say ", "now"));
        press(&mut editor, KeyCode::Home, KeyModifiers::NONE);
        press(&mut editor, KeyCode::Char('f'), KeyModifiers::ALT);
        press(&mut editor, KeyCode::Char('d'), KeyModifiers::ALT);
        assert_eq!(editor.text(), "say");
        assert!(!editor.handle(KeyEvent::new(KeyCode::Char('x'), KeyModifiers::ALT)));
    }

    #[test]
    fn control_w_removes_a_word() {
        let mut editor = LineEditor::new("say it is  ");
        press(&mut editor, KeyCode::Char('w'), KeyModifiers::CONTROL);
        assert_eq!(editor.text(), "say it ");
        press(&mut editor, KeyCode::Left, KeyModifiers::CONTROL);
        assert_eq!(editor.split(), ("say ", "it "));
        press(&mut editor, KeyCode::Char('k'), KeyModifiers::CONTROL);
        assert_eq!(editor.text(), "say ");
        press(&mut editor, KeyCode::Char('u'), KeyModifiers::CONTROL);
        assert_eq!(editor.text(), "");
    }

    #[test]
    fn a_paste_stays_on_one_line() {
        let mut editor = LineEditor::default();
        editor.insert("a\nb\u{1b}[31m");
        assert_eq!(editor.text(), "a b[31m");
    }
}
