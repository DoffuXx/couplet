//! Tabs of one's own: what stands in them, in which order, and the dialog that changes them.
//!
//! An open item is either in the inbox or in one of these. It still moves to Waiting, Later and
//! Done like any other, and comes back to the same place.

use crossterm::event::{KeyCode, KeyEvent};

use super::app::{App, Tab};
use super::dialog::{Dialog, Menu, Purpose};
use super::keys::ItemAction;
use super::rows;
use super::undo::Undo;
use crate::error::{Error, Result};
use crate::inbox::{Item, OwnTab, OwnTabs, State};
use crate::text;

/// What the header has room for, and the keys 6 to 9.
const MOST: usize = 4;

/// Longest name of a tab.
const MAX_NAME_CHARS: usize = 20;

/// Where the chosen items go, or what happens to the tabs.
#[derive(Debug)]
pub struct TabsDialog {
    /// The marked row: the inbox, each tab, and a new one.
    pub choice: usize,
    /// The marked row of what can be done to that tab, when its menu is open.
    pub change: Option<usize>,
}

/// What can be done to a tab. It is a menu of its own, so that every letter in the dialog can
/// start the name of a new tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabChange {
    Rename,
    Fill,
    Left,
    Right,
    Remove,
}

impl TabChange {
    pub const ALL: [Self; 5] = [Self::Rename, Self::Fill, Self::Left, Self::Right, Self::Remove];

    pub fn label(self) -> &'static str {
        match self {
            Self::Rename => "Rename it",
            Self::Fill => "Put tasks in by their words, now and later",
            Self::Left => "Move it to the left",
            Self::Right => "Move it to the right",
            Self::Remove => "Remove it. Its tasks go back to the inbox",
        }
    }
}

impl App {
    /// Every tab, from left to right.
    pub(super) fn tabs(&self) -> Vec<Tab> {
        Tab::ALL.into_iter().chain((0..self.own_tabs.len()).map(Tab::Own)).collect()
    }

    pub(super) fn tab_label(&self, tab: Tab) -> String {
        match tab {
            Tab::Own(index) => self.own_tabs[index].name.clone(),
            tab => tab.label().to_owned(),
        }
    }

    /// Reads the tabs again. Another window can have changed them.
    pub(super) fn load_tabs(&mut self) -> Result<()> {
        let saved = self.workspace.store.own_tabs()?;
        let mut tabs = saved.clone();
        tabs.sort(&self.items);
        if tabs != saved {
            self.workspace.store.save_own_tabs(&tabs)?;
        }
        (self.own_tabs, self.sorted_until) = (tabs.tabs, tabs.sorted_until);
        if let Tab::Own(index) = self.tab
            && index >= self.own_tabs.len()
        {
            self.tab = Tab::Inbox;
        }
        Ok(())
    }

    /// Changes the tabs, and keeps what they were for `u`.
    fn change_tabs(&mut self, change: impl FnOnce(&mut Vec<OwnTab>)) -> Result<()> {
        let before = self.own_tabs.clone();
        change(&mut self.own_tabs);
        self.remember(Undo::Tabs(before));
        self.save_tabs()
    }

    pub(super) fn save_tabs(&mut self) -> Result<()> {
        let (tabs, sorted_until) = (self.own_tabs.clone(), self.sorted_until);
        self.workspace.store.save_own_tabs(&OwnTabs { tabs, sorted_until })?;
        self.reload()
    }

    /// For a deleted item, whose number a later one can get.
    pub(super) fn drop_from_tabs(&mut self, id: i64) -> Result<()> {
        if self.own_tab_of(id).is_none() {
            return Ok(());
        }
        self.own_tabs.iter_mut().for_each(|tab| tab.items.retain(|it| *it != id));
        // Those of before would bring it back.
        self.keep_steps(|step| !matches!(step, Undo::Tabs(_)));
        self.save_tabs()
    }

    /// Whether something in a tab can't wait.
    pub(super) fn is_urgent_in(&self, tab: Tab) -> bool {
        let urgent = [rows::ASKS_YOU, rows::NOW];
        self.items.iter().any(|item| {
            rows::belongs(item, tab, &self.own_tabs)
                && urgent.contains(&rows::section(item, tab, &self.now).1)
        })
    }

    /// The tab of one's own that an item belongs to.
    pub(super) fn own_tab_of(&self, id: i64) -> Option<usize> {
        self.own_tabs.iter().position(|tab| tab.items.contains(&id))
    }

