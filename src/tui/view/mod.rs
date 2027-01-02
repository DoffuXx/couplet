//! Draws the state. Nothing in here changes an item.

mod activity;
mod details;
mod dialogs;
mod footer;
mod list;
mod pages;
mod setup;

use jiff::SignedDuration;
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Borders, Clear, Paragraph, Scrollbar, ScrollbarOrientation, ScrollbarState, Wrap,
};
use unicode_width::UnicodeWidthStr;

use super::app::{App, Side, Tab};
use super::icons;
use super::theme::Theme;
use crate::clock;
use crate::inbox::CheckRecord;
use crate::text::{clip, for_screen};
pub use setup::draw as draw_setup;

/// Columns from which list and details fit side by side.
const SPLIT_FROM: u16 = 100;
/// The smallest screen that shows something useful.
const SMALLEST: (u16, u16) = (36, 8);
/// After this time, the inbox may miss something.
const OLD: SignedDuration = SignedDuration::from_hours(3);
/// Below this height, everything gets tighter.
const TALL_FROM: u16 = 16;

/// Draws one frame, and notes the sizes that the keys need.
pub fn draw(frame: &mut Frame<'_>, app: &mut App) {
    let area = frame.area();
    app.sizes.is_usable = area.width >= SMALLEST.0 && area.height >= SMALLEST.1;
    if !app.sizes.is_usable {
        let text = Line::styled("Make this window a little larger", app.theme.muted());
        let text = Paragraph::new(text).alignment(Alignment::Center).wrap(Wrap { trim: true });
        frame.render_widget(text, area);
        return;
    }
    let is_tall = area.height >= TALL_FROM;
    let [header, body, footer] = Layout::vertical([
        Constraint::Length(if is_tall { 2 } else { 1 }),
        Constraint::Min(1),
        Constraint::Length(if is_tall { 3 } else { 1 }),
    ])
    .areas(area);
    draw_header(frame, app, header);

    app.sizes.is_split = area.width >= SPLIT_FROM;
    if app.sizes.is_split {
        // The details never use more than their widest line, so the titles get the rest.
        let spare = area.width.saturating_sub(details::WIDEST);
        let width = (area.width * 9 / 20).clamp(40, 72).max(spare.min(110));
        let [list, details] =
            Layout::horizontal([Constraint::Length(width), Constraint::Min(1)]).areas(body);
        list::draw(frame, app, list, is_tall);
        let divider = Block::new().borders(Borders::LEFT).border_style(app.theme.rule());
        let inside = divider.inner(details);
        frame.render_widget(divider, details);
        details::draw(frame, app, inside);
    } else if app.side == Side::Details {
        details::draw(frame, app, body);
    } else {
        list::draw(frame, app, body, is_tall);
    }
    footer::draw(frame, app, footer);
    // A dialog brings its own hints, so it covers the footer too.
    dialogs::draw(frame, app, body.union(footer));
    paint(frame, app.theme);
}

/// Puts the background of the theme behind everything that has none of its own. Last,
/// because clearing the place of a dialog clears its colours too.
fn paint(frame: &mut Frame<'_>, theme: Theme) {
    let Some(background) = theme.background() else {
        return;
    };
    for cell in &mut frame.buffer_mut().content {
        if cell.bg == Color::Reset {
            cell.bg = background;
        }
    }
}

