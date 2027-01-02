//! The state of the terminal UI, and what each event does to it.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use jiff::{SignedDuration, Timestamp, ZonedDateTime};
use ratatui::style::Style;

use super::colors::Colors;
use super::dialog::{CommandsDialog, Dialog, Page, Purpose, TextDialog, cycle};
use super::icons;
use super::jobs::{JobReport, Jobs};
use super::keys::{Action, Keymap};
use super::line_editor::LineEditor;
use super::reports::RecapView;
use super::rows::{Row, View};
use super::screen;
use super::theme::{Theme, is_terminal_light};
use super::undo::Undo;
use crate::claude::{Cancel, Doing, ListedSession, Prompt, Skill};
use crate::clock;
use crate::commands::{UsageReport, this_month};
use crate::config::{IconSet, Look};
use crate::connector::{Accent, Connector};
use crate::engine::{CheckReport, Engine, News, Trigger, brief_of_now};
use crate::error::{Error, Result};
use crate::inbox::{Activity, CheckRecord, Item, Kind, Morning, OwnTab, SourceRecord, Usage};
use crate::session::PaneOptions;
use crate::text;
use crate::workspace::Workspace;

/// How long an item has to be on the screen before it counts as read.
const READ_AFTER: Duration = Duration::from_millis(1500);
/// Messages that can still be read after they left the bottom line.
const MAX_SAID: usize = 50;
/// Without a key for this long, nobody may be looking.
const AWAY_AFTER: Duration = Duration::from_mins(1);
/// Without a key for this long, the person comes back and wants to know what is new.
const BACK_AFTER: Duration = Duration::from_mins(5);
/// Name in the database of the moment of the last key.
const LAST_HERE: &str = "last_here";
/// How long a message stays at the bottom.
const TOAST_FOR: Duration = Duration::from_secs(5);
/// Errors stay longer, because they ask for something.
const PROBLEM_FOR: Duration = Duration::from_secs(15);
/// How long the second key of a pair can take.
const SECOND_KEY_WITHIN: Duration = Duration::from_secs(1);
/// How long a key after a number can still belong to it.
const COUNT_WITHIN: Duration = Duration::from_millis(400);
/// How long nobody may have seen that the selection moved.
const UNSEEN_FOR: Duration = Duration::from_hours(1);
/// Lines that the details scroll from the list.
const SCROLL: isize = 3;
/// Lines of the log that the screen knows.
const LOG_LINES: usize = 300;
/// Time between two looks at the sessions of this machine, while they are on the screen.
const SESSIONS_EVERY: Duration = Duration::from_secs(5);

/// The lists of the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Inbox,
    Waiting,
    Later,
    Done,
    Sessions,
    /// One that the person made, counted from the left.
    Own(usize),
}

impl Tab {
    /// The tabs that are always there, from left to right.
    pub const ALL: [Self; 5] =
        [Self::Inbox, Self::Waiting, Self::Later, Self::Done, Self::Sessions];

    /// Name on the screen.
    pub fn label(self) -> &'static str {
        match self {
            Self::Inbox => "Inbox",
            Self::Waiting => "Waiting",
            Self::Later => "Later",
            Self::Done => "Done",
            Self::Sessions => "Sessions",
            Self::Own(_) => "Your tab",
        }
    }
}

/// Name in the database of the choice to sort the inbox by topic.
const BY_TOPIC: &str = "view:by-topic";

/// Name in the database of the colours that people and topics have.
const COLORS: &str = "view:colors";

/// The half of the screen that the arrow keys move in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The list.
    List,
    /// The details of one item.
    Details,
}

/// What a row stands for, whatever its place in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// An item.
    Item(i64),
    /// A session that this app did not start.
    Other(String),
}

/// A message at the bottom of the screen.
#[derive(Debug)]
pub struct Toast {
    /// The message.
    pub text: String,
    /// Something went wrong.
    pub is_problem: bool,
    until: Instant,
}

/// A question about the inbox.
#[derive(Debug, Clone)]
pub struct Asked {
    /// When it was asked. It tells two questions apart.
    pub at: Instant,
    /// The question.
    pub question: String,
    /// The answer, once it is there.
    pub answer: Option<String>,
    /// The items that it is about.
    pub items: Vec<i64>,
    /// Nobody has seen the answer yet.
    pub is_new: bool,
}

/// A message that was at the bottom.
#[derive(Debug)]
pub struct Said {
    pub at: Timestamp,
    pub text: String,
    pub is_problem: bool,
}

