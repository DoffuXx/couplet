//! Everything about one item, on the right.

use jiff::Timestamp;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use unicode_width::UnicodeWidthStr;

use super::{draw_more, wrap};
use crate::claude::ListedSession;
use crate::clock;
use crate::inbox::{Draft, DraftOrigin, Item, Kind, Message, Session, SessionStatus, State};
use crate::text::clip;
use crate::tui::app::{App, Jump};
use crate::tui::icons::{self, Icons};
use crate::tui::theme::Theme;

/// Longer lines are hard to read, however wide the terminal is.
const MAX_WIDTH: usize = 100;
/// The most columns that the page can use, with its border and its margins.
pub const WIDEST: u16 = 105;
/// With fewer lines than this, the next step has to be among the first.
const SHORT: u16 = 14;

pub fn draw(frame: &mut Frame<'_>, app: &mut App, area: Rect) {
    let width = usize::from(area.width).saturating_sub(3).min(MAX_WIDTH);
    let page = Page::new(app, width, area.height < SHORT);
    let (lines, reply_at, step_at) = match (app.item(), app.other()) {
        (Some(item), _) => page.item(item),
        (None, Some(other)) => (page.other(other), None, None),
        (None, None) => (Vec::new(), None, None),
    };
    let jump = app.jump.take();
    if jump == Some(Jump::Reply) {
        app.scroll = reply_at.map_or(app.scroll, |line| u16::try_from(line).unwrap_or(0));
    }
    if jump == Some(Jump::Step)
        && let Some(line) = step_at.map(|line| u16::try_from(line).unwrap_or(u16::MAX))
    {
        let lowest = line.saturating_sub(area.height.saturating_sub(2));
        app.scroll = app.scroll.clamp(lowest, line.max(lowest));
    }
    app.sizes.details_height = area.height;
    app.sizes.details_lines = u16::try_from(lines.len()).unwrap_or(u16::MAX);
    app.scroll = app.scroll.min(app.sizes.details_lines.saturating_sub(area.height));

    let area = Rect { x: area.x + 1, width: area.width.saturating_sub(2), ..area };
    frame.render_widget(Paragraph::new(lines).scroll((app.scroll, 0)), area);
    let hidden = app.sizes.details_lines.saturating_sub(app.scroll + area.height);
    draw_more(frame, app.theme, area, hidden.into(), "lines");
}

/// Collects the lines of the page.
struct Page<'a> {
    app: &'a App,
    theme: Theme,
    width: usize,
    /// Only a few lines fit.
    is_short: bool,
    lines: Vec<Line<'static>>,
    /// The line of the chosen step.
    step_at: Option<usize>,
}

impl<'a> Page<'a> {
    fn new(app: &'a App, width: usize, is_short: bool) -> Self {
        Self { app, theme: app.theme, width, is_short, lines: Vec::new(), step_at: None }
    }

    /// The page of an item, and the lines where its reply and the chosen step start.
    fn item(mut self, item: &Item) -> (Vec<Line<'static>>, Option<usize>, Option<usize>) {
        self.heading(item);
        self.lines.push(Line::styled("─".repeat(self.width), self.theme.rule()));
        self.warning(item);
        self.ask(item);
        // A question of Claude is the next step, so it may not hide below the breakdown.
        let is_asking = item.session_asks_you();
        if is_asking {
            self.session(item);
        }
        self.steps(item);
        if !is_asking {
            self.session(item);
        }
        let reply_at = self.lines.len();
        self.reply(item);
        self.links(item);
        self.conversation(item);
        (self.lines, item.draft.as_ref().map(|_| reply_at), self.step_at)
    }

