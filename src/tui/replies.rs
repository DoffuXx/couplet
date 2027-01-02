//! Writing, checking and sending replies.

use std::time::Instant;

use jiff::Timestamp;

use super::app::{App, Jump, Request, Target, Work};
use super::dialog::{Dialog, Purpose, SendChoice, SendDialog};
use super::undo::Undo;
use crate::clock;
use crate::connector::{Connector, OutgoingReply};
use crate::engine;
use crate::error::{Error, Result};
use crate::inbox::{
    Draft, DraftOrigin, Item, LogKind, Message, SENT_FROM_HERE, SentReply, State, promise,
};
use crate::text;

impl App {
    /// Whether this item can have a reply that was not sent yet, or why not.
    fn can_reply(&mut self, item: &Item) -> bool {
        let Some(reason) = self.no_reply_reason(item) else {
            return true;
        };
        // A line at the bottom is seen too late: the words that follow would act on the
        // inbox. This takes them.
        self.dialog = Some(Dialog::notice(reason));
        false
    }

    fn no_reply_reason(&self, item: &Item) -> Option<String> {
        if self.workspace.reply_rules(item).is_none() {
            let place =
                if item.url.is_empty() { "" } else { ". Esc, then o opens it in the browser" };
            return Some(format!("This item has no place for a reply{place}"));
        }
        if let Some(since) = item.sending_since {
            return Some(if self.busy.contains_key(&item.id) {
                "Its reply is on the way".into()
            } else {
                let until = since + engine::lost_after(&self.workspace.config);
                let until = clock::moment(until, &self.now);
                format!("Another window sends its reply. If that window is gone, try again {until}")
            });
        }
        let is_drafting = self.busy.get(&item.id) == Some(&Work::Drafting);
        is_drafting.then(|| "Claude is still writing its reply".into())
    }

    pub(super) fn edit(&mut self, item: &Item) {
        if self.can_reply(item) {
            self.request = Some(Request::Edit(item.id));
        }
    }

    pub(super) fn ask_wish(&mut self, item: &Item) {
        if self.can_reply(item) {
            self.ask(Purpose::Wish(item.id), "");
        }
    }

    /// Hands rough words to Claude. A quick reply is ready as it is, so it goes straight to the
    /// question whether to send it.
    pub(super) fn write_wish(&mut self, item_id: i64, wish: &str) -> Result<()> {
        // Not from the list on the screen, which can be half a second old.
        let Some(item) = self.workspace.store.item(item_id)? else {
            return Ok(());
        };
        if item.quick_replies().iter().any(|reply| reply == wish) {
            return self.use_own_words(item_id, wish);
        }
        if text::has_secret(wish) {
            self.kept_words.insert(Purpose::Wish(item_id), wish.to_owned());
            let text = "That looks like a password, so Claude was not told. e writes it yourself";
            self.dialog = Some(Dialog::Notice { text: text.into(), keys: "e" });
            return Ok(());
        }
        self.jobs.draft(&self.workspace, item, wish.to_owned())?;
        self.busy.insert(item_id, Work::Drafting);
        self.undo_at.insert(item_id, self.undo.len());
        Ok(())
    }

    /// Takes words as they are, and asks whether to send them.
    pub(super) fn use_own_words(&mut self, item_id: i64, words: &str) -> Result<()> {
        let Some(item) = self.workspace.store.item(item_id)? else { return Ok(()) };
        self.save_draft(item_id, words.to_owned(), DraftOrigin::You, item.newest())?;
        self.item_by_id(item_id).cloned().map_or(Ok(()), |item| self.confirm_send(&item))
    }

    /// Closes the box that said why a key did nothing, once the reason is gone.
    fn close_notice(&mut self) {
        self.dialog.take_if(|dialog| matches!(dialog, Dialog::Notice { .. }));
    }