/// Something that needs the whole terminal, so the main loop has to do it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    /// Run a session right here, because there is no tmux.
    Session(i64, PaneOptions),
    /// Edit the reply of an item.
    Edit(i64),
    /// Edit the reply of an item, and go back to the question whether to send it.
    EditToSend(i64),
    /// Edit the settings file.
    EditSettings,
    /// Edit the file of a connector.
    EditApp(String),
    /// Edit a prompt.
    EditPrompt(Prompt),
    /// Show every prompt in full.
    Prompts,
    /// Go to the shell, until `fg`.
    Suspend,
    /// Draw everything again, after another program wrote over it.
    Redraw,
}

/// A place in the details.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Jump {
    Reply,
    Step,
}

/// Sizes that drawing found out and key presses need.
#[derive(Debug, Clone, Copy, Default)]
pub struct Sizes {
    /// The window is large enough to show anything at all.
    pub is_usable: bool,
    /// List and details are side by side.
    pub is_split: bool,
    /// Lines of the details that fit.
    pub details_height: u16,
    /// Lines of the details in total.
    pub details_lines: u16,
    /// Lines of the list that are above the screen.
    pub list_offset: usize,
    /// Entries of the list that fit.
    pub list_page: usize,
    /// Lines of the open dialog's text that fit. `0` when none of it can be seen.
    pub dialog_page: u16,
    /// How far the open dialog can scroll.
    pub dialog_scroll_end: u16,
}

/// A check that runs right now.
#[derive(Debug)]
pub struct RunningCheck {
    /// What it is doing.
    pub line: String,
    /// Calls to the apps so far.
    pub calls: usize,
    /// When it started.
    pub since: Instant,
    /// Stops it. Missing when the engine started it, because then the engine stops it.
    pub cancel: Option<Cancel>,
}

impl RunningCheck {
    /// A check that was just started.
    pub fn new(cancel: Option<Cancel>) -> Self {
        Self { line: "Starting Claude".into(), calls: 0, since: Instant::now(), cancel }
    }

    /// How long it runs, such as `0:42`.
    pub fn age(&self) -> String {
        let seconds = self.since.elapsed().as_secs();
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

/// Work for one item that goes on in the background.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    /// Claude writes a reply.
    Drafting,
    /// A reply is on its way.
    Sending,
    /// A session starts in the background.
    Preparing,
}

impl Work {
    /// The work in words.
    pub fn label(self) -> &'static str {
        match self {
            Self::Drafting => "writing the reply",
            Self::Sending => "sending the reply",
            Self::Preparing => "starting in the background",
        }
    }
}

/// Whether the inbox closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closing {
    No,
    /// As soon as the reply that is written or sent right now is there.
    WhenReady,
    Now,
}

