//! The pages about usage and about a month. Counting reads the files of every session, so it
//! happens beside the screen.

use crossterm::event::{KeyCode, KeyEvent};
use jiff::ToSpan;
use jiff::civil::Date;

use super::app::App;
use super::dialog::{Dialog, Page};
use super::screen;
use crate::commands::{UsageReport, this_month};
use crate::error::Result;

/// What a page shows once it is counted.
#[derive(Debug)]
pub enum Counted {
    Usage(UsageReport),
    /// A month, by its first day, as Markdown.
    Recap(Date, String),
}

/// What a key does on the page about a month, besides scrolling.
#[derive(Debug, Clone, Copy)]
pub enum RecapKey {
    Before,
    After,
    Copy,
    /// Only the next tab of one's own, or all of it again.
    Tab,
}

impl RecapKey {
    pub fn read(key: KeyEvent) -> Option<Self> {
        match key.code {
            KeyCode::Char('h') | KeyCode::Left => Some(Self::Before),
            KeyCode::Char('l') | KeyCode::Right => Some(Self::After),
            KeyCode::Char('y') => Some(Self::Copy),
            KeyCode::Tab => Some(Self::Tab),
            _ => None,
        }
    }
}

impl App {
    pub(super) fn open_usage(&mut self) -> Result<()> {
        self.dialog = Some(Dialog::Page { page: Page::Usage, scroll: 0 });
        self.jobs.count_usage(&self.workspace)
    }

    /// Shows a month. What comes after this one is empty.
    pub(super) fn open_recap(&mut self, month: Date) -> Result<()> {
        self.recap_of = month.min(this_month());
        self.recap = None;
        self.dialog = Some(Dialog::Page { page: Page::Recap, scroll: 0 });
        let tab = self.recap_tab.and_then(|index| self.own_tabs.get(index));
        let tab = tab.map(|tab| tab.name.clone());
        self.jobs.count_month(&self.workspace, self.recap_of, tab)
    }

    pub(super) fn turn_recap(&mut self, key: RecapKey) -> Result<()> {
        match key {
            RecapKey::Before => self.open_recap(self.recap_of.saturating_sub(1.month())),
            RecapKey::After => self.open_recap(self.recap_of.saturating_add(1.month())),
            RecapKey::Tab => {
                let next = self.recap_tab.map_or(0, |index| index + 1);
                self.recap_tab = Some(next).filter(|index| *index < self.own_tabs.len());
                self.open_recap(self.recap_of)
            }
            RecapKey::Copy => {
                if let Some(text) = &self.recap {
                    screen::copy(text)?;
                    self.say("Copied as Markdown");
                }
                Ok(())
            }
        }
    }

    pub(super) fn finish_counting(&mut self, counted: Result<Counted>) -> Result<()> {
        match counted? {
            Counted::Usage(report) => self.usage_report = Some(report),
            // An older one can still be on its way after the person turned the page.
            Counted::Recap(month, text) if month == self.recap_of => self.recap = Some(text),
            Counted::Recap(..) => {}
        }
        Ok(())
    }
}
