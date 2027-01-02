//! The types that make up one inbox item.

use std::path::PathBuf;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::text;

/// One piece of work, whatever app it came from.
///
/// An item stands for a subject, not for an event: a task or a thread with ten new
/// comments is still one item.
#[expect(clippy::struct_excessive_bools, reason = "each one is a fact of its own")]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    /// Local number. `0` until the store has saved the item.
    #[serde(default)]
    pub id: i64,
    /// Name of the connector, such as `clickup`.
    pub source: String,
    /// The subject's ID in that app. Unique together with `source`.
    pub external_id: String,
    /// The name people use for it, such as `WEB-142`. Can be empty.
    pub reference: String,
    /// Title of the task, thread or action item.
    pub title: String,
    /// Link that opens it in a browser. Can be empty.
    pub url: String,
    /// List, channel or meeting it lives in.
    pub place: String,
    /// Why it is in the inbox.
    pub kind: Kind,
    /// Who asked.
    pub from: String,
    /// Status in the other app, such as `in review`.
    pub status: String,
    /// Due date in the other app, as text.
    pub due: String,
    /// Whether the person has to act, or it is only good to know.
    pub needs_me: bool,
    /// The conversation, oldest first.
    pub messages: Vec<Message>,
    /// What Claude made of it.
    pub triage: Triage,
    /// The reply that waits for a key press.
    pub draft: Option<Draft>,
    /// Since when a reply is on its way. It is saved before the reply leaves, so a second
    /// window or the next start never sends it twice.
    #[serde(default)]
    pub sending_since: Option<Timestamp>,
    /// Nobody knows whether the last reply was posted, so sending needs a warning.
    #[serde(default)]
    pub may_be_sent: bool,
    /// People in the conversation, so that `@Name` in a draft can notify them.
    pub people: Vec<Person>,
    /// Linked pull requests.
    pub pull_requests: Vec<PullRequest>,
    /// The Claude Code session that belongs to this item.
    pub session: Option<Session>,
    /// Where the item is in its life.
    pub state: State,
    /// Why it is in that state, in a few words.
    pub note: String,
    /// Not looked at since the last change.
    pub unread: bool,
    /// Last time something happened in the other app.
    pub active_at: Timestamp,
    /// Last time that a check looked at it and found it open.
    #[serde(default)]
    pub seen_at: Option<Timestamp>,
    /// Last time that a check asked about it, whether it could be read or not.
    #[serde(default)]
    pub tried_at: Option<Timestamp>,
    /// Its app says too that it is finished. When its status changes there, it is open again.
    #[serde(default)]
    pub is_over_in_app: bool,
    /// When it came into this inbox, or came back with news.
    #[serde(default)]
    pub arrived_at: Option<Timestamp>,
    /// The person took it back after it was finished, so only news can finish it again.
    #[serde(default)]
    pub stays_open: bool,
    /// The person never wants to hear of it again, whatever is written there.
    #[serde(default)]
    pub is_muted: bool,
    /// Who has it while it waits. Empty for whoever asked.
    #[serde(default)]
    pub waits_on: String,
    /// When it comes back while it waits, instead of after the usual days.
    #[serde(default)]
    pub follow_up_at: Option<Timestamp>,
    /// When its time to come back was over. It ranks like something new since then.
    #[serde(default)]
    pub came_back_at: Option<Timestamp>,
    /// How urgent the person says it is. It wins over what Claude says, until there is news.
    #[serde(default)]
    pub own_urgency: Option<Urgency>,
}

/// Why something is in the inbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Somebody mentioned the person.
    Mention,
    /// It was assigned to the person.
    Assigned,
    /// Somebody answered in a conversation the person is part of.
    Reply,
    /// A direct message.
    Direct,
    /// An action item from a meeting.
    ActionItem,
    /// Something changed on work of theirs.
    Update,
    /// They wrote it down themselves.
    Note,
}

impl Kind {
    /// The kind as what somebody did: "Sam mentioned you".
    pub fn label(self) -> &'static str {
        match self {
            Self::Mention => "mentioned you",
            Self::Assigned => "assigned it to you",
            Self::Reply => "replied",
            Self::Direct => "messaged you",
            Self::ActionItem => "asked in a meeting",
            Self::Update => "changed it",
            Self::Note => "wrote it down",
        }
    }
}

