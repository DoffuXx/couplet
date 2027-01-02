//! Tabs of one's own, as the database keeps them. The screen and the recap read them.

use serde::{Deserialize, Serialize};

use super::item::Item;
use super::store::Store;
use crate::error::Result;

/// Name in the database.
const TABS: &str = "view:tabs";

/// A tab that the person made.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct OwnTab {
    /// What the person calls it.
    pub name: String,
    /// The numbers of its items, in the person's order.
    pub items: Vec<i64>,
    /// What an item has to contain to come here by itself, such as `WEB-` or `#shop`.
    #[serde(default)]
    pub words: Vec<String>,
}

impl OwnTab {
    /// Whether an item belongs here without being told. The words are looked for where the
    /// item comes from, and not in what people wrote.
    pub fn wants(&self, item: &Item) -> bool {
        let about = format!("{} {} {}", item.reference, item.place, item.from).to_lowercase();
        self.words.iter().any(|word| about.contains(&word.to_lowercase()))
    }
}

/// Every own tab, and which items were sorted into them.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct OwnTabs {
    /// From left to right.
    pub tabs: Vec<OwnTab>,
    /// The highest item number that was looked at. One that the person put elsewhere is not
    /// sorted again.
    pub sorted_until: i64,
}

impl OwnTabs {
    /// Sorts items that are new since the last time. Says whether any of them has a tab now.
    pub fn sort(&mut self, items: &[Item]) -> bool {
        let new = items.iter().filter(|item| item.id > self.sorted_until && !item.is_done());
        let mut is_sorted = false;
        for item in new {
            if self.of(item.id).is_none()
                && let Some(tab) = self.tabs.iter_mut().find(|tab| tab.wants(item))
            {
                tab.items.push(item.id);
                is_sorted = true;
            }
        }
        let last = items.iter().map(|item| item.id).max().unwrap_or(0);
        self.sorted_until = self.sorted_until.max(last);
        is_sorted
    }

    /// The tab that an item is in.
    pub fn of(&self, id: i64) -> Option<&OwnTab> {
        self.tabs.iter().find(|tab| tab.items.contains(&id))
    }
}

impl Store {
    /// The person's own tabs.
    pub fn own_tabs(&self) -> Result<OwnTabs> {
        let saved = self.setting(TABS)?.unwrap_or_default();
        // The first version kept only the list.
        let list = || serde_json::from_str(&saved).map(|tabs| OwnTabs { tabs, sorted_until: 0 });
        Ok(serde_json::from_str(&saved).or_else(|_| list()).unwrap_or_default())
    }

    /// Keeps the tabs.
    pub fn save_own_tabs(&self, tabs: &OwnTabs) -> Result<()> {
        self.remember(TABS, &serde_json::to_string(tabs)?)
    }
}

#[cfg(test)]
mod tests {
    use super::super::item::Kind;
    use super::*;

    fn item(id: i64, reference: &str) -> Item {
        let at = jiff::Timestamp::UNIX_EPOCH;
        let mut item = Item::new("a", id.to_string(), "Header", Kind::Mention, at);
        (item.id, item.reference) = (id, reference.into());
        item
    }

    #[test]
    fn new_items_are_sorted_once_and_stay_where_the_person_puts_them() {
        let shop = OwnTab { name: "Shop".into(), words: vec!["web-".into()], ..OwnTab::default() };
        let mut tabs = OwnTabs { tabs: vec![shop], sorted_until: 1 };
        let items = [item(1, "WEB-1"), item(2, "WEB-2"), item(3, "APP-3")];
        assert!(tabs.sort(&items));
        assert_eq!(tabs.tabs[0].items, [2], "the first one was there before");
        tabs.tabs[0].items.clear();
        assert!(!tabs.sort(&items), "the person took it out");
    }

    #[test]
    fn tabs_of_the_first_version_are_read() {
        let store = Store::in_memory().expect("store");
        store.remember(TABS, r#"[{"name":"Shop","items":[3]}]"#).expect("setting");
        assert_eq!(store.own_tabs().expect("tabs").of(3).expect("a tab").name, "Shop");
    }
}
