//! The bottom: what is going on, and the keys that make sense right now.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::{Hint, between, hints, rule, spinner};
use crate::inbox::{Item, SessionStatus, State};
use crate::text::clip;
use crate::tui::app::{App, Side};

/// Columns that say something about what a check does.
const MIN_LINE: usize = 24;

pub fn draw(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let width = usize::from(area.width);
    let status = status(app, width);
    let lines = if area.height > 1 {
        vec![rule(app.theme.rule(), width), status.unwrap_or_default(), keys(app, width)]
    } else {
        vec![status.unwrap_or_else(|| keys(app, width))]
    };
    frame.render_widget(Paragraph::new(lines), area);
}

/// What just happened, what is running, or what is wrong. In that order.
fn status(app: &App, width: usize) -> Option<Line<'static>> {
    let theme = app.theme;
    if let Some(toast) = &app.toast {
        let (mark, style) =
            if toast.is_problem { ("! ", theme.bad()) } else { ("· ", theme.accent()) };
        return Some(Line::from(vec![
            Span::styled(format!(" {mark}"), style),
            Span::styled(clip(&toast.text, width.saturating_sub(4)), theme.text()),
        ]));
    }
    if let Some(check) = &app.check {
        let calls = match check.calls {
            0 => String::new(),
            1 => "1 call, ".into(),
            count => format!("{count} calls, "),
        };
        let age = check.age();
        let keys = hints(theme, &[("f", "follow"), ("r", "stop")], width);
        let keys_width: usize = keys.iter().map(Span::width).sum();
        // The number of calls is the first thing that a narrow window can do without.
        let room = |time: &str| width.saturating_sub(time.len() + keys_width + 7);
        let time = Some(format!("{calls}{age}   ")).filter(|time| room(time) >= MIN_LINE);
        let time = time.unwrap_or_else(|| format!("{age}   "));
        let line = clip(&format!("{}…", check.line), room(&time) + 1);
        let mut right = vec![Span::styled(time, theme.faint())];
        right.extend(keys);
        let left = vec![
            Span::styled(format!(" {} ", spinner()), theme.accent()),
            Span::styled(line, theme.text()),
        ];
        return Some(between(left, right, width));
    }
    if let Some((id, work)) = app.busy.iter().next() {
        let name = app.item_by_id(*id).map_or("", Item::name);
        let text = clip(&format!("{name}: {}…", work.label()), width.saturating_sub(4));
        return Some(Line::from(vec![
            Span::styled(format!(" {} ", spinner()), theme.accent()),
            Span::styled(text, theme.text()),
        ]));
    }
    let is_asking = app.asked.as_ref().is_some_and(|asked| asked.answer.is_none());
    if is_asking || app.is_learning_style {
        let text = if is_asking {
            "Claude looks through your inbox…"
        } else {
            "Claude looks at how you write…"
        };
        return Some(Line::from(vec![
            Span::styled(format!(" {} ", spinner()), theme.accent()),
            Span::styled(text, theme.text()),
        ]));
    }
    if app.asked.as_ref().is_some_and(|asked| asked.is_new) {
        return Some(Line::from(vec![
            Span::styled(" · ", theme.accent()),
            Span::styled("Claude answered your question. ", theme.text()),
            Span::styled("Q", theme.accent()),
            Span::styled(" shows it", theme.text()),
        ]));
    }
    if let Some(error) = app.last_check.as_ref().and_then(|check| check.error.as_ref()) {
        return Some(problem(app, &format!("The last check failed: {error}"), width));
    }
    // An app that is off keeps its last problem, and nobody has to hear about it.
    let is_on = |name: &str| app.workspace.connectors.iter().any(|app| app.name == name);
    let mut sources = app.sources.iter().filter(|source| is_on(&source.name));
    Some(problem(app, sources.find_map(|source| source.problem.as_ref())?, width))
}

/// What is wrong with the last check. `i` has the rest.
fn problem(app: &App, text: &str, width: usize) -> Line<'static> {
    Line::from(vec![
        Span::styled(" ! ", app.theme.warn()),
        Span::styled(clip(text, width.saturating_sub(12)), app.theme.muted()),
        Span::styled("  i", app.theme.accent()),
    ])
}