    pub(super) fn finish_draft(
        &mut self,
        item_id: i64,
        wish: &str,
        newest: Timestamp,
        result: Result<String>,
    ) -> Result<()> {
        self.busy.remove(&item_id);
        self.close_notice();
        if result.is_err() {
            // The words go back into the field, so nobody has to type them again.
            if self.dialog.is_none() {
                self.ask(Purpose::Wish(item_id), wish);
            } else {
                self.kept_words.insert(Purpose::Wish(item_id), wish.to_owned());
            }
        }
        let text = result?;
        let after = Some(Draft { text, origin: DraftOrigin::Wish, knows_until: newest });
        let before = self.replace_draft(item_id, after.clone())?;
        let at = self.undo_at.remove(&item_id).unwrap_or(usize::MAX);
        self.remember_below(
            Undo::Draft { item_id, before, after, wish: Some(wish.to_owned()) },
            at,
        );
        self.reload()?;
        let Some(item) = self.item_by_id(item_id) else { return Ok(()) };
        let name = item.short_name();
        let place = match item.state {
            State::Open => "",
            State::Waiting { .. } => ", which is in Waiting now",
            State::Snoozed { .. } => ", which is in Later now",
            State::Done { .. } => ", which is in Done now",
        };
        // Only for the item that `s` would really open.
        if self.selected == Some(Target::Item(item_id)) {
            self.jump = Some(Jump::Reply);
            self.say(format!("Reply ready for {name}{place}. s shows it before it is sent"));
        } else {
            self.say(format!("Reply ready for {name}{place}"));
        }
        Ok(())
    }

    /// Puts another reply in place, and returns the one before.
    fn replace_draft(&mut self, item_id: i64, draft: Option<Draft>) -> Result<Option<Draft>> {
        let mut before = None;
        self.workspace.store.change(item_id, |item| {
            before = std::mem::replace(&mut item.draft, draft);
        })?;
        Ok(before)
    }

    /// Keeps a reply that the person wrote or asked for. An empty one removes it.
    ///
    /// `newest` is the time of the newest message that its writer knew.
    pub(super) fn save_draft(
        &mut self,
        item_id: i64,
        text: String,
        origin: DraftOrigin,
        newest: Timestamp,
    ) -> Result<()> {
        let is_empty = text.is_empty();
        let after = (!is_empty).then_some(Draft { text, origin, knows_until: newest });
        let before = self.replace_draft(item_id, after.clone())?;
        self.remember(Undo::Draft { item_id, before, after, wish: None });
        if is_empty {
            self.say("The reply is gone. Press u to undo");
        }
        self.reload()
    }

    /// Notes that the person saw the conversation again, and left the reply as it was.
    pub(super) fn approve_draft(&mut self, item_id: i64, newest: Timestamp) -> Result<()> {
        self.workspace.store.change(item_id, |item| {
            if let Some(draft) = &mut item.draft {
                draft.knows_until = draft.knows_until.max(newest);
            }
        })?;
        self.reload()
    }

    /// Shows the exact reply once more.
    pub(super) fn confirm_send(&mut self, item: &Item) -> Result<()> {
        let reason = self.no_reply_reason(item);
        if self.busy.get(&item.id) == Some(&Work::Sending) {
            // The line that says how it went must not be covered.
            self.say(reason.unwrap_or_default());
        } else if let Some(reason) = reason {
            self.dialog = Some(Dialog::notice(reason));
        } else if !self.workspace.config.send {
            let reason = "Sending is off in config.toml. y copies the reply";
            self.dialog = Some(Dialog::Notice { text: reason.into(), keys: "y" });
        } else if let Some(dialog) = self.send_dialog(item)? {
            self.dialog = Some(Dialog::Send(Box::new(dialog)));
        } else {
            let is_answered = item.messages.last().is_some_and(|message| message.mine);
            let start = if is_answered { "You answered already" } else { "No reply yet" };
            let text = format!("{start}. Press w and say what you mean, or e to write it");
            self.dialog = Some(Dialog::Notice { text, keys: "we" });
        }
        Ok(())
    }

    fn send_dialog(&self, item: &Item) -> Result<Option<SendDialog>> {
        let (Some(draft), Some((connector, rules))) =
            (&item.draft, self.workspace.reply_rules(item))
        else {
            return Ok(None);
        };
        let reply = rules.prepare(item, &draft.text).map_err(Error::Other)?;
        let is_risky = !item.triage.warning.is_empty()
            || text::has_secret(&draft.text)
            || item.draft_is_stale()
            || item.may_be_sent;
        let morning = self.workspace.config.morning;
        let promise = promise(&draft.text, &self.now, morning);
        let likely = SendChoice::likely(item, &draft.text);
        let choice = match promise {
            _ if is_risky => SendChoice::EDIT,
            // Any other time is only offered.
            Some(promise) if promise.is_mine => SendChoice::ALL.len(),
            _ => likely,
        };
        Ok(Some(SendDialog {
            item_id: item.id,
            target: target(connector, item),
            title: item.title.clone(),
            opened: Instant::now(),
            alert: None,
            warnings: warnings(item, &reply, &draft.text),
            facts: facts(item, self.now.timestamp()),
            text: draft.text.clone(),
            newest: item.newest(),
            address: address(connector, item),
            reply,
            remind_at: promise.map(|promise| promise.remind_at),
            choice,
            width: 0,
            scroll: 0,
        }))
    }