/// The whole state.
#[derive(Debug)]
pub struct App {
    pub(super) workspace: Workspace,
    pub(super) theme: Theme,
    pub(super) keys: Keymap,
    pub(super) now: ZonedDateTime,
    pub(super) items: Vec<Item>,
    pub(super) others: Vec<ListedSession>,
    pub(super) sources: Vec<SourceRecord>,
    pub(super) last_check: Option<CheckRecord>,
    /// What checks used, with the name of each period.
    pub(super) usage: Vec<(&'static str, Usage)>,
    pub(super) tab: Tab,
    pub(super) own_tabs: Vec<OwnTab>,
    /// See [`OwnTabs`](crate::inbox::OwnTabs).
    pub(super) sorted_until: i64,
    /// The tab of one's own that an item went to last.
    pub(super) last_tab: Option<usize>,
    pub(super) rows: Vec<Row>,
    pub(super) selected: Option<Target>,
    /// Which entries of the tab are listed, and how.
    pub(super) view: View,
    /// What came in after this is new to the person.
    pub(super) away_since: Timestamp,
    /// Items that the next `d`, `z` or `m` is for.
    pub(super) marked: BTreeSet<i64>,
    pub(super) side: Side,
    pub(super) scroll: u16,
    /// Where the next drawing of the details scrolls to.
    pub(super) jump: Option<Jump>,
    /// The step that was chosen in the details, with its item.
    pub(super) step_at: Option<(i64, usize)>,
    /// The words of a search. The list shows its results while there are any.
    pub(super) search: Option<LineEditor>,
    /// Keys go into the search field.
    pub(super) is_typing_search: bool,
    pub(super) dialog: Option<Dialog>,
    /// Words that were typed into a field before Esc closed it.
    pub(super) kept_words: BTreeMap<Purpose, String>,
    pub(super) toast: Option<Toast>,
    pub(super) check: Option<RunningCheck>,
    /// The items that a check looks at right now.
    pub(super) checking: BTreeSet<i64>,
    /// The end of the log of what Claude does.
    pub(super) activity: Vec<Activity>,
    /// What is being done for single items.
    pub(super) busy: BTreeMap<i64, Work>,
    pub(super) sizes: Sizes,
    /// Quits as soon as a session was opened, for a tmux popup.
    pub(super) is_popup: bool,
    /// The last question about the inbox.
    pub asked: Option<Asked>,
    /// The page about usage, once it is counted.
    pub(super) usage_report: Option<UsageReport>,
    /// What the recap is about, and its text once it is there.
    pub recap_view: RecapView,
    pub(super) recap: Option<String>,
    /// How the person writes, as Claude described it. It is not kept yet.
    pub style: Option<Vec<String>>,
    pub is_learning_style: bool,
    /// Claude's skills for the item in the dialog, once somebody asked for them.
    pub(super) skills: Option<Vec<Skill>>,
    /// The brief as it was when it opened, so its numbers don't move while somebody reads.
    pub brief: Morning,
    pub(super) request: Option<Request>,
    pub(super) closing: Closing,
    pub(super) undo: Vec<Undo>,
    /// What was undone, for doing it again.
    pub(super) redo: Vec<Undo>,
    /// Items to read again once the check that runs is done.
    pub(super) check_next: VecDeque<i64>,
    /// When the last check ended. The key that stops one starts the next.
    pub(super) checked_at: Option<Instant>,
    /// What was said at the bottom, oldest first. A line there is gone after some seconds.
    pub(super) said: VecDeque<Said>,
    /// Earlier questions with their answers, before and after the one that is shown.
    pub(super) asked_before: Vec<Asked>,
    pub(super) asked_after: Vec<Asked>,
    /// The colours of people and topics.
    pub(super) colors: Colors,
    /// The item whose session the key for the next one went to.
    pub(super) last_visit: Option<i64>,
    pub(super) jobs: Jobs,
    /// Where the engine reports to.
    events: Sender<News>,
    engine: Option<Engine>,
    version: i64,
    /// Since when the selected item is on the screen.
    pub(super) shown_since: Instant,
    last_key: Instant,
    /// Until when a key for the selected item only says which one that is. The selection moved
    /// without the person, or a moment ago.
    pub(super) guard_until: Option<Instant>,
    /// When a key last put the selected item away. The next one is under the cursor by then.
    pub(super) put_away_at: Option<Instant>,
    /// When `g` was pressed, the first half of `gg`, `gt` and `gT`.
    pressed_g: Option<Instant>,
    /// How many undo steps there were when Claude started to write a reply.
    pub(super) undo_at: BTreeMap<i64, usize>,
    /// When Ctrl+C was pressed. Only a second time quits.
    asked_to_quit: Option<Instant>,
    /// What is in the text field, as the database has it.
    typed_words: String,
    /// When to look at the sessions of this machine again.
    pub(super) next_sessions: Instant,
}

impl Drop for App {
    /// Work that nobody waits for any more must not go on using Claude.
    fn drop(&mut self) {
        let now = Timestamp::now().as_second().to_string();
        let _ = self.workspace.store.remember(LAST_HERE, &now);
        self.cancel_check();
        self.jobs.stop();
    }
}

impl App {
    /// Loads the inbox and starts the engine.
    pub fn new(
        workspace: Workspace,
        reports: Sender<JobReport>,
        events: Sender<News>,
        is_popup: bool,
    ) -> Result<Self> {
        let config = &workspace.config;
        let (themes, is_light) = (workspace.paths.themes_dir(), is_terminal_light());
        // A look with a mistake is no reason to keep somebody from their work.
        let (theme, mistake) = match Theme::load(&config.look, &themes, is_light) {
            Ok(theme) => (theme, None),
            Err(mistake) => (Theme::load(&Look::default(), &themes, is_light)?, Some(mistake)),
        };
        let mut app = Self {
            theme,
            keys: Keymap::new(&config.keys)?,
            now: ZonedDateTime::now(),
            items: Vec::new(),
            others: Vec::new(),
            sources: Vec::new(),
            last_check: None,
            usage: Vec::new(),
            tab: Tab::Inbox,
            own_tabs: Vec::new(),
            sorted_until: 0,
            last_tab: None,
            rows: Vec::new(),
            selected: None,
            view: View::default(),
            away_since: Timestamp::now(),
            marked: BTreeSet::new(),
            side: Side::List,
            scroll: 0,
            jump: None,
            step_at: None,
            search: None,
            is_typing_search: false,
            dialog: None,
            kept_words: BTreeMap::new(),
            toast: None,
            check: None,
            checking: BTreeSet::new(),
            activity: Vec::new(),
            busy: BTreeMap::new(),
            sizes: Sizes::default(),
            is_popup,
            asked: None,
            usage_report: None,
            recap_view: RecapView { month: this_month(), tab: None, is_for_others: false },
            recap: None,
            style: None,
            is_learning_style: false,
            skills: None,
            brief: Morning::default(),
            request: None,
            closing: Closing::No,
            undo: Vec::new(),
            redo: Vec::new(),
            check_next: VecDeque::new(),
            checked_at: None,
            said: VecDeque::new(),
            asked_before: Vec::new(),
            asked_after: Vec::new(),
            colors: Colors::default(),
            last_visit: None,
            jobs: Jobs::new(reports),
            events,
            engine: None,
            version: 0,
            shown_since: Instant::now(),
            last_key: Instant::now(),
            guard_until: None,
            put_away_at: None,
            pressed_g: None,
            undo_at: BTreeMap::new(),
            asked_to_quit: None,
            typed_words: String::new(),
            next_sessions: Instant::now(),
            workspace,
        };
        app.restart_engine()?;
        let last = app.workspace.store.setting(LAST_HERE)?;
        let last = last.and_then(|it| Timestamp::from_second(it.parse().ok()?).ok());
        app.away_since = last.unwrap_or(app.away_since);
        app.view.is_by_topic = app.workspace.store.setting(BY_TOPIC)?.is_some();
        let colors = app.workspace.store.setting(COLORS)?;
        app.colors = colors.and_then(|it| serde_json::from_str(&it).ok()).unwrap_or_default();
        app.reload()?;
        app.welcome_back();
        app.greet()?;
        app.report_problem(mistake.map_or(Ok(()), Err));
        Ok(app)
    }

