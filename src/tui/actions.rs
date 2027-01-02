//! What the keys do to items: put them away, take that back, open their sessions.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use jiff::Timestamp;

use super::app::Side;
use super::app::{App, Jump, Request, RunningCheck, Target, Work};
use super::dialog::{
    Confirm, Dialog, FolderDialog, Forget, Page, Purpose, SessionDialog, SessionField,
    SnoozeDialog, TextDialog, Then,
};
use super::keys::ItemAction;
use super::line_editor::LineEditor;
use super::rows::NO_TOPIC;
use super::screen;
use super::undo::{Before, Undo};
use crate::claude::{Cancel, MAX_TOPIC_CHARS, remember};
use crate::clock::{self, Reminder};
use crate::config::OpenIn;
use crate::engine::Trigger;
use crate::error::{Error, Result};
use crate::inbox::{Item, Kind, LogKind, Message, SessionStatus, State};
use crate::session::{self, LaunchOptions, Opened};
use crate::text;

/// From more items than this, finishing asks first. It is what fits on a screen.
const MANY: usize = 20;
/// Two presses of `d` within this time are one. Tests press faster than people.
const DOUBLE_PRESS: Duration = Duration::from_millis(if cfg!(test) { 0 } else { 250 });
/// Whoever stops a check within this time after its end came too late, and wants no other one.
const JUST_ENDED: Duration = Duration::from_millis(if cfg!(test) { 0 } else { 1500 });
/// Longest title of a note. A longer one is kept whole below its title.
const MAX_TITLE_CHARS: usize = 300;

/// Who has items now, as it was typed.
#[derive(Debug)]
pub(super) struct HandOver {
    pub(super) name: String,
    /// When they come back. Without it, after the usual days.
    pub(super) back: Option<Timestamp>,
    /// Several people that a short name fits.
    pub(super) fits: Vec<String>,
    /// Nobody in the inbox has such a name.
    pub(super) is_new: bool,
}

impl App {
    /// Whether the key may be meant for another item than this one. Says so, if it is.
    fn is_unsure(&mut self, item: &Item, action: ItemAction) -> bool {
        // `dd` is one thing in Vim, and a key that is held down is one press. The second item
        // would be gone before anybody saw its name.
        if action == ItemAction::Finish
            && self.put_away_at.is_some_and(|at| at.elapsed() < DOUBLE_PRESS)
        {
            self.put_away_at = Some(Instant::now());
            return true;
        }
        let is_moved = self.guard_until.take().is_some_and(|until| Instant::now() < until);
        if is_moved && self.marked.is_empty() {
            let say = format!("This is {} now. Press it again if you mean it", item.short_name());
            // Whoever types a sentence next would run its letters as commands. A box takes them.
            let key = match action {
                ItemAction::Wish => "w",
                ItemAction::HandOver => "M",
                ItemAction::Tell => "T",
                _ => {
                    self.say(say);
                    return true;
                }
            };
            self.dialog = Some(Dialog::Notice { text: say, keys: key });
            return true;
        }
        false
    }

