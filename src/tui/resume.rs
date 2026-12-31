//! Where the inbox opens when the command line asks for a session.

use super::app::{App, Tab, Target};
use super::dialog::Then;
use crate::cli::Start;
use crate::error::Result;
use crate::inbox::{Item, Session, find_session};
use crate::session;

impl App {
    /// Goes to the place that the command line names.
    pub fn start_at(&mut self, start: &Start) -> Result<()> {
        let item = match start {
            Start::Inbox => return Ok(()),
            Start::Sessions | Start::LastSession => {
                self.show(Tab::Sessions);
                last_used(&self.items)
            }
            Start::Session(name) => Some(find_session(&self.items, name)?),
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
        if *start == Start::Sessions {
            return Ok(());
        }
        self.start(&item, Then::Open)?;
        if session::is_inside_tmux() && self.dialog.is_none() {
            // The session is in front. An inbox left behind in the shell would take the next
            // command for keys.
            self.quit();
        }
        Ok(())
    }
}

/// The item whose session was used last.
fn last_used(items: &[Item]) -> Option<&Item> {
    items
        .iter()
        .filter(|item| item.session.is_some())
        .max_by_key(|item| item.session.as_ref().map(Session::last_used))
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;

    use super::*;
    use crate::inbox::Kind;

    #[test]
    fn the_last_session_is_the_one_that_was_used_last() {
        let item = |title: &str, used: Option<i64>| {
            let mut item = Item::new("a", title, title, Kind::Mention, Timestamp::UNIX_EPOCH);
            item.session = used.map(|second| {
                let at = Timestamp::from_second(second).expect("time");
                Session::new(title.into(), "/work".into(), at)
            });
            item
        };
        let items = [item("one", Some(5)), item("two", Some(9)), item("three", None)];
        assert_eq!(last_used(&items).map(|item| item.title.as_str()), Some("two"));
    }
}
