//! Every key in one table. The program reads it to act, the help screen to explain, and
//! the settings to give an action one more key.

use std::collections::BTreeMap;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::app::Tab;
use super::dialog::Page;
use crate::error::{Error, Result};

/// Something a key does. The table below says it in words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Up,
    Down,
    First,
    Last,
    PageUp,
    PageDown,
    ScrollUp,
    ScrollDown,
    PreviousSection,
    NextSection,
    Open,
    OtherSide,
    Back,
    Show(Tab),
    NextTab,
    PreviousTab,
    Search,
    Check,
    AddNote,
    Undo,
    Redo,
    Suspend,
    Redraw,
    Settings,
    Apps,
    Prompts,
    Tabs,
    Commands,
    NextSession,
    MarkAll,
    News,
    Order,
    ByTopic,
    Ask,
    Brief,
    LearnStyle,
    Remember,
    Recap,
    Usage,
    Quit,
    /// Opens something to read.
    Read(Page),
    /// Something that needs a selected item.
    Item(ItemAction),
}

/// Something a key does to the selected item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemAction {
    OpenSession,
    SessionOptions,
    Prepare,
    Tell,
    Skill,
    ShowPrompt,
    Topic,
    Tick,
    Untick,
    LookCloser,
    Send,
    Edit,
    Wish,
    CopyDraft,
    Finish,
    Snooze,
    Wait,
    Mark,
    OpenLink,
    OpenPull,
    CopyLink,
    NextRelated,
    Forget,
    Mute,
    HandOver,
    MoreUrgent,
    LessUrgent,
    /// Up and down in a tab of one's own.
    MoveUp,
    MoveDown,
}

/// A key press.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Key {
    /// A sign.
    Char(char),
    /// A letter that is pressed together with Ctrl.
    Ctrl(char),
    /// Any other key.
    Code(KeyCode),
}

impl Key {
    fn of(event: KeyEvent) -> Option<Self> {
        match (event.code, event.modifiers.contains(KeyModifiers::CONTROL)) {
            (KeyCode::Char(sign), false) => Some(Self::Char(sign)),
            (KeyCode::Char(sign), true) => Some(Self::Ctrl(sign.to_ascii_lowercase())),
            (code, false) => Some(Self::Code(code)),
            (_, true) => None,
        }
    }

    /// Reads a key as the settings write it: `c`, `ctrl+n` or `f5`.
    fn parse(text: &str) -> Option<Self> {
        let only = |text: &str| text.chars().next().filter(|sign| sign.len_utf8() == text.len());
        if let Some(sign) = only(text) {
            return Some(Self::Char(sign));
        }
        let text = text.to_lowercase();
        if let Some(letter) = text.strip_prefix("ctrl+").and_then(only) {
            return letter.is_ascii_lowercase().then_some(Self::Ctrl(letter));
        }
        let number = text.strip_prefix('f')?.parse().ok()?;
        (1..=12).contains(&number).then_some(Self::Code(KeyCode::F(number)))
    }
}

/// One line of the help screen.
#[derive(Debug, Clone, Copy)]
pub struct Binding {
    /// Name in the settings.
    name: &'static str,
    /// The keys. The help shows `shown` instead.
    keys: &'static [Key],
    /// The keys as people read them. Empty when another line speaks for this one.
    pub shown: &'static str,
    /// What it does.
    action: Action,
    /// What it does, in words.
    pub help: &'static str,
}

/// Bindings that belong together.
#[derive(Debug, Clone, Copy)]
pub struct Group {
    /// Title on the help screen.
    pub title: &'static str,
    /// Its keys.
    pub bindings: &'static [Binding],
}

const fn bind(
    name: &'static str,
    keys: &'static [Key],
    shown: &'static str,
    action: Action,
    help: &'static str,
) -> Binding {
    Binding { name, keys, shown, action, help }
}

