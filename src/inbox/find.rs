//! Finds the item that somebody names on the command line.

use super::item::Item;
use crate::error::{Error, Result};

/// The one item that a name fits: its reference, the start of its session ID, or words of its
/// title. More than one is a mistake, so nothing is guessed.
pub fn find<'a>(items: &'a [Item], name: &str) -> Result<&'a Item> {
    find_among(items, name, false)
}

/// The same for whoever wants to go to a session: items with one win.
pub fn find_session<'a>(items: &'a [Item], name: &str) -> Result<&'a Item> {
    find_among(items, name, true)
}

fn find_among<'a>(items: &'a [Item], name: &str, prefers_sessions: bool) -> Result<&'a Item> {
    let name = name.trim().to_lowercase();
    if name.is_empty() {
        return Err(Error::other("Name an item, such as WEB-142"));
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
        items.iter().filter(fits).partition(|item| prefers_sessions && item.session.is_some());
    match if with.is_empty() { &without } else { &with }.as_slice() {
        [] => Err(Error::other(format!("No item fits \"{name}\". Try `couplet list`"))),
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

    use super::super::item::{Kind, Session};
    use super::*;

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
        assert_eq!(found("header"), None, "two fit, and neither is a guess");
        let session = find_session(&items, "header").map(|item| item.title.as_str()).ok();
        assert_eq!(session, Some("Header in the shop"), "only one has a session");
        assert_eq!(found("00000009"), Some("Footer"));
        assert_eq!(found("links"), Some("Footer links"));
        assert_eq!(found("nothing"), None);
    }
}
