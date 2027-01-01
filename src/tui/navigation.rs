//! Finding the way: which rows there are, which one is selected, and how far it scrolled.

use std::time::Instant;

use crossterm::event::{KeyCode, KeyEvent};

use super::app::{App, Jump, Side, Tab, Target};
use super::dialog_keys::step_while_typing;
use super::keys::ItemAction;
use super::rows::{self, Row};
use crate::claude::ListedSession;
use crate::clock;
use crate::error::Result;
use crate::inbox::{Item, State};

impl App {
    /// Builds the list again after anything about it changed.
    pub(super) fn arrange(&mut self) {
        self.arrange_from(self.place());
    }

    /// `old_place` is the row of the selection in the old list.
    pub(super) fn arrange_from(&mut self, old_place: Option<usize>) {
        self.rows = match &self.search {
            Some(words) if !words.text().trim().is_empty() => {
                rows::search(&self.items, words.text())
            }
            _ => {
                let own = &self.own_tabs;
                rows::rows(&self.items, &self.others, self.tab, own, self.view, &self.now)
            }
        };
        // A key for the marked items must not reach one that is out of sight.
        let shown: Vec<_> = (0..self.rows.len()).filter_map(|row| self.target(row)).collect();
        self.marked.retain(|id| shown.contains(&Target::Item(*id)));
        // An item that left the list hands the selection to its neighbour.
        if self.place().is_none() {
            let start = old_place.unwrap_or(0).min(self.rows.len().saturating_sub(1));
            let next =
                (start..self.rows.len()).chain((0..start).rev()).find_map(|row| self.target(row));
            self.select(next);
            // The details of another item would look like the ones that were read, and the next
            // key would act on it.
            self.side = Side::List;
        }
    }

    /// The item that is selected.
    pub(super) fn item(&self) -> Option<&Item> {
        match self.selected.as_ref()? {
            Target::Item(id) => self.item_by_id(*id),
            Target::Other(_) => None,
        }
    }

    pub(super) fn item_by_id(&self, id: i64) -> Option<&Item> {
        self.items.iter().find(|item| item.id == id)
    }

    /// The session from elsewhere that is selected.
    pub(super) fn other(&self) -> Option<&ListedSession> {
        match self.selected.as_ref()? {
            Target::Item(_) => None,
            Target::Other(id) => self.others.iter().find(|other| other.session_id == *id),
        }
    }

    /// The words around a search hit, when neither the title nor the reference shows it.
    pub(super) fn search_hit(&self, item: &Item) -> Option<String> {
        rows::hit(item, self.search.as_ref()?.text())
    }

    /// Items about the same ticket or pull request.
    pub(super) fn related(&self, item: &Item) -> Vec<&Item> {
        self.items.iter().filter(|other| item.is_related_to(other)).collect()
    }

    /// How many entries a tab has.
    pub(super) fn count(&self, tab: Tab) -> usize {
        self.items.iter().filter(|item| rows::belongs(item, tab, &self.own_tabs)).count()
    }

    /// What a row stands for. Nothing for a heading.
    pub(super) fn target(&self, row: usize) -> Option<Target> {
        match self.rows.get(row)? {
            Row::Section(_) | Row::Topic(..) => None,
            Row::Item(index) => Some(Target::Item(self.items[*index].id)),
            Row::Other(index) => Some(Target::Other(self.others[*index].session_id.clone())),
        }
    }