    pub(super) fn open_tabs(&mut self) {
        // Most items go where the last one went.
        let choice = match self.tab {
            Tab::Own(index) => index + 1,
            _ if self.own_tabs.is_empty() => 1,
            _ => self.last_tab.map_or(1, |index| (index + 1).min(self.own_tabs.len())),
        };
        self.dialog = Some(Dialog::Tabs(TabsDialog { choice, change: None }));
    }

    pub(super) fn handle_tabs(&mut self, mut dialog: TabsDialog, key: KeyEvent) -> Result<()> {
        let new = self.own_tabs.len() + 1;
        // Another window can have removed a tab since.
        dialog.choice = dialog.choice.min(new);
        let own = dialog.choice.checked_sub(1).filter(|index| *index < self.own_tabs.len());
        if let (Some(index), Some(marked)) = (own, dialog.change) {
            return self.handle_tab_change(index, marked, key);
        }
        dialog.change = None;
        match key.code {
            KeyCode::Right if own.is_some() => dialog.change = Some(0),
            KeyCode::Char(side @ ('<' | '>')) if let Some(index) = own => {
                dialog.choice = self.shift_tab(index, side == '<')? + 1;
            }
            _ => match Menu::read(key, dialog.choice, new + 1) {
                Some(Menu::Take(choice)) if choice == new => return self.ask_new_tab(""),
                Some(Menu::Take(choice)) => return self.move_to_tab(choice.checked_sub(1)),
                Some(Menu::Mark(choice)) => dialog.choice = choice,
                // Whoever types a name at once means a new tab.
                None if let KeyCode::Char(first) = key.code
                    && first.is_alphabetic() =>
                {
                    return self.ask_new_tab(&first.to_string());
                }
                None => {}
            },
        }
        self.dialog = Some(Dialog::Tabs(dialog));
        Ok(())
    }

    /// The menu of one tab.
    fn handle_tab_change(&mut self, index: usize, marked: usize, key: KeyEvent) -> Result<()> {
        let mut dialog = TabsDialog { choice: index + 1, change: Some(marked) };
        match Menu::read(key, marked, TabChange::ALL.len()) {
            Some(Menu::Mark(marked)) => dialog.change = Some(marked),
            Some(Menu::Take(choice)) => {
                let tab = &self.own_tabs[index];
                match TabChange::ALL[choice] {
                    TabChange::Rename => {
                        let name = tab.name.clone();
                        self.ask(Purpose::RenameTab(index), &name);
                        return Ok(());
                    }
                    TabChange::Fill => {
                        let words = tab.words.join(", ");
                        self.ask(Purpose::TabWords(index), &words);
                        return Ok(());
                    }
                    TabChange::Remove => return self.remove_tab(index),
                    side => {
                        let to = self.shift_tab(index, side == TabChange::Left)?;
                        dialog = TabsDialog { choice: to + 1, change: Some(choice) };
                    }
                }
            }
            None if key.code == KeyCode::Left => dialog.change = None,
            None => {}
        }
        self.dialog = Some(Dialog::Tabs(dialog));
        Ok(())
    }

    /// Moves a tab one place, and says where it is then.
    fn shift_tab(&mut self, index: usize, is_left: bool) -> Result<usize> {
        let to = index.saturating_add_signed(if is_left { -1 } else { 1 });
        if to == index || to >= self.own_tabs.len() {
            return Ok(index);
        }
        self.change_tabs(|tabs| tabs.swap(index, to))?;
        Ok(to)
    }

    /// Asks for the name of a new tab, of which the first letter may be typed already.
    fn ask_new_tab(&mut self, start: &str) -> Result<()> {
        if self.own_tabs.len() >= MOST {
            return Err(Error::other(format!("There is room for {MOST} tabs of your own")));
        }
        self.ask(Purpose::NewTab, start);
        Ok(())
    }

    /// Removes a tab, and its items go back to the inbox.
    fn remove_tab(&mut self, index: usize) -> Result<()> {
        let name = self.own_tabs[index].name.clone();
        self.change_tabs(|tabs| drop(tabs.remove(index)))?;
        self.say(format!("{name} is gone. Its tasks are in the inbox. u undoes it"));
        Ok(())
    }

    /// Says what goes into a tab by itself, and sorts what is open already.
    pub(super) fn fill_tab(&mut self, index: usize, words: &str) -> Result<()> {
        let words: Vec<_> = words.split(',').map(text::single_line).collect();
        let words: Vec<_> = words.into_iter().filter(|word| !word.is_empty()).collect();
        let Some(mut tab) = self.own_tabs.get(index).cloned() else { return Ok(()) };
        tab.words = words;
        let is_free = |item: &&Item| !item.is_done() && self.own_tab_of(item.id).is_none();
        let found = self.items.iter().filter(is_free).filter(|item| tab.wants(item));
        let found: Vec<_> = found.map(|item| item.id).collect();
        tab.items.extend(&found);
        self.say(match (tab.words.as_slice(), found.len()) {
            ([], _) => format!("Only you put tasks into {} now", tab.name),
            (_, 1) => format!("1 task went into {}. New ones follow by themselves", tab.name),
            (_, count) => {
                format!("{count} tasks went into {}. New ones follow by themselves", tab.name)
            }
        });
        self.change_tabs(|tabs| tabs[index] = tab)
    }

