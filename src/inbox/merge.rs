//! Decides what a new finding does to an item that is already in the inbox.
//!
//! This is the heart of the app and has no side effects, so every rule has a test.

use jiff::SignedDuration;

use super::item::{Draft, DraftOrigin, Item, Message, Person, PullRequest, State, Step, Triage};
use crate::text;

/// Messages kept per item. Older ones stay in the other app.
const MAX_MESSAGES: usize = 20;

/// Claude copies times by hand, so the same message can come back a little off.
const CLOCK_SLACK: SignedDuration = SignedDuration::from_mins(2);

/// Characters of a message that is more than "ok, thanks".
const LONG_TEXT: usize = 24;

/// Who a reply is from that this app sent, until the other app is read again and says it
/// in its own words.
pub const SENT_FROM_HERE: &str = "You";

/// What a finding changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// Not seen before.
    New,
    /// It was waiting, snoozed or done, and now needs the person again.
    Reopened,
    /// It was open already, and somebody wrote something new.
    News,
    /// Something else is different.
    Updated,
    /// Nothing is different.
    Unchanged,
}

/// Combines what is known with what a check found.
///
/// The person's own work always wins: ticked steps, their draft, the session, a snooze
/// and "done" survive, unless somebody wrote something new.
pub fn merge(known: Option<Item>, mut found: Item) -> (Item, Change) {
    let Some(known) = known else {
        let state = turn(&found).unwrap_or_else(|| found.state.clone());
        let newest = found.newest();
        if let Some(draft) = &mut found.draft {
            draft.knows_until = newest;
        }
        return (Item { state, ..found }, Change::New);
    };

    let messages = join_messages(&known.messages, &found.messages);
    let newest = messages.iter().filter(|it| !it.mine).map(|it| it.at).max().unwrap_or_default();
    let has_news = newest > known.newest();
    let has_replied = messages.last().is_some_and(|last| {
        last.mine && !known.messages.iter().any(|message| is_same(message, last))
    });

    let mut item = Item {
        title: found.title,
        kind: found.kind,
        status: or_known(found.status, &known.status),
        due: found.due,
        needs_me: found.needs_me || (known.needs_me && known.own_urgency.is_some() && !has_news),
        reference: or_known(found.reference, &known.reference),
        url: or_known(found.url, &known.url),
        place: or_known(found.place, &known.place),
        from: or_known(found.from, &known.from),
        people: join_people(&known.people, found.people),
        pull_requests: join_pulls(&known.pull_requests, found.pull_requests),
        triage: Triage {
            // An item that changes its group with every check cannot be found again.
            topic: or_known(known.triage.topic.clone(), &found.triage.topic),
            steps: join_steps(&known.triage.steps, &found.triage.steps),
            // The person knew the messages when they decided, but not the new ones.
            urgency: known.own_urgency.filter(|_| !has_news).unwrap_or(found.triage.urgency),
            ..found.triage
        },
        draft: match known.draft.clone() {
            // What the person wrote or asked for is never thrown away.
            Some(draft) if draft.origin != DraftOrigin::Check || !has_news => Some(draft),
            // When they wrote last, there is nothing to answer.
            old if messages.last().is_some_and(|last| last.mine) => old,
            old => found.draft.map(|draft| Draft { knows_until: newest, ..draft }).or(old),
        },
        messages,
        active_at: known.active_at.max(found.active_at),
        seen_at: found.seen_at.or(known.seen_at),
        stays_open: known.stays_open && !has_news,
        own_urgency: known.own_urgency.filter(|_| !has_news),
        ..known.clone()
    };

    // It is still kept up to date, so it is true once the person wants it back.
    if known.is_muted {
        if has_news && let Some(message) = item.last_from_others() {
            let text = text::truncate(&text::single_line(&message.text), 120);
            item.note = format!("Muted. {}: {text}", message.from);
        }
        item.unread = false;
        let is_same = item == Item { seen_at: item.seen_at, unread: false, ..known };
        return (item, if is_same { Change::Unchanged } else { Change::Updated });
    }

    // Somebody may have written, and the person answered already in the other app.
    let reply = if has_replied { turn(&item) } else { None };
    if has_news && reply.is_none() {
        if let Some(message) = item.last_from_others() {
            let text = text::truncate(&text::single_line(&message.text), 120);
            item.note = format!("{}: {text}", message.from);
        }
        item.unread = true;
        item.state = State::Open;
        item.is_over_in_app = false;
        let was_open = known.state == State::Open;
        return (item, if was_open { Change::News } else { Change::Reopened });
    }
    if has_replied {
        // The other app shows what was posted, so there is nothing to doubt any more.
        item.may_be_sent = false;
    }
    if item.state == State::Open
        && let Some(state) = reply
    {
        item.note = "You replied".into();
        item.waits_on.clear();
        item.follow_up_at = None;
        item.state = state;
    }
    // That somebody looked is no change.
    let is_unchanged = item == Item { seen_at: item.seen_at, ..known };
    let change = if is_unchanged { Change::Unchanged } else { Change::Updated };
    (item, change)
}

