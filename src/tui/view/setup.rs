//! The setup, in the look of the inbox: the list on the left, and what a row means on the right.

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, Paragraph, Wrap};

use super::list::{fill, keep_visible};
use super::{Hint, SMALLEST, SPLIT_FROM, TALL_FROM, between, hints, paint, rule, spinner, wrap};
use crate::text::{clip, for_screen, join_words};
use crate::tui::setup::{Answer, AppRow, Link, Setup, Step};
use crate::tui::theme::Theme;

/// Columns of the list when the details stand next to it.
const LIST: u16 = 46;
/// Columns that text is easy to read in.
const READABLE: u16 = 90;

pub fn draw(frame: &mut Frame<'_>, setup: &mut Setup) {
    let area = frame.area();
    let theme = setup.theme;
    if area.width < SMALLEST.0 || area.height < SMALLEST.1 {
        let text = Line::styled("Make this window a little larger", theme.muted());
        let text = Paragraph::new(text).alignment(Alignment::Center).wrap(Wrap { trim: true });
        frame.render_widget(text, area);
        return;
    }
    let is_tall = area.height >= TALL_FROM;
    let width = usize::from(area.width);
    let [header, body, footer] = Layout::vertical([
        Constraint::Length(if is_tall { 2 } else { 1 }),
        Constraint::Min(1),
        Constraint::Length(if is_tall { 3 } else { 1 }),
    ])
    .areas(area);
    frame.render_widget(Paragraph::new(header_lines(setup, width)), header);

    if area.width >= SPLIT_FROM {
        let [list, details] =
            Layout::horizontal([Constraint::Length(LIST), Constraint::Min(1)]).areas(body);
        draw_list(frame, setup, list, is_tall);
        draw_details(frame, setup, details, Borders::LEFT);
    } else {
        // The list needs the room more. In a very low window, it gets all of it.
        let below = if is_tall { (body.height / 2).min(12) } else { 0 };
        let [list, details] =
            Layout::vertical([Constraint::Min(1), Constraint::Length(below)]).areas(body);
        draw_list(frame, setup, list, is_tall);
        draw_details(frame, setup, details, Borders::TOP);
    }

    let keys = keys(setup, width);
    let status = status(setup, width);
    let lines = if footer.height > 1 {
        vec![rule(theme.rule(), width), status.unwrap_or_default(), keys]
    } else {
        vec![status.unwrap_or(keys)]
    };
    frame.render_widget(Paragraph::new(lines), footer);
    paint(frame, theme);
}

/// The name, the two steps, and what Claude Code says.
fn header_lines(setup: &Setup, width: usize) -> Vec<Line<'static>> {
    let theme = setup.theme;
    let mut left =
        vec![Span::styled(" couplet", theme.strong()), Span::styled("▌ ", theme.accent())];
    if let Some(profile) = &setup.profile {
        left.push(Span::styled(format!("{} ", clip(profile, 16)), theme.accent()));
    }
    let steps: &[_] = if setup.is_from_inbox {
        &[(Step::Prompts, " Prompts ")]
    } else {
        &[(Step::Apps, " 1 Apps "), (Step::Prompts, " 2 Prompts ")]
    };
    for &(step, label) in steps {
        let style = if step == setup.step {
            theme.strong().underlined().patch(theme.selection())
        } else {
            theme.muted()
        };
        left.extend([Span::styled(label, style), " ".into()]);
    }
    let right = match &setup.answer {
        _ if setup.is_from_inbox => Span::default(),
        Answer::Waiting => {
            Span::styled(format!("{} looking for your apps ", spinner()), theme.accent())
        }
        Answer::Failed(_) => Span::styled("! could not look for your apps ", theme.bad()),
        Answer::Servers(_) => {
            let count = setup.apps.iter().filter(|row| row.link == Link::Connected).count();
            Span::styled(format!("{count} connected "), theme.faint())
        }
    };
    vec![between(left, vec![right], width), rule(theme.rule(), width)]
}