/// The few keys that fit the selected item, most useful first. `?` has the rest.
fn keys(app: &App, width: usize) -> Line<'static> {
    let theme = app.theme;
    let mut spans = vec![Span::from(" ")];
    let mut keys: Vec<Hint> = Vec::new();
    // The words after the keys are shorter there, so that all keys fit.
    let is_narrow = !app.sizes.is_split;
    if app.is_typing_search {
        keys.extend([("Enter", "keep the list"), ("Esc", "clear")]);
    } else if !app.marked.is_empty() {
        spans.push(Span::styled(format!("{} marked   ", app.marked.len()), theme.strong()));
        let prepare = if is_narrow { "Claude" } else { "Claude prepares" };
        let is_all = |fits: fn(&Item) -> bool| {
            app.marked.iter().filter_map(|id| app.item_by_id(*id)).all(fits)
        };
        // The keys that put items away bring them back when all of them are away already.
        let done = if is_all(Item::is_done) { "open again" } else { "done" };
        let wait = if is_all(|it| matches!(it.state, State::Waiting { .. })) {
            "back to inbox"
        } else {
            "their turn"
        };
        keys.extend([("d", done), ("z", "later"), ("m", wait), ("M", "hand over"), ("b", prepare)]);
        keys.push(("Esc", "unmark"));
    } else {
        if !app.sizes.is_split && app.selected.is_some() {
            let is_reading = app.side == Side::Details;
            keys.push(if is_reading { ("Esc", "list") } else { ("Enter", "read") });
        }
        let app_keys = app_keys(app);
        if let Some(item) = app.item() {
            keys.extend(item_keys(app, item, is_narrow));
            // The rarer keys come last, because a narrow window cuts off the end.
            let rest = rarer_item_keys(item);
            let (next, last) = if is_narrow { (app_keys, rest) } else { (rest, app_keys) };
            keys.extend(next.into_iter().chain(last));
        } else {
            let is_other = app.other().is_some();
            keys.push(if is_other { ("Enter", "go there") } else { ("n", "note") });
            keys.extend(app_keys);
        }
    }

    // These always fit, so there is always a way to find out more, and one to leave.
    let help = hints(theme, &[("?", "help"), ("q", "quit")], width);
    let taken: usize = spans.iter().chain(&help).map(Span::width).sum();
    let help = if app.is_typing_search { Vec::new() } else { help };
    spans.extend(hints(theme, &keys, width.saturating_sub(taken)));
    spans.extend(help);
    Line::from(spans)
}

/// The keys that are not about an item.
fn app_keys(app: &App) -> Vec<Hint> {
    app.check.is_none().then_some(("r", "check")).into_iter().collect()
}

/// The keys that an item is opened for.
fn item_keys(app: &App, item: &Item, is_narrow: bool) -> Vec<Hint> {
    let does = match item.session.as_ref().map(|session| session.status) {
        _ if is_narrow => "Claude",
        None => "start Claude",
        Some(SessionStatus::NeedsYou) => "answer Claude",
        Some(SessionStatus::Closed) => "resume session",
        Some(_) => "go to session",
    };
    let mut keys = vec![("a", does)];
    // Nobody should be invited to answer a scam.
    let can_reply = app.workspace.reply_rules(item).is_some()
        && !app.busy.contains_key(&item.id)
        && item.sending_since.is_none()
        && item.triage.warning.is_empty();
    if can_reply {
        keys.push(match (item.draft.is_some(), is_narrow) {
            (true, _) if !app.workspace.config.send => ("y", "copy reply"),
            (true, true) => ("s", "send"),
            (true, false) => ("s", "see and send reply"),
            (false, true) => ("w", "reply"),
            (false, false) => ("w", "write reply"),
        });
    }
    keys.push(("d", if item.is_done() { "open again" } else { "done" }));
    keys
}

fn rarer_item_keys(item: &Item) -> Vec<Hint> {
    let mut keys = Vec::new();
    match item.state {
        State::Open => keys.push(("z", "later")),
        State::Snoozed { .. } => keys.push(("z", "back to inbox")),
        State::Waiting { .. } => keys.push(("m", "back to inbox")),
        State::Done { .. } => {}
    }
    if !item.is_done() && item.triage.steps.iter().any(|step| !step.done) {
        keys.push(("x", "tick step"));
    }
    if !item.url.is_empty() {
        keys.push(("o", "browser"));
    }
    keys
}
