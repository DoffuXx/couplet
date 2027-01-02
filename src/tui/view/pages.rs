//! The pages that are only there to be read. A dialog shows them.

use ratatui::text::{Line, Span};

use super::{spinner, wrap};
use crate::claude::{Prompt, brief, prompt_text};
use crate::clock;
use crate::commands::{self, UsageLine};
use crate::connector::{Accent, Connector, ReadTool};
use crate::inbox::SessionStatus;
use crate::text::clip;
use crate::text::join_words;
use crate::tui::app::{App, Said};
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
    let costs = commands::usual_costs(&app.workspace).unwrap_or_default();
    let costs: Vec<_> =
        costs.iter().map(|(what, used)| format!("{} for {what}", commands::short(*used))).collect();
    let usual = if costs.is_empty() {
        "What that takes shows here after the first check".into()
    } else {
        let costs: Vec<_> = costs.iter().map(String::as_str).collect();
        format!("Usually about {}, in new tokens", join_words(&costs))
    };
    let mark = Span::styled(format!("  {USES_CLAUDE:<9}"), theme.accent());
    let text = format!("A key with this sign uses your Claude limits. {usual}");
    lines.extend(wrap(&text, width, vec![mark], theme.text()));
    lines.push(Line::default());
    marks(app, &mut lines);
    for group in keys::GROUPS {
        lines.push(Line::default());
        lines.push(Line::styled(group.title, theme.section()));
        for binding in group.bindings.iter().filter(|binding| !binding.shown.is_empty()) {
            let key = Span::styled(format!("  {:<9}", binding.shown), theme.accent());
            let sign = if binding.uses_claude() { USES_CLAUDE } else { "" };
            let help = format!("{} {sign}", binding.help);
            lines.extend(wrap(help.trim_end(), width, vec![key], theme.text()));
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

/// Stands behind what a key does when that uses Claude.
pub const USES_CLAUDE: &str = "✦";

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

/// A question about the inbox, and what Claude says.
pub fn answer(app: &App, width: usize) -> Vec<Line<'static>> {
    let theme = app.theme;
    let Some(asked) = &app.asked else { return Vec::new() };
    // One line, so that a small window has room for the answer.
    let question = clip(&asked.question, width.saturating_sub(2));
    let mut lines = vec![Line::styled(format!("│ {question}"), theme.muted())];
    let Some(answer) = &asked.answer else {
        let text = format!(" {} ", spinner());
        lines.push(Line::from(vec![
            Span::styled(text, theme.accent()),
            Span::styled("Claude looks through your inbox", theme.muted()),
        ]));
        return lines;
    };
    for line in answer.lines() {
        lines.extend(wrap(line, width, Vec::new(), theme.text()));
    }
    lines.push(Line::default());
    for (index, id) in asked.items.iter().enumerate() {
        if let Some(item) = app.item_by_id(*id) {
            let number = Span::styled(format!("{}  ", index + 1), theme.accent());
            let name = format!("{} {}", item.reference, item.title);
            lines.extend(wrap(name.trim_start(), width, vec![number], theme.text()));
        }
    }
    let text = "From what is in this inbox. Claude can be wrong, so look before you rely on it";
    lines.extend(wrap(text, width, Vec::new(), theme.faint()));
    lines
}

/// How the person writes, before it is kept.
pub fn style(app: &App, width: usize) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    if app.style.is_none() {
        let text = "Claude looks at messages that you wrote in your apps. Nothing is kept before \
                    you say so. Esc goes on working, and the result waits here";
        return wrap(text, width, Vec::new(), app.theme.muted());
    }
    for rule in app.style.iter().flatten() {
        lines.extend(wrap(rule, width, vec!["· ".into()], app.theme.text()));
    }
    lines.push(Line::default());
    let text = "Replies follow this once you keep it. It changes how they sound, never what they \
                say. I, then my-style, changes it later";
    lines.extend(wrap(text, width, Vec::new(), app.theme.muted()));
    lines
}

/// The morning brief, as `couplet brief` prints it.
pub fn brief(app: &App, width: usize) -> Vec<Line<'static>> {
    let theme = app.theme;
    let brief = &app.brief;
    let mut lines = Vec::new();
    if !brief.warning.is_empty() {
        let mark = Span::styled("! ", theme.bad());
        lines.extend(wrap(&brief.warning, width, vec![mark], theme.text()));
        lines.push(Line::default());
    }
    lines.extend([Line::styled(brief.title.clone(), theme.strong()), Line::default()]);
    for (index, ask) in brief.asks.iter().enumerate() {
        let number = Span::styled(format!("{}  ", index + 1), theme.accent());
        lines.extend(wrap(&ask.name, width, vec![number], theme.text()));
        for line in [&ask.news, &ask.next].into_iter().filter(|line| !line.is_empty()) {
            lines.extend(wrap(line, width, vec!["   ".into()], theme.muted()));
        }
    }
    if brief.more > 0 {
        lines.push(Line::styled(format!("   and {} more in the inbox", brief.more), theme.muted()));
    }
    for (title, facts) in &brief.parts {
        lines.push(Line::default());
        lines.push(Line::styled(*title, theme.section()));
        for fact in facts {
            lines.extend(wrap(fact, width, vec!["  ".into()], theme.text()));
        }
    }
    lines
}