    /// Does what a key stands for, to the selected item.
    pub(super) fn act_on_item(&mut self, action: ItemAction) -> Result<()> {
        if self.other().is_some() {
            return match action {
                ItemAction::OpenSession => self.go_to_other(),
                _ => {
                    Err(Error::other("Couplet did not start this session, so it can only go there"))
                }
            };
        }
        let Some(item) = self.item().cloned() else {
            return Ok(());
        };
        if self.is_unsure(&item, action) {
            return Ok(());
        }
        if !self.marked.is_empty() && !is_for_many(action) {
            // The cursor moves on with each mark, so this would reach an item that nobody meant.
            let count = self.marked.len();
            self.say(format!(
                "{count} selected: d, z, m, M, F or b takes them. Esc, then try again"
            ));
            return Ok(());
        }
        if action == ItemAction::Mute && self.marked.len() > MANY {
            self.dialog = Some(Dialog::Confirm(Confirm::Mute(self.marked.len())));
            return Ok(());
        }
        if !self.marked.is_empty() && action == ItemAction::Finish && self.marked.len() > MANY {
            let count = self.marked.len();
            let is_back = self.chosen().iter().all(Item::is_done);
            let what = if is_back { Confirm::OpenAgain(count) } else { Confirm::Finish(count) };
            self.dialog = Some(Dialog::Confirm(what));
            return Ok(());
        }
        match action {
            ItemAction::OpenSession => self.start(&item, Then::Open)?,
            ItemAction::SessionOptions => self.start(&item, Then::ShowOptions)?,
            ItemAction::Prepare if self.marked.is_empty() => self.start(&item, Then::Prepare)?,
            ItemAction::Prepare => self.prepare_marked()?,
            ItemAction::Tell => self.ask_tell(&item),
            ItemAction::Skill => self.ask_skill(&item),
            ItemAction::ShowPrompt => {
                self.dialog = Some(Dialog::Page { page: Page::Prompt, scroll: 0 });
            }
            ItemAction::Topic => self.ask_about_chosen(Purpose::Topic(item.id)),
            // In the details, these keys mean the step that is chosen there.
            ItemAction::Tick | ItemAction::Mark if self.marked_step().is_some() => {
                self.toggle_step()?;
            }
            ItemAction::Tick => self.tick_step(&item)?,
            ItemAction::Untick => self.untick_step(&item)?,
            ItemAction::LookCloser if self.workspace.connector_of(&item).is_none() => {
                self.say("Only items from your apps can be read again");
            }
            ItemAction::LookCloser => self.check(Trigger::Item(item.id))?,
            ItemAction::Send => self.confirm_send(&item)?,
            ItemAction::Edit => self.edit(&item),
            ItemAction::Wish => self.ask_wish(&item),
            ItemAction::CopyDraft => self.copy(item.draft.as_ref().map(|it| &*it.text), "reply")?,
            ItemAction::Finish => self.finish_chosen()?,
            ItemAction::Forget => self.ask_forget(),
            ItemAction::Snooze => {
                let is_snoozed = |item: &Item| matches!(item.state, State::Snoozed { .. });
                let items = self.chosen();
                if items.iter().all(is_snoozed) {
                    self.open_again()?;
                } else {
                    let dialog = SnoozeDialog { items, choice: 0, typed: None };
                    self.dialog = Some(Dialog::Snooze(dialog));
                }
            }
            ItemAction::Wait => self.wait()?,
            ItemAction::HandOver => self.ask_about_chosen(Purpose::HandOver(item.id)),
            ItemAction::Mute => self.mute()?,
            ItemAction::MoreUrgent => self.shift_urgency(true)?,
            ItemAction::LessUrgent => self.shift_urgency(false)?,
            ItemAction::MoveUp | ItemAction::MoveDown => self.move_in_tab(item.id, action)?,
            ItemAction::Mark => {
                if !self.marked.remove(&item.id) {
                    self.marked.insert(item.id);
                }
                self.move_selection(1);
            }
            ItemAction::OpenLink => self.open(link_of(&item), "link")?,
            ItemAction::CopyLink => self.copy(link_of(&item), "link")?,
            ItemAction::OpenPull => {
                self.open(item.pull_requests.last().map(|pull| pull.url.as_str()), "pull request")?;
            }
            ItemAction::NextRelated => self.go_to_related(&item),
        }
        Ok(())
    }

    /// Starts a check, or stops the one that runs.
    pub(super) fn check(&mut self, trigger: Trigger) -> Result<()> {
        if self.check.is_some() {
            if let Trigger::Item(id) = trigger {
                let name = self.item_by_id(id).map(Item::short_name).unwrap_or_default();
                if !self.check_next.contains(&id) {
                    self.check_next.push_back(id);
                }
                self.say(format!("A check is running. {name} is read again right after it"));
            } else {
                self.cancel_check();
            }
            return Ok(());
        }
        if trigger == Trigger::Person && self.checked_at.is_some_and(|at| at.elapsed() < JUST_ENDED)
        {
            self.say("That check was done already. r starts another one");
            return Ok(());
        }
        let cancel = Cancel::default();
        self.jobs.check(&self.workspace, trigger, cancel.clone())?;
        self.check = Some(RunningCheck::new(Some(cancel)));
        Ok(())
    }

    // Sessions.

    /// Opens or prepares a session. Asks for the folder when nobody knows it.
    pub(super) fn start(&mut self, item: &Item, then: Then) -> Result<()> {
        self.start_in(item, String::new(), then)
    }

    /// Opens a session with words for Claude.
    fn start_with(&mut self, item: &Item, words: &str) -> Result<()> {
        self.start_in(item, words.to_owned(), Then::Open)
    }

    fn start_in(&mut self, item: &Item, words: String, then: Then) -> Result<()> {
        if then == Then::Prepare && item.session.is_some() {
            self.say("It already has a session. Press a to open it");
            return Ok(());
        }
        let folder = self.workspace.known_folder(item)?;
        let is_known = folder.is_some();
        let folder = folder.map_or_else(std::env::current_dir, Ok)?;
        let options = LaunchOptions { words, ..self.workspace.launch_options(item, folder) };
        if is_known {
            self.go_on(item, options, then)
        } else {
            self.ask_folder(item.id, options, then);
            Ok(())
        }
    }