use Action::Item;
use ItemAction::{
    CopyDraft, CopyLink, Edit, Finish, Forget, HandOver, LessUrgent, LookCloser, Mark, MoreUrgent,
    MoveDown, MoveUp, Mute, NextRelated, OpenLink, OpenPull, OpenSession, Prepare, Send,
    SessionOptions, ShowPrompt, Skill, Snooze, Tell, Tick, Topic, Untick, Wait, Wish,
};
use Key::{Char, Code, Ctrl};
use KeyCode::{BackTab, End, Enter, Esc, Home, Left, PageDown, PageUp, Right};

/// All keys. One line each, so they can be compared.
#[rustfmt::skip]
pub const GROUPS: [Group; 5] = [
    Group {
        title: "Work on it",
        bindings: &[
            bind("session", &[Char('a')], "a", Item(OpenSession), "Open its Claude session, or go back"),
            bind("session-options", &[Char('A')], "A", Item(SessionOptions), "Choose folder and mode first"),
            bind("prepare", &[Char('b')], "b", Item(Prepare), "Let Claude prepare it in the background"),
            bind("next-session", &[Char('N')], "N", Action::NextSession, "Go to the next Claude session that waits for you"),
            bind("tell", &[Char('T')], "T", Item(Tell), "Write to Claude: the first thing it should do, or the next one. / lists your skills"),
            bind("skill", &[Char('S')], "S", Item(Skill), "Use one of your Claude skills on it"),
            bind("prompt", &[Char('P')], "P", Item(ShowPrompt), "Show what Claude gets about it, word for word"),
            bind("tick", &[Char('x')], "x", Item(Tick), "Tick the next step"),
            bind("untick", &[Char('X')], "X", Item(Untick), "Take the last tick back"),
            bind("read-again", &[Char('R')], "R", Item(LookCloser), "Read this one again, completely"),
        ],
    },
    Group {
        title: "Answer",
        bindings: &[
            bind("send", &[Char('s')], "s", Item(Send), "Look at the reply once more, and then send it"),
            bind("edit", &[Char('e')], "e", Item(Edit), "Edit the reply in your editor"),
            bind("write", &[Char('w')], "w", Item(Wish), "Answer: say roughly what you mean and Claude writes it, or take your own words"),
            bind("copy", &[Char('y')], "y", Item(CopyDraft), "Copy the reply"),
        ],
    },
    Group {
        title: "Put it away",
        bindings: &[
            bind("done", &[Char('d')], "d", Item(Finish), "Done, or open again"),
            bind("later", &[Char('z')], "z", Item(Snooze), "Later: choose when it comes back"),
            bind("their-turn", &[Char('m')], "m", Item(Wait), "Their turn: you wait for an answer, and it comes back with one"),
            bind("hand-over", &[Char('M')], "M", Item(HandOver), "Somebody else has it now: name them, and when you want to ask again"),
            bind("more-urgent", &[Char('+')], "+ -", Item(MoreUrgent), "More urgent, less urgent. It stays like that until there is news"),
            bind("less-urgent", &[Char('-')], "", Item(LessUrgent), "Less urgent"),
            bind("move-up", &[Char('<')], "< >", Item(MoveUp), "Move it up or down. In your own tabs, the order is yours"),
            bind("move-down", &[Char('>')], "", Item(MoveDown), "Move it down"),
            bind("topic", &[], "", Item(Topic), "Say what it is about, so it stands with others about the same"),
            bind("mark", &[Char(' '), Char('v')], "Space v", Item(Mark), "Select it, then d, z, m or b takes all of them"),
            bind("mark-all", &[Char('V')], "V", Action::MarkAll, "Select the whole list, or nothing. Good after a search"),
            bind("undo", &[Char('u')], "u ^r", Action::Undo, "Undo, and do it again"),
            bind("redo", &[Ctrl('r')], "", Action::Redo, "Do again what was undone"),
            bind("mute", &[], "", Item(Mute), "Never bring it back, whatever is written there. Again, or d, takes that back"),
            bind("forget", &[], "", Item(Forget), "Delete it here for good, after a question"),
        ],
    },
    Group {
        title: "Get around",
        bindings: &[
            bind("down", &[Code(KeyCode::Down), Char('j')], "j ↓", Action::Down, "Down"),
            bind("up", &[Code(KeyCode::Up), Char('k')], "k ↑", Action::Up, "Up"),
            bind("first", &[Code(Home), Char('g')], "gg", Action::First, "First"),
            bind("last", &[Code(End), Char('G')], "G", Action::Last, "Last"),
            bind("next-section", &[Char('}')], "{ }", Action::NextSection, "Section before, section after"),
            bind("previous-section", &[Char('{')], "", Action::PreviousSection, "Section before"),
            bind("open", &[Code(Enter), Code(Right), Char('l')], "l Enter", Action::Open, "Read it"),
            bind("back", &[Code(Esc), Code(Left), Char('h')], "h Esc", Action::Back, "Back to the list"),
            bind("other-side", &[Code(KeyCode::Tab)], "Tab", Action::OtherSide, "Switch between list and details"),
            bind("scroll-down", &[Char('J')], "J K", Action::ScrollDown, "Scroll the details while you stay in the list"),
            bind("scroll-up", &[Char('K')], "", Action::ScrollUp, "Scroll the details up"),
            bind("page-down", &[Code(PageDown), Ctrl('d'), Ctrl('f')], "^d ^u", Action::PageDown, "Page down, page up. ^f and ^b too"),
            bind("page-up", &[Code(PageUp), Ctrl('u'), Ctrl('b')], "", Action::PageUp, "Page up"),
            bind("previous-tab", &[Char('H'), Char('[')], "H L", Action::PreviousTab, "Tab before, tab after. [ and ] too"),
            bind("next-tab", &[Char('L'), Char(']'), Code(BackTab)], "", Action::NextTab, "Tab after"),
            bind("inbox", &[Char('1')], "1 to 5", Action::Show(Tab::Inbox), "Go to a tab"),
            bind("waiting", &[Char('2')], "", Action::Show(Tab::Waiting), "Go to Waiting"),
            bind("put-away", &[Char('3')], "", Action::Show(Tab::Later), "Go to Later"),
            bind("finished", &[Char('4')], "", Action::Show(Tab::Done), "Go to Done"),
            bind("sessions", &[Char('5')], "", Action::Show(Tab::Sessions), "Go to Sessions"),
            bind("own-tab-1", &[Char('6')], "6 to 9", Action::Show(Tab::Own(0)), "Go to a tab of your own"),
            bind("own-tab-2", &[Char('7')], "", Action::Show(Tab::Own(1)), "Go to your second tab"),
            bind("own-tab-3", &[Char('8')], "", Action::Show(Tab::Own(2)), "Go to your third tab"),
            bind("own-tab-4", &[Char('9')], "", Action::Show(Tab::Own(3)), "Go to your fourth tab"),
            bind("tabs", &[Char('F')], "F", Action::Tabs, "Put it into a tab of your own. New, rename, move and remove are there too"),
            bind("search", &[Char('/')], "/", Action::Search, "Search everything"),
            bind("news", &[Char('.')], ".", Action::News, "Only what is new since you were away"),
            bind("order", &[Char('O')], "O", Action::Order, "Oldest first in each section, or newest first again"),
            bind("by-topic", &[Char('#')], "#", Action::ByTopic, "Sort the inbox by what it is about, or by how soon it matters"),
            bind("related", &[Char('t')], "t", Item(NextRelated), "Go to a related item"),
        ],
    },
    Group {
        title: "Everything else",
        bindings: &[
            bind("check", &[Char('r')], "r", Action::Check, "Check your apps now, or stop the check"),
            bind("note", &[Char('n')], "n", Action::AddNote, "Add something yourself. With @fri 14:00 at the end, it reminds you then"),
            bind("browser", &[Char('o')], "o", Item(OpenLink), "Open it in the browser"),
            bind("pull-request", &[Char('p')], "p", Item(OpenPull), "Open its pull request"),
            bind("copy-link", &[Char('Y')], "Y", Item(CopyLink), "Copy its link"),
            bind("activity", &[Char('f')], "f", Action::Read(Page::Activity), "Follow what Claude is doing, step by step"),
            bind("sources", &[Char('i')], "i", Action::Read(Page::Sources), "Sources, limits and usage"),
            bind("settings", &[Char(',')], ",", Action::Settings, "Theme, icons and other settings"),
            bind("apps", &[Char('I')], "I", Action::Apps, "Add apps, turn them off, edit prompts"),
            bind("prompts", &[Char('E')], "E", Action::Prompts, "Every prompt in full: what Claude is told, and how to change it"),
            bind("change-log", &[Char('c')], "c", Action::Read(Page::ChangeLog), "What changed in Couplet"),
            bind("ask", &[Char('Q')], "Q", Action::Ask, "Ask Claude about your inbox: what did I promise Aisha?"),
            bind("brief", &[Char('B')], "B", Action::Brief, "The morning brief: what needs you today, and who has something of yours"),
            bind("remember", &[], "", Action::Remember, "Tell Claude something about you, for every check and reply"),
            bind("learn-style", &[], "", Action::LearnStyle, "Let Claude look at how you write, so that replies sound like you"),
            bind("standup", &[], "", Action::Read(Page::Standup), "What you did and what is next, to paste for your team"),
            bind("recap", &[], "", Action::Recap, "Your month in one page: what you finished, for whom, and what it took"),
            bind("usage", &[Char('U')], "U", Action::Usage, "How many tokens Claude used, by day and by what it was for"),
            bind("sent", &[], "", Action::Read(Page::Sent), "Every reply that was posted from here, word for word"),
            bind("privacy", &[], "", Action::Read(Page::Privacy), "What leaves this machine, and what stays"),
            bind("commands", &[Char(':'), Ctrl('p')], ": ^p", Action::Commands, "Find a command by its words, and run it"),
            bind("messages", &[], "", Action::Read(Page::Said), "What was said at the bottom, in case you looked away"),
            bind("suspend", &[Ctrl('z')], "^z", Action::Suspend, "Go to your shell. `fg` comes back"),
            bind("redraw", &[Ctrl('l')], "", Action::Redraw, "Draw the screen again"),
            bind("help", &[Char('?')], "?", Action::Read(Page::Help), "This help"),
            bind("quit", &[Char('q')], "q", Action::Quit, "Quit. Sessions keep running"),
        ],
    },
];