    /// Starts the engine with the settings of now.
    pub(super) fn restart_engine(&mut self) -> Result<()> {
        // The old one has to let go of its lock first.
        self.engine = None;
        self.check.take_if(|check| check.cancel.is_none());
        self.engine = Some(Engine::start(&self.workspace, self.events.clone())?);
        Ok(())
    }

    /// Shows the brief when the person comes back on another day than they left.
    pub fn open_brief(&mut self) {
        let last = self.away_since.to_zoned_datetime(self.now.time_zone().clone()).date();
        let is_wanted = self.workspace.config.brief && !self.items.is_empty() && !self.is_popup;
        let is_free = self.dialog.is_none() && self.request.is_none() && !self.is_typing_search;
        if is_wanted && is_free && last < self.now.date() {
            let result = self.show_brief();
            self.report_problem(result);
        }
    }

    fn show_brief(&mut self) -> Result<()> {
        // A reminder can be due before the engine has looked.
        self.brief = brief_of_now(&self.workspace, &self.now)?;
        self.dialog = Some(Dialog::Page { page: Page::Brief, scroll: 0 });
        Ok(())
    }

    /// Says how much came in while nobody looked.
    fn welcome_back(&mut self) {
        let count = self.count_news();
        if count > 0 {
            let since = clock::moment(self.away_since, &self.now);
            self.say(format!("{count} new since {since}. Press . to see only those"));
        }
    }

    /// Says once that there is a new version, and always that something is wrong.
    fn greet(&mut self) -> Result<()> {
        const VERSION: &str = env!("CARGO_PKG_VERSION");
        let seen = self.workspace.store.setting("version")?;
        if seen.as_deref() != Some(VERSION) {
            self.workspace.store.remember("version", VERSION)?;
            // Without an old version, the inbox is new and so is everything in it.
            if seen.is_some() {
                self.say(format!("This is Couplet {VERSION}. Press c to see what changed"));
            } else if self.workspace.config.look.icons == IconSet::Nerd {
                self.say("Empty boxes in place of icons? Press , and choose plain ones");
            }
        }
        let broken = self.workspace.store.broken_items()?.len();
        if broken > 0 {
            let items = if broken == 1 { "1 item" } else { &format!("{broken} items") };
            let text = format!("{items} in inbox.db cannot be read. `couplet doctor` says which");
            self.toast(text, true);
        }
        Ok(())
    }

    /// Reads the items again and keeps the selection where it was.
    pub(super) fn reload(&mut self) -> Result<()> {
        let place = self.place();
        let was_unread = self.item().is_some_and(|item| item.unread);
        self.version = self.workspace.store.version()?;
        self.items = self.workspace.store.items()?;
        self.load_tabs()?;
        self.sources = self.workspace.store.sources()?;
        self.last_check = self.workspace.store.last_check()?;
        let log = self.workspace.store.activity(LOG_LINES)?;
        self.activity = log.into_iter().map(|(_, line)| line).collect();
        let days_ago = |days: i64| Timestamp::now() - SignedDuration::from_hours(24 * days);
        self.usage = vec![
            ("Last 24 hours", self.workspace.store.usage_since(days_ago(1))?),
            ("Last 7 days", self.workspace.store.usage_since(days_ago(7))?),
        ];
        if self.colors.add(&self.items) {
            self.workspace.store.remember(COLORS, &serde_json::to_string(&self.colors)?)?;
        }
        self.arrange_from(place);
        self.refresh_send_dialog();
        if !was_unread && self.item().is_some_and(|item| item.unread) {
            // News for the item that is open. It has not been on the screen for long.
            self.shown_since = Instant::now();
        }
        Ok(())
    }