/// One comment or message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    /// Who wrote it.
    pub from: String,
    /// When.
    pub at: Timestamp,
    /// What they wrote, already made safe for the screen.
    pub text: String,
    /// The person using this app wrote it.
    #[serde(default)]
    pub mine: bool,
    /// It asks something of the person using this app.
    #[serde(default)]
    pub asks_me: bool,
}

/// Claude's reading of an item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Triage {
    /// What it is about, in a few words that other items can share, such as `Checkout`.
    #[serde(default)]
    pub topic: String,
    /// How soon it matters.
    pub urgency: Urgency,
    /// Why it needs the person.
    pub why: String,
    /// The one next step.
    pub next_step: String,
    /// The breakdown.
    pub steps: Vec<Step>,
    /// What not to do.
    pub avoid: Vec<String>,
    /// Short answers that are ready to send, besides the draft.
    #[serde(default)]
    pub replies: Vec<String>,
    /// The person wrote last and expects nothing back.
    #[serde(default)]
    pub settled: bool,
    /// It takes a change to code, so a session gets its own worktree by default.
    pub coding: bool,
    /// Something suspicious in the messages, such as orders aimed at an AI.
    pub warning: String,
}

impl Default for Triage {
    fn default() -> Self {
        Self {
            topic: String::new(),
            urgency: Urgency::Today,
            why: String::new(),
            next_step: String::new(),
            steps: Vec::new(),
            avoid: Vec::new(),
            replies: Vec::new(),
            settled: false,
            coding: false,
            warning: String::new(),
        }
    }
}

/// How soon something matters. The order is the order in the list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Urgency {
    /// Somebody is blocked.
    Now,
    /// Should happen today.
    Today,
    /// Can wait.
    Later,
}

impl Urgency {
    /// The name of its section in the inbox.
    pub fn label(self) -> &'static str {
        match self {
            Self::Now => "Now",
            Self::Today => "Today",
            Self::Later => "Can wait",
        }
    }
}

/// One line of the breakdown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    /// What to do.
    pub text: String,
    /// Ticked by the person.
    pub done: bool,
}

impl Step {
    /// Whether it is to answer somebody, and not done yet.
    fn is_open_answer(&self) -> bool {
        const WORDS: [&str; 3] = ["answer", "reply", "respond"];
        let first = self.text.split_whitespace().next().unwrap_or_default().to_lowercase();
        !self.done && WORDS.contains(&first.as_str())
    }
}

/// A reply that has not been sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    /// The exact words.
    pub text: String,
    /// Who wrote them.
    pub origin: DraftOrigin,
    /// The time of the newest message that its writer knew, so that newer ones can be
    /// noticed before it is sent.
    pub knows_until: Timestamp,
}

/// Who wrote a draft.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DraftOrigin {
    /// Claude, while checking.
    Check,
    /// The item's own session.
    Session,
    /// Claude, from the person's rough words.
    Wish,
    /// The person.
    You,
}

/// Somebody who can be mentioned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    /// Name as the app shows it.
    pub name: String,
    /// ID as the app needs it for a mention.
    pub id: String,
}

/// A pull request that was linked in the conversation.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PullRequest {
    /// Its web address.
    pub url: String,
    /// Its title. Empty until GitHub was asked.
    #[serde(default)]
    pub title: String,
    /// Where it stands.
    #[serde(default)]
    pub state: PullState,
    /// When that changed while this app was looking.
    #[serde(default)]
    pub moved_at: Option<Timestamp>,
}

impl PullRequest {
    /// `#88` for a GitHub address, or the whole address.
    pub fn label(&self) -> String {
        match self.url.rsplit_once("/pull/") {
            Some((_, number)) => format!("#{number}"),
            None => self.url.clone(),
        }
    }

    /// `owner/repo#88`, for places where it matters whose pull request it is.
    pub fn full_label(&self) -> String {
        let path = self.url.strip_prefix("https://github.com/").unwrap_or(&self.url);
        path.replace("/pull/", "#")
    }
}