/// Other words that people type for a command.
const ALSO: [(&str, &str); 33] = [
    ("undo", "go back oops mistake wrong revert restore cancel"),
    ("write", "answer reply respond message"),
    ("send", "answer reply respond post"),
    ("edit", "answer reply respond editor"),
    ("messages", "history notification toast error warning"),
    ("redo", "undo back again"),
    ("by-topic", "group similar category"),
    ("skill", "slash command run"),
    ("prompt", "context instructions send message"),
    ("topic", "group label tag category"),
    ("ask", "question find who what when promise"),
    ("mute", "ignore never silence"),
    ("learn-style", "my style voice tone writing"),
    ("note", "remind reminder todo"),
    ("hand-over", "delegate assign owner person"),
    ("more-urgent", "priority raise"),
    ("less-urgent", "priority lower"),
    ("remember", "memory rule preference about me"),
    ("later", "snooze postpone"),
    ("done", "finish close archive complete"),
    ("their-turn", "wait"),
    ("session-options", "worktree git copy phone model"),
    ("session", "resume start"),
    ("tell", "queue write"),
    ("check", "refresh sync update reload"),
    ("search", "find filter"),
    ("forget", "remove erase privacy"),
    ("sent", "history posted log"),
    ("standup", "report daily summary end of day"),
    ("recap", "month monthly report summary history"),
    ("usage", "tokens cost money graph chart spend"),
    ("tabs", "new tab name rename group list project"),
    ("prompts", "system prompt instructions"),
];

