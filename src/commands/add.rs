//! Adds items by hand or from a script.
//!
//! This is the second way to connect an app: anything that can print JSON can feed the
//! inbox, and it uses no Claude at all.

use std::io::{self, IsTerminal};

use jiff::{Timestamp, ZonedDateTime};
use serde::Deserialize;
use serde_json::Value;

use crate::cli::AddArgs;
use crate::clock::{self, Reminder};
use crate::connector::split_https;
use crate::error::{Error, Result};
use crate::inbox::{Change, Item, Kind, Message, State, Step, Triage, Urgency};
use crate::text;
use crate::workspace::Workspace;

/// One item as a script writes it. Only `title` is needed.
#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct NewItem {
    /// Name of the app, such as `github`.
    source: String,
    /// Something that stays the same when the item is sent again.
    id: String,
    reference: String,
    title: String,
    url: String,
    place: String,
    from: String,
    why: String,
    text: String,
    /// When it happened. Without it, now.
    at: Option<Timestamp>,
    urgency: Option<Urgency>,
    steps: Vec<String>,
}

/// Longest value that has to fit on a line.
const MAX_LINE_CHARS: usize = 300;

/// Longest text of a message.
const MAX_TEXT_CHARS: usize = 4000;

/// Adds what the flags or stdin say.
pub fn add(workspace: &Workspace, args: AddArgs) -> Result<()> {
    let now = Timestamp::now();
    let mut until = None;
    let items = if args.json {
        if io::stdin().is_terminal() {
            let text = "--json reads from stdin, such as: my-script | couplet add --json";
            return Err(Error::other(text));
        }
        read(serde_json::from_reader(io::stdin())?, now)?
    } else {
        let title = args.title.join(" ");
        // Something written by hand is always new, also when it was done once before.
        let id = uuid::Uuid::new_v4().to_string();
        let url = args.url.unwrap_or_default();
        let reminder =
            clock::read_reminder(&title, &ZonedDateTime::now(), workspace.config.morning);
        let title = match reminder {
            Reminder::At(title, at) => {
                until = Some(at);
                title.to_owned()
            }
            Reminder::Unclear(why) => {
                eprintln!("Added without a reminder. {why}");
                title
            }
            Reminder::None => title,
        };
        let mut item = NewItem { id, title, url, ..NewItem::default() }.into_item(now)?;
        if let Some(until) = until {
            item.state = State::Snoozed { until };
        }
        vec![item]
    };
    let is_connector = |item: &Item| workspace.connector_of(item).is_some();
    if let Some(item) = items.iter().find(|item| is_connector(item)) {
        let name = &item.source;
        return Err(Error::other(format!("`{name}` is a connector. Pick another source name")));
    }

    // Nothing is saved before every item was read, so a mistake never leaves half a list.
    let (mut added, mut updated, mut same, mut back) = (0, 0, 0, 0);
    for mut item in items {
        if let Some(old) = workspace.store.find(&item.source, &item.external_id)? {
            keep_known_times(&mut item, &old, now);
        }
        match workspace.store.merge(item)?.1 {
            Change::New => added += 1,
            Change::Reopened => back += 1,
            Change::News | Change::Updated => updated += 1,
            Change::Unchanged => same += 1,
        }
    }
    let counts = [
        (added, "added"),
        (updated, "updated"),
        (back, "back in the inbox"),
        (same, "already there"),
    ];
    let counts: Vec<_> = counts
        .iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, what)| format!("{count} {what}"))
        .collect();
    let back =
        until.map(|at| format!(". It comes back {}", clock::moment(at, &ZonedDateTime::now())));
    let counts = if counts.is_empty() { "0 added".into() } else { counts.join(", ") };
    println!("{counts}{}", back.unwrap_or_default());
    Ok(())
}

/// Reads one item or a list, and says which one has a mistake.
fn read(input: Value, now: Timestamp) -> Result<Vec<Item>> {
    let items = match input {
        Value::Array(items) => items,
        item => vec![item],
    };
    let read_one = |(index, item)| {
        serde_json::from_value::<NewItem>(item)
            .map_err(Error::from)
            .and_then(|item| item.into_item(now))
            .map_err(|error| Error::other(format!("Item {}: {error}", index + 1)))
    };
    items.into_iter().enumerate().map(read_one).collect()
}