    fn heading(&mut self, item: &Item) {
        let theme = self.theme;
        let mut first = Vec::new();
        if !item.reference.is_empty() {
            first.push(Span::styled(format!("{} ", item.reference), theme.muted()));
        }
        self.text(&item.title, first, theme.strong());
        if self.is_short {
            self.next(&item.next_step());
        }

        let source = self.app.workspace.connector_of(item);
        let (tag, tag_style) = self.app.tag(item);
        let name = match (source, item.kind) {
            (Some(source), _) => source.label.clone(),
            (None, Kind::Note) => "Your note".into(),
            (None, _) => item.source.clone(),
        };
        // The sign of the app, as the list shows it. Letters would only repeat the name.
        let icon = source.filter(|_| theme.has_icons()).map_or("", |source| &source.icon);
        let icon = match (source, theme.has_icons()) {
            (Some(_), _) => icons::before(icon),
            (None, true) => tag,
            (None, false) => String::new(),
        };
        let name = icon + &name;
        let due = match item.due.as_str() {
            "" => String::new(),
            due => format!("{}due {due}", icons::before(theme.icons.due)),
        };
        let about = [&item.place, &item.status, &due, &item.triage.topic]
            .into_iter()
            .filter(|text| !text.is_empty())
            .fold(String::new(), |line, text| line + " · " + text);
        self.lines.push(Line::from(vec![
            Span::styled(name.clone(), tag_style),
            Span::styled(clip(&about, self.width.saturating_sub(name.width())), theme.muted()),
        ]));

        if !item.from.is_empty() {
            let mark = Span::styled(icons::before(theme.icons.conversation), theme.faint());
            match item.messages.last() {
                Some(last) if last.mine => {
                    let who = format!("You wrote last, {}", self.when(last.at));
                    self.text(&who, vec![mark], theme.muted());
                }
                _ => {
                    let when = self.when(item.active_at);
                    let does = format!("{}, {when}", item.kind.label());
                    let from = clip(&item.from, self.width / 2);
                    let name = Span::styled(format!("{from} "), self.app.name_style(&item.from));
                    self.text(&does, vec![mark, name], theme.muted());
                }
            }
        }

        let state = match item.state {
            State::Open => match item.waits_on.as_str() {
                "" => item.note.clone(),
                name if name == item.from || item.note.contains(name) => item.note.clone(),
                name if item.note.is_empty() => format!("{name} had it"),
                name => format!("{}. {name} had it", item.note),
            },
            State::Waiting { since: at } => {
                let mut text = format!("Their turn since {}", clock::moment(at, &self.app.now));
                if !item.note.is_empty() {
                    text = format!("{text}. {}", item.note);
                }
                if let Some(back) = item.follow_up_at {
                    text = format!("{text}. Comes back {}", clock::moment(back, &self.app.now));
                }
                text
            }
            State::Snoozed { until } => {
                format!("Comes back {}", clock::moment(until, &self.app.now))
            }
            State::Done { at } if item.note.is_empty() => format!("Done {}", self.when(at)),
            State::Done { at } => format!("Done {}: {}", self.when(at), item.note),
        };
        if !state.is_empty() {
            let icon = match item.state {
                State::Open => "",
                State::Waiting { .. } => theme.icons.waiting,
                State::Snoozed { .. } => theme.icons.later,
                State::Done { .. } => theme.icons.finished,
            };
            let mark = Span::styled(icons::before(icon), theme.muted());
            self.text(&state, vec![mark], theme.text());
        }
        let here = item.arrived_at.map(|at| clock::exact(at, &self.app.now));
        let here = here.map(|at| format!("Found {at}"));
        let seen = item.seen_at.filter(|_| !item.is_done()).zip(source);
        let seen = seen.map(|(at, source)| {
            format!("Checked {}, still open in {}", self.when(at), source.label)
        });
        let times: Vec<_> = here.into_iter().chain(seen).collect();
        if !times.is_empty() {
            self.text(&times.join(". "), Vec::new(), theme.faint());
        }
    }

    /// How long ago it was, and the date: `2d ago, Dec 30 18:05`.
    fn when(&self, at: Timestamp) -> String {
        let now = &self.app.now;
        format!("{}, {}", clock::ago(at, now.timestamp()), clock::exact(at, now))
    }

    fn warning(&mut self, item: &Item) {
        if !item.triage.warning.is_empty() {
            self.blank();
            let mark = Span::styled(icons::before(self.theme.icons.warning), self.theme.bad());
            self.text(&item.triage.warning, vec![mark], self.theme.bad());
        }
    }

    fn ask(&mut self, item: &Item) {
        let triage = &item.triage;
        if !triage.why.is_empty() {
            self.blank();
            self.text(&triage.why, Vec::new(), self.theme.text());
        }
        // The breakdown marks its first open step already. Saying it twice helps nobody.
        let marked = triage.steps.iter().find(|step| !step.done);
        let next = item.next_step();
        if !self.is_short && marked.is_none_or(|step| step.text != next) {
            self.blank();
            self.next(&next);
        }
    }

