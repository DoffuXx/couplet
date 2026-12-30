//! Taking back what a key did.

use super::app::App;
use crate::error::Result;
use crate::inbox::{Draft, LogKind, State, Step};

/// How many steps back are possible.
const MAX_UNDO: usize = 50;

/// One step back.
#[derive(Debug)]
pub enum Undo {
    /// Puts items back the way they were.
    Items(Vec<Before>),
    /// Brings an older reply back, if nobody changed it since.
    Draft { item_id: i64, before: Option<Draft>, after: Option<Draft> },
    /// Removes a note that was just added.
    Note(i64),
    /// A reply went to this item. That cannot be taken back, and saying so is better than
    /// undoing something older.
    Sent(String),
}

/// What an item looked like before a key press.
#[derive(Debug)]
pub struct Before {
    pub(super) item_id: i64,
    pub(super) state: State,
    pub(super) note: String,
    pub(super) steps: Vec<Step>,
    /// What the key press led to. When something else changed it since, that wins.
    pub(super) after: (State, Vec<Step>),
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

    /// Goes one step back, and says what came of it.
    pub(super) fn take_back(&mut self) -> Result<()> {
        let steps_back = match self.undo.pop() {
            None => {
                self.say("Nothing to undo");
                return Ok(());
            }
            Some(Undo::Sent(name)) => {
                self.say(format!("The reply to {name} is sent. That can't be undone"));
                return Ok(());
            }
            Some(Undo::Draft { item_id, before, after }) => {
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
        for before in steps_back {
            let mut is_same = false;
            let item = self.workspace.store.change(before.item_id, |item| {
                is_same = (&item.state, &item.triage.steps) == (&before.after.0, &before.after.1);
                if is_same {
                    item.state = before.state;
                    item.note = before.note;
                    item.triage.steps = before.steps;
                }
            })?;
            if let Some(item) = item.filter(|_| is_same) {
                if let Some(kind) = before.logged {
                    self.workspace.store.unlog(kind, item.id)?;
                }
                undone.push(item);
            }
        }
        self.reload()?;
        match undone.as_slice() {
            [] => self.say("It changed in the meantime, so it stays"),
            [item] => {
                self.go_to(item.id);
                self.say(format!("Undone: {}", item.title));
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