    /// Keeps an open send dialog true. When it has to warn of something new, or the words
    /// changed, the mark jumps away from sending, because Enter may already be on its way.
    pub(super) fn refresh_send_dialog(&mut self) {
        let Some(Dialog::Send(mut old)) = self.dialog.take_if(|it| matches!(it, Dialog::Send(_)))
        else {
            return;
        };
        let item = self.item_by_id(old.item_id).filter(|item| item.sending_since.is_none());
        let Some(Ok(Some(new))) = item.map(|item| self.send_dialog(item)) else {
            self.say("The reply is sent or gone");
            return;
        };
        let is_same = (&new.text, &new.reply) == (&old.text, &old.reply);
        let has_new_warning = new.warnings.iter().any(|it| !old.warnings.contains(it));
        let has_news = new.newest > old.newest;
        if !is_same || has_new_warning || has_news {
            old.choice = SendChoice::EDIT;
        }
        let alert = if !is_same {
            Some("The reply was written again just now. Read it before you send it")
        } else if has_news {
            // The warning may read the same as the one before, so this says it is another.
            Some("A new message came in just now. Look at it before you send this")
        } else {
            old.alert
        };
        *old = SendDialog {
            choice: old.choice.min(new.choices().len() - 1),
            alert,
            width: old.width,
            scroll: if is_same { old.scroll } else { 0 },
            ..new
        };
        self.dialog = Some(Dialog::Send(old));
    }

    pub(super) fn send(&mut self, dialog: Box<SendDialog>, then: SendChoice) -> Result<()> {
        let mut claim = Err("This item is gone");
        let item = self.workspace.store.change(dialog.item_id, |item| {
            let is_warned = |warning| dialog.warnings.contains(warning);
            claim = if warnings(item, &dialog.reply, &dialog.text).iter().all(is_warned)
                && !item.has_news_since(dialog.newest)
            {
                item.claim_reply(&dialog.text, Timestamp::now())
            } else {
                Err("Something new came in. Look again before you send it")
            };
        })?;
        if let Err(reason) = claim {
            self.dialog = Some(Dialog::Send(dialog));
            self.reload()?;
            return Err(Error::other(reason));
        }
        let Some(item) = item else { return Ok(()) };
        let item_id = item.id;
        let started = self.jobs.send(&self.workspace, item, dialog.reply, dialog.text, then);
        if started.is_ok() {
            self.busy.insert(item_id, Work::Sending);
        } else {
            self.workspace.store.change(item_id, |item| item.sending_since = None)?;
        }
        self.reload()?;
        started
    }

    pub(super) fn finish_send(
        &mut self,
        item_id: i64,
        text: &str,
        then: SendChoice,
        newest: Timestamp,
        result: Result<()>,
    ) -> Result<()> {
        self.busy.remove(&item_id);
        if let Err(error) = result {
            let is_unsure = matches!(error, Error::SendUnconfirmed | Error::SentPastGuard);
            self.workspace.store.change(item_id, |item| {
                if is_unsure {
                    item.lose_reply();
                } else {
                    item.sending_since = None;
                    item.note = "Your reply was not sent".into();
                }
            })?;
            self.reload()?;
            return Err(error);
        }
        let now = Timestamp::now();
        let item = self.workspace.store.change(item_id, |item| {
            settle(item, text, then, newest, now);
        })?;
        if let Some(item) = item {
            let (target, address) = match self.workspace.connector_of(&item) {
                Some(connector) => (target(connector, &item), address(connector, &item)),
                None => (item.name().to_owned(), item.external_id.clone()),
            };
            self.workspace.store.record_sent(&SentReply {
                at: now,
                item_id,
                target: target.clone(),
                address,
                text: text.to_owned(),
                url: item.url.clone(),
            })?;
            self.workspace.store.log(LogKind::Replied, &item, now)?;
            if item.is_done() {
                self.workspace.store.log(LogKind::Done, &item, now)?;
            }
            // Another version of these words would bring nothing back.
            self.keep_steps(
                |step| !matches!(step, Undo::Draft { item_id: id, .. } if *id == item_id),
            );
            self.remember(Undo::Sent { item_id, name: item.name().to_owned() });
            let and =
                if item.has_news_since(newest) { ". Meanwhile somebody wrote again" } else { "" };
            let now = match item.state {
                State::Open => "It stays in the inbox",
                State::Waiting { .. } => "It is in Waiting now",
                State::Snoozed { until } => {
                    &format!("It comes back {}", clock::moment(until, &self.now))
                }
                State::Done { .. } => "It is in Done now",
            };
            self.say(format!("Sent to {target}. {now}{and}"));
        }
        self.reload()
    }
}

