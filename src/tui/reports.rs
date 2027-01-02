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
    /// A month as Markdown.
    Recap(RecapView, String),
}

/// What the page about a month shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecapView {
    /// By its first day.
    pub month: Date,
    /// Only what is in this tab of one's own.
    pub tab: Option<usize>,
    /// Without what is nobody else's business.
    pub is_for_others: bool,
}

/// What a key does on the page about a month, besides scrolling.
#[derive(Debug, Clone, Copy)]
pub enum RecapKey {
    Before,
    After,
    Copy,
    /// Only the next tab of one's own, or all of it again.
    Tab,
    /// Without what is nobody else's business, or with it again.
    ForOthers,
}

impl RecapKey {
    pub fn read(key: KeyEvent) -> Option<Self> {
        match key.code {
            KeyCode::Char('h') | KeyCode::Left => Some(Self::Before),
            KeyCode::Char('l') | KeyCode::Right => Some(Self::After),
            KeyCode::Char('y') => Some(Self::Copy),
            KeyCode::Tab => Some(Self::Tab),
            KeyCode::Char('o') => Some(Self::ForOthers),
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
        self.recap_view.month = month.min(this_month());
        self.recap = None;
        self.dialog = Some(Dialog::Page { page: Page::Recap, scroll: 0 });
        let tab = self.recap_view.tab.and_then(|index| self.own_tabs.get(index));
        let tab = tab.map(|tab| tab.name.clone());
        self.jobs.count_month(&self.workspace, self.recap_view, tab)
    }

    pub(super) fn turn_recap(&mut self, key: RecapKey) -> Result<()> {
        let month = self.recap_view.month;
        match key {
            RecapKey::Before => self.open_recap(month.saturating_sub(1.month())),
            RecapKey::After => self.open_recap(month.saturating_add(1.month())),
            RecapKey::Tab => {
                let next = self.recap_view.tab.map_or(0, |index| index + 1);
                self.recap_view.tab = Some(next).filter(|index| *index < self.own_tabs.len());
                self.open_recap(month)
            }
            RecapKey::ForOthers => {
                self.recap_view.is_for_others ^= true;
                self.open_recap(month)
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
            Counted::Recap(view, text) if view == self.recap_view => self.recap = Some(text),
            Counted::Recap(..) => {}
        }
        Ok(())
    }
}
