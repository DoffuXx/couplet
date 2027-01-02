//! The list on the left.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Modifier;
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use super::{activity, between, draw_more, spinner, wrap};
use crate::claude::ListedSession;
use crate::clock;
use crate::inbox::{Item, SessionStatus, State, Urgency};
use crate::text::{clip, join_words};
use crate::tui::app::{App, Side, Tab};
use crate::tui::icons;
use crate::tui::rows::{NO_TOPIC, NOBODY, Row, section};
use crate::tui::theme::Theme;

/// What stands at the side of the two lines of an item that belongs to a topic.
#[derive(Clone, Copy)]
struct Edge(&'static str, &'static str);

/// The logo for the terminal: two lines that belong together, and the cursor.
const LOGO: [(&str, &str); 2] = [("━━━━━━━━━━", ""), ("━━━━━━━ ", "█")];

pub fn draw(frame: &mut Frame<'_>, app: &mut App, area: Rect, is_tall: bool) {
    let width = usize::from(area.width);
    let mut lines = Vec::new();
    if let Some(search) = &app.search {
        let (before, after) = search.split();
        let mut spans =
            vec![Span::styled(format!(" {} ", app.theme.icons.search), app.theme.accent())];
        spans.push(Span::styled(before.to_owned(), app.theme.text()));
        if app.is_typing_search {
            spans.push(Span::styled("▏", app.theme.accent()));
        }
        spans.push(Span::styled(after.to_owned(), app.theme.text()));
        let is_searching = !search.text().trim().is_empty();
        let found = if is_searching { format!("{} found ", app.rows.len()) } else { String::new() };
        lines.push(between(spans, vec![Span::styled(found, app.theme.faint())], width));
    } else if let Some(since) = app.view.since {
        // Without this, the items that are not listed would seem to be gone.
        let since = format!(" Only what is new since {}", clock::moment(since, &app.now));
        let keys =
            vec![Span::styled(". ", app.theme.accent()), Span::styled("all ", app.theme.muted())];
        let left = vec![Span::styled(clip(&since, width.saturating_sub(8)), app.theme.accent())];
        lines.push(between(left, keys, width));
    } else if app.rows.is_empty() {
        frame.render_widget(Paragraph::new(empty(app, width)), area);
        return;
    }

    let selected = app.place();
    let mut marked = (0, 0);
    // How many of the next items belong to the topic above them.
    let mut in_topic = 0;
    for (place, row) in app.rows.iter().enumerate() {
        let is_selected = selected == Some(place);
        let start = lines.len();
        match row {
            Row::Section(title) => {
                if place > 0 && is_tall {
                    lines.push(Line::default());
                }
                let after = &app.rows[place + 1..];
                let count = after
                    .iter()
                    .take_while(|it| !matches!(it, Row::Section(_)))
                    .filter(|it| !matches!(it, Row::Topic(..)))
                    .count();
                // People and topics have a colour of their own, and the other sections share one.
                let is_name = (app.tab == Tab::Waiting && title != NOBODY)
                    || (app.tab == Tab::Inbox && app.view.is_by_topic && title != NO_TOPIC);
                let style = if is_name { app.name_style(title) } else { app.theme.section() };
                lines.push(Line::from(vec![
                    Span::styled(format!(" {title}"), style.add_modifier(Modifier::BOLD)),
                    Span::styled(format!("  {count}"), app.theme.faint()),
                ]));
            }
            Row::Topic(topic, count) => {
                in_topic = *count;
                lines.push(Line::from(vec![
                    Span::styled("╭ ", app.theme.rule()),
                    Span::styled(clip(topic, width.saturating_sub(6)), app.name_style(topic)),
                    Span::styled(format!("  {count}"), app.theme.faint()),
                ]));
            }
            Row::Item(index) => {
                let edge = match (in_topic, is_tall) {
                    (0, _) => None,
                    (1, true) => Some(Edge("│", "╰")),
                    (1, false) => Some(Edge("╰", "")),
                    _ => Some(Edge("│", "│")),
                };
                in_topic = in_topic.saturating_sub(1);
                let entry = item_lines(app, &app.items[*index], is_selected, edge, width);
                lines.extend(entry.into_iter().take(if is_tall { 2 } else { 1 }));
            }
            Row::Other(index) => {
                let entry = other_lines(app.theme, &app.others[*index], is_selected, width);
                lines.extend(entry.into_iter().take(if is_tall { 2 } else { 1 }));
            }
        }
        if is_selected {
            marked = (start, lines.len());
            for line in &mut lines[start..] {
                fill(line, width);
                line.style = app.theme.selection();
            }
        }
    }

    let height = usize::from(area.height);
    let offset = keep_visible(app.sizes.list_offset, marked, height, lines.len());
    app.sizes.list_offset = offset;
    let lines_per_item = if is_tall { 2 } else { 1 };
    app.sizes.list_page = (height / lines_per_item).saturating_sub(1).max(1);
    let hidden = lines.len().saturating_sub(offset + height);
    let visible: Vec<_> = lines.into_iter().skip(offset).take(height).collect();
    frame.render_widget(Paragraph::new(visible), area);
    // Never over the selection.
    if marked.1 < offset + height {
        let more = Rect { x: area.x + 1, width: area.width.saturating_sub(1), ..area };
        draw_more(frame, app.theme, more, hidden, "lines");
    }
}