/// What went wrong, or why no app is marked as connected.
fn status(setup: &Setup, width: usize) -> Option<Line<'static>> {
    let theme = setup.theme;
    let problem = match (&setup.problem, &setup.answer) {
        (Some(problem), _) => problem.clone(),
        (None, Answer::Failed(why)) if setup.step == Step::Apps => {
            format!("Nobody knows what is connected: {why}. You can choose anyway")
        }
        _ => return None,
    };
    Some(Line::from(vec![
        Span::styled(" ! ", theme.bad()),
        Span::styled(clip(&problem, width.saturating_sub(4)), theme.text()),
    ]))
}

fn keys(setup: &Setup, width: usize) -> Line<'static> {
    const MOVE: Hint = ("↑↓", "move");
    let keys: &[Hint] = match (setup.step, setup.place().row) {
        (Step::Apps, _) => {
            &[("Space", "on or off"), ("Enter", "next"), MOVE, ("Esc", "leave"), ("J K", "scroll")]
        }
        (Step::Prompts, 0) if setup.is_from_inbox => &[("Enter", "back to the inbox"), MOVE],
        (Step::Prompts, 0) => &[("Enter", "finish"), MOVE, ("Esc", "back to the apps")],
        (Step::Prompts, row) if setup.prompts.get(row - 1).is_some_and(|it| it.is_own) => &[
            ("Enter", "change it"),
            ("b", "back to the built-in one"),
            MOVE,
            ("J K", "scroll"),
            ("Esc", "back"),
        ],
        (Step::Prompts, _) => {
            &[("Enter", "change it in your editor"), MOVE, ("J K", "scroll"), ("Esc", "back")]
        }
    };
    let mut line = vec![" ".into()];
    line.extend(hints(setup.theme, keys, width.saturating_sub(1)));
    Line::from(line)
}

fn draw_list(frame: &mut Frame<'_>, setup: &mut Setup, area: Rect, is_tall: bool) {
    let width = usize::from(area.width);
    let title = match setup.step {
        Step::Apps => " Which apps should Couplet read?",
        Step::Prompts => " What should Claude be told?",
    };
    let mut lines = vec![Line::styled(title, setup.theme.strong())];
    let selected = setup.place().row;
    let mut marked = (0, 0);
    let mut add = |lines: &mut Vec<Line<'static>>, row: usize, mut line: Line<'static>| {
        if row == selected {
            marked = (lines.len(), lines.len() + 1);
            line.spans.insert(0, Span::styled("▌", setup.theme.accent()));
            fill(&mut line, width);
            line.style = setup.theme.selection();
        } else {
            line.spans.insert(0, " ".into());
        }
        lines.push(line);
    };
    match setup.step {
        Step::Apps => {
            let mut above = None;
            for (index, row) in setup.apps.iter().enumerate() {
                let section = section(row);
                if above != Some(section) {
                    lines.extend(is_tall.then(Line::default));
                    lines.push(Line::styled(format!(" {section}"), setup.theme.section()));
                    above = Some(section);
                }
                add(&mut lines, index, app_line(setup.theme, row, width - 1));
            }
        }
        Step::Prompts => {
            lines.extend(is_tall.then(Line::default));
            let is_any_own = setup.prompts.iter().any(|row| row.is_own);
            let label = match (setup.is_from_inbox, is_any_own) {
                (true, _) => " Back to the inbox",
                (false, true) => " Use these, and finish",
                (false, false) => " Keep the built-in ones, and finish",
            };
            let first = Span::styled(label, setup.theme.strong());
            add(&mut lines, 0, Line::from(first));
            lines.extend(is_tall.then(Line::default));
            lines.push(Line::styled(" Or change what Claude is told", setup.theme.section()));
            for (index, row) in setup.prompts.iter().enumerate() {
                let left =
                    vec![Span::styled(format!(" {}", row.prompt.name()), setup.theme.text())];
                let right = if row.is_own {
                    Span::styled("yours ", setup.theme.accent())
                } else {
                    Span::styled("built in ", setup.theme.faint())
                };
                add(&mut lines, index + 1, between(left, vec![right], width - 1));
            }
        }
    }

    let height = usize::from(area.height);
    let place = &mut setup.places[setup.step as usize];
    place.offset = keep_visible(place.offset, marked, height, lines.len());
    // The title and the first section belong to the first row.
    if selected == 0 {
        place.offset = 0;
    }
    let (offset, total) = (place.offset, lines.len());
    let visible: Vec<_> = lines.into_iter().skip(offset).take(height).collect();
    frame.render_widget(Paragraph::new(visible), area);
    super::draw_bar(frame, setup.theme, area, offset, total);
}