    /// Prepares every marked item. For the ones whose folder nobody knows it asks once, for
    /// all of them.
    fn prepare_marked(&mut self) -> Result<()> {
        let (mut started, mut skipped, mut scams, mut unknown) = (0, 0, 0, Vec::new());
        for item in self.take_chosen() {
            if item.session.is_some() {
                skipped += 1;
            } else if !item.triage.warning.is_empty() {
                // Nobody should hand orders for an AI to one by accident.
                scams += 1;
            } else if self.workspace.known_folder(&item)?.is_some() {
                self.start(&item, Then::Prepare)?;
                started += 1;
            } else {
                unknown.push(item);
            }
        }
        let had =
            if skipped > 0 { format!(". {skipped} had a session already") } else { String::new() };
        let scams = match scams {
            0 => "",
            _ => ". What looks suspicious was left out",
        };
        self.say(format!("Claude prepares {started}{had}{scams}"));
        self.reload()?;
        if let Some((first, rest)) = unknown.split_first() {
            self.start(first, Then::Prepare)?;
            if let Some(Dialog::Folder(dialog)) = &mut self.dialog {
                dialog.others = rest.iter().map(|item| item.id).collect();
            }
        }
        Ok(())
    }

    /// Prepares more items in the folder that was just chosen for one of them.
    pub(super) fn prepare_in(&mut self, ids: &[i64], like: &Item, then: Then) -> Result<()> {
        if ids.is_empty() || then != Then::Prepare {
            return Ok(());
        }
        let Some(folder) = self.workspace.known_folder(like)? else { return Ok(()) };
        for id in ids {
            if let Some(item) = self.item_by_id(*id).filter(|it| it.session.is_none()).cloned() {
                let options = self.workspace.launch_options(&item, folder.clone());
                self.go_on(&item, options, then)?;
            }
        }
        self.say(format!("Claude prepares {} there", ids.len() + 1));
        Ok(())
    }

    /// Asks for the next line for Claude, or for the first one when there is no session.
    fn ask_tell(&mut self, item: &Item) {
        let status = item.session.as_ref().map(|session| session.status);
        let reason = if matches!(status, None | Some(SessionStatus::Closed))
            || (item.session_is_your_turn() && self.workspace.sessions().has_window(item))
        {
            self.skills = None;
            self.ask(Purpose::Tell(item.id), "");
            return;
        } else if item.session_asks_you() {
            // Nobody should type a sentence to hear that it has nowhere to go.
            "Claude asks for a permission. Esc, then a, so you see what you allow"
        } else if item.session_is_your_turn() {
            "It runs in the background. Esc, then a opens it once, and T works from then on"
        } else {
            "Claude does not wait for you there now. Esc, then a to look"
        };
        self.dialog = Some(Dialog::notice(reason));
    }

    /// The same field with the list of skills open.
    fn ask_skill(&mut self, item: &Item) {
        self.ask_tell(item);
        if let Some(Dialog::Text(dialog)) = &mut self.dialog {
            dialog.editor = LineEditor::new("/");
            self.find_skills(item.id);
        }
    }

    /// Looks for Claude's skills, once for each time that the field is open.
    pub(super) fn find_skills(&mut self, item_id: i64) {
        if self.skills.is_none() {
            let folder = self.item_by_id(item_id).map(|item| self.workspace.known_folder(item));
            let folder = folder.and_then(|folder| folder.ok().flatten());
            self.skills = Some(self.workspace.claude.skills(folder.as_deref()));
        }
    }

    /// Hands a line to the session of an item, or starts it with that.
    pub(super) fn tell_claude(&mut self, item_id: i64, line: &str) -> Result<()> {
        // Not from the list on the screen, which can be half a second old.
        let Some(item) = self.workspace.store.item(item_id)? else {
            return Ok(());
        };
        let status = item.session.as_ref().map(|session| session.status);
        let result = if matches!(status, None | Some(SessionStatus::Closed)) {
            self.start_with(&item, line)
        } else {
            self.workspace.sessions().tell(&item, line).map(|()| {
                self.say(format!("Told Claude in {}", item.short_name()));
            })
        };
        if result.is_err() {
            self.kept_words.insert(Purpose::Tell(item_id), line.to_owned());
        } else {
            self.kept_words.remove(&Purpose::Tell(item_id));
        }
        result
    }