    /// Remembers that the selection moved, when it is not on `before` any more. Nobody can see
    /// that as fast as a key follows, so the next key for an item only says which one it is.
    fn guard_selection(&mut self, before: Option<&Target>) {
        if before.is_some() && self.selected.as_ref() != before {
            self.guard_until = Some(Instant::now() + UNSEEN_FOR);
        }
    }

    /// Does what is due without a key press. Says whether the screen changed.
    pub fn tick(&mut self) -> Result<bool> {
        let before = self.selected.clone();
        let result = self.do_what_is_due();
        self.guard_selection(before.as_ref());
        result
    }

    fn do_what_is_due(&mut self) -> Result<bool> {
        self.now = ZonedDateTime::now();
        let mut changed = false;
        if let Some(problem) = self.workspace.store.take_file_problem() {
            self.toast(problem, true);
            changed = true;
        }
        if self.toast.as_ref().is_some_and(|toast| toast.until <= Instant::now()) {
            self.toast = None;
            changed = true;
        }
        if let Some(Dialog::Text(TextDialog { purpose, editor, .. })) = &self.dialog
            && editor.text() != self.typed_words
        {
            // The connection can break in the middle of a sentence.
            self.save_words(*purpose, editor.text());
            self.typed_words = editor.text().to_owned();
        }
        if self.workspace.store.version()? != self.version {
            self.reload()?;
            changed = true;
        }
        if self.tab == Tab::Sessions && self.next_sessions <= Instant::now() {
            self.next_sessions = Instant::now() + SESSIONS_EVERY;
            self.jobs.list_sessions(&self.workspace)?;
        }
        let is_shown = self.sizes.is_split || self.side == Side::Details;
        let is_here = self.last_key.elapsed() < AWAY_AFTER;
        if is_shown && is_here && self.dialog.is_none() && self.shown_since.elapsed() >= READ_AFTER
        {
            changed |= self.mark_read()?;
        }
        Ok(changed)
    }

    fn mark_read(&mut self) -> Result<bool> {
        let Some(id) = self.item().filter(|item| item.unread).map(|item| item.id) else {
            return Ok(false);
        };
        self.workspace.store.change(id, |item| item.unread = false)?;
        self.reload()?;
        Ok(true)
    }

    /// Handles a key.
    pub fn handle_key(&mut self, key: KeyEvent) {
        let away = self.last_key.elapsed();
        self.last_key = Instant::now();
        let is_back = away >= BACK_AFTER;
        if is_back {
            self.away_since = SignedDuration::try_from(away)
                .map_or(self.away_since, |away| Timestamp::now() - away);
        }
        // Terminals send Esc and a quick next key as Alt and that key. Without this, the
        // second key would still go to the dialog that Esc was meant to close.
        // In a text field, it can also be a letter that was typed with Alt by accident, and
        // no letter may act on the inbox.
        let is_edited = |field: &LineEditor| field.clone().handle(key);
        if key.modifiers.contains(KeyModifiers::ALT) && !self.field().is_some_and(is_edited) {
            let is_typing = self.field().is_some();
            self.handle_key(KeyCode::Esc.into());
            if !is_typing {
                self.handle_key(KeyEvent::new(key.code, key.modifiers - KeyModifiers::ALT));
            }
            return;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            // Whoever just left a session with it may press it once too often. Claude Code
            // wants it twice too.
            let is_second = self.asked_to_quit.is_some_and(|at| at.elapsed() < TOAST_FOR);
            self.asked_to_quit = Some(Instant::now());
            match self.closing {
                Closing::No if is_second => self.quit(),
                Closing::No => self.say("Press Ctrl+C again to quit"),
                // The second time means it.
                Closing::WhenReady | Closing::Now => self.closing = Closing::Now,
            }
            return;
        }
        if !self.sizes.is_usable && key.code != KeyCode::Char('q') {
            // Nobody can see what the key would do.
            return;
        }
        // A message has been read once the person goes on. A dialog may have covered it.
        if self.dialog.is_none() {
            self.toast = None;
        }
        let result = if let Some(dialog) = self.dialog.take() {
            self.handle_dialog(dialog, key)
        } else if self.is_typing_search {
            self.handle_search(key);
            Ok(())
        } else if key.code == KeyCode::Enter && self.marked_step().is_some() {
            // Only Enter ticks. `l` opens too, and is pressed twice by accident.
            self.toggle_step()
        } else {
            self.action_of(key).map_or(Ok(()), |action| self.act(action))
        };
        self.report_problem(result);
        if is_back {
            if self.toast.is_none() {
                self.welcome_back();
            }
            self.open_brief();
        }
    }