/// Where an item goes when the person wrote last and nothing else is left for them to do.
fn turn(item: &Item) -> Option<State> {
    let last = item.messages.last()?;
    if !last.mine || !item.is_settled_by_reply() {
        return None;
    }
    Some(if item.triage.settled {
        State::Done { at: last.at }
    } else {
        State::Waiting { since: last.at }
    })
}

/// A check leaves out what it did not see, so an empty text says nothing.
fn or_known(found: String, known: &str) -> String {
    if found.is_empty() { known.to_owned() } else { found }
}

/// Nobody who is known gets another ID, or a mention could reach somebody else.
fn join_people(known: &[Person], found: Vec<Person>) -> Vec<Person> {
    let mut all = known.to_vec();
    for person in found {
        if !all.iter().any(|old| old.id == person.id) {
            all.push(person);
        }
    }
    all
}

/// The state of a pull request comes from GitHub and not from a check.
fn join_pulls(known: &[PullRequest], found: Vec<PullRequest>) -> Vec<PullRequest> {
    let mut all = known.to_vec();
    for pull in found {
        if !all.iter().any(|old| old.url == pull.url) {
            all.push(pull);
        }
    }
    all
}

/// Both lists together, oldest first and without repeats.
fn join_messages(known: &[Message], found: &[Message]) -> Vec<Message> {
    let mut all = known.to_vec();
    for message in found {
        match all.iter_mut().find(|old| is_same(old, message)) {
            // The text may have been edited, but the first time we saw is the one we keep.
            Some(old) => *old = Message { at: old.at, ..message.clone() },
            None => all.push(message.clone()),
        }
    }
    all.sort_by_key(|message| message.at);
    all.drain(..all.len().saturating_sub(MAX_MESSAGES));
    all
}

/// Whether two readings are the same message.
fn is_same(old: &Message, new: &Message) -> bool {
    let apart = new.at.duration_since(old.at).abs();
    if old.mine && new.mine && old.from == SENT_FROM_HERE && apart <= CLOCK_SLACK {
        return true;
    }
    // Nobody writes the same long sentence twice a day. A time that is off by hours comes
    // from another time zone.
    let is_long = new.text.chars().count() >= LONG_TEXT;
    let slack = if is_long { SignedDuration::from_hours(24) } else { CLOCK_SLACK };
    old.from == new.from && (apart.is_zero() || (apart <= slack && old.text == new.text))
}

