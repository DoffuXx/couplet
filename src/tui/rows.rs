//! Which items a tab lists, and in which order.

use jiff::{Timestamp, ZonedDateTime};

use super::app::Tab;
use crate::claude::ListedSession;
use crate::inbox::{Item, OwnTab, SessionStatus, State, Urgency};

/// One entry of the list. The numbers point into the lists of the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    /// A title between the entries.
    Section(String),
    /// What this many entries below it are about. They stay in their section.
    Topic(String, usize),
    /// An item.
    Item(usize),
    /// A session that this app did not start.
    Other(usize),
}

/// Which entries of a tab are listed, and how.
#[derive(Debug, Clone, Copy, Default)]
pub struct View {
    /// Only what came in after this moment.
    pub since: Option<Timestamp>,
    /// The other way round in each section.
    pub is_reversed: bool,
    /// The sections of the inbox say what the items are about, and not how soon they matter.
    pub is_by_topic: bool,
}

impl View {
    /// The order of a tab in words. In Waiting, the longest wait is on top already, and in
    /// Later what comes back first.
    pub fn order_in(self, tab: Tab) -> &'static str {
        match (tab, self.is_reversed) {
            (Tab::Own(_), _) => "The order is yours here: < and > move a task",
            (Tab::Later, false) => "What comes back first is on top",
            (Tab::Later, true) => "What comes back last is on top",
            (Tab::Waiting, true) => "Newest first",
            (_, true) | (Tab::Waiting, false) => "Oldest first",
            (_, false) => "Newest first",
        }
    }
}

/// The section of an item in the inbox that has no topic.
pub const NO_TOPIC: &str = "Everything else";

/// The sections that can't wait.
pub const ASKS_YOU: &str = "Claude asks you";
pub const NOW: &str = "Now";

/// The section in Waiting for items that nobody is known to have.
pub const NOBODY: &str = "Their turn";

/// The entries of a tab, with section titles.
pub fn rows(
    items: &[Item],
    others: &[ListedSession],
    tab: Tab,
    own: &[OwnTab],
    view: View,
    now: &ZonedDateTime,
) -> Vec<Row> {
    if let Tab::Own(index) = tab {
        // The person's order, and nothing that sorts it again.
        let place = |id: &i64| items.iter().position(|item| item.id == *id);
        let listed = own.get(index).into_iter().flat_map(|tab| &tab.items).filter_map(place);
        return listed.filter(|at| items[*at].state == State::Open).map(Row::Item).collect();
    }
    let is_new = |item: &Item| view.since.is_none_or(|since| item.arrived_at > Some(since));
    let holders = if tab == Tab::Waiting { holders(items) } else { Vec::new() };
    let mut entries: Vec<(usize, &str, i64, usize)> = items
        .iter()
        .enumerate()
        // What is new is listed wherever it is.
        .filter(|(_, item)| belongs(item, tab, if view.since.is_some() { &[] } else { own }))
        .filter(|(_, item)| is_new(item))
        .map(|(index, item)| {
            let (rank, section) = match holders.iter().position(|name| *name == item.holder()) {
                Some(rank) => (rank, holders[rank]),
                None => section(item, tab, now),
            };
            let order = order(item, tab);
            (rank, section, if view.is_reversed { -order } else { order }, index)
        })
        .collect();
    entries.sort_unstable();
    if tab == Tab::Inbox && view.is_by_topic {
        return by_topic(items, entries.into_iter().map(|(.., index)| index));
    }

    let mut rows = Vec::new();
    for part in entries.chunk_by(|(one, ..), (other, ..)| one == other) {
        rows.push(Row::Section(part[0].1.to_owned()));
        let part = part.iter().map(|(.., index)| *index);
        // Everywhere else, the order says something of its own.
        if tab == Tab::Inbox {
            push_by_topic(&mut rows, items, part);
        } else {
            rows.extend(part.map(Row::Item));
        }
    }
    if tab == Tab::Sessions && !others.is_empty() {
        rows.push(Row::Section("Elsewhere on this machine".to_owned()));
        rows.extend((0..others.len()).map(Row::Other));
    }
    rows
}