    /// What a key does. `g` waits for a second key, as in Vim, so that `gd` and other habits
    /// don't act on the first item.
    fn action_of(&mut self, key: KeyEvent) -> Option<Action> {
        let action = self.keys.action(key);
        if self.pressed_g.take().is_some_and(|at| at.elapsed() < SECOND_KEY_WITHIN) {
            return match key.code {
                KeyCode::Char('t') => Some(Action::NextTab),
                KeyCode::Char('T') => Some(Action::PreviousTab),
                KeyCode::Char('g') => Some(Action::First),
                KeyCode::Char(_) => None,
                _ => action,
            };
        }
        if key.code == KeyCode::Char('g') && action == Some(Action::First) {
            self.pressed_g = Some(Instant::now());
            return None;
        }
        if matches!((key.code, action), (KeyCode::Char('1'..='9'), Some(Action::Show(_)))) {
            // Whoever types `3d` means three items and not the first one in Later.
            self.guard_until = Some(Instant::now() + COUNT_WITHIN);
        } else if !matches!(action, Some(Action::Item(_))) {
            self.guard_until = None;
        }
        action
    }

    /// The text field that has the cursor.
    fn field(&self) -> Option<&LineEditor> {
        match &self.dialog {
            Some(Dialog::Text(dialog)) => Some(&dialog.editor),
            Some(Dialog::Folder(dialog)) => Some(&dialog.filter),
            Some(Dialog::Commands(dialog)) => Some(&dialog.filter),
            Some(Dialog::Snooze(dialog)) => dialog.typed.as_ref(),
            Some(_) => None,
            None => self.search.as_ref().filter(|_| self.is_typing_search),
        }
    }

    /// Closes the inbox, but not while a reply is written or on its way.
    pub(super) fn quit(&mut self) {
        let what = if self.is_doing(Work::Sending) {
            "A reply is on its way"
        } else if self.is_doing(Work::Drafting) {
            "Claude still writes a reply"
        } else {
            self.closing = Closing::Now;
            return;
        };
        self.closing = Closing::WhenReady;
        self.say(format!("{what}. Couplet closes after that. Ctrl+C closes it now"));
    }

    /// Whether this kind of work goes on for any item.
    fn is_doing(&self, work: Work) -> bool {
        self.busy.values().any(|it| *it == work)
    }

    /// Handles pasted text.
    pub fn handle_paste(&mut self, text: &str) {
        match &mut self.dialog {
            Some(Dialog::Text(dialog)) => dialog.editor.insert(text),
            Some(Dialog::Folder(dialog)) => dialog.filter.insert(text),
            Some(Dialog::Commands(dialog)) => dialog.filter.insert(text),
            Some(Dialog::Snooze(dialog)) => {
                if let Some(typed) = &mut dialog.typed {
                    typed.insert(text);
                }
            }
            None if self.is_typing_search => {
                if let Some(search) = &mut self.search {
                    search.insert(text);
                }
                self.arrange();
            }
            _ => {}
        }
    }

    /// Does what a key stands for.
    pub(super) fn act(&mut self, action: Action) -> Result<()> {
        match action {
            Action::Up => self.step(-1),
            Action::Down => self.step(1),
            Action::First => self.step(isize::MIN),
            Action::Last => self.step(isize::MAX),
            Action::PageUp => self.page(-1),
            Action::PageDown => self.page(1),
            Action::ScrollUp => self.scroll_by(-SCROLL),
            Action::ScrollDown => self.scroll_by(SCROLL),
            Action::PreviousSection => self.move_section(-1),
            Action::NextSection => self.move_section(1),
            Action::Open => return self.open_row(),
            Action::OtherSide => {
                self.side = match self.side {
                    Side::List if self.selected.is_some() => Side::Details,
                    _ => Side::List,
                };
            }
            Action::Back => self.back(),
            Action::Show(Tab::Own(index)) if index >= self.own_tabs.len() => {
                self.say(format!("There is no tab {} yet. F makes one", index + 6));
            }
            Action::Show(tab) => self.show(tab),
            Action::NextTab => self.show(cycle(&self.tabs(), self.tab, 1)),
            Action::PreviousTab => self.show(cycle(&self.tabs(), self.tab, -1)),
            Action::Tabs => self.open_tabs(),
            Action::Search => {
                // Marks on items that a search hides would be a surprise.
                if !self.marked.is_empty() {
                    self.say(format!("{} no longer selected", self.marked.len()));
                    self.marked.clear();
                }
                self.search = Some(LineEditor::default());
                self.is_typing_search = true;
                self.side = Side::List;
            }
            Action::Read(page) => {
                self.dialog = Some(Dialog::Page { page, scroll: page.start() });
            }
            Action::Commands => {
                self.dialog = Some(Dialog::Commands(CommandsDialog::default()));
            }
            Action::NextSession => return self.go_to_next_session(),
            Action::MarkAll => self.mark_all(),
            Action::News => self.show_news(),
            Action::Order => {
                self.view.is_reversed ^= !matches!(self.tab, Tab::Own(_));
                self.arrange();
                self.say(self.view.order_in(self.tab));
            }
            Action::ByTopic => {
                self.view.is_by_topic = !self.view.is_by_topic;
                let store = &self.workspace.store;
                if self.view.is_by_topic {
                    store.remember(BY_TOPIC, "yes")?;
                } else {
                    store.drop_setting(BY_TOPIC)?;
                }
                if self.tab == Tab::Inbox && self.search.is_none() {
                    self.arrange();
                } else {
                    self.show(Tab::Inbox);
                }
                self.say(if self.view.is_by_topic {
                    "Sorted by what it is about. # sorts by urgency again"
                } else {
                    "Sorted by urgency"
                });
            }
            Action::Ask => {
                if let Some(asked) = &mut self.asked {
                    asked.is_new = false;
                }
                self.ask(Purpose::Ask, "");
            }
            Action::LearnStyle => self.ask_learn_style(),
            Action::Brief => self.show_brief()?,
            Action::Remember => self.ask(Purpose::Remember, ""),
            Action::Usage => return self.open_usage(),
            Action::Recap => return self.open_recap(this_month()),
            Action::Settings => self.open_settings(),
            Action::Apps => self.open_apps(0),
            Action::Prompts => self.request = Some(Request::Prompts),
            Action::Quit => self.quit(),
            Action::Check => return self.check(Trigger::Person),
            Action::AddNote => self.ask(Purpose::Note, ""),
            Action::Undo => return self.take_back(),
            Action::Redo => return self.do_again(),
            Action::Suspend => self.request = Some(Request::Suspend),
            Action::Redraw => self.request = Some(Request::Redraw),
            Action::Item(action) => return self.act_on_item(action),
        }
        Ok(())
    }