/// The name, the tabs, and how fresh the inbox is.
fn draw_header(frame: &mut Frame<'_>, app: &App, area: Rect) {
    let theme = app.theme;
    // Two inboxes look the same, so the name of the profile is always there.
    let profile = app.workspace.paths.profile.as_deref().map(|name| format!("{} ", clip(name, 16)));
    let mut left =
        vec![Span::styled(" couplet", theme.strong()), Span::styled("▌ ", theme.accent())];
    left.extend(profile.clone().map(|name| Span::styled(name, theme.accent())));
    let right = vec![freshness(app)];
    let width = usize::from(area.width);
    let taken = Line::from(left.clone()).width() + Line::from(right.clone()).width();
    let all = app.tabs();
    let mut shown = all.clone();
    let mut line = tabs(app, &shown, true);
    if taken + line.width() >= width {
        // The icons are the first thing that a narrow window can do without.
        line = tabs(app, &shown, false);
    }
    if line.width() + 10 > width {
        left = vec![" ".into()];
        left.extend(profile.map(|name| Span::styled(name, theme.accent())));
    }
    // Then the tabs that are farthest from this one go.
    while line.width() >= width && shown.len() > 1 {
        let at = shown.iter().position(|tab| *tab == app.tab).unwrap_or(0);
        shown.remove(if at * 2 >= shown.len() { 0 } else { shown.len() - 1 });
        line = tabs(app, &shown, false);
        let sign = |text: &'static str| Span::styled(text, theme.faint());
        if shown.first() != all.first() {
            line.spans.insert(0, sign("‹"));
        }
        if shown.last() != all.last() {
            line.spans.push(sign("›"));
        }
    }
    left.extend(line.spans);
    let has_failed =
        app.check.is_none() && app.last_check.as_ref().is_some_and(CheckRecord::failed);
    if has_failed && taken_by(&left) + taken_by(&right) >= width {
        // There is no room to say how long ago, but nobody may take an old list for a new one.
        left[0] = Span::styled("!", theme.bad());
    }
    let mut lines = vec![between(left, right, width)];
    if area.height > 1 {
        lines.push(rule(theme.rule(), width));
    }
    frame.render_widget(Paragraph::new(lines), area);
}

/// The tabs, and how many entries they have.
fn tabs(app: &App, shown: &[Tab], has_icons: bool) -> Line<'static> {
    let theme = app.theme;
    let mut tabs = Vec::new();
    for &tab in shown {
        let is_current = tab == app.tab && app.search.is_none();
        let style = if is_current { theme.strong().underlined() } else { theme.muted() };
        let start = tabs.len();
        tabs.push(" ".into());
        if has_icons {
            let icon = match tab {
                Tab::Inbox => theme.icons.inbox,
                Tab::Waiting => theme.icons.waiting,
                Tab::Later => theme.icons.later,
                Tab::Done => theme.icons.finished,
                Tab::Sessions => theme.icons.sessions,
                Tab::Own(_) => "",
            };
            let style = if is_current { theme.accent() } else { theme.faint() };
            tabs.push(Span::styled(icons::before(icon), style));
        }
        tabs.push(Span::styled(app.tab_label(tab), style));
        let count = app.count(tab);
        if tab != Tab::Done && count > 0 {
            // Nothing urgent may hide in a tab that is rarely opened.
            let style = match tab {
                Tab::Own(_) if app.is_urgent_in(tab) => theme.bad(),
                _ if is_current => theme.accent(),
                _ => theme.faint(),
            };
            // Not everybody sees the colour.
            let sign = if matches!(tab, Tab::Own(_)) && app.is_urgent_in(tab) { "!" } else { "" };
            tabs.push(Span::styled(format!(" {count}{sign}"), style));
        }
        tabs.push(" ".into());
        if is_current {
            for span in &mut tabs[start..] {
                span.style = span.style.patch(theme.selection());
            }
        }
        tabs.push(" ".into());
    }
    Line::from(tabs)
}

/// That a check runs, or how long ago the last one was.
fn freshness(app: &App) -> Span<'static> {
    let theme = app.theme;
    if let Some(check) = &app.check {
        // At the bottom, a message can cover what the check is doing.
        return Span::styled(format!("{} checking {} ", spinner(), check.age()), theme.accent());
    }
    match &app.last_check {
        Some(check) => {
            let ago = clock::ago(check.at, app.now.timestamp());
            if check.failed() {
                Span::styled(format!("! check failed {ago} "), theme.bad())
            } else if app.now.timestamp().duration_since(check.at) > OLD {
                Span::styled(format!("checked {ago} "), theme.warn())
            } else {
                Span::styled(format!("checked {ago} "), theme.faint())
            }
        }
        None => Span::styled("not checked yet ", theme.faint()),
    }
}