/// A script sends the same text again and again. Without a time of its own, it is only news
/// the first time.
fn keep_known_times(item: &mut Item, known: &Item, now: Timestamp) {
    for message in item.messages.iter_mut().filter(|message| message.at == now) {
        if let Some(old) = known.messages.iter().find(|old| old.text == message.text) {
            message.at = old.at;
        }
    }
}

impl NewItem {
    fn into_item(self, now: Timestamp) -> Result<Item> {
        // Nothing can come from the future, or it would stay new forever.
        let at = self.at.unwrap_or(now).min(now);
        let line = |value: &str| text::truncate(&text::single_line(value), MAX_LINE_CHARS);
        let title = line(&self.title);
        if title.is_empty() {
            return Err(Error::other("An item needs a title"));
        }
        if !self.url.is_empty() && split_https(&self.url).is_none() {
            return Err(Error::other(format!(
                "`{}` is not an https link",
                text::single_line(&self.url)
            )));
        }
        let or =
            |value: String, other: &str| if value.is_empty() { other.to_owned() } else { value };
        let source = or(line(&self.source), "note");
        // Without an ID, the same link or title is the same item.
        let id =
            [&self.id, &self.url, &title].into_iter().find(|id| !id.is_empty()).map(|id| line(id));
        let kind = if source == "note" { Kind::Note } else { Kind::Update };
        let mut item = Item::new(source, id.unwrap_or_default(), title, kind, at);
        item.reference = line(&self.reference);
        item.url = self.url;
        item.place = line(&self.place);
        item.from = line(&self.from);
        item.triage = Triage {
            urgency: self.urgency.unwrap_or(Urgency::Today),
            why: line(&self.why),
            steps: self.steps.iter().map(|step| Step { text: line(step), done: false }).collect(),
            ..Triage::default()
        };
        let body = text::truncate(&text::sanitize(&self.text), MAX_TEXT_CHARS);
        if !body.is_empty() {
            item.messages.push(Message {
                from: or(item.from.clone(), &item.source),
                at,
                text: body,
                mine: false,
                asks_me: false,
            });
        }
        Ok(item)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(json: &str) -> Result<Item> {
        serde_json::from_str::<NewItem>(json)?.into_item(Timestamp::UNIX_EPOCH)
    }

    #[test]
    fn a_title_is_enough() {
        let item = item(r#"{"title": "Call the bank"}"#).expect("item");
        assert_eq!((item.source.as_str(), item.external_id.as_str()), ("note", "Call the bank"));
        assert_eq!(item.kind, Kind::Note);
    }

    #[test]
    fn mistakes_are_named() {
        assert!(item(r#"{"title": ""}"#).is_err());
        assert!(item(r#"{"title": "x", "url": "javascript:alert(1)"}"#).is_err());
        assert!(item(r#"{"title": "x", "urgent": true}"#).is_err());
    }

    #[test]
    fn the_item_with_the_mistake_is_named() {
        let input = serde_json::json!([{"title": "x"}, {"title": "y", "urgent": true}]);
        let error = read(input, Timestamp::UNIX_EPOCH).expect_err("a mistake").to_string();
        assert!(error.starts_with("Item 2:") && error.contains("urgent"), "{error}");
        let one = read(serde_json::json!({"title": "x"}), Timestamp::UNIX_EPOCH).expect("one");
        assert_eq!(one.len(), 1);
    }

    #[test]
    fn the_same_text_is_only_news_once() {
        let json = r#"{"source": "ci", "id": "1", "title": "Build", "text": "red"}"#;
        let known = item(json).expect("item");
        let read = serde_json::from_str::<NewItem>(json).expect("item");
        let now = Timestamp::from_second(99_999).expect("time");
        let mut again = read.into_item(now).expect("item");
        keep_known_times(&mut again, &known, now);
        assert_eq!(again.messages, known.messages);
    }
}
