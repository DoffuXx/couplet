//! The pages that are only there to be read. A dialog shows them.

use ratatui::text::{Line, Span};

use super::wrap;
use crate::clock;
use crate::inbox::SessionStatus;
use crate::tui::app::App;
use crate::tui::keys;
use crate::tui::theme::Theme;

/// All keys, and what the signs mean.
pub fn help(app: &App, width: usize) -> Vec<Line<'static>> {
    let theme = app.theme;
    let mut lines = vec![Line::styled("Five keys to start with", theme.section())];
    for (key, does) in STARTERS {
        let key = Span::styled(format!("  {key:<9}"), theme.accent());
        lines.extend(wrap(does, width, vec![key], theme.text()));
    }
    lines.push(Line::default());
    marks(app, &mut lines);
    for group in keys::GROUPS {
        lines.push(Line::default());
        lines.push(Line::styled(group.title, theme.section()));
        for binding in group.bindings.iter().filter(|binding| !binding.shown.is_empty()) {
            let key = Span::styled(format!("  {:<9}", binding.shown), theme.accent());
            lines.extend(wrap(binding.help, width, vec![key], theme.text()));
        }
    }
    for (index, (key, help)) in app.keys.own().enumerate() {
        if index == 0 {
            lines.push(Line::default());
            lines.push(Line::styled("Your own keys", theme.section()));
        }
        let key = Span::styled(format!("  {key:<9}"), theme.accent());
        lines.extend(wrap(help, width, vec![key], theme.text()));
    }
    lines
}

/// The keys of a whole round: find it, read it, answer it, put it away, take that back.
const STARTERS: [(&str, &str); 5] = [
    ("↑ ↓", "Go through the list"),
    ("Enter", "Read an item. Esc goes back"),
    ("s", "Look at the reply. Nothing is sent before you press Enter there"),
    ("d", "Done with it"),
    ("u", "Undo that"),
];

/// What the signs in the list mean.
fn marks(app: &App, lines: &mut Vec<Line<'static>>) {
    let theme = app.theme;
    lines.push(Line::styled("What the marks mean", theme.section()));
    let mut mark = |mark: &str, style, text: &str| {
        lines.push(Line::from(vec![
            Span::styled(format!("  {mark:<9}"), style),
            Span::styled(text.to_owned(), theme.text()),
        ]));
    };
    for connector in &app.workspace.connectors {
        let text = format!("It comes from {}", connector.label);
        let (tag, style) = app.connector_tag(connector);
        mark(&tag, style, &text);
    }
    mark(theme.icons.note, theme.accent(), "You wrote it down yourself");
    mark(theme.icons.unread, theme.accent(), "It is new, or something about it is");
    for (status, text) in [
        (SessionStatus::NeedsYou, "Claude asks you something in its session"),
        (SessionStatus::YourTurn, "Claude is ready, and waits for you to go on"),
        (SessionStatus::Working, "Claude is working"),
        (SessionStatus::Closed, "Its session is closed, and a opens it again"),
    ] {
        let (symbol, style) = theme.session(status);
        mark(symbol, style, text);
    }
}

/// The connectors, and what checks used.
pub fn sources(app: &App, width: usize) -> Vec<Line<'static>> {
    let theme = app.theme;
    let now = app.now.timestamp();
    let mut lines = Vec::new();
    for connector in &app.workspace.connectors {
        let record = app.sources.iter().find(|source| source.name == connector.name);
        let (mark, style, text) = match record {
            None => ("○", theme.faint(), "not read yet".to_owned()),
            Some(source) => match (&source.problem, source.read_until) {
                (Some(problem), _) => ("!", theme.bad(), problem.clone()),
                (None, Some(at)) => ("●", theme.good(), format!("read {}", clock::ago(at, now))),
                (None, None) => ("○", theme.faint(), "not read yet".into()),
            },
        };
        let first = vec![
            Span::styled(format!("{mark} "), style),
            Span::styled(format!("{:<12}", connector.label), theme.strong()),
        ];
        lines.extend(wrap(&text, width, first, theme.muted()));
    }

    if let Some(problem) = app.last_check.as_ref().and_then(|check| check.error.as_ref()) {
        lines.push(Line::default());
        let mark = Span::styled("! ", theme.bad());
        lines.extend(wrap(
            &format!("The last check failed: {problem}"),
            width,
            vec![mark],
            theme.text(),
        ));
    }
    lines.push(Line::default());
    let config = &app.workspace.config;
    let automatic = match config.check.every {
        Some(every) => format!(
            "Checks every {} minutes on its own, {} times a day at most",
            every.as_mins(),
            config.check.max_per_day
        ),
        None => "Checks only when you press r. Set check.every to change that".into(),
    };
    lines.extend(wrap(&automatic, width, Vec::new(), theme.text()));
    for (name, usage) in &app.usage {
        let checks = if usage.checks == 1 { "check" } else { "checks" };
        let text = format!(
            "{} {checks}, {} without a key press, about ${:.2} by Claude Code's estimate",
            usage.checks, usage.automatic, usage.cost_usd
        );
        let first = vec![Span::styled(format!("{name:<15}"), theme.muted())];
        lines.extend(wrap(&text, width, first, theme.muted()));
    }
    let note =
        "On a Claude plan the estimate is not a bill. It shows how much of your limits it takes.";
    lines.extend(wrap(note, width, Vec::new(), theme.faint()));
    lines.push(Line::default());
    let file = app.workspace.paths.config_file();
    lines.extend(wrap(&format!("Settings: {}", file.display()), width, Vec::new(), theme.faint()));
    lines
}

/// Shows the change log, which is written in a small part of Markdown.
pub fn change_log(theme: Theme, width: usize) -> Vec<Line<'static>> {
    let text = crate::CHANGE_LOG.replace("\n  ", " ").replace('`', "");
    let mut lines = Vec::new();
    for line in text.lines().skip_while(|line| !line.starts_with("## ")) {
        if let Some(version) = line.strip_prefix("## ") {
            lines.push(Line::styled(version.to_owned(), theme.strong()));
        } else if let Some(part) = line.strip_prefix("### ") {
            lines.push(Line::styled(part.to_owned(), theme.section()));
        } else if let Some(change) = line.strip_prefix("- ") {
            let mark = Span::styled("· ", theme.accent());
            lines.extend(wrap(change, width, vec![mark], theme.text()));
        } else if line.is_empty() {
            lines.push(Line::default());
        } else {
            lines.extend(wrap(line, width, Vec::new(), theme.muted()));
        }
    }
    lines
}