    /// Puts the chosen items into a tab, or back into the inbox.
    fn move_to_tab(&mut self, tab: Option<usize>) -> Result<()> {
        let chosen = self.chosen();
        let what = match chosen.as_slice() {
            // Without an item, the dialog is a way to get there.
            [] => {
                self.show(tab.map_or(Tab::Inbox, Tab::Own));
                return Ok(());
            }
            [item] if item.state != State::Open => {
                format!("Once it is open again, {} goes to", item.short_name())
            }
            [item] => format!("{} is in", item.short_name()),
            many => {
                // The tab shows only what is open, so its number alone would look wrong.
                let away = many.iter().filter(|item| item.state != State::Open).count();
                let away = match away {
                    0 => String::new(),
                    away => format!(", {away} of them done or away for now,"),
                };
                format!("{} items{away} are in", many.len())
            }
        };
        let items: Vec<_> = chosen.iter().map(|item| item.id).collect();
        let place =
            tab.map_or_else(|| "the inbox".into(), |index| self.own_tabs[index].name.clone());
        self.last_tab = tab.or(self.last_tab);
        self.marked.clear();
        self.change_tabs(|tabs| {
            for own in tabs.iter_mut() {
                own.items.retain(|id| !items.contains(id));
            }
            if let Some(index) = tab {
                tabs[index].items.extend(&items);
            }
        })?;
        self.say(format!("{what} {place}"));
        Ok(())
    }

    /// Makes a tab, and puts the chosen items into it.
    pub(super) fn new_tab(&mut self, name: &str) -> Result<()> {
        let name = self.tab_name(name, None)?;
        let (before, steps) = (self.own_tabs.clone(), self.undo.len());
        self.own_tabs.push(OwnTab { name, ..OwnTab::default() });
        self.save_tabs()?;
        self.move_to_tab(Some(self.own_tabs.len() - 1))?;
        // One `u` takes back the tab and what went into it.
        self.undo.truncate(steps);
        self.remember(Undo::Tabs(before));
        Ok(())
    }

    pub(super) fn rename_tab(&mut self, index: usize, name: &str) -> Result<()> {
        let name = self.tab_name(name, Some(index))?;
        self.change_tabs(|tabs| {
            if let Some(tab) = tabs.get_mut(index) {
                tab.name = name;
            }
        })
    }

    /// Cleans a name, and refuses one that another tab has.
    fn tab_name(&self, name: &str, of: Option<usize>) -> Result<String> {
        let name = text::truncate(&text::single_line(name), MAX_NAME_CHARS);
        let is_taken = self.tabs().into_iter().any(|tab| {
            of.map(Tab::Own) != Some(tab) && self.tab_label(tab).eq_ignore_ascii_case(&name)
        });
        if name.is_empty() {
            return Err(Error::other("A tab needs a name"));
        }
        if is_taken {
            return Err(Error::other(format!("There is a tab {name} already")));
        }
        Ok(name)
    }

    /// Moves the selected item up or down in a tab where the order is the person's.
    pub(super) fn move_in_tab(&mut self, id: i64, way: ItemAction) -> Result<()> {
        let Tab::Own(tab) = self.tab else {
            self.say("This tab sorts itself. F puts a task into a tab of your own, in your order");
            return Ok(());
        };
        // Items that wait or are finished keep their place, and nobody sees them here.
        let is_open = |id: &i64| self.item_by_id(*id).is_some_and(|it| it.state == State::Open);
        let items = &self.own_tabs[tab].items;
        let shown: Vec<_> = (0..items.len()).filter(|at| is_open(&items[*at])).collect();
        let Some(from) = shown.iter().position(|at| items[*at] == id) else { return Ok(()) };
        let Some(to) = from
            .checked_add_signed(if way == ItemAction::MoveUp { -1 } else { 1 })
            .and_then(|to| shown.get(to).copied())
        else {
            return Ok(());
        };
        let from = shown[from];
        self.change_tabs(|tabs| {
            let id = tabs[tab].items.remove(from);
            tabs[tab].items.insert(to, id);
        })
    }
}
