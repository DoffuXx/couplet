//! What dialogs hold. `dialog_keys.rs` says what keys do in them, `view/dialogs.rs` how
//! they look.

use std::path::PathBuf;
use std::time::Instant;

use crossterm::event::{KeyCode, KeyEvent};
use jiff::{Timestamp, ZonedDateTime};

use super::apps::AppsDialog;
use super::line_editor::LineEditor;
use super::settings::SettingsDialog;
use super::tabs::TabsDialog;
use crate::claude::Prompt;
use crate::clock;
use crate::config::{OpenIn, SessionMode};
use crate::connector::OutgoingReply;
use crate::inbox::{Item, ItemFile};
use crate::session::LaunchOptions;

/// The dialog on top of the inbox.
#[derive(Debug)]
pub enum Dialog {
    /// Something to read.
    Page {
        /// What it is about.
        page: Page,
        /// First line that is shown.
        scroll: u16,
    },
    /// Theme, icons and other settings.
    Settings(Box<SettingsDialog>),
    /// Which apps are read, and the prompts.
    Apps(AppsDialog),
    /// The person's own tabs, and where the chosen items go.
    Tabs(TabsDialog),
    /// When the chosen items come back.
    Snooze(SnoozeDialog),
    /// The last look before a reply is sent.
    Send(Box<SendDialog>),
    /// How a session starts.
    Session(SessionDialog),
    /// Where a session works.
    Folder(FolderDialog),
    /// One line of text.
    Text(TextDialog),
    /// Every command, found by its words.
    Commands(CommandsDialog),
    /// Why a key did nothing. It takes the keys that were meant for a text field.
    Notice {
        /// The reason.
        text: String,
        /// Keys that close it and do what they always do, when one of them comes first.
        /// Later ones belong to a sentence that somebody types without looking.
        keys: &'static str,
    },
    /// Something that is asked about once more, because it is hard to take back.
    Confirm(Confirm),
}

impl Dialog {
    /// A [`Dialog::Notice`] that only Esc closes.
    pub fn notice(text: impl Into<String>) -> Self {
        Self::Notice { text: text.into(), keys: "" }
    }
}

/// Items that are about to be deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Forget {
    pub items: Vec<i64>,
    /// What they are called in a sentence.
    pub name: String,
    /// Their titles, when it is more than one.
    pub titles: Vec<String>,
    /// Their Markdown files. They go too, unless the person keeps them.
    pub files: Vec<ItemFile>,
}

/// What [`Dialog::Confirm`] asks about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Confirm {
    /// Finish this many items at once.
    Finish(usize),
    /// Mute this many items at once.
    Mute(usize),
    /// Let Claude read this many messages that the person wrote, from these apps.
    LearnStyle(usize, String),
    /// Bring this many finished items back at once.
    OpenAgain(usize),
    /// Delete items for good.
    Forget(Forget),
}

/// The commands to choose from.
#[derive(Debug, Default)]
pub struct CommandsDialog {
    /// Filters the list.
    pub filter: LineEditor,
    /// The choice that is marked, counted in [`commands`](super::keys::commands).
    pub choice: usize,
}

/// The pages that are only there to be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    /// All keys.
    Help,
    /// Connectors, limits and usage.
    Sources,
    /// What changed in this version and the ones before.
    ChangeLog,
    /// What Claude does, step by step.
    Activity,
    /// What needs the person today.
    Brief,
    /// How the person writes, before it is kept.
    Style,
    /// What was done and what is next, to paste somewhere.
    Standup,
    /// A month in one page.
    Recap,
    /// How many tokens Claude used.
    Usage,
    /// Every reply that was posted.
    Sent,
    /// What leaves this machine, and what stays.
    Privacy,
    /// What Claude gets about the selected item.
    Prompt,
    /// What was said at the bottom.
    Said,
}

impl Page {
    /// Scrolls to the end of a page, and stays there when it gets longer.
    pub const END: u16 = u16::MAX;

    /// The line that it opens at. A log opens at its newest one.
    pub fn start(self) -> u16 {
        if matches!(self, Self::Activity | Self::Sent | Self::Said) { Self::END } else { 0 }
    }
}