    fn next(&mut self, step: &str) {
        if !step.is_empty() {
            let label = Span::styled("Next  ", self.theme.accent());
            self.text(step, vec![label], self.theme.strong());
        }
    }

    fn steps(&mut self, item: &Item) {
        let theme = self.theme;
        if !item.triage.steps.is_empty() {
            let done = item.triage.steps.iter().filter(|step| step.done).count();
            let all = item.triage.steps.len();
            let bar = "■".repeat(done) + &"□".repeat(all - done);
            let how = if self.app.marked_step().is_some() { " · Enter ticks" } else { "" };
            self.section(theme.icons.steps, "Do", &format!("{bar} {done} of {all}{how}"));
            let next = item.triage.steps.iter().position(|step| !step.done);
            let chosen = self.app.marked_step();
            for (index, step) in item.triage.steps.iter().enumerate() {
                let (mark, mark_style, style) = match (step.done, next == Some(index)) {
                    (true, _) => (theme.icons.done, theme.good(), theme.faint()),
                    (_, true) => (theme.icons.next, theme.accent(), theme.text()),
                    _ => (theme.icons.open, theme.faint(), theme.text()),
                };
                let mut first = vec![Span::styled(icons::before(mark), mark_style)];
                let mut style = style;
                if let Some(chosen) = chosen {
                    let is_chosen = chosen == index;
                    let arrow = if is_chosen { "❯ " } else { "  " };
                    first.insert(0, Span::styled(arrow, theme.accent()));
                    if is_chosen {
                        self.step_at = Some(self.lines.len());
                        style = theme.strong();
                    }
                }
                self.text(&step.text, first, style);
            }
        }
        if !item.triage.avoid.is_empty() {
            self.section(theme.icons.avoid, "Avoid", "");
            for line in &item.triage.avoid {
                let mark = Span::styled(icons::before(theme.icons.avoid), theme.bad());
                self.text(line, vec![mark], theme.text());
            }
        }
    }

    fn session(&mut self, item: &Item) {
        let Some(session) = &item.session else {
            return;
        };
        let theme = self.theme;
        self.section(theme.icons.claude, "Claude", "");
        let (mark, style) = theme.session(session.status);
        let mut spans = vec![Span::styled(format!("{mark} {}", session.status.label()), style)];
        spans.push(Span::styled(place_of(session, theme.icons), theme.muted()));
        self.lines.push(Line::from(spans));
        let advice = match session.status {
            SessionStatus::NeedsYou => "Press a and answer it",
            SessionStatus::Closed => "Press a to go on where you stopped",
            _ => "",
        };
        if !advice.is_empty() {
            self.text(advice, Vec::new(), theme.muted());
        }
        if !item.doing().is_empty() {
            let mark = Span::styled("▸ ", theme.accent());
            self.text(item.doing(), vec![mark], theme.text());
        }
        if !session.changes.is_empty() {
            let text = format!("Not committed there: {}", session.changes);
            self.text(&text, Vec::new(), theme.muted());
        }
        if !session.last_words.is_empty() {
            self.quote(&session.last_words);
        }
    }

    fn reply(&mut self, item: &Item) {
        if self.app.workspace.reply_rules(item).is_none() {
            return;
        }
        let Some(draft) = &item.draft else {
            if matches!(item.state, State::Open) {
                self.section(
                    self.theme.icons.reply,
                    "Reply",
                    if item.quick_replies().is_empty() {
                        "w tell Claude what to say   e write it yourself"
                    } else {
                        "w has quick answers   e write it yourself"
                    },
                );
            }
            return;
        };
        self.section(self.theme.icons.reply, "Reply", &format!("{}, not sent", origin(draft)));
        self.quote(&draft.text);
        if item.draft_is_stale() {
            self.text("Somebody wrote after this was drafted", Vec::new(), self.theme.warn());
        }
    }

