//! Taking back what a key did, and doing it again.

use jiff::Timestamp;

use super::app::App;
use super::dialog::Purpose;
use crate::claude::{Prompt, save_prompt, unremember};
use crate::error::Result;
use crate::inbox::{Draft, Item, LogKind, OwnTab, State, Step, Urgency};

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
    /// Whether that line is in the log now. After `u` it is not, and doing it again brings it
    /// back.
    pub(super) is_logged: bool,
}

impl App {
    /// Keeps a step back. What was undone before it can't be done again, as in any editor.
    pub(super) fn remember(&mut self, undo: Undo) {
        self.redo.clear();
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

    /// Forgets the steps that don't fit any more, in both directions.
    pub(super) fn keep_steps(&mut self, fits: impl Fn(&Undo) -> bool) {
        self.undo.retain(&fits);
        self.redo.retain(&fits);
    }

    /// Takes lines out of the log for what was just changed. `u` brings them back.
    pub(super) fn unlog(&mut self, kind: LogKind, items: &[i64]) -> Result<()> {
        let Some(Undo::Items(steps)) = self.undo.last_mut() else { return Ok(()) };
        for step in steps.iter_mut().filter(|step| items.contains(&step.item_id)) {
            if self.workspace.store.unlog(kind, step.item_id)? {
                (step.logged, step.is_logged) = (Some(kind), false);
            }
        }
        Ok(())
    }

    /// Goes one step back, and says what came of it.
    pub(super) fn take_back(&mut self) -> Result<()> {
        match self.undo.pop() {
            None => self.say("Nothing to undo"),
            Some(Undo::Sent { name, .. }) => {
                self.say(format!("The reply to {name} is sent. That can't be undone"));
            }
            Some(Undo::Forgotten(name)) => {
                self.say(format!("{name} is deleted. That can't be undone"));
            }
            Some(Undo::Style(before)) => {
                save_prompt(&self.workspace.paths, Prompt::MyStyle, &before)?;
                self.say("Undone. Replies are written as before");
            }
            Some(Undo::Remembered(line)) => {
                let is_gone = unremember(&self.workspace.paths, &line)?;
                self.say(if is_gone { "Undone. Claude forgot it" } else { "It was gone already" });
            }
            Some(Undo::Note(item_id)) => {
                self.workspace.store.remove(item_id)?;
                self.say("Undone. The note is gone");
                return self.reload();
            }
            Some(step) => {
                let step = self.turn_back(step, "Undone")?;
                self.redo.extend(step);
            }
        }
        Ok(())
    }

    /// Does again what was undone last.
    pub(super) fn do_again(&mut self) -> Result<()> {
        let Some(step) = self.redo.pop() else {
            self.say("Nothing to do again. u undoes, and this takes that back");
            return Ok(());
        };
        let step = self.turn_back(step, "Done again")?;
        self.undo.extend(step);
        Ok(())
    }

    /// Goes back to what a step remembers, and returns the step in the other direction.
    fn turn_back(&mut self, step: Undo, says: &str) -> Result<Option<Undo>> {
        match step {
            Undo::Items(steps) => {
                let steps = self.turn_back_items(steps, says)?;
                Ok((!steps.is_empty()).then_some(Undo::Items(steps)))
            }
            Undo::Tabs(before) => {
                let after = std::mem::replace(&mut self.own_tabs, before);
                self.say(format!("{says}. Your tabs are back to what they were"));
                self.save_tabs()?;
                Ok(Some(Undo::Tabs(after)))
            }
            Undo::Draft { item_id, before, after, wish } => {
                if let Some(wish) = wish {
                    self.kept_words.insert(Purpose::Wish(item_id), wish);
                }
                let other = Undo::Draft {
                    item_id,
                    before: after.clone(),
                    after: before.clone(),
                    wish: None,
                };
                let is_same = self.turn_back_draft(item_id, before, after.as_ref(), says)?;
                Ok(is_same.then_some(other))
            }
            _ => Ok(None),
        }
    }

    fn turn_back_items(&mut self, steps: Vec<Before>, says: &str) -> Result<Vec<Before>> {
        let (mut others, mut names) = (Vec::new(), Vec::new());
        let mut changed = String::new();
        for before in steps {
            let (item_id, logged, is_logged) = (before.item_id, before.logged, before.is_logged);
            let mut other = None;
            let item = self.workspace.store.change(item_id, |item| {
                other = before.apply(item);
            })?;
            if let Some((item, other)) = item.zip(other) {
                match logged {
                    Some(kind) if is_logged => drop(self.workspace.store.unlog(kind, item.id)?),
                    Some(kind) => {
                        // What was finished last week is not finished today.
                        let at = match item.state {
                            State::Done { at } if kind == LogKind::Done => at,
                            _ => self.now.timestamp(),
                        };
                        self.workspace.store.log(kind, &item, at)?;
                    }
                    None => {}
                }
                names.push((item.id, item.title));
                others.push(other);
            } else if let Some(item) = self.item_by_id(item_id) {
                changed = item.short_name();
            }
        }
        self.reload()?;
        match names.as_slice() {
            [] => self.say(format!("{changed} changed in the meantime, so it stays")),
            [(id, title)] => {
                self.go_to(*id);
                let rest = match changed.as_str() {
                    "" => String::new(),
                    name => format!(". {name} changed, so it stays"),
                };
                self.say(format!("{says}: {title}{rest}"));
            }
            many => self.say(format!("{says}, {} items", many.len())),
        }
        Ok(others)
    }

    fn turn_back_draft(
        &mut self,
        item_id: i64,
        before: Option<Draft>,
        after: Option<&Draft>,
        says: &str,
    ) -> Result<bool> {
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
            format!("{says}. The other reply is back")
        } else {
            "The reply changed in the meantime, so it stays".into()
        });
        Ok(is_same)
    }
}