    /// The row of the selection.
    pub(super) fn place(&self) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        self.rows.iter().position(|row| match (row, selected) {
            (Row::Item(index), Target::Item(id)) => self.items[*index].id == *id,
            (Row::Other(index), Target::Other(id)) => self.others[*index].session_id == *id,
            _ => false,
        })
    }

    pub(super) fn select(&mut self, target: Option<Target>) {
        if self.selected != target {
            self.selected = target;
            self.scroll = 0;
            self.shown_since = Instant::now();
        }
        if self.selected.is_none() {
            self.side = Side::List;
        }
    }

    pub(super) fn show(&mut self, tab: Tab) {
        self.tab = tab;
        self.view.since = None;
        self.search = None;
        self.side = Side::List;
        self.selected = None;
        if !self.marked.is_empty() {
            self.say(format!("{} no longer selected", self.marked.len()));
        }
        self.marked.clear();
        self.next_sessions = Instant::now();
        self.arrange();
    }

    pub(super) fn step(&mut self, step: isize) {
        match self.side {
            Side::List => self.move_selection(step),
            // One step at a time goes through the checklist. Past its ends, the page scrolls.
            Side::Details => {
                if step.abs() != 1 || !self.choose_step(step) {
                    self.scroll_by(step);
                }
            }
        }
    }

    /// Moves to the step above or below. Says whether there is one.
    fn choose_step(&mut self, step: isize) -> bool {
        let (Some(at), Some(item)) = (self.marked_step(), self.item()) else {
            return false;
        };
        let (id, count) = (item.id, item.triage.steps.len());
        let Some(next) = at.checked_add_signed(step).filter(|next| *next < count) else {
            return false;
        };
        (self.step_at, self.jump) = (Some((id, next)), Some(Jump::Step));
        true
    }

    /// Pages through the half of the screen that the arrow keys move in.
    pub(super) fn page(&mut self, pages: isize) {
        let is_list = self.side == Side::List;
        let lines = if is_list {
            self.sizes.list_page
        } else {
            usize::from(self.sizes.details_height.saturating_sub(2))
        };
        let step = pages * isize::try_from(lines.max(1)).unwrap_or(1);
        if is_list { self.move_selection(step) } else { self.scroll_by(step) }
    }

    pub(super) fn move_selection(&mut self, step: isize) {
        let is_entry = |row: &Row| !matches!(row, Row::Section(_) | Row::Topic(..));
        let places: Vec<_> =
            (0..self.rows.len()).filter(|row| is_entry(&self.rows[*row])).collect();
        let at = self.place().and_then(|row| places.iter().position(|place| *place == row));
        let next = at.unwrap_or(0).saturating_add_signed(step).min(places.len().saturating_sub(1));
        if let Some(row) = places.get(next) {
            self.select(self.target(*row));
        }
    }

    /// Goes to the first entry of the section before or after this one.
    pub(super) fn move_section(&mut self, step: isize) {
        let is_heading = |row: usize| matches!(self.rows[row], Row::Section(_) | Row::Topic(..));
        let is_first = |row: &usize| *row > 0 && !is_heading(*row) && is_heading(row - 1);
        let starts: Vec<_> = (0..self.rows.len()).filter(is_first).collect();
        let place = self.place().unwrap_or(0);
        let next = if step < 0 {
            starts.iter().rev().find(|start| **start < place)
        } else {
            starts.iter().find(|start| **start > place)
        };
        if let Some(row) = next {
            self.select(self.target(*row));
        }
    }

    pub(super) fn scroll_by(&mut self, lines: isize) {
        let last = self.sizes.details_lines.saturating_sub(self.sizes.details_height);
        let scroll = usize::from(self.scroll).saturating_add_signed(lines);
        self.scroll = u16::try_from(scroll).unwrap_or(u16::MAX).min(last);
    }

    pub(super) fn open_row(&mut self) -> Result<()> {
        if self.other().is_some() {
            return self.act_on_item(ItemAction::OpenSession);
        }
        if self.selected.is_some() {
            self.side = Side::Details;
            // The step of last time can be done by now.
            self.step_at = None;
        }
        Ok(())
    }

    pub(super) fn back(&mut self) {
        if self.side == Side::Details {
            self.side = Side::List;
        } else if !self.marked.is_empty() {
            self.marked.clear();
        } else if self.search.is_some() {
            self.end_search();
        } else if self.view.since.take().is_some() {
            self.arrange();
        }
    }

    /// Lists only what came in since the person was away, or everything again.
    pub(super) fn show_news(&mut self) {
        let is_shown = self.view.since.is_some();
        self.show(Tab::Inbox);
        if is_shown {
            return;
        }
        if self.count_news() == 0 {
            let since = clock::moment(self.away_since, &self.now);
            self.say(format!("Nothing new since {since}"));
            return;
        }
        self.view.since = Some(self.away_since);
        self.arrange();
    }

    /// How many items in the inbox came in since the person was away.
    pub(super) fn count_news(&self) -> usize {
        let is_new =
            |item: &&Item| item.state == State::Open && item.arrived_at > Some(self.away_since);
        self.items.iter().filter(is_new).count()
    }

    /// Selects an item, in the tab where it is.
    pub(super) fn go_to(&mut self, id: i64) {
        let Some(item) = self.item_by_id(id) else {
            return;
        };
        let tab = match item.state {
            State::Open => self.own_tab_of(id).map_or(Tab::Inbox, Tab::Own),
            State::Waiting { .. } => Tab::Waiting,
            State::Snoozed { .. } => Tab::Later,
            State::Done { .. } => Tab::Done,
        };
        let side = self.side;
        let is_listed = (0..self.rows.len()).any(|row| self.target(row) == Some(Target::Item(id)));
        // Whoever works through a search or the news wants to stay there.
        if !is_listed && (self.tab != tab || self.search.is_some() || self.view.since.is_some()) {
            self.show(tab);
        }
        self.select(Some(Target::Item(id)));
        self.side = if self.selected.is_some() { side } else { Side::List };
    }

    /// Walks through the related items by number, so repeating the key visits all of them.
    pub(super) fn go_to_related(&mut self, item: &Item) {
        let mut ids: Vec<_> = self.related(item).iter().map(|other| other.id).collect();
        ids.sort_unstable();
        match ids.iter().find(|id| **id > item.id).or(ids.first()) {
            Some(id) => self.go_to(*id),
            None => self.say("Nothing else is about the same work"),
        }
    }

    /// Handles a key while the search field is open.
    pub(super) fn handle_search(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => self.end_search(),
            KeyCode::Enter => self.is_typing_search = false,
            _ => {
                if let Some(step) = step_while_typing(key) {
                    self.move_selection(step);
                } else if self.search.get_or_insert_default().handle(key) {
                    self.selected = None;
                    self.arrange();
                }
            }
        }
    }

    fn end_search(&mut self) {
        self.search = None;
        self.is_typing_search = false;
        self.arrange();
    }
}