/// Where an app stands in the list.
fn section(row: &AppRow) -> &'static str {
    match (&row.link, &row.app) {
        (Link::Unknown, _) => "Apps",
        (Link::Connected, Some(_)) => "Connected",
        (Link::Connected, None) => "Connected, and new to Couplet",
        _ => "Not connected",
    }
}

/// `[x] Slack    reads and replies`
fn app_line(theme: Theme, row: &AppRow, width: usize) -> Line<'static> {
    let (mark, style) = if row.is_on { ("[x]", theme.good()) } else { ("[ ]", theme.faint()) };
    let does = match &row.app {
        Some(app) if app.reply.is_some() => "reads and replies ",
        Some(_) => "only reads ",
        None => "needs a file ",
    };
    let room = width.saturating_sub(6 + does.len());
    let left = vec![
        Span::styled(format!(" {mark} "), style),
        Span::styled(
            clip(&label(row), room),
            if row.is_on { theme.strong() } else { theme.text() },
        ),
    ];
    between(left, vec![Span::styled(does, theme.faint())], width)
}

/// Its name on the screen. The name of a server comes from outside.
fn label(row: &AppRow) -> String {
    let server = row.name.strip_prefix("claude.ai ").unwrap_or(&row.name);
    for_screen(row.app.as_ref().map_or(server, |app| &app.label))
}

fn draw_details(frame: &mut Frame<'_>, setup: &mut Setup, area: Rect, border: Borders) {
    let block = Block::new().borders(border).border_style(setup.theme.rule());
    let inside = block.inner(area);
    frame.render_widget(block, area);
    let inside = Rect { x: inside.x + 1, width: inside.width.saturating_sub(2), ..inside };
    let inside = Rect { width: inside.width.min(READABLE), ..inside };
    if inside.is_empty() {
        return;
    }
    let lines = match setup.step {
        Step::Apps => app_details(setup, usize::from(inside.width)),
        Step::Prompts => prompt_details(setup, usize::from(inside.width)),
    };
    let height = usize::from(inside.height);
    setup.scroll = setup.scroll.min(lines.len().saturating_sub(height));
    let hidden = lines.len().saturating_sub(setup.scroll + height);
    let visible: Vec<_> = lines.into_iter().skip(setup.scroll).take(height).collect();
    frame.render_widget(Paragraph::new(visible), inside);
    if hidden > 0 {
        let line = Rect { y: inside.bottom() - 1, height: 1, ..inside };
        frame.render_widget(Clear, line);
        let more = format!("↓ {} more lines, J shows them", hidden + 1);
        frame.render_widget(Line::styled(more, setup.theme.accent()), line);
    }
}

fn app_details(setup: &Setup, width: usize) -> Vec<Line<'static>> {
    let theme = setup.theme;
    let Some(row) = setup.apps.get(setup.place().row) else { return Vec::new() };
    let mut lines = vec![Line::styled(label(row), theme.strong())];
    let (text, style) = match &row.link {
        Link::Unknown if matches!(setup.answer, Answer::Waiting) => (
            "Claude Code looks at each of your servers. This can take a minute".into(),
            theme.muted(),
        ),
        Link::Unknown => ("Nobody knows whether it is connected".into(), theme.warn()),
        Link::Connected => ("Connected to Claude Code".into(), theme.good()),
        Link::Broken(why) => (format!("Claude Code says: {why}"), theme.warn()),
        Link::Missing(how) => (how.clone(), theme.warn()),
    };
    lines.extend(wrap(&text, width, Vec::new(), style));
    lines.push(Line::default());
    let Some(app) = &row.app else {
        let text = "Couplet has no file for it yet. Turn it on, and Claude looks at its tools and \
                    writes one when you finish. You see what it may do before it is used.\n\n\
                    This uses a little of your Claude limits.";
        lines.extend(wrap(text, width, Vec::new(), theme.text()));
        return lines;
    };
    let plain = if app.reply.is_some() {
        "Claude reads what is for you there. It writes nothing on its own: a reply goes out only \
         after you saw it and pressed Enter."
    } else {
        "Claude only reads what is for you there."
    };
    lines.extend(wrap(plain, width, Vec::new(), theme.text()));
    lines.push(Line::default());
    lines.push(Line::styled("The exact permissions", theme.section()));
    // The first line is the name, which stands above.
    for line in app.permissions().iter().skip(1) {
        let style = if line.contains("! ") { theme.warn() } else { theme.text() };
        let mark = Span::styled("· ", theme.accent());
        lines.extend(wrap(line.trim(), width, vec![mark], style));
    }
    lines
}