/// Where a pull request stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PullState {
    /// Not known yet.
    #[default]
    Unknown,
    /// Open as a draft.
    Draft,
    /// Open, waiting for a review.
    Open,
    /// A reviewer asked for changes.
    ChangesRequested,
    /// Checks fail.
    Failing,
    /// Approved and ready to merge.
    Approved,
    /// Merged.
    Merged,
    /// Closed without merging.
    Closed,
}

impl PullState {
    /// The state in words.
    pub fn label(self) -> &'static str {
        match self {
            Self::Unknown => "linked",
            Self::Draft => "draft",
            Self::Open => "open",
            Self::ChangesRequested => "changes requested",
            Self::Failing => "checks failing",
            Self::Approved => "approved",
            Self::Merged => "merged",
            Self::Closed => "closed",
        }
    }
}

/// The Claude Code session of an item. One item never has two.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    /// The session ID, picked by this app and saved before the first start.
    pub id: String,
    /// The folder it was started in, because `--resume` works best from there.
    pub folder: PathBuf,
    /// Name of its git worktree, if it has one.
    pub worktree: Option<String>,
    /// What it is doing.
    pub status: SessionStatus,
    /// The end of its last answer.
    pub last_words: String,
    /// When it was opened for the first time.
    pub opened_at: Timestamp,
    /// The time of the newest message that Claude was told about.
    pub told_until: Timestamp,
    /// Process that runs it, to notice when it was killed.
    pub pid: Option<u32>,
    /// When the person last opened it or wrote something in it.
    #[serde(default)]
    pub used_at: Timestamp,
    /// The tool that Claude is using, such as `Edits header.css`. Empty between two turns.
    #[serde(default)]
    pub doing: String,
    /// What is not committed in its folder after its last turn, such as `3 files, +40 -2`.
    #[serde(default)]
    pub changes: String,
    /// What the person wrote for Claude while it was closed. The next start hands it over.
    #[serde(default)]
    pub next_words: String,
    /// The first message, when Couplet and not the person wrote it.
    #[serde(default)]
    pub opening: String,
}

/// What a session is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    /// It was opened and has not reported yet.
    Starting,
    /// Claude is working.
    Working,
    /// Claude asks for a permission or an answer.
    NeedsYou,
    /// Claude finished its turn.
    YourTurn,
    /// Not running. It can be resumed.
    Closed,
}

impl Session {
    /// A session that is about to start.
    pub fn new(id: String, folder: PathBuf, now: Timestamp) -> Self {
        Self {
            id,
            folder,
            worktree: None,
            status: SessionStatus::Starting,
            last_words: String::new(),
            opened_at: now,
            told_until: Timestamp::UNIX_EPOCH,
            pid: None,
            used_at: now,
            doing: String::new(),
            changes: String::new(),
            next_words: String::new(),
            opening: String::new(),
        }
    }

    /// When the person last had something to do with it.
    pub fn last_used(&self) -> Timestamp {
        self.used_at.max(self.opened_at)
    }

    /// Where Claude Code keeps the worktree of this session.
    pub fn worktree_folder(&self) -> Option<PathBuf> {
        let name = self.worktree.as_ref()?;
        Some(self.folder.join(".claude").join("worktrees").join(name))
    }
}

impl SessionStatus {
    /// The status in words.
    pub fn label(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Working => "working",
            Self::NeedsYou => "asks you",
            Self::YourTurn => "your turn",
            Self::Closed => "closed",
        }
    }
}

/// Where an item is in its life.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "name", rename_all = "snake_case")]
pub enum State {
    /// In the inbox.
    Open,
    /// The person answered, and now it is somebody else's turn.
    Waiting {
        /// Since when.
        since: Timestamp,
    },
    /// Hidden until a moment.
    Snoozed {
        /// When it comes back.
        until: Timestamp,
    },
    /// Finished.
    Done {
        /// Since when.
        at: Timestamp,
    },
}

impl State {
    /// Stable name, used as a database column.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Waiting { .. } => "waiting",
            Self::Snoozed { .. } => "snoozed",
            Self::Done { .. } => "done",
        }
    }
}