/// When items come back.
#[derive(Debug)]
pub struct SnoozeDialog {
    /// The items, as they were when the dialog opened.
    pub items: Vec<Item>,
    /// The choice that is marked, counted in [`Snooze::ALL`](crate::clock::Snooze::ALL). The
    /// one after them is a moment that the person types.
    pub choice: usize,
    /// The moment that is being typed.
    pub typed: Option<LineEditor>,
}

/// The last look before a reply is sent.
#[derive(Debug)]
pub struct SendDialog {
    /// The item.
    pub item_id: i64,
    /// Where it goes, in words.
    pub target: String,
    /// The title of the item, because a place alone can be that of another one.
    pub title: String,
    /// The words.
    pub text: String,
    /// The time of the newest message that the person can know. See [`Item::newest`].
    pub newest: Timestamp,
    /// The place in the app, as the app names it.
    pub address: String,
    /// The exact call.
    pub reply: OutgoingReply,
    /// When these words came to the screen.
    pub opened: Instant,
    /// What changed while the dialog was open. It stays until the next key.
    pub alert: Option<&'static str>,
    /// What the person should know first.
    pub warnings: Vec<String>,
    /// What is true about the work, whatever the reply says.
    pub facts: Vec<String>,
    /// When to remind the person of what they wrote. Then there is one more choice.
    pub remind_at: Option<Timestamp>,
    /// The choice that is marked, counted in [`SendDialog::choices`].
    pub choice: usize,
    /// The width that the text was wrapped to. With another one, reading starts again.
    pub width: usize,
    /// First line of the text that is shown.
    pub scroll: u16,
}

impl SendDialog {
    /// Every choice, in the order of the dialog.
    pub fn choices(&self) -> Vec<SendChoice> {
        let promise = self.remind_at.map(SendChoice::Remind);
        SendChoice::ALL.into_iter().chain(promise).collect()
    }
}

/// What happens in [`SendDialog`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendChoice {
    /// Send it. The item waits for an answer.
    Wait,
    /// Send it. The item stays in the inbox.
    Keep,
    /// Send it. The item is done.
    Finish,
    /// Do not send it yet.
    Edit,
    /// Send it. The item comes back a little before the time that the reply names.
    Remind(Timestamp),
}

impl SendChoice {
    /// Every choice that is always there, in the order of the dialog.
    pub const ALL: [Self; 4] = [Self::Wait, Self::Keep, Self::Finish, Self::Edit];

    /// The place of the only choice that sends nothing.
    pub const EDIT: usize = 3;

    /// The place of the choice that fits most likely.
    ///
    /// Work that is left keeps the item open. A question waits for its answer, and so does
    /// work that is handed to somebody else. "I'll look at it" is no answer yet, so an item with
    /// steps to do before the answer stays too. Anything else settles it.
    pub fn likely(item: &Item, reply: &str) -> usize {
        let likely = if item.handed_to().is_some() {
            // Somebody else has it, and words to them don't change that.
            Self::Wait
        } else if !item.is_settled_by_reply() {
            Self::Keep
        } else if reply.contains(['?', '？', '؟']) || item.addressee(reply) != item.from {
            Self::Wait
        } else if item.has_steps_before_answer() {
            Self::Keep
        } else {
            Self::Finish
        };
        Self::ALL.iter().position(|choice| *choice == likely).unwrap_or(0)
    }

    /// The choice in words.
    pub fn label(self, now: &ZonedDateTime) -> String {
        match self {
            Self::Wait => "Send, and it's their turn".into(),
            Self::Keep => "Send, and I still have work here".into(),
            Self::Finish => "Send, and I'm done with it".into(),
            Self::Edit => "Edit it first".into(),
            Self::Remind(at) => format!("Send, and remind me {}", clock::moment(at, now)),
        }
    }
}

/// How a session starts.
#[derive(Debug)]
pub struct SessionDialog {
    /// The item.
    pub item_id: i64,
    /// The choices so far.
    pub options: LaunchOptions,
    /// The field that is marked.
    pub field: SessionField,
    /// It has not started yet. Later, its folder and mode are Claude Code's business.
    pub is_new: bool,
}