    /// The colour of a person or a topic.
    pub fn name_style(&self, name: &str) -> Style {
        let own = self.workspace.config.own_color(name);
        self.theme.tag(own.or_else(|| self.colors.of(name)).unwrap_or_default())
    }

    /// Handles news from the engine.
    pub fn handle_event(&mut self, event: News) {
        let before = self.selected.clone();
        let result = match event {
            News::CheckProgress(doing) => {
                self.show_progress(&doing);
                Ok(())
            }
            News::CheckFinished(result) => {
                let is_for_me = result.as_ref().is_ok_and(|it| !it.needs_you.is_empty());
                let rung = if is_for_me { self.ring() } else { Ok(()) };
                self.finish_check(result).and(rung)
            }
            News::Woke(items) => {
                match items.as_slice() {
                    [item] => self.say(format!("{}: {}", item.name(), item.note)),
                    many => self.say(format!("{} items are back", many.len())),
                }
                self.ring().and(self.reload())
            }
            News::Problem(error) => Err(error),
        };
        self.guard_selection(before.as_ref());
        self.report_problem(result);
    }

    /// Over SSH, a notification would show on the other computer, and only a bell arrives here.
    fn ring(&self) -> Result<()> {
        let is_far = std::env::var_os("SSH_CONNECTION").is_some();
        if is_far && self.workspace.config.notify { screen::ring() } else { Ok(()) }
    }

    /// The title of the window: how much needs the person, also while another one is in front.
    pub fn window_title(&self) -> String {
        let name = self.workspace.paths.profile.as_ref();
        let name = name.map_or_else(|| "couplet".into(), |name| format!("couplet {name}"));
        match self.items.iter().filter(|item| item.is_work()).count() {
            0 => name,
            1 => format!("{name} · 1 needs you"),
            count => format!("{name} · {count} need you"),
        }
    }

    /// Handles the report of a job.
    pub fn handle_report(&mut self, report: JobReport) {
        let before = self.selected.clone();
        let result = match report {
            JobReport::CheckProgress(doing) => {
                self.show_progress(&doing);
                Ok(())
            }
            JobReport::Checked(result) => self.finish_check(result),
            JobReport::Sent { item_id, text, then, newest, result } => {
                self.finish_send(item_id, &text, then, newest, result)
            }
            JobReport::Drafted { item_id, wish, newest, result } => {
                self.finish_draft(item_id, &wish, newest, result)
            }
            JobReport::Answered { asked_at, result } => self.finish_answer(asked_at, result),
            JobReport::Counted(result) => self.finish_counting(result),
            JobReport::Learned(result) => self.finish_style(result),
            JobReport::Prepared { item_id, result } => {
                self.busy.remove(&item_id);
                result.and_then(|()| {
                    // With more than one, the line that counts them says more.
                    if self.toast.is_none() {
                        self.say("Claude prepares it in the background. Press a to look at it");
                    }
                    self.reload()
                })
            }
            JobReport::Sessions(sessions) => {
                let is_ours = |id: &str| {
                    self.items
                        .iter()
                        .any(|item| item.session.as_ref().is_some_and(|own| own.id == id))
                };
                self.others =
                    sessions.into_iter().filter(|other| !is_ours(&other.session_id)).collect();
                self.arrange();
                Ok(())
            }
        };
        self.guard_selection(before.as_ref());
        let has_failed = result.is_err();
        self.report_problem(result);
        let is_ready = !self.is_doing(Work::Sending) && !self.is_doing(Work::Drafting);
        if self.closing == Closing::WhenReady && is_ready {
            // A reply that did not work must not go unnoticed.
            // Neither must a note that the person writes while they wait.
            let has_reason = has_failed || self.dialog.is_some();
            self.closing = if has_reason { Closing::No } else { Closing::Now };
        }
    }