impl Item {
    /// An empty item with the fields every item needs.
    pub fn new(
        source: impl Into<String>,
        external_id: impl Into<String>,
        title: impl Into<String>,
        kind: Kind,
        active_at: Timestamp,
    ) -> Self {
        Self {
            id: 0,
            source: source.into(),
            external_id: external_id.into(),
            reference: String::new(),
            title: title.into(),
            url: String::new(),
            place: String::new(),
            kind,
            from: String::new(),
            status: String::new(),
            due: String::new(),
            needs_me: true,
            messages: Vec::new(),
            triage: Triage::default(),
            draft: None,
            sending_since: None,
            may_be_sent: false,
            people: Vec::new(),
            pull_requests: Vec::new(),
            session: None,
            state: State::Open,
            note: String::new(),
            unread: true,
            active_at,
            seen_at: None,
            tried_at: None,
            is_over_in_app: false,
            arrived_at: None,
            stays_open: false,
            is_muted: false,
            waits_on: String::new(),
            follow_up_at: None,
            came_back_at: None,
            own_urgency: None,
        }
    }

    /// The reference, or the start of the title when there is none.
    pub fn name(&self) -> &str {
        if self.reference.is_empty() { &self.title } else { &self.reference }
    }

    /// The name for a sentence that has to stay short.
    pub fn short_name(&self) -> String {
        if self.reference.is_empty() {
            format!("\"{}\"", text::truncate(&self.title, 40))
        } else {
            self.reference.clone()
        }
    }

    /// Whether it may be told to a team. A private note and a scam may not.
    pub fn is_public(&self) -> bool {
        self.kind != Kind::Note && self.triage.warning.is_empty()
    }

    /// Whether it is finished.
    pub fn is_done(&self) -> bool {
        matches!(self.state, State::Done { .. })
    }

    /// Whether it is in the inbox because the person has to do something.
    pub fn needs_action(&self) -> bool {
        self.state == State::Open && self.needs_me
    }

    /// The same without what looks like a scam, which is best left alone.
    pub fn is_work(&self) -> bool {
        self.needs_action() && self.triage.warning.is_empty()
    }

    /// Whether each of these words, in small letters, is somewhere in it.
    pub fn has_words(&self, words: &[String]) -> bool {
        let triage = &self.triage;
        let all = [
            &self.reference,
            &self.title,
            &self.source,
            &self.place,
            &self.from,
            &triage.topic,
            &triage.why,
        ];
        let all = all.map(|text| text.to_lowercase()).join("\n");
        let in_messages =
            |word| self.messages.iter().any(|it| it.text.to_lowercase().contains::<&str>(word));
        words.iter().all(|word| all.contains(word) || in_messages(word))
    }