/// The fields of [`SessionDialog`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionField {
    Folder,
    Worktree,
    Mode,
    OpenIn,
    RemoteControl,
}

impl SessionField {
    /// Every field, from top to bottom.
    pub const ALL: [Self; 5] =
        [Self::Folder, Self::Worktree, Self::Mode, Self::OpenIn, Self::RemoteControl];
}

impl SessionDialog {
    /// The fields that can still be changed.
    pub fn fields(&self) -> &'static [SessionField] {
        const LATER: usize = 3;
        if self.is_new { &SessionField::ALL } else { &SessionField::ALL[LATER..] }
    }

    /// Moves to another field.
    pub fn move_by(&mut self, step: isize) {
        self.field = cycle(self.fields(), self.field, step);
    }

    /// Changes the marked field to its next or previous value.
    pub fn change_by(&mut self, step: isize) {
        let options = &mut self.options;
        match self.field {
            SessionField::Folder => {}
            // Only git can make one.
            SessionField::Worktree => {
                options.worktree = !options.worktree && options.folder.join(".git").exists();
            }
            SessionField::Mode => options.mode = cycle(&SessionMode::ALL, options.mode, step),
            SessionField::OpenIn => options.open_in = cycle(&OpenIn::ALL, options.open_in, step),
            SessionField::RemoteControl => options.remote_control = !options.remote_control,
        }
    }
}

/// Where a session works.
#[derive(Debug)]
pub struct FolderDialog {
    /// The item.
    pub item_id: i64,
    /// More items that the same folder is for.
    pub others: Vec<i64>,
    /// Everything else about the session.
    pub options: LaunchOptions,
    /// What happens once the folder is chosen.
    pub then: Then,
    /// Filters the list, or is a path.
    pub filter: LineEditor,
    /// Folders to choose from.
    pub folders: Vec<PathBuf>,
    /// The choice that is marked, counted in [`FolderDialog::matches`].
    pub choice: usize,
}

/// What follows the choice of a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Then {
    /// Open the session.
    Open,
    /// Prepare it in the background.
    Prepare,
    /// Go back to the other options.
    ShowOptions,
}

impl FolderDialog {
    /// The folders that fit what was typed.
    pub fn matches(&self) -> Vec<&PathBuf> {
        let words: Vec<_> = self.filter.text().split_whitespace().map(str::to_lowercase).collect();
        self.folders
            .iter()
            .filter(|folder| {
                let path = folder.to_string_lossy().to_lowercase();
                words.iter().all(|word| path.contains(word))
            })
            .collect()
    }

    /// The folder that Enter picks: a typed path, or the marked entry.
    pub fn picked(&self) -> Option<PathBuf> {
        let typed = self.filter.text().trim();
        if typed.starts_with(['/', '~']) {
            let folder = crate::config::expand_home(typed);
            if folder.is_dir() {
                return Some(folder);
            }
        }
        self.matches().get(self.choice).map(|folder| (*folder).clone())
    }
}

/// One line of text.
#[derive(Debug)]
pub struct TextDialog {
    /// What it is for.
    pub purpose: Purpose,
    /// The text.
    pub editor: LineEditor,
    /// First line of the answer that is shown. Only for [`Purpose::Ask`].
    pub scroll: u16,
    /// The items that it is for, as they were when it opened. Only for [`Purpose::HandOver`]
    /// and [`Purpose::Topic`].
    pub items: Vec<Item>,
    /// The marked one of the lines below the field.
    pub choice: Option<usize>,
}

/// What a [`TextDialog`] is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Purpose {
    /// Rough words for a reply to this item.
    Wish(i64),
    /// A new note.
    Note,
    /// The name of a new app.
    NewApp,
    /// The next line for the session of this item, or the first one.
    Tell(i64),
    /// What the items are about. It names the item under the cursor.
    Topic(i64),
    /// Who has the items now, and when to ask again. It names the item under the cursor.
    HandOver(i64),
    /// Something about the person that Claude should know.
    Remember,
    /// A question about the inbox.
    Ask,
    /// The name of a new tab.
    NewTab,
    /// Another name for a tab.
    RenameTab(usize),
    /// What goes into a tab by itself.
    TabWords(usize),
}