fn bindings() -> impl Iterator<Item = &'static Binding> {
    GROUPS.iter().flat_map(|group| group.bindings)
}

/// The commands that fit what was typed: a key such as `q`, or words of what it does. An
/// exact key or name comes first.
pub fn commands(typed: &str) -> Vec<&'static Binding> {
    let words: Vec<_> = typed.split_whitespace().map(str::to_lowercase).collect();
    let mut found: Vec<_> = bindings()
        // Moving is for the hands. In a list of commands it would only be in the way.
        .filter(|binding| !matches!(binding.action, Action::Commands | Action::Up | Action::Down))
        // A line that another one speaks for, such as `}` for `{`.
        .filter(|binding| {
            // `less-urgent` is no such line, because people type it.
            use Action::{NextTab, PageUp, PreviousSection, ScrollUp};
            !matches!(binding.action, NextTab | PageUp | PreviousSection | ScrollUp)
        })
        .filter_map(|binding| {
            let is_key =
                !words.is_empty() && binding.shown.split(' ').any(|key| key == typed.trim());
            let also = ALSO.iter().find(|(name, _)| *name == binding.name);
            let also = also.map_or("", |(_, words)| words);
            let all = format!("{} {} {also}", binding.name, binding.help).to_lowercase();
            let is_match = is_key || words.iter().all(|word| all.contains(word));
            let is_name = words.first().is_some_and(|word| binding.name.starts_with(word.as_str()));
            // Words that people say for it mean more than words that only explain it.
            let is_said = words.iter().all(|word| also.split(' ').any(|it| it.starts_with(word)));
            is_match.then_some((!is_key, !is_name, !is_said, binding))
        })
        .collect();
    // The order of the table stays, because the most useful ones are on top there.
    found.sort_by_key(|(is_no_key, is_no_name, is_not_said, _)| {
        (*is_no_key, *is_no_name, *is_not_said)
    });
    found.into_iter().map(|(.., binding)| binding).collect()
}

