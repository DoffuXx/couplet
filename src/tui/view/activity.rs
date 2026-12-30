//! What Claude does right now, and what it did before.

use ratatui::text::{Line, Span};

use super::{spinner, wrap};
use crate::inbox::{Activity, ActivityKind};
use crate::text::clip;
use crate::tui::app::App;

/// Columns for the time in front of a line.
const TIME: usize = 10;
/// Columns for the name of an app.
const APP: usize = 12;
/// Columns for how long a call took.
const TOOK: usize = 7;
/// Below this width, the words need the columns of the time.
const NARROW: usize = 60;

/// The log, oldest first.
pub fn log(app: &App, width: usize) -> Vec<Line<'static>> {
    let theme = app.theme;
    if app.activity.is_empty() {
        let text = "Nothing yet. Checks, replies and sessions show up here while Claude works.";
        return wrap(text, width, Vec::new(), theme.muted());
    }
    let mut lines = Vec::new();
    for entry in &app.activity {
        let time = entry
            .at
            .to_zoned_datetime(app.now.time_zone().clone())
            .strftime("%H:%M:%S")
            .to_string();
        let time = if width < NARROW { String::new() } else { format!("{time:<TIME$}") };
        let mut first = vec![Span::styled(time, theme.faint())];
        if entry.kind == ActivityKind::Start {
            if !lines.is_empty() {
                lines.push(Line::default());
            }
            lines.extend(wrap(&entry.text, width, first, theme.strong()));
            continue;
        }
        let style = match entry.kind {
            ActivityKind::Call | ActivityKind::Session => {
                let (mark, style) = mark(app, entry);
                first.push(Span::styled(format!("{mark} "), style));
                let name = format!("{:<APP$}", clip(&entry.app, APP - 1));
                first.push(Span::styled(name, theme.accent()));
                theme.text()
            }
            ActivityKind::Words => {
                first.push(Span::styled("“ ", theme.faint()));
                theme.muted()
            }
            ActivityKind::Result => {
                first.push(Span::styled("→ ", theme.good()));
                theme.text()
            }
            ActivityKind::Problem => {
                first.push(Span::styled("! ", theme.bad()));
                theme.bad()
            }
            ActivityKind::Phase | ActivityKind::Start => {
                first.push(Span::styled("· ", theme.faint()));
                theme.muted()
            }
        };
        let indent = first.iter().map(Span::width).sum();
        let mut wrapped = wrap(&entry.text, width.saturating_sub(TOOK), first, style);
        if let (Some(last), Some(seconds)) = (wrapped.last_mut(), entry.seconds) {
            last.push_span(Span::styled(format!("  {seconds:.1}s"), theme.faint()));
        }
        lines.extend(wrapped);
        if let Some(problem) = &entry.problem {
            let indent = Span::from(" ".repeat(indent));
            lines.extend(wrap(problem, width, vec![indent], theme.bad()));
        }
    }
    lines
}

/// How far the running check is with each app. Nothing when no check runs.
pub fn progress(app: &App, width: usize) -> Vec<Line<'static>> {
    let theme = app.theme;
    if app.check.is_none() {
        return Vec::new();
    }
    let start = app.activity.iter().rposition(|entry| entry.kind == ActivityKind::Start);
    let entries = &app.activity[start.unwrap_or(0)..];
    let connectors = app.workspace.connectors.iter();
    let line = |label: &str| {
        let calls: Vec<_> = entries
            .iter()
            .filter(|entry| entry.kind == ActivityKind::Call && entry.app == label)
            .collect();
        let running = calls.iter().rfind(|entry| entry.is_running());
        let last = running.or(calls.last());
        let (mark, style) = last.map_or(("○", theme.faint()), |entry| self::mark(app, entry));
        let text = match (running, calls.len()) {
            (Some(entry), _) => entry.text.clone(),
            (None, 0) => "not read yet".into(),
            (None, 1) => "1 call".into(),
            (None, count) => format!("{count} calls"),
        };
        Line::from(vec![
            Span::styled(format!("{mark} "), style),
            Span::styled(format!("{:<APP$}", clip(label, APP - 1)), theme.text()),
            Span::styled(clip(&text, width.saturating_sub(APP + 2)), theme.muted()),
        ])
    };
    connectors.map(|connector| line(&connector.label)).collect()
}

/// How a call went.
fn mark(app: &App, entry: &Activity) -> (&'static str, ratatui::style::Style) {
    let theme = app.theme;
    match entry.problem {
        Some(_) => ("!", theme.bad()),
        None if entry.kind == ActivityKind::Session => ("▸", theme.faint()),
        None if entry.is_running() && app.check.is_some() => (spinner(), theme.accent()),
        None => ("✓", theme.good()),
    }
}