fn prompt_details(setup: &Setup, width: usize) -> Vec<Line<'static>> {
    let theme = setup.theme;
    let Some(index) = setup.place().row.checked_sub(1) else {
        if setup.is_from_inbox {
            let text = "These are the instructions that Couplet gives to Claude, and you can change \
                        each of them. Behind every one stands a fixed line about safety. Your own \
                        ones stay when Couplet is updated, and b goes back to the built-in one.\n\nP on an item shows what Claude gets about it.";
            return wrap(text, width, Vec::new(), theme.text());
        }
        return summary(setup, width);
    };
    let Some(row) = setup.prompts.get(index) else { return Vec::new() };
    let name = Span::styled(row.prompt.name(), theme.strong());
    let whose = if row.is_own { "  yours" } else { "  built in" };
    let mut lines = vec![Line::from(vec![name, Span::styled(whose, theme.faint())])];
    lines.extend(wrap(row.prompt.about(), width, Vec::new(), theme.muted()));
    lines.push(Line::default());
    lines.extend(wrap(&row.text, width, Vec::new(), theme.text()));
    if row.is_own {
        lines.extend([Line::default(), Line::styled("The built-in one", theme.section())]);
        lines.extend(wrap(row.prompt.built_in(), width, Vec::new(), theme.muted()));
    }
    lines
}

/// What happens when the person finishes.
fn summary(setup: &Setup, width: usize) -> Vec<Line<'static>> {
    let theme = setup.theme;
    let labels = |is_known: bool| -> Vec<String> {
        let rows = setup.apps.iter();
        rows.filter(|row| row.is_on && row.app.is_some() == is_known).map(label).collect()
    };
    let join = |names: &[String]| join_words(&names.iter().map(String::as_str).collect::<Vec<_>>());
    let mut lines = vec![Line::styled("Your setup", theme.strong()), Line::default()];
    let mut say = |name: &'static str, text: &str, style| {
        let name = Span::styled(format!("{name:<9}"), theme.muted());
        lines.extend(wrap(text, width, vec![name], style));
    };
    match (labels(true), &setup.answer) {
        (on, Answer::Waiting) if on.is_empty() => {
            say("Reads", "Still looking for your apps. Wait a moment", theme.warn());
        }
        (on, _) if on.is_empty() => say("Reads", "No app yet", theme.warn()),
        (on, _) => say("Reads", &join(&on), theme.text()),
    }
    let new = labels(false);
    if !new.is_empty() {
        let text = format!("{}. Claude writes the file, and you say yes to it", join(&new));
        say("New", &text, theme.text());
    }
    let own: Vec<_> = setup.prompts.iter().filter(|it| it.is_own).collect();
    let own: Vec<_> = own.iter().map(|it| it.prompt.name().to_owned()).collect();
    let prompts = if own.is_empty() {
        "The built-in ones".to_owned()
    } else {
        format!("Your own words for {}", join(&own))
    };
    say("Prompts", &prompts, theme.text());
    lines.push(Line::default());
    let note = "`couplet init` opens this again, and I in the inbox changes one thing.";
    lines.extend(wrap(note, width, Vec::new(), theme.faint()));
    lines
}