/// Moves the window only as far as the selection needs. The line above the selection
/// comes along, because it can be the section title.
pub(super) fn keep_visible(
    offset: usize,
    (start, end): (usize, usize),
    height: usize,
    total: usize,
) -> usize {
    offset
        .min(start.saturating_sub(1))
        .max(end.saturating_sub(height))
        .min(total.saturating_sub(height))
}

/// The two lines of an item. `edge` is the line at the side of a topic, down to its last item.
fn item_lines(
    app: &App,
    item: &Item,
    is_selected: bool,
    edge: Option<Edge>,
    width: usize,
) -> [Line<'static>; 2] {
    let theme = app.theme;
    let side = |sign: Option<&'static str>| match sign.filter(|_| !is_selected) {
        Some(sign) => Span::styled(sign, theme.rule()),
        None => bar(theme, is_selected, app.side),
    };
    let (tag, tag_style) = app.tag(item);
    let age = match item.state {
        State::Snoozed { until } => clock::moment(until, &app.now),
        State::Waiting { since } => clock::age(since, app.now.timestamp()),
        State::Done { at } => clock::age(at, app.now.timestamp()),
        State::Open => clock::age(item.active_at, app.now.timestamp()),
    };
    // Claude looks at it right now, so what stands here may change in a moment.
    let is_checked = app.checking.contains(&item.id);
    let title_style = match (item.unread, is_selected) {
        _ if is_checked => theme.active(),
        (true, _) | (_, true) => theme.strong(),
        _ => theme.text(),
    };
    let mark = match (app.marked.contains(&item.id), item.unread) {
        (true, _) => icons::before(theme.icons.marked),
        _ if is_checked => icons::before(spinner()),
        (false, true) => icons::before(theme.icons.unread),
        (false, false) => "  ".into(),
    };
    let mut left = vec![
        side(edge.map(|edge| edge.0)),
        Span::styled(mark, theme.accent()),
        Span::styled(format!("{tag} "), tag_style),
    ];
    let mut right = Vec::new();
    if let Some(session) = &item.session {
        // Repeated here, because short windows only show this line.
        let (mark, style) = theme.session(session.status);
        right.push(Span::styled(format!("{mark} "), style));
    }
    let mut room = width.saturating_sub(9 + age.len() + 1);
    // The heading says what it is about, so this has to say how soon it matters.
    if app.view.is_by_topic && app.tab == Tab::Inbox && app.search.is_none() {
        let (_, soon) = section(item, app.tab, &app.now);
        let is_now = item.needs_me && item.triage.urgency == Urgency::Now;
        let style = if is_now { theme.warn() } else { theme.muted() };
        right.push(Span::styled(format!("{soon} "), style));
        room = room.saturating_sub(soon.len() + 1);
    }
    right.push(Span::styled(format!("{age} "), theme.faint()));
    if !item.reference.is_empty() {
        let reference = format!("{} ", clip(&item.reference, 14));
        room = room.saturating_sub(reference.len());
        left.push(Span::styled(reference, theme.muted()));
    }
    left.push(Span::styled(clip(&item.title, room), title_style));
    let first = between(left, right, width);

    let mut right = Vec::new();
    if let Some(work) = app.busy.get(&item.id) {
        right.push(Span::styled(format!("{}… ", work.label()), theme.accent()));
    } else if is_checked {
        right.push(Span::styled("checking… ", theme.active()));
    } else if let Some(session) = &item.session {
        let (_, style) = theme.session(session.status);
        // What Claude is doing says more than that it does something.
        let is_busy = session.status == SessionStatus::Working && !session.doing.is_empty();
        let label = if is_busy { &session.doing } else { session.status.label() };
        right.push(Span::styled(format!("{} ", clip(label, width / 2)), style));
    }
    if app.search.is_some() {
        // A search finds everything, and `d` on a finished item opens it again.
        let place = match item.state {
            State::Open => "",
            State::Waiting { .. } => "their turn ",
            State::Snoozed { .. } => "later ",
            State::Done { .. } => "done ",
        };
        right.push(Span::styled(place, theme.good()));
    }
    let taken: usize = right.iter().map(Span::width).sum();
    let (headline, style) = match app.search_hit(item) {
        Some(hit) => (hit, theme.text()),
        None if !item.triage.warning.is_empty() => {
            (icons::before(theme.icons.warning) + &item.triage.warning, theme.bad())
        }
        None if item.note.is_empty() || item.session_waits() => {
            (item.headline().to_owned(), theme.muted())
        }
        // The heading says who has it.
        None if app.tab == Tab::Waiting && item.follow_up_at.is_some() => {
            let back = item.follow_up_at.map(|at| clock::moment(at, &app.now));
            (format!("Comes back {}", back.unwrap_or_default()), theme.text())
        }
        None => (item.note.clone(), theme.text()),
    };
    let headline = clip(&headline, width.saturating_sub(8 + taken));
    let (before, name, rest) = split_name(item, &headline);
    let left = vec![
        side(edge.map(|edge| edge.1)),
        "     ".into(),
        Span::styled(before.to_owned(), style),
        Span::styled(name.0.to_owned(), app.name_style(name.1)),
        Span::styled(rest.to_owned(), style),
    ];
    [first, between(left, right, width)]
}