    fn links(&mut self, item: &Item) {
        let theme = self.theme;
        if !item.pull_requests.is_empty() {
            self.section(theme.icons.pull, "Pull requests", "");
            for pull in &item.pull_requests {
                let (icon, style) = theme.pull(pull.state);
                let icon = Span::styled(icons::before(icon), style);
                let label = Span::styled(format!("{} ", pull.full_label()), theme.text());
                let state = Span::styled(format!("{} ", pull.state.label()), style);
                self.text(&pull.title, vec![icon, label, state], theme.muted());
            }
        }
        let related = self.app.related(item);
        if !related.is_empty() {
            self.section(theme.icons.related, "Same work", "press t to go there");
            for other in related.into_iter().take(5) {
                let (tag, style) = self.app.tag(other);
                self.text(&other.title, vec![Span::styled(format!("{tag} "), style)], theme.text());
            }
        }
    }

    fn conversation(&mut self, item: &Item) {
        if item.messages.is_empty() {
            return;
        }
        self.section(self.theme.icons.conversation, "Conversation", "newest first");
        for (index, message) in item.messages.iter().rev().enumerate() {
            if index > 0 {
                self.blank();
            }
            self.message(message);
        }
    }

    fn message(&mut self, message: &Message) {
        let theme = self.theme;
        let (who, style) = if message.mine {
            ("You", theme.good())
        } else {
            (message.from.as_str(), self.app.name_style(&message.from))
        };
        let heading = |when: String| {
            let mut spans = vec![
                Span::styled(who.to_owned(), style),
                Span::styled(format!("  {when}"), theme.faint()),
            ];
            if message.asks_me {
                spans.push(Span::styled("  asks you", theme.accent()));
            }
            Line::from(spans)
        };
        let mut line = heading(self.when(message.at));
        if line.width() > self.width {
            line = heading(clock::ago(message.at, self.app.now.timestamp()));
        }
        self.lines.push(line);
        self.text(&message.text, vec!["  ".into()], theme.text());
    }

    fn other(mut self, other: &ListedSession) -> Vec<Line<'static>> {
        let theme = self.theme;
        let name = if other.name.is_empty() { "Unnamed session" } else { &other.name };
        self.text(name, Vec::new(), theme.strong());
        let (mark, style) = theme.session(other.shown_status());
        self.lines.push(Line::styled(format!("{mark} {}", other.shown_status().label()), style));
        self.blank();
        self.text(&other.cwd.to_string_lossy(), Vec::new(), theme.muted());
        self.blank();
        let text =
            "Couplet did not start this session, so it only shows it. Press Enter to go there.";
        self.text(text, Vec::new(), theme.muted());
        self.lines
    }

    // Building blocks.

    fn section(&mut self, icon: &str, title: &str, aside: &str) {
        self.blank();
        let title = Span::styled(icons::before(icon) + title, self.theme.section());
        let aside = if aside.is_empty() { String::new() } else { format!("  {aside}") };
        let aside = Span::styled(aside, self.theme.faint());
        let fill = self.width.saturating_sub(title.width() + aside.width() + 1);
        let rule = Span::styled(format!(" {}", "─".repeat(fill)), self.theme.rule());
        self.lines.push(Line::from(vec![title, aside, rule]));
    }

    fn quote(&mut self, text: &str) {
        for line in wrap(text, self.width.saturating_sub(2), Vec::new(), self.theme.text()) {
            let mut spans = vec![Span::styled("│ ", self.theme.rule())];
            spans.extend(line.spans);
            self.lines.push(Line::from(spans));
        }
    }

    fn text(&mut self, text: &str, first: Vec<Span<'static>>, style: ratatui::style::Style) {
        if text.is_empty() && !first.is_empty() {
            self.lines.push(Line::from(first));
            return;
        }
        self.lines.extend(wrap(text, self.width, first, style));
    }

    fn blank(&mut self) {
        self.lines.push(Line::default());
    }
}

fn origin(draft: &Draft) -> &'static str {
    match draft.origin {
        DraftOrigin::Check => "drafted by Claude",
        DraftOrigin::Session => "written in its session",
        DraftOrigin::Wish => "written by Claude from your words",
        DraftOrigin::You => "yours",
    }
}

/// Where a session works, such as ` · worktree web-142 in shop`.
fn place_of(session: &Session, icons: &Icons) -> String {
    let folder = session.folder.file_name().map(|name| name.to_string_lossy().into_owned());
    let folder = folder.unwrap_or_else(|| session.folder.display().to_string());
    match &session.worktree {
        Some(worktree) => {
            format!(" · {}worktree {worktree} in {folder}", icons::before(icons.branch))
        }
        None => format!(" · {}in {folder}", icons::before(icons.folder)),
    }
}