impl Binding {
    /// What it does.
    pub fn action(&self) -> Action {
        self.action
    }

    /// Whether it starts something that Claude does, and so takes from the person's limits.
    pub fn uses_claude(&self) -> bool {
        use ItemAction::{LookCloser, OpenSession, Prepare, SessionOptions, Skill, Tell, Wish};
        matches!(
            self.action,
            Action::Check
                | Action::Ask
                | Action::LearnStyle
                | Item(
                    OpenSession
                        | SessionOptions
                        | Prepare
                        | Tell
                        | Skill
                        | LookCloser
                        | Wish
                        | ItemAction::Send
                )
        )
    }

    /// Its first key, as people read it. Empty when it has none.
    pub fn key(&self) -> String {
        match (self.shown.split(' ').next(), self.keys.first()) {
            (Some(shown), _) if !shown.is_empty() => shown.to_owned(),
            (_, Some(Char(sign))) => sign.to_string(),
            _ => String::new(),
        }
    }
}

/// The built-in keys together with the ones of the settings.
///
/// An own key is always one more key. The built-in ones stay, so what the screen says
/// about them is true for everybody.
#[derive(Debug, Default)]
pub struct Keymap(Vec<(Key, String, &'static Binding)>);

impl Keymap {
    /// Reads the keys of the settings.
    pub fn new(settings: &BTreeMap<String, String>) -> Result<Self> {
        settings.iter().map(|(key, name)| own_key(key, name)).collect::<Result<_>>().map(Self)
    }

    /// What a key does outside of dialogs.
    pub fn action(&self, event: KeyEvent) -> Option<Action> {
        let key = Key::of(event)?;
        let own = self.0.iter().find(|(own, ..)| *own == key).map(|(_, _, binding)| *binding);
        let binding = own.or_else(|| bindings().find(|binding| binding.keys.contains(&key)))?;
        Some(binding.action)
    }

    /// The keys of the settings, and what they do.
    pub fn own(&self) -> impl Iterator<Item = (&str, &'static str)> {
        self.0.iter().map(|(_, shown, binding)| (shown.as_str(), binding.help))
    }
}

fn own_key(text: &str, name: &str) -> Result<(Key, String, &'static Binding)> {
    let mistake = |what: String| Error::other(format!("[keys] in config.toml: {what}"));
    let key = Key::parse(text)
        .ok_or_else(|| mistake(format!("`{text}` is not a key such as c, ctrl+n or f5")))?;
    if key == Ctrl('c') {
        return Err(mistake("ctrl+c always quits".into()));
    }
    if let Key::Ctrl('i' | 'm') = key {
        return Err(mistake(format!("a terminal takes `{text}` for Tab or Enter")));
    }
    if let Some(taken) = bindings().find(|binding| binding.keys.contains(&key)) {
        return Err(mistake(format!("`{text}` is the key for {} already", taken.name)));
    }
    let binding = bindings().find(|binding| binding.name == name).ok_or_else(|| {
        let names: Vec<_> = bindings().map(|binding| binding.name).collect();
        mistake(format!("there is no `{name}`. There are {}", names.join(", ")))
    })?;
    Ok((key, text.to_owned(), binding))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keymap(key: &str, name: &str) -> Result<Keymap> {
        Keymap::new(&BTreeMap::from([(key.to_owned(), name.to_owned())]))
    }

    #[test]
    fn no_key_and_no_name_is_used_twice() {
        let (mut keys, mut names) = (Vec::new(), Vec::new());
        for binding in bindings() {
            assert!(!names.contains(&binding.name), "{} is there twice", binding.name);
            names.push(binding.name);
            for key in binding.keys {
                assert!(!keys.contains(key), "{key:?} is bound twice");
                keys.push(*key);
            }
        }
    }

    #[test]
    fn a_command_is_found_by_key_name_and_words() {
        let first = |typed: &str| commands(typed).first().map(|binding| binding.name);
        assert_eq!(first("q"), Some("quit"));
        assert_eq!(first("theme"), Some("settings"));
        assert_eq!(first("snooze"), Some("later"));
        assert_eq!(first("worktree"), Some("session-options"));
        assert_eq!(first("their"), Some("their-turn"));
        assert_eq!(first("folder mode"), Some("session-options"));
        assert_eq!(first("nonsense"), None);
        assert_eq!(first(""), Some("session"));
    }

    #[test]
    fn the_settings_page_lists_every_name() {
        let page = include_str!("../../docs/SETTINGS.md");
        for binding in bindings() {
            assert!(page.contains(&format!("`{}`", binding.name)), "{} is missing", binding.name);
        }
    }

    #[test]
    fn own_keys_come_on_top() {
        let press = |code, modifiers| KeyEvent::new(code, modifiers);
        let keys = keymap("ctrl+n", "down").expect("a key");
        let own = press(KeyCode::Char('n'), KeyModifiers::CONTROL);
        assert_eq!(keys.action(own), Some(Action::Down));
        let built_in = press(KeyCode::Char('n'), KeyModifiers::NONE);
        assert_eq!(keys.action(built_in), Some(Action::AddNote));
        let keys = keymap("F5", "check").expect("a key");
        assert_eq!(keys.action(KeyCode::F(5).into()), Some(Action::Check));
    }

    #[test]
    fn own_keys_with_a_mistake_are_refused() {
        for (key, name, says) in [
            ("d", "check", "key for done"),
            ("ctrl+c", "check", "always quits"),
            ("ctrl+i", "check", "Tab or Enter"),
            ("super+x", "check", "not a key"),
            ("ctrl+1", "check", "not a key"),
            ("", "check", "not a key"),
            ("c c", "check", "not a key"),
            ("D", "delete", "there is no `delete`"),
        ] {
            let error = keymap(key, name).expect_err(key).to_string();
            assert!(error.contains(says), "{error}");
        }
    }
}