/// Finds the first person in a line. Gives what stands before the name, the name as it stands
/// there and in full, and the rest: `Sam` of `Sam shows the shop` is `Sam Rivera`.
fn split_name<'a>(item: &'a Item, line: &'a str) -> (&'a str, (&'a str, &'a str), &'a str) {
    let find = |name: &str| {
        line.match_indices(name).map(|(at, _)| at).find(|at| {
            !line[..*at].ends_with(char::is_alphanumeric)
                && !line[at + name.len()..].starts_with(char::is_alphanumeric)
        })
    };
    let places = item.others().filter_map(|name| {
        let first = name.split_whitespace().next()?;
        let (short, at) = [name, first].into_iter().find_map(|it| Some((it, find(it)?)))?;
        Some((at, short.len(), name))
    });
    // The first one in the line, and the longer one of two that start there.
    match places.min_by_key(|(at, length, _)| (*at, std::cmp::Reverse(*length))) {
        Some((at, length, name)) => {
            let end = at + length;
            (&line[..at], (&line[at..end], name), &line[end..])
        }
        None => (line, ("", ""), ""),
    }
}
fn other_lines(
    theme: Theme,
    other: &ListedSession,
    is_selected: bool,
    width: usize,
) -> [Line<'static>; 2] {
    let name = if other.name.is_empty() { "Unnamed session" } else { &other.name };
    let (mark, style) = theme.session(other.shown_status());
    let status = vec![Span::styled(format!("{mark} {} ", other.shown_status().label()), style)];
    let folder = other.cwd.to_string_lossy();
    [
        between(
            vec![
                bar(theme, is_selected, Side::List),
                "    ".into(),
                Span::styled(clip(name, width.saturating_sub(20)), theme.text()),
            ],
            status,
            width,
        ),
        Line::from(vec![
            bar(theme, is_selected, Side::List),
            "    ".into(),
            Span::styled(clip(&folder, width.saturating_sub(6)), theme.faint()),
        ]),
    ]
}

/// The mark of the selected row. It is dim while the arrow keys scroll the details.
fn bar(theme: Theme, is_selected: bool, side: Side) -> Span<'static> {
    let style = if side == Side::List { theme.accent() } else { theme.faint() };
    Span::styled(if is_selected { "▌" } else { " " }, style)
}

/// Lets the background of the selection reach the edge.
pub(super) fn fill(line: &mut Line<'static>, width: usize) {
    let missing = width.saturating_sub(line.width());
    if missing > 0 {
        line.push_span(" ".repeat(missing));
    }
}