impl Purpose {
    /// Name in the database of the words that were typed for it. An item's number comes last,
    /// so [`Store::forget`](crate::inbox::Store::forget) finds it.
    pub fn key(self) -> String {
        match self {
            Self::Wish(id) => format!("words:wish:{id}"),
            Self::Tell(id) => format!("words:tell:{id}"),
            Self::Topic(id) => format!("words:topic:{id}"),
            Self::Note => "words:note".into(),
            Self::NewApp => "words:app".into(),
            Self::HandOver(id) => format!("words:hand-over:{id}"),
            Self::Remember => "words:remember".into(),
            Self::Ask => "words:ask".into(),
            Self::NewTab | Self::RenameTab(_) | Self::TabWords(_) => "words:tab".into(),
        }
    }
}

impl Purpose {
    /// The prompt that decides what Claude makes of the words.
    pub fn prompt(self) -> Option<Prompt> {
        match self {
            Self::Ask => Some(Prompt::Ask),
            Self::Wish(_) => Some(Prompt::Draft),
            Self::Remember => Some(Prompt::AboutMe),
            _ => None,
        }
    }
}

/// What a key means in a numbered list of choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Menu {
    /// Mark this choice.
    Mark(usize),
    /// Take this choice.
    Take(usize),
}

impl Menu {
    /// Reads a key. `Enter` takes the marked choice, a number takes its own.
    pub fn read(key: KeyEvent, choice: usize, count: usize) -> Option<Self> {
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => Some(Self::Mark(choice.saturating_sub(1))),
            KeyCode::Down | KeyCode::Char('j') => {
                Some(Self::Mark((choice + 1).min(count.saturating_sub(1))))
            }
            KeyCode::Enter => Some(Self::Take(choice)),
            KeyCode::Char(c) => {
                let number = usize::try_from(c.to_digit(10)?).ok()?;
                (1..=count).contains(&number).then(|| Self::Take(number - 1))
            }
            _ => None,
        }
    }
}

/// The value `step` places away, starting again at the other end.
pub fn cycle<T: Copy + PartialEq>(all: &[T], current: T, step: isize) -> T {
    let at = all.iter().position(|value| *value == current).unwrap_or(0);
    let count = all.len();
    all[at.saturating_add(count).saturating_add_signed(step) % count]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cycling_wraps_around() {
        assert_eq!(cycle(&[1, 2, 3], 3, 1), 1);
        assert_eq!(cycle(&[1, 2, 3], 1, -1), 3);
    }

    #[test]
    fn the_likely_choice_follows_the_words() {
        use crate::inbox::{Kind, Step};
        let mut item = Item::new("a", "1", "x", Kind::Mention, jiff::Timestamp::UNIX_EPOCH);
        let likely = |item: &Item, reply| SendChoice::ALL[SendChoice::likely(item, reply)];
        assert_eq!(likely(&item, "The voucher wins."), SendChoice::Finish);
        assert_eq!(likely(&item, "Which one do you mean?"), SendChoice::Wait);
        item.triage.coding = true;
        item.triage.steps = vec![Step { text: "fix".into(), done: false }];
        assert_eq!(likely(&item, "I'm on it."), SendChoice::Keep);
    }

    #[test]
    fn numbers_beyond_the_menu_do_nothing() {
        let key = |code| KeyEvent::from(code);
        assert_eq!(Menu::read(key(KeyCode::Char('2')), 0, 3), Some(Menu::Take(1)));
        assert_eq!(Menu::read(key(KeyCode::Char('4')), 0, 3), None);
        assert_eq!(Menu::read(key(KeyCode::Char('0')), 0, 3), None);
        assert_eq!(Menu::read(key(KeyCode::Down), 2, 3), Some(Menu::Mark(2)));
    }
}