    /// Asks for something that all chosen items get.
    fn ask_about_chosen(&mut self, purpose: Purpose) {
        let items = self.chosen();
        self.ask(purpose, "");
        if let Some(Dialog::Text(dialog)) = &mut self.dialog {
            dialog.items = items;
        }
    }

    pub(super) fn set_topic(&mut self, items: Vec<Item>, topic: &str) -> Result<()> {
        self.marked.clear();
        let mut topic = text::truncate(&text::single_line(topic), MAX_TOPIC_CHARS);
        if topic.eq_ignore_ascii_case(NO_TOPIC) {
            topic.clear();
        }
        if topic.is_empty() && items.iter().all(|item| item.triage.topic.is_empty()) {
            return Ok(());
        }
        let say = if topic.is_empty() { "No topic" } else { &topic };
        self.change(items, Some(say), None, |item| item.triage.topic.clone_from(&topic))
    }

    /// Marks everything in the list, or takes all marks away.
    pub(super) fn mark_all(&mut self) {
        if !self.marked.is_empty() {
            self.marked.clear();
            return;
        }
        let items = (0..self.rows.len()).filter_map(|row| match self.target(row) {
            Some(Target::Item(id)) => Some(id),
            _ => None,
        });
        self.marked = items.collect();
    }

    /// Goes to the next session that waits for the person.
    pub(super) fn go_to_next_session(&mut self) -> Result<()> {
        if session::is_inside_tmux() {
            let place =
                if self.is_popup { OpenIn::Window } else { self.workspace.config.tmux.open };
            if let Some(id) = self.workspace.open_next_session(self.last_visit, place)? {
                self.last_visit = Some(id);
                self.leave_popup();
                self.reload()?;
                // The next key after coming back is most likely about it.
                self.go_to(id);
                return Ok(());
            }
        } else if let Some(item) = self
            .items
            .iter()
            .filter(|item| item.session_waits())
            .min_by_key(|item| (!item.session_asks_you(), item.id))
            .cloned()
        {
            return self.start(&item, Then::Open);
        }
        self.say("No session waits for you");
        Ok(())
    }

    pub(super) fn ask_folder(&mut self, item_id: i64, options: LaunchOptions, then: Then) {
        self.dialog = Some(Dialog::Folder(FolderDialog {
            item_id,
            others: Vec::new(),
            options,
            then,
            filter: LineEditor::default(),
            folders: self.workspace.folders(),
            choice: 0,
        }));
    }

    pub(super) fn go_on(
        &mut self,
        item: &Item,
        mut options: LaunchOptions,
        then: Then,
    ) -> Result<()> {
        if then == Then::ShowOptions {
            let is_new = item.session.is_none();
            let field = if is_new { SessionField::Folder } else { SessionField::OpenIn };
            let dialog = SessionDialog { item_id: item.id, options, field, is_new };
            self.dialog = Some(Dialog::Session(dialog));
            return Ok(());
        }
        self.workspace.remember_folder(item, &options.folder)?;
        if then == Then::Prepare {
            self.jobs.prepare(&self.workspace, item.clone(), options)?;
            self.busy.insert(item.id, Work::Preparing);
            return Ok(());
        }
        // A popup floats over other work, and a pane would squeeze that.
        if self.is_popup && options.open_in == OpenIn::Auto {
            options.open_in = OpenIn::Window;
        }
        match self.workspace.sessions().open(item, &options)? {
            Opened::Here => self.request = Some(Request::Session(item.id, options.for_pane())),
            Opened::Focused | Opened::InTmux => self.leave_popup(),
        }
        self.reload()
    }

    fn go_to_other(&mut self) -> Result<()> {
        let Some(pid) = self.other().and_then(|other| other.pid) else {
            return Err(Error::other("It has no terminal. Run: claude agents"));
        };
        if !session::is_inside_tmux() {
            return Err(Error::other("Going to a session needs tmux"));
        }
        if !session::focus_process(pid)? {
            return Err(Error::other("This session does not run inside this tmux"));
        }
        self.leave_popup();
        Ok(())
    }

    /// A popup has done its work once a session is in front.
    fn leave_popup(&mut self) {
        if self.is_popup {
            self.quit();
        }
    }

    // Putting items away.

    /// The items a key is for: the marked ones, or the selected one.
    pub(super) fn chosen(&self) -> Vec<Item> {
        if self.marked.is_empty() {
            return self.item().cloned().into_iter().collect();
        }
        self.items.iter().filter(|item| self.marked.contains(&item.id)).cloned().collect()
    }