/// What was done and what is next, as `couplet standup` prints it.
pub fn standup(app: &App, width: usize) -> Vec<Line<'static>> {
    let text = commands::standup_text(&app.workspace, None, false)
        .unwrap_or_else(|error| error.to_string());
    let line = |line: &str| match line.strip_prefix("**").and_then(|it| it.strip_suffix("**")) {
        Some(title) => vec![Line::styled(title.to_owned(), app.theme.section())],
        None => wrap(line, width, Vec::new(), app.theme.text()),
    };
    text.lines().flat_map(line).collect()
}

/// A month, as `couplet recap` prints it, without the signs of Markdown.
pub fn recap(app: &App, width: usize) -> Vec<Line<'static>> {
    let theme = app.theme;
    let Some(text) = &app.recap else { return vec![counting(app)] };
    let line = |line: &str| {
        let bold = line.strip_prefix("**").and_then(|it| it.strip_suffix("**"));
        if let Some(month) = line.strip_prefix("# ") {
            return vec![Line::styled(month.to_owned(), theme.strong())];
        }
        match line.strip_prefix("## ") {
            Some(title) => {
                vec![Line::default(), Line::styled(title.to_owned(), theme.section())]
            }
            None if let Some(topic) = bold => {
                vec![Line::styled(topic.to_owned(), app.name_style(topic))]
            }
            None => match line.strip_prefix("- ") {
                Some(fact) => wrap(&fact.replace("**", ""), width, vec!["· ".into()], theme.text()),
                None => wrap(line, width, Vec::new(), theme.text()),
            },
        }
    };
    text.lines().flat_map(line).collect()
}

/// The tokens of the last days, as `couplet usage` prints them. The bars say with their colours
/// what for.
pub fn usage(app: &App, width: usize) -> Vec<Line<'static>> {
    let theme = app.theme;
    let Some(report) = &app.usage_report else { return vec![counting(app)] };
    let lines = report.lines(width).into_iter().flat_map(|line| match line {
        UsageLine::Text(text) => wrap(&text, width, Vec::new(), theme.text()),
        UsageLine::Title(title) => {
            vec![Line::default(), Line::styled(title, theme.section())]
        }
        UsageLine::Bar(name, pieces, words) => {
            let mut spans = vec![Span::styled(format!("  {name:<11}"), theme.muted())];
            spans.extend(pieces.into_iter().map(|(part, columns)| {
                Span::styled(
                    commands::USAGE_FILLS[part].repeat(columns),
                    theme.tag(PART_COLORS[part]),
                )
            }));
            spans.push(Span::styled(format!(" {words}"), theme.text()));
            vec![Line::from(spans)]
        }
    });
    lines.collect()
}

/// The colours of [`USAGE_PARTS`](commands::USAGE_PARTS) in the bars.
const PART_COLORS: [Accent; commands::USAGE_PARTS.len()] =
    [Accent::Blue, Accent::Green, Accent::Yellow, Accent::Gray, Accent::Purple];

fn counting(app: &App) -> Line<'static> {
    Line::from(vec![
        Span::styled(format!("{} ", spinner()), app.theme.accent()),
        Span::styled("Counting", app.theme.muted()),
    ])
}

/// Replies that the page shows.
const MAX_SENT: usize = 100;

/// Every reply that was posted, as `couplet log --sent` prints it.
pub fn sent(app: &App, width: usize) -> Vec<Line<'static>> {
    let sent = app.workspace.store.sent(MAX_SENT).unwrap_or_default();
    if sent.is_empty() {
        return vec![Line::styled("Nothing was sent yet", app.theme.muted())];
    }
    let mut lines = Vec::new();
    for reply in &sent {
        lines.extend(wrap(&commands::receipt(reply), width, Vec::new(), app.theme.text()));
        lines.push(Line::default());
    }
    lines
}

/// The messages of the bottom line, for whoever looked away.
pub fn said(app: &App, width: usize) -> Vec<Line<'static>> {
    let theme = app.theme;
    if app.said.is_empty() {
        return vec![Line::styled("Nothing yet", theme.muted())];
    }
    let line = |said: &Said| {
        let at = clock::exact(said.at, &app.now);
        let mark = if said.is_problem { "! " } else { "  " };
        let first =
            vec![Span::styled(format!("{at}  "), theme.faint()), Span::styled(mark, theme.bad())];
        wrap(&said.text, width, first, theme.text())
    };
    app.said.iter().flat_map(line).collect()
}