/// What the first check will do. Nobody should have to guess before they press the key.
fn welcome(app: &App) -> String {
    let apps: Vec<_> = app.workspace.connectors.iter().map(|it| it.label.as_str()).collect();
    if apps.is_empty() {
        return "No app is on yet. Press I to choose from those that Couplet knows. `couplet init` \
                looks for what you have, and `couplet app asana` adds any other one. Or run \
                `couplet demo` to look around first."
            .into();
    }
    format!(
        "Press r and Claude reads the last {} days of {} for you. It only reads. It uses your \
         Claude limits, about ${:.2} at most. Press ? for all keys, or run `couplet demo` to look \
         around first.",
        app.workspace.config.check.first_check_days,
        join_words(&apps),
        app.workspace.config.claude.max_usd_per_check,
    )
}

/// What an empty tab says.
fn empty(app: &App, width: usize) -> Vec<Line<'static>> {
    let theme = app.theme;
    let failure = app
        .last_check
        .as_ref()
        .and_then(|check| check.error.as_deref())
        .map(|error| format!("{error}. Press r to try again, or run `couplet doctor`."));
    let welcome = welcome(app);
    let (title, text) = match (app.tab, &failure) {
        (Tab::Inbox, _) if app.check.is_some() => {
            ("Reading your apps", "The first items show up as soon as Claude has read them.")
        }
        (Tab::Inbox, Some(failure)) => ("Your apps could not be read", failure.as_str()),
        (Tab::Inbox, None) if app.last_check.is_none() && app.items.is_empty() => {
            ("Welcome", welcome.as_str())
        }
        (Tab::Inbox, None) => {
            let count =
                app.items.iter().filter(|it| !it.is_done() && it.session_asks_you()).count();
            if count > 0 {
                ("Claude waits for you", "It asks something in a session. Press N to go there.")
            } else {
                ("All clear", "Nothing needs you. Press r to check again, or n to add a note.")
            }
        }
        (Tab::Waiting, _) if app.items.iter().any(|it| it.state == State::Open && it.is_back()) => {
            (
                "Nothing waits here now",
                "Some waited long enough, so they are back in the inbox. Ask again there, or press m.",
            )
        }
        (Tab::Waiting, _) => (
            "Nobody owes you an answer",
            "What you replied to waits here, and comes back when they write or when they don't.",
        ),
        (Tab::Later, _) => ("Nothing is put away", "Press z on an item to see it again later."),
        (Tab::Done, _) => ("Nothing finished yet", "Press d on an item when it is done."),
        (Tab::Own(_), _) => (
            "Nothing in here",
            "Press F on a task to put it into this tab. < and > change the order.",
        ),
        (Tab::Sessions, _) => (
            "No sessions",
            "Press a on an item to open a Claude session for it. It keeps the same session for good.",
        ),
    };
    let mut lines = vec![Line::default()];
    if app.tab == Tab::Inbox {
        for (line, cursor) in LOGO {
            lines.push(Line::from(vec![
                Span::styled(format!("   {line}"), theme.text()),
                Span::styled(cursor, theme.accent()),
            ]));
        }
        lines.push(Line::default());
    }
    lines.push(Line::styled(format!("   {title}"), theme.strong()));
    let width = width.saturating_sub(2).min(60);
    lines.extend(wrap(text, width, vec!["   ".into()], theme.muted()));
    if app.tab == Tab::Inbox && app.check.is_some() {
        lines.push(Line::default());
        lines.extend(activity::progress(app, width.saturating_sub(3)).into_iter().map(|line| {
            let indent = Span::from("   ");
            std::iter::once(indent).chain(line.spans).collect::<Line<'_>>()
        }));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_person_is_found_anywhere_in_a_line() {
        let at = jiff::Timestamp::UNIX_EPOCH;
        let mut item = Item::new("a", "1", "Title", crate::inbox::Kind::Mention, at);
        item.from = "Tomasz Nowak".into();
        item.waits_on = "Al".into();
        let line = "Also said that Tomasz gets it";
        let found = split_name(&item, line);
        assert_eq!(found, ("Also said that ", ("Tomasz", "Tomasz Nowak"), " gets it"));
        assert_eq!(split_name(&item, "Tomasz Nowak: é").1, ("Tomasz Nowak", "Tomasz Nowak"));
        assert_eq!(split_name(&item, "Nobody").0, "Nobody");
    }

    #[test]
    fn the_window_follows_the_selection() {
        assert_eq!(keep_visible(0, (0, 2), 10, 40), 0);
        assert_eq!(keep_visible(0, (12, 14), 10, 40), 4);
        assert_eq!(keep_visible(4, (8, 10), 10, 40), 4, "it is already visible");
        assert_eq!(keep_visible(4, (2, 4), 10, 40), 1);
        assert_eq!(keep_visible(30, (0, 2), 10, 5), 0, "the list became shorter");
    }
}