    /// The same, and takes the marks away.
    fn take_chosen(&mut self) -> Vec<Item> {
        let chosen = self.chosen();
        self.marked.clear();
        chosen
    }

    /// Changes items so that one key press undoes it.
    fn change(
        &mut self,
        items: Vec<Item>,
        say: Option<&str>,
        log: Option<LogKind>,
        edit: impl Fn(&mut Item),
    ) -> Result<()> {
        let place = self.place();
        let mut steps_back = Vec::new();
        let name = items.first().map(Item::short_name).unwrap_or_default();
        let mut has_news = None;
        for item in items {
            // Something may have arrived that the screen does not show yet.
            let stored = self.workspace.store.item(item.id)?;
            if stored.is_some_and(|stored| stored.has_news_since(item.newest())) {
                has_news = Some(item.short_name());
                continue;
            }
            let changed =
                self.workspace.store.change_and_log(item.id, log.as_slice(), |item| edit(item))?;
            let Some(changed) = changed else { continue };
            let mut before = Before::of(&item);
            before.came_to(&changed);
            (before.logged, before.is_logged) = (log, true);
            steps_back.push(before);
        }
        match (say, steps_back.len()) {
            _ if has_news.is_some() => {
                let name = has_news.unwrap_or_default();
                self.say(format!("{name} has news, so it stays. Look at it first"));
                if steps_back.is_empty() {
                    return self.reload();
                }
            }
            (None, _) => {}
            // With its name, so a key that was pressed twice is noticed.
            (Some(say), 1) => self.say(format!("{say}: {name}. Press u to undo")),
            (Some(say), count) => self.say(format!("{say}, {count} items. Press u to undo")),
        }
        self.remember(Undo::Items(steps_back));
        let before = self.selected.clone();
        self.reload()?;
        if self.selected != before {
            self.put_away_at = Some(Instant::now());
        }
        self.go_on_in_search(place);
        Ok(())
    }

    /// A search still lists what was put away, further down. The cursor stays where it was, for
    /// the next item that is open.
    fn go_on_in_search(&mut self, place: Option<usize>) {
        let is_open = |app: &Self, row: usize| match app.target(row) {
            Some(Target::Item(id)) => app.item_by_id(id).is_some_and(|it| it.state == State::Open),
            _ => false,
        };
        let is_put_away = self.item().is_some_and(|item| item.state != State::Open);
        let Some(place) = place.filter(|_| self.search.is_some() && is_put_away) else {
            return;
        };
        let rows = (place..self.rows.len()).chain((0..place).rev());
        match rows.into_iter().find(|row| is_open(self, *row)) {
            Some(row) => self.select(self.target(row)),
            // Pressed twice, the same key would bring it back.
            None => self.guard_until = Some(Instant::now() + Duration::from_secs(1)),
        }
    }

    /// Asks before an item is deleted. An open session would only write it again.
    fn ask_forget(&mut self) {
        let is_open = |item: &&Item| {
            item.session.as_ref().is_some_and(|it| it.status != SessionStatus::Closed)
        };
        let items = self.chosen();
        if let Some(item) = items.iter().find(is_open) {
            let text = format!("The session of {} is still open. Close it first", item.name());
            self.dialog = Some(Dialog::notice(text));
            return;
        }
        let (name, titles) = match items.as_slice() {
            [item] => (item.short_name(), Vec::new()),
            many => (
                format!("these {}", many.len()),
                many.iter().map(|item| format!("{} {}", item.reference, item.title)).collect(),
            ),
        };
        let files = items.iter().flat_map(|item| self.workspace.store.files_of(item)).collect();
        let items = items.iter().map(|item| item.id).collect();
        self.dialog = Some(Dialog::Confirm(Confirm::Forget(Forget { items, name, titles, files })));
    }

    /// Deletes items for good, and everything of them that is still around in here.
    pub(super) fn forget(&mut self, what: &Forget, with_files: bool) -> Result<()> {
        self.marked.clear();
        for id in &what.items {
            let Some(item) = self.workspace.store.item(*id)? else { continue };
            self.workspace.store.forget(&item, with_files)?;
            self.keep_steps(|step| !step.is_about(item.id));
            self.drop_from_tabs(item.id)?;
            self.kept_words.remove(&Purpose::Wish(item.id));
            self.kept_words.remove(&Purpose::Tell(item.id));
        }
        // A question, its answer or a message can hold words of any item.
        (self.asked, self.asked_before, self.asked_after) = (None, Vec::new(), Vec::new());
        self.said.clear();
        self.kept_words.remove(&Purpose::Ask);
        self.save_words(Purpose::Ask, "");
        self.remember(Undo::Forgotten(what.name.clone()));
        let kept =
            if with_files || what.files.is_empty() { "" } else { ". Its files are still there" };
        self.say(format!("Deleted {}{kept}", what.name));
        self.reload()
    }