/// What the session of the selected item gets, word for word.
pub fn prompt(app: &App, width: usize) -> Vec<Line<'static>> {
    let theme = app.theme;
    let Some(item) = app.item() else {
        return vec![Line::styled("Select an item first", theme.muted())];
    };
    let first = prompt_text(&app.workspace.paths, Prompt::Session)
        .unwrap_or_else(|error| error.to_string());
    let about_first = if item.session.is_some() {
        "Its session has started, so Claude got this or your own words already."
    } else {
        "Or your own words, when you start it with T or S. I, then session, changes these."
    };
    let mut lines = Vec::new();
    for (title, about, text) in [
        ("1. The first message", about_first, first),
        (
            "2. What comes with it",
            "Again after a resume, a /clear and a compaction. Later messages bring only what is new.",
            brief::render(item),
        ),
    ] {
        lines.push(Line::styled(title, theme.section()));
        lines.extend(wrap(about, width, Vec::new(), theme.muted()));
        lines.push(Line::default());
        for line in text.lines() {
            let edge = vec![Span::styled("│ ", theme.faint())];
            if line.is_empty() {
                lines.push(Line::from(edge));
            } else {
                lines.extend(wrap(line, width, edge, theme.text()));
            }
        }
        lines.push(Line::default());
    }
    lines
}

/// What leaves this machine. docs/SAFETY.md says the same with more words.
pub fn privacy(app: &App, width: usize) -> Vec<Line<'static>> {
    let theme = app.theme;
    let labels: Vec<_> = app.workspace.connectors.iter().map(|it| it.label.as_str()).collect();
    let tools = |connector: &Connector| {
        let posts = connector.reply.as_ref().map_or("nothing", |reply| reply.tool.as_str());
        // A tool that can also write is only allowed in its reading half.
        let reads: Vec<_> = connector.read.iter().map(ReadTool::in_words).collect();
        format!("{}: reads with {}. Posts with {posts}", connector.label, reads.join(", "))
    };
    let mut parts = vec![(
        "To Claude, through your own account",
        vec![
            format!("When you check: what your connectors find in {}", join_words(&labels)),
            "When you press w: the conversation of that item and your rough words".into(),
            "When you press Q: a short form of every item, and your question".into(),
            "When you run `:learn-style`: up to 60 messages that you wrote in your apps".into(),
            "With each of these: what you told it with `:remember`, and how you write".into(),
            "When you open or prepare a session, or press T: that item, and what Claude reads there"
                .into(),
        ],
    )];
    parts[0].1.push(
        "To your phone, only for a session where you turn on \"Also on phone\" under A".into(),
    );
    parts.push((
        "To your apps",
        vec![
            if app.workspace.config.send {
            "Only a reply, after you pressed Enter under its exact words. `:sent` lists them".into()
        } else {
            "Nothing from the inbox. Sending is off in the settings".into()
        },
            "A session that you open can use your connectors too, like any session of Claude Code. \
             It asks you first, unless your own Claude settings allow it"
                .into(),
        ],
    ));
    parts.push(("What each app allows", app.workspace.connectors.iter().map(tools).collect()));
    parts.push((
        "Only on this machine",
        vec![
            format!("Items, replies and the log: {}", app.workspace.paths.database().display()),
            format!(
                "Your prompts, and what you told Claude about you: {}",
                app.workspace.paths.prompts_dir().display()
            ),
            match app.workspace.config.markdown_folder() {
                Some(folder) => format!("A Markdown file for each task: {}", folder.display()),
                None => "No Markdown files. They are off in the settings".into(),
            },
            "Only your user can open it. It is not encrypted, so an encrypted disk helps".into(),
            "`:forget` deletes one item. Its Claude session stays in Claude Code".into(),
            "There is no server of Couplet and there are no statistics".into(),
        ],
    ));
    let mut lines = Vec::new();
    for (title, facts) in parts {
        if !lines.is_empty() {
            lines.push(Line::default());
        }
        lines.push(Line::styled(title, theme.section()));
        for fact in facts {
            lines.extend(wrap(
                &fact,
                width,
                vec![Span::styled("· ", theme.accent())],
                theme.text(),
            ));
        }
    }
    lines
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
        None => "While it is open, it checks only when you press r. Set check.every to change that"
            .into(),
    };
    lines.extend(wrap(&automatic, width, Vec::new(), theme.text()));
    for line in commands::schedule_lines(&app.workspace, &app.now) {
        lines.extend(wrap(&line, width, Vec::new(), theme.text()));
    }
    for (name, usage) in &app.usage {
        let checks = if usage.checks == 1 { "check" } else { "checks" };
        let text =
            format!("{} {checks}, {} of them started without you", usage.checks, usage.automatic);
        let first = vec![Span::styled(format!("{name:<15}"), theme.muted())];
        lines.extend(wrap(&text, width, first, theme.muted()));
    }
    let note = format!(
        "One check may use about ${:.2} at most, by Claude Code's estimate. Set \
         claude.max_usd_per_check to change that. U shows what everything used",
        config.claude.max_usd_per_check
    );
    lines.extend(wrap(&note, width, Vec::new(), theme.faint()));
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