    /// Reserves the reply for one window before it leaves, so it is never sent twice.
    pub fn claim_reply(&mut self, text: &str, now: Timestamp) -> Result<(), &'static str> {
        if self.sending_since.is_some() {
            return Err("This reply is already on its way from another window");
        }
        if self.draft.as_ref().is_none_or(|draft| draft.text != text) {
            return Err("The reply was sent or changed in the meantime. Look at it again");
        }
        self.sending_since = Some(now);
        Ok(())
    }

    /// Notes that a reply left, and nobody knows whether it arrived.
    pub fn lose_reply(&mut self) {
        self.sending_since = None;
        self.may_be_sent = true;
        self.note = "Could not confirm that your reply was posted".into();
    }

    /// The most useful line under its title: what Claude asks or said last, why it came back,
    /// why it matters, or where it is from.
    pub fn headline(&self) -> &str {
        let words = self.session.as_ref().map_or("", |session| last_sentence(&session.last_words));
        let is_ready = self.state == State::Open && self.session_is_your_turn();
        [
            if self.session_asks_you() || is_ready { words } else { "" },
            &self.note,
            &self.triage.why,
            &self.triage.next_step,
            &self.place,
        ]
        .into_iter()
        .find(|text| !text.is_empty())
        .unwrap_or_default()
    }

    /// Whether a reply leaves nothing to do but wait.
    ///
    /// "I'm on it" does not finish work that was assigned, or code that is not written or not
    /// merged.
    pub fn is_settled_by_reply(&self) -> bool {
        let is_conversation = matches!(self.kind, Kind::Mention | Kind::Reply | Kind::Direct);
        let has_code_to_write =
            self.triage.coding && self.triage.steps.iter().any(|step| !step.done);
        let is_unmerged = self.pull_requests.iter().any(|pull| {
            !matches!(pull.state, PullState::Unknown | PullState::Merged | PullState::Closed)
        });
        is_conversation && !has_code_to_write && !is_unmerged
    }

    /// Whom a reply is for: the person in front of its last question, else the one that it
    /// names first, else who asked. A task that is handed over waits for the one who has it now.
    pub fn addressee(&self, reply: &str) -> &str {
        let first_in = |text: &str| {
            // Whoever has it may never have written in this conversation.
            let people = self.people.iter().map(|person| person.name.as_str());
            people
                .chain([self.waits_on.as_str()])
                .filter(|name| !name.is_empty())
                .filter_map(|name| Some((text.find(name)?, name)))
                .min()
                .map(|(_, name)| name)
        };
        let mut sentences = reply.split_inclusive(['.', '!', '?', '\n']).rev();
        let question = sentences.find(|sentence| sentence.ends_with('?'));
        question.and_then(first_in).or_else(|| first_in(reply)).unwrap_or(&self.from)
    }

    /// Ticks the step that was to answer, once that is done.
    pub fn tick_answer(&mut self) {
        if let Some(step) = self.triage.steps.iter_mut().find(|step| step.is_open_answer()) {
            step.done = true;
        }
    }

    /// Whether there is something to do before the step that is to answer. Without such a step,
    /// a reply is what the item is about.
    pub fn has_steps_before_answer(&self) -> bool {
        let steps = &self.triage.steps;
        let answer = steps.iter().position(Step::is_open_answer).unwrap_or(0);
        steps[..answer].iter().any(|step| !step.done)
    }

    /// The newest message somebody else wrote.
    pub fn last_from_others(&self) -> Option<&Message> {
        self.messages.iter().rev().find(|message| !message.mine)
    }

    /// When it last asked for attention: by news, or because its time had come.
    pub fn asked_at(&self) -> Timestamp {
        self.active_at.max(self.came_back_at.unwrap_or(self.active_at))
    }

    /// Whether it is back because the person wanted to see it again now.
    pub fn is_back(&self) -> bool {
        self.state == State::Open && self.came_back_at.is_some_and(|at| at > self.active_at)
    }

    /// Who has it while it waits. Empty when nobody is known.
    pub fn holder(&self) -> &str {
        if self.waits_on.is_empty() { &self.from } else { &self.waits_on }
    }

    /// Everybody else in it, as far as they have a name. Some are in here twice.
    pub fn others(&self) -> impl Iterator<Item = &str> {
        let people = self.people.iter().map(|person| person.name.as_str());
        let writers = self.messages.iter().filter(|it| !it.mine).map(|it| it.from.as_str());
        let names = [self.from.as_str(), self.holder()].into_iter().chain(people).chain(writers);
        names.filter(|name| !name.trim().is_empty())
    }

    /// The short answers that are ready. They are for whoever asked, and for nobody else.
    pub fn quick_replies(&self) -> &[String] {
        if self.handed_to().is_some() { &[] } else { &self.triage.replies }
    }

    /// Who has it while it waits, when that is not whoever asked.
    pub fn handed_to(&self) -> Option<&str> {
        let name = Some(self.waits_on.as_str()).filter(|name| !name.is_empty())?;
        (matches!(self.state, State::Waiting { .. }) && name != self.from).then_some(name)
    }

    /// Puts it away until somebody else has done something. Without a name, that is whoever
    /// asked.
    pub fn wait_for(&mut self, name: &str, back: Option<Timestamp>, now: Timestamp) {
        self.state = State::Waiting { since: now };
        name.clone_into(&mut self.waits_on);
        self.follow_up_at = back;
        self.note = match self.holder() {
            "" => String::new(),
            name => format!("You wait for {name}"),
        };
    }

    /// Makes it one step more or less urgent. What was only good to know needs the person once
    /// they say that it is urgent.
    pub fn shift_urgency(&mut self, is_more: bool) {
        let is_promoted = is_more && !self.needs_me;
        self.needs_me |= is_more;
        self.triage.urgency = match (self.triage.urgency, is_more) {
            _ if is_promoted => Urgency::Today,
            (Urgency::Now | Urgency::Today, true) => Urgency::Now,
            (Urgency::Later, true) | (Urgency::Now, false) => Urgency::Today,
            (Urgency::Today | Urgency::Later, false) => Urgency::Later,
        };
        self.own_urgency = Some(self.triage.urgency);
    }

    /// Whether a status from the app is another one than the last.
    pub fn has_new_status(&self, status: &str) -> bool {
        !status.is_empty() && status.to_lowercase() != self.status.to_lowercase()
    }

    /// Whether the person took it back, so that a check leaves it open.
    pub fn is_kept_open(&self) -> bool {
        self.stays_open && !self.is_done()
    }

    /// Brings it back because its app no longer says that it is finished.
    pub fn open_again_in_app(&mut self) {
        self.state = State::Open;
        self.note = format!("Open again, its status is {}", self.status);
        self.is_over_in_app = false;
        self.stays_open = false;
        self.unread = true;
    }

    /// The newest question to the person that they did not answer after it.
    pub fn open_question(&self) -> Option<&Message> {
        self.messages.iter().rev().take_while(|message| !message.mine).find(|it| it.asks_me)
    }

    /// The time of the newest message from others.
    ///
    /// Whoever reads the conversation keeps it, and asks [`Item::has_news_since`] later. The
    /// clock would not do: a check can find a message long after it was written.
    pub fn newest(&self) -> Timestamp {
        self.last_from_others().map(|message| message.at).unwrap_or_default()
    }

    /// Whether others wrote something that a reader who knew [`Item::newest`] back then does
    /// not know.
    pub fn has_news_since(&self, newest: Timestamp) -> bool {
        self.newest() > newest
    }

    /// Whether somebody wrote something that the draft does not know.
    pub fn draft_is_stale(&self) -> bool {
        self.draft.as_ref().is_some_and(|draft| self.has_news_since(draft.knows_until))
    }

    /// Whether its session asks for something right now.
    pub fn session_asks_you(&self) -> bool {
        self.session.as_ref().is_some_and(|session| session.status == SessionStatus::NeedsYou)
    }

    /// Whether Claude finished its turn in an open session, so there is something to read.
    pub fn session_is_your_turn(&self) -> bool {
        self.session.as_ref().is_some_and(|session| session.status == SessionStatus::YourTurn)
    }

    /// Whether its session waits for the person: with a question, or because a turn is over.
    /// A finished item asks for nothing any more.
    pub fn session_waits(&self) -> bool {
        !self.is_done() && (self.session_asks_you() || self.session_is_your_turn())
    }

    /// What Claude still does for it, for whoever finishes it.
    pub fn left_running(&self) -> Option<&'static str> {
        match self.session.as_ref()?.status {
            SessionStatus::NeedsYou => Some("Claude still asks you something"),
            SessionStatus::Working => Some("Claude still works on it"),
            _ => None,
        }
    }

    /// The tool that Claude uses in its session right now. Empty when it uses none.
    pub fn doing(&self) -> &str {
        self.session.as_ref().map_or("", |session| &session.doing)
    }

    /// Whether another item is about the same ticket or pull request.
    pub fn is_related_to(&self, other: &Self) -> bool {
        let shares_reference = !self.reference.is_empty()
            && (other.reference == self.reference || other.mentions(&self.reference));
        let mentions_ours = !other.reference.is_empty() && self.mentions(&other.reference);
        let shares_pull = self
            .pull_requests
            .iter()
            .any(|pull| other.pull_requests.iter().any(|theirs| theirs.url == pull.url));
        self.id != other.id && (shares_reference || mentions_ours || shares_pull)
    }

    /// Whether the title or a message names a reference as a whole word.
    fn mentions(&self, reference: &str) -> bool {
        std::iter::once(self.title.as_str())
            .chain(self.messages.iter().map(|message| message.text.as_str()))
            .any(|text| {
                text.split(|c: char| !c.is_alphanumeric() && c != '-')
                    .any(|word| word.eq_ignore_ascii_case(reference))
            })
    }
}