/// Items in any tab that contain every word of a search: first those in the inbox, and among
/// them those that have it in their name.
pub fn search(items: &[Item], words: &str) -> Vec<Row> {
    let words: Vec<_> = words.split_whitespace().map(str::to_lowercase).collect();
    let mut found: Vec<_> = items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| {
            let name = format!("{} {}", item.reference, item.title).to_lowercase();
            let triage = &item.triage;
            let rest = format!(
                "{} {} {} {} {}",
                item.source, item.place, item.from, triage.topic, triage.why
            )
            .to_lowercase();
            let in_messages = |word: &String| {
                item.messages.iter().any(|message| message.text.to_lowercase().contains(word))
            };
            let is_match =
                words.iter().all(|w| name.contains(w) || rest.contains(w) || in_messages(w));
            let in_name = words.iter().all(|word| name.contains(word));
            let is_away = item.state != State::Open;
            is_match.then_some((is_away, !in_name, order(item, Tab::Inbox), index))
        })
        .collect();
    found.sort_unstable();
    found.into_iter().map(|(.., index)| Row::Item(index)).collect()
}

/// The part of a message around the first word that its item was found by, unless the
/// title or the reference already shows that word.
pub fn hit(item: &Item, words: &str) -> Option<String> {
    let title = format!("{} {}", item.reference, item.title).to_lowercase();
    let word =
        words.split_whitespace().map(str::to_lowercase).find(|word| !title.contains(word))?;
    item.messages.iter().rev().find_map(|message| {
        let words: Vec<_> = message.text.split_whitespace().collect();
        let at = words.iter().position(|text| text.to_lowercase().contains(&word))?;
        Some(format!("{}: …{}", message.from, words[at.saturating_sub(3)..].join(" ")))
    })
}

/// Whether an item is listed in a tab.
pub fn belongs(item: &Item, tab: Tab, own: &[OwnTab]) -> bool {
    match tab {
        Tab::Inbox => {
            item.state == State::Open && !own.iter().any(|tab| tab.items.contains(&item.id))
        }
        Tab::Own(index) => {
            item.state == State::Open
                && own.get(index).is_some_and(|it| it.items.contains(&item.id))
        }
        Tab::Waiting => matches!(item.state, State::Waiting { .. }),
        Tab::Later => matches!(item.state, State::Snoozed { .. }),
        Tab::Done => item.is_done(),
        Tab::Sessions => item.session.is_some(),
    }
}

/// The section of an item, and the section's place in the list.
pub fn section(item: &Item, tab: Tab, now: &ZonedDateTime) -> (usize, &'static str) {
    match tab {
        Tab::Inbox | Tab::Own(_) if item.session_asks_you() => (0, ASKS_YOU),
        Tab::Inbox | Tab::Own(_) if !item.needs_me => (5, "Good to know"),
        Tab::Inbox | Tab::Own(_) if item.triage.urgency == Urgency::Now => (1, NOW),
        Tab::Inbox | Tab::Own(_) if item.session_is_your_turn() => (2, "Claude is ready"),
        Tab::Inbox | Tab::Own(_) => match item.triage.urgency {
            Urgency::Later => (4, "Can wait"),
            Urgency::Now | Urgency::Today => (3, "Today"),
        },
        // Those that nobody is known for come after everybody else.
        Tab::Waiting => (usize::MAX, NOBODY),
        Tab::Later => (0, "Comes back"),
        Tab::Done => match item.state {
            State::Done { at } if is_today(at, now) => (0, "Finished today"),
            _ => (1, "Earlier"),
        },
        Tab::Sessions => match item.session.as_ref().map(|session| session.status) {
            Some(SessionStatus::NeedsYou) => (0, "Claude asks you"),
            Some(SessionStatus::YourTurn) => (1, "Claude is ready"),
            Some(SessionStatus::Working | SessionStatus::Starting) => (2, "Working"),
            Some(SessionStatus::Closed) | None => (3, "Closed"),
        },
    }
}

/// Sorts newest first, apart from what comes back first and who waits longest.
fn order(item: &Item, tab: Tab) -> i64 {
    if let (Tab::Sessions, Some(session)) = (tab, &item.session) {
        return -session.last_used().as_millisecond();
    }
    match item.state {
        State::Open => -item.asked_at().as_millisecond(),
        State::Waiting { since } => since.as_millisecond(),
        State::Snoozed { until } => until.as_millisecond(),
        State::Done { at } => -at.as_millisecond(),
    }
}

fn is_today(at: Timestamp, now: &ZonedDateTime) -> bool {
    at.to_zoned_datetime(now.time_zone().clone()).date() == now.date()
}

