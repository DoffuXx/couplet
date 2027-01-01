//! Taking back what a key did.

use jiff::Timestamp;

use super::app::App;
use super::dialog::Purpose;
use super::tabs::OwnTab;
use crate::claude::{Prompt, save_prompt, unremember};
use crate::error::Result;
use crate::inbox::{Draft, LogKind, State, Step, Urgency};

/// How many steps back are possible.
const MAX_UNDO: usize = 50;

/// One step back.
#[derive(Debug)]
pub enum Undo {
    /// Puts items back the way they were.
    Items(Vec<Before>),
    /// Brings an older reply back, if nobody changed it since.
    Draft {
        item_id: i64,
        before: Option<Draft>,
        after: Option<Draft>,
        /// The rough words that Claude made it from. They go back into the field.
        wish: Option<String>,
    },
    /// Removes a note that was just added.
    Note(i64),
    /// Forgets a line that Claude was just told about the person.
    Remembered(String),
    /// Goes back to how the person wrote before.
    Style(String),
    /// Goes back to the tabs of before.
    Tabs(Vec<OwnTab>),
    /// An item was deleted for good. That cannot be taken back either.
    Forgotten(String),
    /// A reply went to this item. That cannot be taken back, and saying so is better than
    /// undoing something older.
    Sent { item_id: i64, name: String },
}

impl Undo {
    /// Whether it says anything about an item.
    pub fn is_about(&self, id: i64) -> bool {
        match self {
            Self::Items(items) => items.iter().any(|before| before.item_id == id),
            Self::Draft { item_id, .. } | Self::Note(item_id) | Self::Sent { item_id, .. } => {
                *item_id == id
            }
            Self::Remembered(_) | Self::Style(_) | Self::Tabs(_) | Self::Forgotten(_) => false,
        }
    }
}

/// What an item looked like before a key press.
#[derive(Debug)]
pub struct Before {
    pub(super) item_id: i64,
    pub(super) state: State,
    pub(super) note: String,
    pub(super) steps: Vec<Step>,
    pub(super) waits_on: String,
    pub(super) follow_up_at: Option<Timestamp>,
    pub(super) is_muted: bool,
    pub(super) urgency: Urgency,
    pub(super) needs_me: bool,
    pub(super) own_urgency: Option<Urgency>,
    pub(super) topic: String,
    /// What the key press led to. When something else changed it since, that wins.
    pub(super) after: (State, Vec<Step>, Option<Urgency>, String, String),
    pub(super) logged: Option<LogKind>,
}

impl App {
    /// Keeps a step back.
    pub(super) fn remember(&mut self, undo: Undo) {
        self.undo.push(undo);
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
    }

    /// Keeps a step back for work that ended by itself. It goes below what the person did since
    /// it started, because `u` means the last key press.
    pub(super) fn remember_below(&mut self, undo: Undo, at: usize) {
        self.undo.insert(at.min(self.undo.len()), undo);
    }

    /// Goes one step back, and says what came of it.
    pub(super) fn take_back(&mut self) -> Result<()> {
        let steps_back = match self.undo.pop() {
            None => {
                self.say("Nothing to undo");
                return Ok(());
            }
            Some(Undo::Sent { name, .. }) => {
                self.say(format!("The reply to {name} is sent. That can't be undone"));
                return Ok(());
            }
            Some(Undo::Forgotten(name)) => {
                self.say(format!("{name} is deleted. That can't be undone"));
                return Ok(());
            }
            Some(Undo::Style(before)) => {
                save_prompt(&self.workspace.paths, Prompt::MyStyle, &before)?;
                self.say("Undone. Replies are written as before");
                return Ok(());
            }
            Some(Undo::Tabs(before)) => {
                self.own_tabs = before;
                self.say("Undone. Your tabs are as before");
                return self.save_tabs();
            }
            Some(Undo::Remembered(line)) => {
                let is_gone = unremember(&self.workspace.paths, &line)?;
                self.say(if is_gone { "Undone. Claude forgot it" } else { "It was gone already" });
                return Ok(());
            }
            Some(Undo::Draft { item_id, before, after, wish }) => {
                if let Some(wish) = wish {
                    self.kept_words.insert(Purpose::Wish(item_id), wish);
                }
                return self.take_back_draft(item_id, before, after.as_ref());
            }
            Some(Undo::Note(item_id)) => {
                self.workspace.store.remove(item_id)?;
                self.say("Undone. The note is gone");
                return self.reload();
            }
            Some(Undo::Items(steps_back)) => steps_back,
        };
        let mut undone = Vec::new();
        let mut stays = String::new();
        for before in steps_back {
            let mut is_same = false;
            let item = self.workspace.store.change(before.item_id, |item| {
                let (state, steps, urgency, topic, note) = &before.after;
                // A check may have changed what the key did not touch, and that stays.
                let is_tick = *steps != before.steps;
                let is_shift = *urgency != before.own_urgency;
                is_same = item.state == *state
                    && (!is_tick || item.triage.steps == *steps)
                    && (!is_shift || item.own_urgency == *urgency);
                if is_same {
                    item.state = before.state;
                    if item.note == *note {
                        item.note = before.note;
                    }
                    if is_tick {
                        item.triage.steps = before.steps;
                    }
                    item.waits_on = before.waits_on;
                    item.follow_up_at = before.follow_up_at;
                    item.is_muted = before.is_muted;
                    if item.triage.topic == *topic {
                        item.triage.topic = before.topic;
                    }
                    if is_shift {
                        item.triage.urgency = before.urgency;
                        item.own_urgency = before.own_urgency;
                        item.needs_me = before.needs_me;
                    }
                }
            })?;
            if let Some(item) = item.filter(|_| is_same) {
                if let Some(kind) = before.logged {
                    self.workspace.store.unlog(kind, item.id)?;
                }
                undone.push(item);
            } else if let Some(item) = self.item_by_id(before.item_id) {
                stays = item.short_name();
            }
        }
        self.reload()?;
        match undone.as_slice() {
            [] => self.say(format!("{stays} changed in the meantime, so it stays")),
            [item] => {
                self.go_to(item.id);
                let stays = if stays.is_empty() {
                    String::new()
                } else {
                    format!(". {stays} changed, so it stays")
                };
                self.say(format!("Undone: {}{stays}", item.title));
            }
            many => self.say(format!("Undone, {} items", many.len())),
        }
        Ok(())
    }

    fn take_back_draft(
        &mut self,
        item_id: i64,
        before: Option<Draft>,
        after: Option<&Draft>,
    ) -> Result<()> {
        let mut is_same = false;
        self.workspace.store.change(item_id, |item| {
            is_same = item.draft.as_ref() == after && item.sending_since.is_none();
            if is_same {
                item.draft = before;
            }
        })?;
        self.reload()?;
        self.go_to(item_id);
        self.say(if is_same {
            "Undone. The older reply is back"
        } else {
            "The reply changed in the meantime, so it stays"
        });
        Ok(())
    }
}