/// Says in the last line of an area that there is more below it.
fn draw_more(frame: &mut Frame<'_>, theme: Theme, area: Rect, hidden: usize, what: &str) {
    if hidden == 0 || area.height < 4 {
        return;
    }
    let line = Rect { y: area.bottom() - 1, height: 1, ..area };
    // The line below it can leave its style behind.
    frame.render_widget(Clear, line);
    frame.render_widget(Line::styled(format!("↓ {} more {what}", hidden + 1), theme.faint()), line);
}

/// A thin bar on the right edge of a list that is longer than its area.
fn draw_bar(frame: &mut Frame<'_>, theme: Theme, area: Rect, offset: usize, total: usize) {
    let height = usize::from(area.height);
    if total <= height {
        return;
    }
    let mut state = ScrollbarState::new(total - height).position(offset);
    let bar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
        .begin_symbol(None)
        .end_symbol(None)
        .track_symbol(Some("│"))
        .track_style(theme.rule())
        .thumb_symbol("┃")
        .thumb_style(theme.accent());
    frame.render_stateful_widget(bar, area, &mut state);
}

/// Text on the left and on the right of one line. The right side goes first when there
/// is not enough room.
fn between(left: Vec<Span<'static>>, right: Vec<Span<'static>>, width: usize) -> Line<'static> {
    let (left_width, right_width) = (taken_by(&left), taken_by(&right));
    let mut spans = left;
    if left_width + right_width < width {
        spans.push(" ".repeat(width - left_width - right_width).into());
        spans.extend(right);
    }
    Line::from(spans)
}

fn taken_by(spans: &[Span<'_>]) -> usize {
    spans.iter().map(Span::width).sum()
}

/// Frames of the spinner, one per 100 ms.
const SPINNER: [&str; 8] = ["⣾", "⣽", "⣻", "⢿", "⡿", "⣟", "⣯", "⣷"];

fn spinner() -> &'static str {
    let now = std::time::UNIX_EPOCH.elapsed().unwrap_or_default().as_millis() / 100;
    SPINNER[usize::try_from(now % SPINNER.len() as u128).unwrap_or(0)]
}

fn rule(style: Style, width: usize) -> Line<'static> {
    Line::styled("─".repeat(width), style)
}

/// Wraps text. The first line starts with `first`, the others with as many spaces.
fn wrap(text: &str, width: usize, first: Vec<Span<'static>>, style: Style) -> Vec<Line<'static>> {
    let indent: usize = first.iter().map(|span| span.content.width()).sum();
    let room = width.saturating_sub(indent).max(8);
    let mut first = Some(first);
    for_screen(text)
        .lines()
        .flat_map(|line| match textwrap::wrap(line, room) {
            wrapped if wrapped.is_empty() => vec![String::new()],
            wrapped => wrapped.into_iter().map(std::borrow::Cow::into_owned).collect(),
        })
        .map(|line| {
            let mut spans = first.take().unwrap_or_else(|| vec![" ".repeat(indent).into()]);
            spans.push(Span::styled(line, style));
            Line::from(spans)
        })
        .collect()
}

/// A key and what it does.
type Hint = (&'static str, &'static str);

/// The hints that fit, most useful first. The last one is the way out, so it stays as long as
/// the first one does. The space after it may stick out.
fn hints(theme: Theme, hints: &[Hint], width: usize) -> Vec<Span<'static>> {
    let room = |(key, does): &Hint| key.width() + 1 + does.width();
    let last = hints.last().map_or(0, room);
    let mut spans = Vec::new();
    let mut used = 0;
    let mut is_full = false;
    for (index, hint @ (key, does)) in hints.iter().enumerate() {
        let is_last = index + 1 == hints.len();
        let after = if is_last || index == 0 { 0 } else { 3 + last };
        is_full |= used + room(hint) + after > width;
        if is_full && !(is_last && used + last <= width) {
            continue;
        }
        used += room(hint) + 3;
        spans.push(Span::styled(*key, theme.accent()));
        spans.push(Span::styled(format!(" {does}   "), theme.muted()));
    }
    spans
}