/// Everybody who has something that the person waits for, the one who has it longest first.
fn holders(items: &[Item]) -> Vec<&str> {
    let mut waiting: Vec<_> = items
        .iter()
        .filter(|item| !item.holder().is_empty())
        .filter_map(|item| match item.state {
            State::Waiting { since } => Some((since, item.holder())),
            _ => None,
        })
        .collect();
    waiting.sort_unstable();
    let mut names = Vec::new();
    for (_, name) in waiting {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names
}

/// Puts the items of a section below each other when they are about the same thing. A group
/// stands where its first item would. One that is alone needs no heading.
fn push_by_topic(rows: &mut Vec<Row>, items: &[Item], part: impl Iterator<Item = usize>) {
    for (topic, group) in groups(items, part) {
        if group.len() > 1 && !topic.is_empty() {
            rows.push(Row::Topic(topic.to_owned(), group.len()));
        }
        rows.extend(group.into_iter().map(Row::Item));
    }
}

/// The whole inbox with a section for each topic, the one with the most urgent item first.
fn by_topic(items: &[Item], sorted: impl Iterator<Item = usize>) -> Vec<Row> {
    let (named, rest): (Vec<_>, Vec<_>) =
        groups(items, sorted).into_iter().partition(|(topic, _)| !topic.is_empty());
    let rest: Vec<_> = rest.into_iter().flat_map(|(_, group)| group).collect();
    let rest = (!rest.is_empty()).then_some((NO_TOPIC, rest));
    let mut rows = Vec::new();
    for (title, group) in named.into_iter().chain(rest) {
        rows.push(Row::Section(title.to_owned()));
        rows.extend(group.into_iter().map(Row::Item));
    }
    rows
}

/// Items by topic, in the order of the first one of each. One without a topic is alone.
fn groups(items: &[Item], part: impl Iterator<Item = usize>) -> Vec<(&str, Vec<usize>)> {
    let mut groups: Vec<(&str, Vec<usize>)> = Vec::new();
    for index in part {
        let topic = items[index].triage.topic.as_str();
        match groups.iter_mut().find(|(name, _)| !topic.is_empty() && is_same_topic(name, topic)) {
            Some((_, group)) => group.push(index),
            None => groups.push((topic, vec![index])),
        }
    }
    groups
}

/// Every topic in use, the one with the most items first.
pub fn topics(items: &[Item]) -> Vec<&str> {
    let mut topics: Vec<(usize, &str)> = Vec::new();
    for item in items.iter().filter(|item| !item.is_done() && !item.triage.topic.is_empty()) {
        match topics.iter_mut().find(|(_, topic)| is_same_topic(topic, &item.triage.topic)) {
            Some((count, _)) => *count += 1,
            None => topics.push((1, &item.triage.topic)),
        }
    }
    topics.sort_by_key(|(count, topic)| (std::cmp::Reverse(*count), *topic));
    topics.into_iter().map(|(_, topic)| topic).collect()
}

/// Claude does not always write a topic the same way twice.
fn is_same_topic(one: &str, other: &str) -> bool {
    one.to_lowercase() == other.to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inbox::Kind;

    fn heading(title: &str) -> Row {
        Row::Section(title.into())
    }

    fn item(title: &str, second: i64, urgency: Urgency) -> Item {
        let at = Timestamp::from_second(second).expect("time");
        let mut item = Item::new("a", title, title, Kind::Mention, at);
        item.triage.urgency = urgency;
        item
    }

    #[test]
    fn a_tab_of_ones_own_keeps_its_order_and_takes_its_items_out_of_the_inbox() {
        let now = jiff::Timestamp::UNIX_EPOCH.to_zoned_datetime(jiff::tz::TimeZone::UTC);
        let items: Vec<_> = (1..=4)
            .map(|id| {
                let mut item = Item::new("a", id.to_string(), "x", Kind::Mention, now.timestamp());
                (item.id, item.needs_me) = (id, true);
                item
            })
            .collect();
        let own = [OwnTab { name: "Release".into(), items: vec![3, 9, 1], words: Vec::new() }];
        let list = |tab, view| rows(&items, &[], tab, &own, view, &now);
        // The item 9 is gone for good, which bothers nobody.
        assert_eq!(list(Tab::Own(0), View::default()), [Row::Item(2), Row::Item(0)]);
        assert_eq!(
            list(Tab::Inbox, View::default())[1..],
            [Row::Item(1), Row::Item(3)],
            "the others stay in the inbox"
        );
    }

    #[test]
    fn the_inbox_starts_with_what_is_urgent() {
        let mut fyi = item("fyi", 9, Urgency::Now);
        fyi.needs_me = false;
        let mut done = item("done", 9, Urgency::Now);
        done.state = State::Done { at: Timestamp::UNIX_EPOCH };
        let items = [
            item("old", 1, Urgency::Today),
            fyi,
            item("new", 5, Urgency::Today),
            item("blocked", 0, Urgency::Now),
            done,
        ];
        let now = "2026-03-02T09:00[UTC]".parse().expect("time");
        assert_eq!(
            rows(&items, &[], Tab::Inbox, &[], View::default(), &now),
            [
                heading("Now"),
                Row::Item(3),
                heading("Today"),
                Row::Item(2),
                Row::Item(0),
                heading("Good to know"),
                Row::Item(1),
            ]
        );
    }

    #[test]
    fn items_about_the_same_thing_stand_together() {
        let about = |title: &str, second, urgency, topic: &str| {
            let mut item = item(title, second, urgency);
            item.triage.topic = topic.into();
            item
        };
        let items = [
            about("a", 9, Urgency::Today, "Checkout"),
            about("b", 8, Urgency::Today, "Photos"),
            about("c", 7, Urgency::Today, "checkout"),
            about("d", 6, Urgency::Today, ""),
            about("e", 5, Urgency::Today, ""),
            about("f", 1, Urgency::Now, "Checkout"),
        ];
        let now = "2026-03-02T09:00[UTC]".parse().expect("time");
        assert_eq!(
            rows(&items, &[], Tab::Inbox, &[], View::default(), &now),
            [
                heading("Now"),
                Row::Item(5),
                heading("Today"),
                Row::Topic("Checkout".into(), 2),
                Row::Item(0),
                Row::Item(2),
                Row::Item(1),
                Row::Item(3),
                Row::Item(4),
            ]
        );
        assert_eq!(topics(&items), ["Checkout", "Photos"]);
        let view = View { is_by_topic: true, ..View::default() };
        assert_eq!(
            rows(&items, &[], Tab::Inbox, &[], view, &now),
            [
                heading("Checkout"),
                Row::Item(5),
                Row::Item(0),
                Row::Item(2),
                heading("Photos"),
                Row::Item(1),
                heading("Everything else"),
                Row::Item(3),
                Row::Item(4),
            ]
        );
    }

    #[test]
    fn a_view_shows_only_news_or_the_oldest_first() {
        let at = |second| Timestamp::from_second(second).ok();
        let mut items = [item("a", 1, Urgency::Today), item("b", 5, Urgency::Today)];
        items[1].arrived_at = at(50);
        let now = "2026-03-02T09:00[UTC]".parse().expect("time");
        let list = |view| rows(&items, &[], Tab::Inbox, &[], view, &now);
        let news = View { since: at(40), ..View::default() };
        assert_eq!(list(news), [heading("Today"), Row::Item(1)]);
        let oldest = View { is_reversed: true, ..View::default() };
        assert_eq!(list(oldest), [heading("Today"), Row::Item(0), Row::Item(1)]);
        assert_eq!(oldest.order_in(Tab::Inbox), "Oldest first");
        assert_eq!(oldest.order_in(Tab::Waiting), "Newest first");
        assert_eq!(View::default().order_in(Tab::Waiting), "Oldest first");
    }

    #[test]
    fn waiting_is_sorted_by_who_has_it() {
        let since = |second| Timestamp::from_second(second).expect("time");
        let waits = |title: &str, name: &str, second| {
            let mut item = item(title, 0, Urgency::Today);
            item.wait_for(name, None, since(second));
            item
        };
        let items =
            [waits("a", "Ana", 9), waits("b", "Tom", 1), waits("c", "Ana", 5), waits("d", "", 0)];
        let now = "2026-03-02T09:00[UTC]".parse().expect("time");
        assert_eq!(
            rows(&items, &[], Tab::Waiting, &[], View::default(), &now),
            [
                heading("Tom"),
                Row::Item(1),
                heading("Ana"),
                Row::Item(2),
                Row::Item(0),
                heading("Their turn"),
                Row::Item(3),
            ]
        );
    }

    #[test]
    fn search_needs_every_word_and_prefers_titles() {
        let mut other = item("Footer", 9, Urgency::Now);
        other.triage.why = "Sam asks about the header".into();
        let items = [other, item("Sticky header", 1, Urgency::Now)];
        assert_eq!(search(&items, "HEADER"), [Row::Item(1), Row::Item(0)]);
        assert_eq!(search(&items, "header sam"), [Row::Item(0)]);
        assert!(search(&items, "header xyz").is_empty());
        assert_eq!(hit(&items[1], "sticky"), None);
    }

    #[test]
    fn search_lists_what_is_finished_last() {
        let mut done = item("Header", 9, Urgency::Now);
        done.state = State::Done { at: Timestamp::UNIX_EPOCH };
        let mut other = item("Footer", 1, Urgency::Now);
        other.triage.why = "Sam asks about the header".into();
        assert_eq!(search(&[done, other], "header"), [Row::Item(1), Row::Item(0)]);
    }
}
