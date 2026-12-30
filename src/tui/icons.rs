//! The signs next to words: icons of a Nerd Font, or plain ones that every font has.

use crate::config::IconSet;

/// Every sign, one column wide. An empty one is left out, because a word says the same.
#[derive(Debug, PartialEq, Eq)]
pub struct Icons {
    /// A note that the person wrote.
    pub note: &'static str,
    /// An item that a script added.
    pub script: &'static str,
    /// Something that was not read yet.
    pub unread: &'static str,
    /// A row that is marked.
    pub marked: &'static str,
    /// Something is suspicious.
    pub warning: &'static str,
    /// A step that is done.
    pub done: &'static str,
    /// The step that is next.
    pub next: &'static str,
    /// A step that comes later.
    pub open: &'static str,
    /// Something not to do.
    pub avoid: &'static str,
    /// A session that starts.
    pub starting: &'static str,
    /// Claude is working.
    pub working: &'static str,
    /// Claude asks something.
    pub asks_you: &'static str,
    /// Claude is ready.
    pub your_turn: &'static str,
    /// A session that is closed.
    pub closed: &'static str,
    /// A pull request.
    pub pull: &'static str,
    /// A pull request that is a draft.
    pub pull_draft: &'static str,
    /// A pull request that was approved.
    pub pull_approved: &'static str,
    /// A pull request that was closed, fails or needs changes.
    pub pull_rejected: &'static str,
    /// A pull request that is in.
    pub pull_merged: &'static str,
    /// The inbox.
    pub inbox: &'static str,
    /// What waits for others.
    pub waiting: &'static str,
    /// What comes back later.
    pub later: &'static str,
    /// What is done.
    pub finished: &'static str,
    /// The sessions.
    pub sessions: &'static str,
    /// What to do.
    pub steps: &'static str,
    /// What Claude said.
    pub claude: &'static str,
    /// The reply.
    pub reply: &'static str,
    /// Items about the same work.
    pub related: &'static str,
    /// The conversation.
    pub conversation: &'static str,
    /// A day by which something is due.
    pub due: &'static str,
    /// A folder.
    pub folder: &'static str,
    /// A git worktree.
    pub branch: &'static str,
    /// The search.
    pub search: &'static str,
}

/// The names are those of <https://www.nerdfonts.com/cheat-sheet>.
const NERD: Icons = Icons {
    note: "\u{f03eb}",   // md-pencil
    script: "\u{f018d}", // md-console
    unread: "•",
    marked: "\u{f0e1e}",       // md-check_bold
    warning: "\u{f0026}",      // md-alert
    done: "\u{f0132}",         // md-checkbox_marked
    next: "\u{f0735}",         // md-arrow_right_bold_box
    open: "\u{f0131}",         // md-checkbox_blank_outline
    avoid: "\u{f073a}",        // md-cancel
    starting: "\u{f0996}",     // md-progress_clock
    working: "\u{f06a9}",      // md-robot
    asks_you: "\u{f173a}",     // md-message_question
    your_turn: "\u{f05e0}",    // md-check_circle
    closed: "\u{f0904}",       // md-power_sleep
    pull: "\u{f407}",          // oct-git_pull_request
    pull_draft: "\u{f4dd}",    // oct-git_pull_request_draft
    pull_approved: "\u{ec46}", // cod-git_pull_request_done
    pull_rejected: "\u{f4dc}", // oct-git_pull_request_closed
    pull_merged: "\u{f419}",   // oct-git_merge
    inbox: "\u{f0687}",        // md-inbox
    waiting: "\u{f0b56}",      // md-account_clock
    later: "\u{f068e}",        // md-alarm_snooze
    finished: "\u{f012d}",     // md-check_all
    sessions: "\u{f07b7}",     // md-console_line
    steps: "\u{f0756}",        // md-format_list_checks
    claude: "\u{f06a9}",       // md-robot
    reply: "\u{f045a}",        // md-reply
    related: "\u{f0339}",      // md-link_variant
    conversation: "\u{f0369}", // md-message_text
    due: "\u{f00f0}",          // md-calendar_clock
    folder: "\u{f024b}",       // md-folder
    branch: "\u{f062c}",       // md-source_branch
    search: "\u{f0349}",       // md-magnify
};

const PLAIN: Icons = Icons {
    note: "✎",
    script: "",
    unread: "•",
    marked: "✓",
    warning: "⚠",
    done: "✓",
    next: "▸",
    open: "·",
    avoid: "✗",
    starting: "◌",
    working: "◐",
    asks_you: "◆",
    your_turn: "●",
    closed: "○",
    pull: "",
    pull_draft: "",
    pull_approved: "",
    pull_rejected: "",
    pull_merged: "",
    inbox: "",
    waiting: "",
    later: "",
    finished: "",
    sessions: "",
    steps: "",
    claude: "",
    reply: "",
    related: "",
    conversation: "",
    due: "",
    folder: "",
    branch: "",
    search: "/",
};

impl Icons {
    /// The signs of a set.
    pub fn of(set: IconSet) -> &'static Self {
        match set {
            IconSet::Nerd => &NERD,
            IconSet::Plain => &PLAIN,
        }
    }
}

/// A sign and a space, or nothing when the set has no such sign.
pub fn before(icon: &str) -> String {
    if icon.is_empty() { String::new() } else { format!("{icon} ") }
}