/// What a reply that arrived does to its item.
///
/// Somebody may have written while it was on its way, after `newest`. Then the choice was
/// made without knowing that, and the item stays in the inbox.
fn settle(item: &mut Item, text: &str, then: SendChoice, newest: Timestamp, now: Timestamp) {
    let has_news = item.has_news_since(newest);
    item.sending_since = None;
    item.may_be_sent = false;
    item.messages.push(Message {
        from: SENT_FROM_HERE.into(),
        at: now,
        text: text.to_owned(),
        mine: true,
        asks_me: false,
    });
    // A newer draft may have been written while this one was on its way.
    item.draft.take_if(|draft| draft.text == text);
    if has_news {
        item.state = State::Open;
        return;
    }
    item.note = match item.addressee(text) {
        "" => "You replied".into(),
        name => format!("You replied to {name}"),
    };
    // Whoever still has work here may only have said that they will answer.
    if !matches!(then, SendChoice::Keep | SendChoice::Remind(_)) {
        item.tick_answer();
    }
    item.triage.replies.clear();
    let had_it = item.handed_to().map(str::to_owned);
    // A few words that name nobody don't take the item from whoever has it.
    let name = item.addressee(text);
    if item.waits_on.is_empty() || name != item.from || text.contains(name) {
        item.waits_on = name.to_owned();
    }
    item.state = match then {
        SendChoice::Wait => State::Waiting { since: now },
        SendChoice::Finish => State::Done { at: now },
        SendChoice::Keep | SendChoice::Edit => State::Open,
        SendChoice::Remind(until) => State::Snoozed { until },
    };
    // The day to ask again belongs to whoever has it.
    if item.handed_to() != had_it.as_deref() {
        item.follow_up_at = None;
    }
    if let SendChoice::Remind(at) = then {
        item.follow_up_at = Some(at);
        // Their own words say best what it is about.
        item.note = format!("You wrote: {}", text::truncate(&text::single_line(text), QUOTE_CHARS));
    }
}

/// Where a reply goes, in words: `ClickUp WEB-142` or `Slack #bike-shop`.
fn target(connector: &Connector, item: &Item) -> String {
    let place = if item.reference.is_empty() { &item.place } else { &item.reference };
    format!("{} {place}", connector.label).trim_end().to_owned()
}

/// The place in the app, as the app names it.
fn address(connector: &Connector, item: &Item) -> String {
    format!("{} ID {}", connector.label, item.external_id)
}

/// Characters of a message that a warning quotes.
const QUOTE_CHARS: usize = 160;

/// What the person should know before the reply leaves.
fn warnings(item: &Item, reply: &OutgoingReply, text: &str) -> Vec<String> {
    let mut warnings = Vec::new();
    if !item.triage.warning.is_empty() {
        warnings.push(item.triage.warning.clone());
    }
    if text::has_secret(text) {
        warnings.push("It looks like this holds a password or a key".into());
    }
    if item.may_be_sent {
        warnings.push("The last try may have worked. Look at the conversation first".into());
    }
    if item.draft_is_stale()
        && let Some(message) = item.last_from_others()
    {
        let words = text::truncate(&text::single_line(&message.text), QUOTE_CHARS);
        warnings.push(format!("This reply does not know what {} wrote: {words}", message.from));
    }
    if let Some(name) = item.handed_to().filter(|name| !text.contains(name)) {
        warnings.push(format!("{name} has it now, and this reply does not name them"));
    }
    for added in &reply.added {
        warnings.push(format!("The app file adds {added}, whatever this dialog says"));
    }
    if reply.is_for_everyone {
        warnings.push("It goes to the whole channel, not into a thread".into());
    }
    if !reply.broadcasts.is_empty() {
        warnings.push(format!("{} can notify the whole channel", reply.broadcasts.join(" and ")));
    }
    for name in &reply.plain_mentions {
        warnings.push(format!(
            "@{name} notifies nobody. Only whoever wrote in this conversation can be mentioned, with the name as it stands there and a comma after it"
        ));
    }
    warnings
}