/// The new breakdown, with ticks kept and finished steps on top.
fn join_steps(known: &[Step], found: &[Step]) -> Vec<Step> {
    if found.is_empty() {
        return known.to_vec();
    }
    let is_done = |step: &Step| known.iter().any(|old| old.done && old.text == step.text);
    known
        .iter()
        .filter(|old| old.done && !found.iter().any(|step| step.text == old.text))
        .cloned()
        .chain(found.iter().map(|step| Step { done: step.done || is_done(step), ..step.clone() }))
        .collect()
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;

    use super::super::item::Kind;
    use super::super::item::{Draft, Session, SessionStatus};
    use super::*;

    fn time(second: i64) -> Timestamp {
        Timestamp::from_second(second).expect("test time")
    }

    fn message(from: &str, second: i64) -> Message {
        Message {
            from: from.into(),
            at: time(second),
            text: format!("{from} at {second}"),
            mine: from == "me",
            asks_me: from != "me",
        }
    }

    fn found(messages: &[Message]) -> Item {
        Item {
            messages: messages.to_vec(),
            ..Item::new("clickup", "1", "Header", Kind::Mention, time(0))
        }
    }

    fn merged(known: Item, messages: &[Message]) -> (Item, Change) {
        merge(Some(known), found(messages))
    }

    #[test]
    fn a_new_item_can_be_put_away_already() {
        let until = time(99);
        let (item, _) = merge(None, Item { state: State::Snoozed { until }, ..found(&[]) });
        assert_eq!(item.state, State::Snoozed { until });
    }

    #[test]
    fn a_new_question_opens() {
        let (item, change) = merge(None, found(&[message("sam", 1)]));
        assert_eq!((item.state, change), (State::Open, Change::New));
    }

    #[test]
    fn answering_in_the_other_app_moves_it_to_waiting() {
        let (item, _) = merged(found(&[message("sam", 1)]), &[message("me", 2)]);
        assert_eq!(item.state, State::Waiting { since: time(2) });
        assert_eq!(item.note, "You replied");
    }

    #[test]
    fn answering_does_not_finish_assigned_work() {
        let known = Item { kind: Kind::Assigned, ..found(&[message("sam", 1)]) };
        let update = Item { kind: Kind::Assigned, ..found(&[message("me", 2)]) };
        assert_eq!(merge(Some(known), update).0.state, State::Open);
    }

    #[test]
    fn a_new_message_reopens_waiting_snoozed_and_done() {
        for state in [
            State::Waiting { since: time(1) },
            State::Snoozed { until: time(900) },
            State::Done { at: time(1) },
        ] {
            let known = Item { state, unread: false, ..found(&[message("sam", 1)]) };
            let (item, change) = merged(known, &[message("sam", 1), message("kim", 5)]);
            assert_eq!((item.state, change), (State::Open, Change::Reopened));
            assert_eq!(item.note, "kim: kim at 5");
            assert!(item.unread);
        }
    }

    #[test]
    fn a_question_that_was_answered_elsewhere_stays_away() {
        let known =
            Item { state: State::Waiting { since: time(1) }, ..found(&[message("sam", 1)]) };
        let (item, change) = merged(known, &[message("kim", 5), message("me", 6)]);
        assert_eq!((item.state, change), (State::Waiting { since: time(1) }, Change::Updated));
        let (item, _) = merged(found(&[message("sam", 1)]), &[message("kim", 5), message("me", 6)]);
        assert_eq!(item.state, State::Waiting { since: time(6) });
    }

    #[test]
    fn an_answer_without_a_status_keeps_the_last_one() {
        let known = Item { status: "deployed".into(), ..found(&[message("sam", 1)]) };
        let (item, change) = merged(known, &[message("sam", 1)]);
        assert_eq!((item.status.as_str(), change), ("deployed", Change::Unchanged));
    }

    #[test]
    fn an_item_that_is_kept_open_stays_open() {
        let known = found(&[message("sam", 1), message("me", 2)]);
        let (item, change) = merged(known, &[message("sam", 1), message("me", 2)]);
        assert_eq!((item.state, change), (State::Open, Change::Unchanged));
    }

    #[test]
    fn an_answer_that_settles_it_finishes_it() {
        let mut update = found(&[message("sam", 1), message("me", 2)]);
        update.triage.settled = true;
        let (item, _) = merge(Some(found(&[message("sam", 1)])), update);
        assert_eq!(item.state, State::Done { at: time(2) });
    }

    #[test]
    fn what_a_check_leaves_out_is_kept() {
        let mut known = found(&[message("sam", 1)]);
        known.url = "https://example.com".into();
        known.people = vec![Person { name: "Sam".into(), id: "7".into() }];
        let (item, change) = merge(Some(known.clone()), found(&[message("sam", 1)]));
        assert_eq!((item, change), (known, Change::Unchanged));
    }

    #[test]
    fn a_wrong_time_zone_is_not_news() {
        let text = "Can you look at the header before the demo?";
        let asked = |second| Message { text: text.into(), ..message("sam", second) };
        let known = Item { state: State::Done { at: time(3) }, ..found(&[asked(1)]) };
        let (item, change) = merged(known, &[asked(7200)]);
        assert_eq!((item.messages.len(), change), (1, Change::Unchanged));
    }

    #[test]
    fn no_draft_after_the_last_word() {
        let mut update = found(&[message("sam", 1), message("me", 2)]);
        let draft =
            Draft { text: "again".into(), origin: DraftOrigin::Check, knows_until: time(5) };
        update.draft = Some(draft);
        assert_eq!(merge(Some(found(&[message("sam", 1)])), update).0.draft, None);
    }

    #[test]
    fn a_reply_from_here_is_recognised_later() {
        let sent = Message { from: SENT_FROM_HERE.into(), mine: true, ..message("me", 100) };
        let read = Message { text: "[@Sam](#1) ok".into(), ..message("me", 130) };
        let (item, _) = merged(found(&[sent]), std::slice::from_ref(&read));
        assert_eq!(item.messages.len(), 1);
        let (item, _) = merged(found(&[read]), &[message("me", 140)]);
        assert_eq!(item.messages.len(), 2, "two quick messages from the other app");
    }

    #[test]
    fn a_new_message_on_an_open_item_is_news() {
        let (item, change) = merged(found(&[message("sam", 1)]), &[message("sam", 5)]);
        assert_eq!((change, item.note.as_str()), (Change::News, "sam: sam at 5"));
    }

    #[test]
    fn seeing_the_same_thing_again_changes_nothing() {
        let known = Item {
            state: State::Done { at: time(3) },
            unread: false,
            ..found(&[message("sam", 1)])
        };
        let (item, change) = merged(known.clone(), &[message("sam", 1)]);
        assert_eq!((item, change), (known, Change::Unchanged));
    }

    #[test]
    fn a_muted_item_stays_away_whatever_is_written() {
        let mut known = found(&[message("sam", 1)]);
        (known.is_muted, known.state) = (true, State::Done { at: time(3) });
        let (item, change) = merged(known, &[message("sam", 5)]);
        assert_eq!(
            (item.state, item.unread, change),
            (State::Done { at: time(3) }, false, Change::Updated)
        );
        assert_eq!(item.messages.len(), 2, "it still knows what was written");
    }

    #[test]
    fn the_persons_own_urgency_stays_until_there_is_news() {
        let mut known = found(&[message("sam", 1)]);
        known.shift_urgency(true);
        let (item, _) = merged(known.clone(), &[message("sam", 1)]);
        assert_eq!(item.triage.urgency, known.triage.urgency);
        let (item, _) = merged(known, &[message("sam", 5)]);
        assert_eq!(item.own_urgency, None);
        assert_eq!(item.triage.urgency, found(&[]).triage.urgency);
    }

    #[test]
    fn my_own_message_does_not_reopen_done() {
        let known = Item { state: State::Done { at: time(3) }, ..found(&[message("sam", 1)]) };
        let (item, _) = merged(known, &[message("me", 9)]);
        assert_eq!(item.state, State::Done { at: time(3) });
    }

    #[test]
    fn a_hand_written_draft_is_never_replaced() {
        let draft = |origin| Draft { text: "mine".into(), origin, knows_until: time(1) };
        let newer =
            Draft { text: "newer".into(), origin: DraftOrigin::Check, knows_until: time(5) };
        for (origin, expected) in [
            (DraftOrigin::You, "mine"),
            (DraftOrigin::Session, "mine"),
            (DraftOrigin::Wish, "mine"),
            (DraftOrigin::Check, "newer"),
        ] {
            let known = Item { draft: Some(draft(origin)), ..found(&[message("sam", 1)]) };
            let update = Item { draft: Some(newer.clone()), ..found(&[message("sam", 5)]) };
            let (item, _) = merge(Some(known), update);
            assert_eq!(item.draft.expect("a draft").text, expected);
        }
    }

    #[test]
    fn ticks_and_the_session_survive_a_new_breakdown() {
        let step = |text: &str, done| Step { text: text.into(), done };
        let mut known = found(&[message("sam", 1)]);
        known.triage.steps = vec![step("read", true), step("fix", true), step("old", false)];
        known.session = Some(Session {
            status: SessionStatus::Closed,
            ..Session::new("s".into(), "/work".into(), time(0))
        });
        let mut update = found(&[message("sam", 1)]);
        update.triage.steps = vec![step("fix", false), step("deploy", false)];

        let (item, _) = merge(Some(known.clone()), update);
        let expected = [step("read", true), step("fix", true), step("deploy", false)];
        assert_eq!(item.triage.steps, expected);
        assert_eq!(item.session, known.session);
    }

    #[test]
    fn an_edited_message_replaces_the_old_text() {
        let edited = Message { text: "edited".into(), ..message("sam", 1) };
        let (item, _) = merged(found(&[message("sam", 1)]), std::slice::from_ref(&edited));
        assert_eq!(item.messages, [edited]);
    }

    #[test]
    fn a_time_that_is_a_little_off_is_not_news() {
        let known = Item { state: State::Done { at: time(3) }, ..found(&[message("sam", 1)]) };
        let rounded = Message { at: time(60), ..message("sam", 1) };
        let (item, change) = merged(known, std::slice::from_ref(&rounded));
        assert_eq!((item.messages.len(), change), (1, Change::Unchanged));

        let next_day = Message { at: time(90_000), ..rounded };
        assert_eq!(merged(item, &[next_day]).1, Change::Reopened, "asked again");
    }

    #[test]
    fn long_threads_keep_the_newest_messages() {
        let many: Vec<_> = (0..50).map(|second| message("sam", second)).collect();
        let (item, _) = merged(found(&[]), &many);
        assert_eq!(item.messages.len(), MAX_MESSAGES);
        assert_eq!(item.messages.last(), many.last());
    }
}
