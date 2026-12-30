//! The terminal: taking it over, and giving it back for a while.

use std::io::{Write, stdout};
use std::time::Duration;

use crossterm::clipboard::CopyToClipboard;
use crossterm::event::{self, DisableBracketedPaste, EnableBracketedPaste};
use crossterm::execute;
use ratatui::{DefaultTerminal, Frame};

use crate::error::Result;

/// The terminal while the inbox is on it. Dropping it restores the terminal.
#[derive(Debug)]
pub struct Screen(DefaultTerminal);

impl Screen {
    /// Takes the terminal over. A panic gives it back too.
    pub fn open() -> Result<Self> {
        Ok(Self(take_over()?))
    }

    /// Draws one frame.
    pub fn draw(&mut self, draw: impl FnOnce(&mut Frame<'_>)) -> Result<()> {
        self.0.draw(draw)?;
        Ok(())
    }

    /// Gives the terminal to another program until it ends.
    pub fn lend<T>(&mut self, program: impl FnOnce() -> T) -> Result<T> {
        give_back();
        let result = program();
        self.0 = take_over()?;
        self.0.clear()?;
        // Keys that were typed blindly in the meantime were not meant for the inbox.
        while event::poll(Duration::from_millis(1))? {
            event::read()?;
        }
        Ok(result)
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        give_back();
    }
}

fn take_over() -> Result<DefaultTerminal> {
    let terminal = ratatui::try_init()?;
    execute!(stdout(), EnableBracketedPaste)?;
    Ok(terminal)
}

fn give_back() {
    let _ = execute!(stdout(), DisableBracketedPaste);
    ratatui::restore();
}

/// Copies text through the terminal, which also works over SSH and inside tmux when
/// `set-clipboard` is on.
pub fn copy(text: &str) -> Result<()> {
    let mut out = stdout();
    execute!(out, CopyToClipboard::to_clipboard_from(text))?;
    out.flush()?;
    Ok(())
}