/// The newest pull requests that the dialog names. More would push the reply away.
const MAX_FACTS: usize = 3;

/// Facts that a reply can contradict by accident: a newer message, or "it's live" while the
/// pull request is still open.
fn facts(item: &Item, now: Timestamp) -> Vec<String> {
    let last = item.last_from_others().map(|message| {
        let words = text::truncate(&text::single_line(&message.text), QUOTE_CHARS);
        format!("{}, {}: {words}", message.from, clock::ago(message.at, now))
    });
    let pulls = item
        .pull_requests
        .iter()
        .rev()
        .take(MAX_FACTS)
        .map(|pull| format!("{} is {}", pull.full_label(), pull.state.label()));
    last.into_iter().chain(pulls).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inbox::Kind;

    #[test]
    fn a_reply_that_got_old_is_noticed() {
        let at = |second| Timestamp::from_second(second).expect("time");
        let mut item = Item::new("slack", "1", "Title", Kind::Mention, at(0));
        item.draft =
            Some(Draft { text: "ok".into(), origin: DraftOrigin::Check, knows_until: at(5) });
        let mut message = Message {
            from: "Sam".into(),
            at: at(5),
            text: "hi".into(),
            mine: false,
            asks_me: true,
        };
        item.messages.push(message.clone());
        let reply = |plain: &[&str], broadcasts: &[&str], is_for_everyone| OutgoingReply {
            tool: String::new(),
            arguments: serde_json::Map::new(),
            preview: String::new(),
            notifies: Vec::new(),
            plain_mentions: plain.iter().map(ToString::to_string).collect(),
            broadcasts: broadcasts.iter().map(ToString::to_string).collect(),
            is_for_everyone,
            is_in_thread: false,
            added: Vec::new(),
        };
        assert!(warnings(&item, &reply(&[], &[], false), "ok").is_empty());
        message.at = at(20);
        item.messages.push(message);
        item.lose_reply();
        assert_eq!(warnings(&item, &reply(&["kim"], &["@here"], true), "ok").len(), 5);
        item.triage.warning = "It asks for a password".into();
        let warned = warnings(&item, &reply(&[], &[], false), "password: hunter2");
        assert!(warned[0].contains("asks for") && warned[1].contains("holds a password"));
    }

    #[test]
    fn news_during_the_sending_stays_in_the_inbox() {
        let at = |second| Timestamp::from_second(second).expect("time");
        let question = |second| Message {
            from: "Sam".into(),
            at: at(second),
            text: "?".into(),
            mine: false,
            asks_me: true,
        };
        let sent = |then, messages: &[i64]| {
            let mut item = Item::new("slack", "1", "Title", Kind::Mention, at(0));
            item.state = State::Done { at: at(1) };
            item.messages = messages.iter().copied().map(question).collect();
            settle(&mut item, "ok", then, at(5), at(20));
            item.state
        };
        assert_eq!(sent(SendChoice::Finish, &[5]), State::Done { at: at(20) });
        assert_eq!(sent(SendChoice::Wait, &[5]), State::Waiting { since: at(20) });
        assert_eq!(sent(SendChoice::Keep, &[5]), State::Open, "there is still work in it");
        assert_eq!(sent(SendChoice::Finish, &[5, 9]), State::Open, "nobody has read the 9");
    }

    #[test]
    fn words_to_whoever_has_it_change_nothing_about_that() {
        let at = |second| Timestamp::from_second(second).expect("time");
        let mut item = Item::new("slack", "1", "Voucher", Kind::Mention, at(1));
        item.from = "Aisha".into();
        item.wait_for("Tomasz", Some(at(99)), at(2));
        assert_eq!(SendChoice::ALL[SendChoice::likely(&item, "Please answer")], SendChoice::Wait);
        settle(&mut item, "@Tomasz, which one wins?", SendChoice::Wait, at(1), at(3));
        assert_eq!((item.handed_to(), item.follow_up_at), (Some("Tomasz"), Some(at(99))));
        settle(&mut item, "@Aisha, it is the voucher", SendChoice::Wait, at(1), at(4));
        assert_eq!((item.holder(), item.follow_up_at), ("Aisha", None));
    }
}
