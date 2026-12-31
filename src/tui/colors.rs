//! A colour for every person and every topic, which stays once it is given.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::rows;
use crate::connector::Accent;
use crate::inbox::Item;

/// What a name can get. Orange is what is selected, and red asks for something. Green is the
/// person at this keyboard, so only topics get that one.
const COLORS: [Accent; 5] =
    [Accent::Blue, Accent::Yellow, Accent::Purple, Accent::Aqua, Accent::Green];

/// The colours that were given, by the name in small letters. The database keeps them.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Colors(BTreeMap<String, Accent>);

impl Colors {
    /// The colour of a name.
    pub fn of(&self, name: &str) -> Option<Accent> {
        self.0.get(&name.to_lowercase()).copied()
    }

    /// Gives every new topic and person the colour that the fewest others in the inbox have.
    /// Says whether there was somebody new.
    pub fn add(&mut self, items: &[Item]) -> bool {
        let before = self.0.len();
        self.share_out(&rows::topics(items), &COLORS);
        let open = items.iter().filter(|item| !item.is_done());
        let people: Vec<_> = open.flat_map(Item::others).collect();
        self.share_out(&people, &COLORS[..4]);
        self.0.len() > before
    }

    fn share_out(&mut self, names: &[&str], colors: &[Accent]) {
        let mut names: Vec<_> = names.iter().map(|name| name.to_lowercase()).collect();
        names.sort();
        names.dedup();
        let mut used: Vec<_> = names.iter().filter_map(|name| self.of(name)).collect();
        for name in names {
            if self.0.contains_key(&name) {
                continue;
            }
            let count = |color: &&Accent| used.iter().filter(|it| it == color).count();
            let Some(color) = colors.iter().min_by_key(count).copied() else { return };
            used.push(color);
            self.0.insert(name, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;

    use super::*;
    use crate::inbox::Kind;

    #[test]
    fn colours_differ_and_stay() {
        let item = |topic: &str, from: &str| {
            let mut item = Item::new("a", topic, topic, Kind::Mention, Timestamp::UNIX_EPOCH);
            item.triage.topic = topic.into();
            item.from = from.into();
            item
        };
        let mut items =
            vec![item("Menu", "Sam Rivera"), item("Photos", "Mina"), item("Cart", "Ana")];
        let mut colors = Colors::default();
        assert!(colors.add(&items));
        assert!(!colors.add(&items), "nobody is new");
        let before = ["menu", "Photos", "Cart"].map(|name| colors.of(name).expect("a colour"));
        assert!(before[0] != before[1] && before[1] != before[2] && before[0] != before[2]);
        assert_ne!(colors.of("Sam Rivera"), colors.of("Mina"));
        items.insert(0, item("Another", "Zoe"));
        assert!(colors.add(&items));
        assert_eq!(before, ["menu", "Photos", "Cart"].map(|name| colors.of(name).expect("it")));
    }
}