impl Before {
    /// Puts an item back, unless something else changed it since. Returns the way forward.
    fn apply(self, item: &mut Item) -> Option<Self> {
        let (state, steps, urgency, topic, note) = &self.after;
        // A check may have changed what the key did not touch, and that stays.
        let is_tick = *steps != self.steps;
        let is_shift = *urgency != self.own_urgency;
        let is_same = item.state == *state
            && (!is_tick || item.triage.steps == *steps)
            && (!is_shift || item.own_urgency == *urgency);
        if !is_same {
            return None;
        }
        let (has_note, has_topic) = (item.note == *note, item.triage.topic == *topic);
        let mut other = Self::of(item);
        item.state = self.state;
        if has_note {
            item.note = self.note;
        }
        if is_tick {
            item.triage.steps = self.steps;
        }
        item.waits_on = self.waits_on;
        item.follow_up_at = self.follow_up_at;
        item.is_muted = self.is_muted;
        if has_topic {
            item.triage.topic = self.topic;
        }
        if is_shift {
            item.triage.urgency = self.urgency;
            item.own_urgency = self.own_urgency;
            item.needs_me = self.needs_me;
        }
        other.came_to(item);
        (other.logged, other.is_logged) = (self.logged, !self.is_logged);
        Some(other)
    }

    /// The item as it is now.
    pub(super) fn of(item: &Item) -> Self {
        Self {
            item_id: item.id,
            state: item.state.clone(),
            note: item.note.clone(),
            steps: item.triage.steps.clone(),
            waits_on: item.waits_on.clone(),
            follow_up_at: item.follow_up_at,
            is_muted: item.is_muted,
            urgency: item.triage.urgency,
            own_urgency: item.own_urgency,
            needs_me: item.needs_me,
            topic: item.triage.topic.clone(),
            after: Self::part(item),
            logged: None,
            is_logged: false,
        }
    }

    /// Remembers what the change led to.
    pub(super) fn came_to(&mut self, item: &Item) {
        self.after = Self::part(item);
    }

    fn part(item: &Item) -> (State, Vec<Step>, Option<Urgency>, String, String) {
        (
            item.state.clone(),
            item.triage.steps.clone(),
            item.own_urgency,
            item.triage.topic.clone(),
            item.note.clone(),
        )
    }
}
