//! Where the inbox opens when the command line asks for a session.

use super::app::{App, Tab, Target};
use super::dialog::Then;
use crate::cli::Start;
use crate::error::{Error, Result};
use crate::inbox::{Item, Session};

impl App {
    /// Goes to the place that the command line names.
    pub fn start_at(&mut self, start: &Start) -> Result<()> {
        let item = match start {
            Start::Inbox => return Ok(()),
            Start::Sessions | Start::LastSession => {
                self.show(Tab::Sessions);
                last_used(&self.items)
            }
            Start::Session(name) => Some(find(&self.items, name)?),
        };
        let Some(item) = item.cloned() else {
            self.say("There is no session yet. Press a on an item to start one");
            self.show(Tab::Inbox);
            return Ok(());
        };
        if item.session.is_none() {
            // A session is only started by a key.
            self.go_to(item.id);
            self.say(format!("{} has no session yet. Press a to start one", item.short_name()));
            return Ok(());
        }
        self.show(Tab::Sessions);
        self.select(Some(Target::Item(item.id)));
        if *start == Start::Sessions { Ok(()) } else { self.start(&item, Then::Open) }
    }
}

/// The item whose session was used last.
fn last_used(items: &[Item]) -> Option<&Item> {
    items
        .iter()
        .filter(|item| item.session.is_some())
        .max_by_key(|item| item.session.as_ref().map(Session::last_used))
}

/// The one item that a name fits: its reference, the start of its session ID, or words of its
/// title. Items with a session win.
fn find<'a>(items: &'a [Item], name: &str) -> Result<&'a Item> {
    let name = name.trim().to_lowercase();
    if name.is_empty() {
        return Err(Error::other("Name an item, such as `couplet --resume WEB-142`"));
    }
    let is_named = |item: &&Item| item.reference.to_lowercase() == name;
    let has_id = |item: &&Item| {
        // Fewer letters could be a word of a title.
        name.len() >= 8 && item.session.as_ref().is_some_and(|it| it.id.starts_with(&name))
    };
    if let Some(item) = items.iter().find(is_named).or_else(|| items.iter().find(has_id)) {
        return Ok(item);
    }
    let fits = |item: &&Item| item.title.to_lowercase().contains(&name);
    let (with, without): (Vec<_>, Vec<_>) =
        items.iter().filter(fits).partition(|item| item.session.is_some());
    match if with.is_empty() { &without } else { &with }.as_slice() {
        [] => Err(Error::other(format!("No item fits \"{name}\". Try `couplet --resume`"))),
        [item] => Ok(item),
        many => {
            let names: Vec<_> = many.iter().take(5).map(|item| item.short_name()).collect();
            let names = names.join(", ");
            Err(Error::other(format!("\"{name}\" fits more than one item: {names}")))
        }
    }
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;

    use super::*;
    use crate::inbox::Kind;

    fn item(reference: &str, title: &str, used: Option<i64>) -> Item {
        let mut item = Item::new("a", title, title, Kind::Mention, Timestamp::UNIX_EPOCH);
        item.reference = reference.into();
        item.session = used.map(|second| {
            let at = Timestamp::from_second(second).expect("time");
            Session::new(format!("{second:08}-0000"), "/work".into(), at)
        });
        item
    }

    #[test]
    fn a_name_finds_one_item() {
        let items = [
            item("WEB-14", "Sticky header", None),
            item("WEB-142", "Header in the shop", Some(5)),
            item("", "Footer", Some(9)),
            item("", "Footer links", None),
        ];
        let found = |name| find(&items, name).ok().map(|item| item.title.as_str());
        assert_eq!(found("web-14"), Some("Sticky header"));
        assert_eq!(found("header"), Some("Header in the shop"), "the one with a session");
        assert_eq!(found("00000009"), Some("Footer"));
        assert_eq!(found("links"), Some("Footer links"));
        assert_eq!(found("nothing"), None);
        assert_eq!(last_used(&items).map(|item| item.title.as_str()), Some("Footer"));
    }
}