    pub(super) fn finish_chosen(&mut self) -> Result<()> {
        if self.chosen().iter().all(Item::is_done) {
            return self.open_again();
        }
        let chosen = self.take_chosen();
        let left = chosen.iter().find_map(Item::left_running);
        let say = left.map_or_else(|| "Done".into(), |left| format!("Done, though {left}"));
        self.change(chosen, Some(&say), Some(LogKind::Done), |item| {
            item.state = State::Done { at: Timestamp::now() };
            item.note.clear();
        })
    }

    /// Brings the chosen items back to the inbox. The key that put them away does it.
    fn open_again(&mut self) -> Result<()> {
        let chosen = self.take_chosen();
        let done = chosen.iter().filter(|item| item.is_done());
        let done: Vec<_> = done.map(|item| item.id).collect();
        self.change(chosen, Some("Back in the inbox"), None, |item| {
            // The next check would only finish it again.
            item.stays_open |= item.is_done();
            item.is_muted = false;
            item.is_over_in_app = false;
            item.state = State::Open;
            item.note.clear();
        })?;
        self.unlog(LogKind::Done, &done)
    }

    fn wait(&mut self) -> Result<()> {
        if self.chosen().iter().all(|item| matches!(item.state, State::Waiting { .. })) {
            return self.open_again();
        }
        let chosen = self.take_chosen();
        self.change(chosen, Some("Their turn now"), None, |item| {
            item.wait_for("", None, Timestamp::now());
        })
    }

    /// Puts items away for good. They are still updated, so they are true when they come back.
    pub(super) fn mute(&mut self) -> Result<()> {
        if self.chosen().iter().all(|item| item.is_muted) {
            return self.open_again();
        }
        let chosen = self.take_chosen();
        self.change(chosen, Some("Muted for good"), None, |item| {
            item.state = State::Done { at: Timestamp::now() };
            item.is_muted = true;
            item.note = "You muted it".into();
        })
    }

    fn shift_urgency(&mut self, is_more: bool) -> Result<()> {
        let mut chosen = self.take_chosen();
        // A key that changes nothing is nothing to undo.
        chosen.retain(|item| {
            let mut shifted = item.clone();
            shifted.shift_urgency(is_more);
            (shifted.triage.urgency, shifted.needs_me) != (item.triage.urgency, item.needs_me)
        });
        let say = match chosen.as_slice() {
            [] => {
                self.say(if is_more { "It is Now already" } else { "It can wait already" });
                return Ok(());
            }
            [item] => {
                let mut shifted = item.clone();
                shifted.shift_urgency(is_more);
                let label = shifted.triage.urgency.label();
                let stays =
                    if item.session_waits() { ", but Claude waits for you in it" } else { "" };
                format!("{}: {label}{stays}. Press u to undo", item.short_name())
            }
            many => {
                let what = if is_more { "More" } else { "Less" };
                format!("{what} urgent, {} items. Press u to undo", many.len())
            }
        };
        self.change(chosen, None, None, |item| item.shift_urgency(is_more))?;
        self.say(say);
        Ok(())
    }

    /// Puts items away because somebody else has them. Nothing is sent.
    pub(super) fn hand_over(&mut self, mut items: Vec<Item>, given: &HandOver) -> Result<()> {
        self.marked.clear();
        items.retain(|item| {
            self.item_by_id(item.id)
                .is_some_and(|now| now.state == item.state && !now.has_news_since(item.newest()))
        });
        if items.is_empty() {
            self.say("It changed in the meantime, so it stays where it is");
            return Ok(());
        }
        let say = format!("{} has it now", given.name);
        self.change(items, Some(&say), Some(LogKind::Handed), |item| {
            item.wait_for(&given.name, given.back, Timestamp::now());
        })
    }