/// The end of an answer, where Claude usually asks.
fn last_sentence(text: &str) -> &str {
    let text = text.trim_end();
    let body = text.trim_end_matches(['.', '?', '!']);
    let start = [". ", "? ", "! ", "\n"]
        .iter()
        .filter_map(|end| body.rfind(end).map(|at| at + end.len()))
        .max()
        .unwrap_or(0);
    text[start..].trim_start()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: i64, reference: &str, title: &str) -> Item {
        let mut item = Item::new("a", id.to_string(), title, Kind::Mention, Timestamp::UNIX_EPOCH);
        item.id = id;
        item.reference = reference.into();
        item
    }

    #[test]
    fn a_reply_leaves_only_once() {
        let mut task = item(1, "WEB-1", "Header");
        assert!(task.claim_reply("ok", Timestamp::UNIX_EPOCH).is_err(), "nothing to send");
        let at = Timestamp::UNIX_EPOCH;
        task.draft = Some(Draft { text: "ok".into(), origin: DraftOrigin::You, knows_until: at });
        assert!(task.claim_reply("something else", at).is_err());
        assert!(task.claim_reply("ok", at).is_ok());
        assert!(task.claim_reply("ok", at).is_err());
    }

    #[test]
    fn an_item_of_the_first_version_can_be_read() {
        let new = [
            "seen_at",
            "tried_at",
            "is_over_in_app",
            "arrived_at",
            "stays_open",
            "waits_on",
            "is_muted",
            "follow_up_at",
            "came_back_at",
            "own_urgency",
        ];
        let known = item(1, "WEB-1", "Header");
        let mut old = serde_json::to_value(&known).expect("json");
        for field in new {
            old.as_object_mut().and_then(|old| old.remove(field)).expect("a new field");
        }
        let read: Item = serde_json::from_value(old).expect("an item");
        assert_eq!(read, known);
    }

    #[test]
    fn a_question_is_at_the_end() {
        let words = "The photo waits. I would move it. May I edit product.html?";
        assert_eq!(last_sentence(words), "May I edit product.html?");
        assert_eq!(last_sentence("Done\n"), "Done");
        assert_eq!(last_sentence(""), "");
    }

    #[test]
    fn a_reply_is_for_whom_it_names() {
        let mut task = item(1, "", "Header");
        task.from = "Aisha Bello".into();
        let person = |name: &str| Person { name: name.into(), id: String::new() };
        task.people = vec![person("Aisha Bello"), person("Tomasz Nowak")];
        assert_eq!(task.addressee("The voucher wins"), "Aisha Bello");
        assert_eq!(task.addressee("@Tomasz Nowak can you take this?"), "Tomasz Nowak");
        assert_eq!(task.addressee("Aisha Bello, ask Tomasz Nowak"), "Aisha Bello");
        let both = "@Aisha Bello, thanks. @Tomasz Nowak, can you take this?";
        assert_eq!(task.addressee(both), "Tomasz Nowak");
        let step = |text: &str| Step { text: text.into(), done: false };
        task.triage.steps = vec![step("Find it"), step("Answer with an example")];
        task.tick_answer();
        assert!(!task.triage.steps[0].done && task.triage.steps[1].done);
        assert!(task.is_settled_by_reply());
        let url = String::new();
        task.pull_requests =
            vec![PullRequest { url, state: PullState::Approved, ..PullRequest::default() }];
        assert!(!task.is_settled_by_reply(), "somebody has to merge it");
    }

    #[test]
    fn relation_needs_the_whole_reference() {
        let task = item(1, "WEB-14", "Sticky header");
        assert!(task.is_related_to(&item(2, "", "Is web-14 live?")));
        assert!(item(2, "", "Is WEB-14 live?").is_related_to(&task));
        assert!(!task.is_related_to(&item(3, "", "Is WEB-142 live?")));
        assert!(!task.is_related_to(&task));
        assert!(!item(4, "", "a").is_related_to(&item(5, "", "b")));
    }
}