    fn show_progress(&mut self, doing: &Doing) {
        // The engine started it when nobody here did.
        let check = self.check.get_or_insert_with(|| RunningCheck::new(None));
        check.calls += usize::from(matches!(doing, Doing::Call { .. }));
        if let Some(line) = doing.headline() {
            check.line = line;
        }
        if let Doing::Items(items) = doing {
            self.checking = items.iter().copied().collect();
        }
    }

    fn finish_check(&mut self, result: Result<CheckReport>) -> Result<()> {
        let was_shown = self.check.take().is_some();
        self.checked_at = Some(Instant::now());
        self.checking.clear();
        // It can have ticked or added steps, and the cursor would stand on another one.
        self.step_at = None;
        self.reload()?;
        let report = match result {
            // New settings stopped it, and the engine starts it again when it is due.
            Err(Error::Cancelled) if !was_shown => return Ok(()),
            Ok(report) => report,
            Err(error) => {
                // Whoever stops a check wants quiet, and after a failure the next one fails too.
                self.check_next.clear();
                if matches!(error, Error::Cancelled) {
                    self.say("Stopped. Nothing is lost. What it used until then, nobody counts");
                    return Ok(());
                }
                return Err(error);
            }
        };
        match report.problem() {
            Some(problem) => self.toast(format!("{}. {problem}", report.summary()), true),
            None => self.say(report.summary()),
        }
        self.check_what_waits()
    }

    /// Reads the next item that somebody wanted to have read again during the check.
    fn check_what_waits(&mut self) -> Result<()> {
        self.check_next.pop_front().map_or(Ok(()), |id| self.check(Trigger::Item(id)))
    }

    /// Stops the check that is running, whoever started it.
    pub(super) fn cancel_check(&mut self) {
        let Some(check) = &mut self.check else {
            return;
        };
        check.line = "Stopping".into();
        match (&check.cancel, &self.engine) {
            (Some(cancel), _) => cancel.cancel(),
            (None, Some(engine)) => engine.cancel_check(),
            (None, None) => {}
        }
    }

    /// Whether something on the screen moves by itself.
    pub fn is_animated(&self) -> bool {
        let is_asking = self.asked.as_ref().is_some_and(|asked| asked.answer.is_none());
        self.check.is_some() || !self.busy.is_empty() || is_asking || self.is_learning_style
    }

    /// A sign and a colour that say where an item came from. Always two columns wide.
    pub(super) fn tag(&self, item: &Item) -> (String, Style) {
        if let Some(connector) = self.workspace.connector_of(item) {
            return self.connector_tag(connector);
        }
        let icon = match item.kind {
            Kind::Note => self.theme.icons.note,
            _ => self.theme.icons.script,
        };
        let tag = if icon.is_empty() { text::initials(&item.source) } else { icons::before(icon) };
        (tag, self.theme.tag(Accent::Orange))
    }

    /// The same for a connector.
    pub(super) fn connector_tag(&self, connector: &Connector) -> (String, Style) {
        let tag = if self.theme.has_icons() && !connector.icon.is_empty() {
            icons::before(&connector.icon)
        } else {
            connector.tag.clone()
        };
        (tag, self.theme.tag(connector.color))
    }

    pub(super) fn say(&mut self, text: impl Into<String>) {
        self.toast(text, false);
    }

    pub(super) fn toast(&mut self, text: impl Into<String>, is_problem: bool) {
        let stay = if is_problem { PROBLEM_FOR } else { TOAST_FOR };
        let text = text::single_line(&text.into());
        self.said.push_back(Said { at: Timestamp::now(), text: text.clone(), is_problem });
        if self.said.len() > MAX_SAID {
            self.said.pop_front();
        }
        self.toast = Some(Toast { text, is_problem, until: Instant::now() + stay });
    }

    pub(super) fn report_problem(&mut self, result: Result<()>) {
        match result {
            Ok(()) => {}
            Err(Error::Cancelled) => self.say("Stopped"),
            Err(error) => self.toast(error.to_string(), true),
        }
    }
}