    /// Reads `jonas fri 14:00`: who, and when the item comes back. A part of a name is enough
    /// when only one person in the inbox has it.
    pub(super) fn read_hand_over(&self, words: &str) -> Result<HandOver, &'static str> {
        let words: Vec<_> = words.split_whitespace().collect();
        let morning = self.workspace.config.morning;
        let when = |words: &[&str]| {
            let skipped = usize::from(["on", "by", "in", "at", "until"].contains(&words[0]));
            let text = words[skipped..].join(" ");
            clock::parse_moment(text.trim_start_matches('@'), &self.now, morning).ok()
        };
        let back = (1..words.len()).find_map(|at| Some((at, when(&words[at..])?)));
        let (end, back) = back.map_or((words.len(), None), |(at, back)| (at, Some(back)));
        let typed = words[..end].join(" ").trim_end_matches(',').to_owned();
        let mut fits = self.people_like(&typed.to_lowercase());
        if fits.is_empty() && when(&words).is_some() {
            return Err("Who has it? Write a name first, such as jonas fri");
        }
        let has_day = words[1..end].iter().any(|word| when(&[word]).is_some());
        if fits.is_empty() && has_day
            || fits.is_empty() && typed.contains(|c: char| c.is_ascii_digit() || c == '@')
        {
            return Err("I can't read when. Try jonas fri 14:00, jonas 3d or jonas 15 jan");
        }
        let is_new = fits.is_empty();
        let name = if fits.len() == 1 { fits.remove(0) } else { typed };
        Ok(HandOver { name, back, fits, is_new })
    }

    /// The people of the inbox whose name, or a part of it, starts like this. Whoever wrote
    /// something suspicious is nobody to hand work to.
    fn people_like(&self, start: &str) -> Vec<String> {
        let is_like = |name: &str| {
            let name = name.to_lowercase();
            name.starts_with(start) || name.split(' ').any(|part| part.starts_with(start))
        };
        let names: BTreeSet<_> = self
            .items
            .iter()
            .filter(|item| item.triage.warning.is_empty())
            .flat_map(|item| {
                let people = item.people.iter().map(|person| person.name.as_str());
                people.chain([item.from.as_str(), item.waits_on.as_str()])
            })
            .filter(|name| !name.is_empty() && is_like(name))
            .collect();
        // The whole name is no question, even when it is a part of another one.
        match names.iter().find(|name| name.to_lowercase() == start) {
            Some(name) => vec![(*name).to_owned()],
            None => names.into_iter().map(str::to_owned).collect(),
        }
    }

    /// Hides the items of the dialog, apart from those that a check finished or changed in the
    /// meantime.
    pub(super) fn snooze(&mut self, mut items: Vec<Item>, until: Timestamp) -> Result<()> {
        self.marked.clear();
        items.retain(|item| {
            self.item_by_id(item.id)
                .is_some_and(|now| now.state == item.state && !now.has_news_since(item.newest()))
        });
        if items.is_empty() {
            self.say("It changed in the meantime, so it stays where it is");
            return Ok(());
        }
        let say = format!("Back {}", clock::moment(until, &self.now));
        self.change(items, Some(&say), None, |item| {
            item.state = State::Snoozed { until };
            item.follow_up_at = None;
            item.note.clear();
        })
    }

    fn tick_step(&mut self, item: &Item) -> Result<()> {
        let Some(next) = item.triage.steps.iter().position(|step| !step.done) else {
            self.say("There is no step left to tick");
            return Ok(());
        };
        self.mark_step(item, next, true)?;
        if next + 1 == item.triage.steps.len() {
            self.say("That was the last step");
        }
        Ok(())
    }

    fn untick_step(&mut self, item: &Item) -> Result<()> {
        match item.triage.steps.iter().rposition(|step| step.done) {
            Some(last) => self.mark_step(item, last, false),
            None => Ok(()),
        }
    }

    /// The step that keys act on while the details have them: the chosen one, else the next.
    pub(super) fn marked_step(&self) -> Option<usize> {
        if self.side != Side::Details {
            return None;
        }
        let item = self.item()?;
        let steps = &item.triage.steps;
        let last = steps.len().checked_sub(1)?;
        Some(match self.step_at {
            Some((id, step)) if id == item.id => step.min(last),
            _ => steps.iter().position(|step| !step.done).unwrap_or(0),
        })
    }

    pub(super) fn toggle_step(&mut self) -> Result<()> {
        let (Some(at), Some(item)) = (self.marked_step(), self.item().cloned()) else {
            return Ok(());
        };
        // It stays chosen, so a second press takes the tick back.
        (self.step_at, self.jump) = (Some((item.id, at)), Some(Jump::Step));
        self.mark_step(&item, at, !item.triage.steps[at].done)
    }

    fn mark_step(&mut self, item: &Item, step: usize, done: bool) -> Result<()> {
        self.change(vec![item.clone()], None, done.then_some(LogKind::Step), |item| {
            if let Some(step) = item.triage.steps.get_mut(step) {
                step.done = done;
            }
        })?;
        if done { Ok(()) } else { self.unlog(LogKind::Step, &[item.id]) }
    }

    pub(super) fn read_reminder<'a>(&self, note: &'a str) -> Reminder<'a> {
        clock::read_reminder(note, &self.now, self.workspace.config.morning)
    }

    pub(super) fn add_note(&mut self, title: &str) -> Result<()> {
        let id = uuid::Uuid::new_v4().to_string();
        let reminder = self.read_reminder(title);
        let title = if let Reminder::At(title, _) = reminder { title } else { title };
        let words = text::single_line(title);
        let title = text::truncate(&words, MAX_TITLE_CHARS);
        let mut note = Item::new("note", id, title, Kind::Note, Timestamp::now());
        if words.chars().count() > MAX_TITLE_CHARS {
            note.messages.push(Message {
                from: "You".into(),
                at: note.active_at,
                text: words,
                mine: true,
                asks_me: false,
            });
        }
        note.unread = false;
        let (item, _) = self.workspace.store.merge(note)?;
        self.remember(Undo::Note(item.id));
        if let Reminder::At(_, until) = reminder {
            self.workspace.store.change(item.id, |it| it.state = State::Snoozed { until })?;
            self.say(format!("Back {}. Press u to undo", clock::moment(until, &self.now)));
            return self.reload();
        }
        self.reload()?;
        self.go_to(item.id);
        self.say(match reminder {
            Reminder::Unclear(_) => "Added, but I can't read when to remind you. Press u to undo",
            _ => "Added. Press u to undo",
        });
        Ok(())
    }

    /// Tells Claude something about the person for all checks and replies to come.
    pub(super) fn remember_about_me(&mut self, words: &str) -> Result<()> {
        if text::has_secret(words) {
            return Err(Error::other("That looks like a password, so Claude was not told"));
        }
        let line = text::single_line(words);
        remember(&self.workspace.paths, &line)?;
        self.remember(Undo::Remembered(line));
        self.say("Claude knows it from now on. Press u to undo");
        Ok(())
    }

    // Everything else.

    pub(super) fn ask(&mut self, purpose: Purpose, text: &str) {
        let kept = self.kept_words.remove(&purpose).or_else(|| self.saved_words(purpose));
        let mut text = if text.is_empty() { kept.unwrap_or_default() } else { text.into() };
        if matches!(purpose, Purpose::Tell(_)) && !text.is_empty() {
            // An order that was cancelled may not stand in front of the next one.
            self.kept_words.insert(purpose, std::mem::take(&mut text));
        }
        self.dialog = Some(Dialog::Text(TextDialog {
            purpose,
            editor: LineEditor::new(&text),
            scroll: 0,
            items: Vec::new(),
            choice: None,
        }));
    }

    /// Words from a window that was closed while somebody typed.
    fn saved_words(&self, purpose: Purpose) -> Option<String> {
        self.workspace.store.setting(&purpose.key()).ok().flatten()
    }

    /// Keeps the words of a text field in the database. Empty ones remove what is there.
    pub(super) fn save_words(&self, purpose: Purpose, words: &str) {
        let store = &self.workspace.store;
        // It is a safety net, so a busy database is no reason to interrupt anybody.
        let _ = if words.trim().is_empty() {
            store.drop_setting(&purpose.key())
        } else {
            store.remember(&purpose.key(), words)
        };
    }

    fn copy(&mut self, text: Option<&str>, what: &str) -> Result<()> {
        match text {
            Some(text) => {
                screen::copy(text)?;
                self.say(format!("Copied the {what}"));
            }
            None => self.say(format!("It has no {what}")),
        }
        Ok(())
    }

    fn open(&mut self, url: Option<&str>, what: &str) -> Result<()> {
        match url {
            // The crate only knows the exit code of the opener, which helps nobody.
            Some(url) if open::that_detached(url).is_err() => {
                return Err(Error::other(format!("No browser could open {url}")));
            }
            Some(_) => {}
            None => self.say(format!("It has no {what}")),
        }
        Ok(())
    }
}

/// Whether a key works on all marked items, or on none.
fn is_for_many(action: ItemAction) -> bool {
    use ItemAction::{
        Finish, Forget, HandOver, LessUrgent, Mark, MoreUrgent, Mute, Prepare, Snooze, Topic, Wait,
    };
    matches!(
        action,
        Finish
            | Forget
            | HandOver
            | LessUrgent
            | Mark
            | MoreUrgent
            | Mute
            | Prepare
            | Snooze
            | Topic
            | Wait
    )
}

fn link_of(item: &Item) -> Option<&str> {
    Some(item.url.as_str()).filter(|url| !url.is_empty())
}
