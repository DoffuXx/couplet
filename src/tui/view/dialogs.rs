//! Dialogs come up from the bottom, so the item they are about stays visible.

use std::path::Path;

use jiff::ZonedDateTime;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::{Hint, activity, hints, pages, rule, wrap};
use crate::clock::{self, Reminder, Snooze};
use crate::config::IconSet;
use crate::connector::MENTION;
use crate::inbox::{Item, SessionStatus};
use crate::text::{clip, clip_start};
use crate::tui::actions::HandOver;
use crate::tui::app::{App, Tab};
use crate::tui::apps::{AppsDialog, AppsRow};
use crate::tui::dialog::{
    CommandsDialog, Confirm, Dialog, FolderDialog, Forget, Page, Purpose, SendChoice, SendDialog,
    SessionDialog, SessionField, SnoozeDialog, TextDialog,
};
use crate::tui::dialog_keys::snooze_until;
use crate::tui::keys;
use crate::tui::line_editor::LineEditor;
use crate::tui::settings::{SettingsDialog, SettingsField};
use crate::tui::tabs::{TabChange, TabsDialog};
use crate::tui::theme::{AUTO, Theme};

/// Folders that are listed at once.
const MAX_FOLDERS: usize = 8;

/// Commands that are listed at once.
const MAX_COMMANDS: usize = 10;

/// Lines of the message that is being answered.
const MAX_QUOTE: usize = 4;

/// Names that the send dialog lists.
const MAX_NAMES: usize = 6;

/// For the fields whose words go to Claude.
const CHANGE_PROMPT: Hint = ("^o", "change the prompt");

/// What a dialog shows.
struct Sheet {
    title: String,
    /// Text that can be longer than the screen.
    text: Vec<Line<'static>>,
    /// Lines below the text that are always visible, such as the choices.
    pinned: Vec<Line<'static>>,
    hints: Vec<Hint>,
    /// First line of the text that is shown.
    scroll: u16,
}

pub fn draw(frame: &mut Frame<'_>, app: &mut App, area: Rect) {
    let width = usize::from(area.width);
    let room = width.saturating_sub(3).min(100);
    if let Some(Dialog::Send(dialog)) = &mut app.dialog
        && dialog.width != room
    {
        // The lines are others now, so the ones above may never have been on the screen.
        (dialog.width, dialog.scroll) = (room, 0);
    }
    let Some(dialog) = &app.dialog else {
        return;
    };
    let theme = app.theme;
    let mut sheet = match dialog {
        Dialog::Page { page, scroll } => read_only(app, *page, *scroll, room),
        Dialog::Settings(dialog) => settings(app, dialog, room, usize::from(area.height)),
        Dialog::Apps(dialog) => apps(app, dialog, room, usize::from(area.height)),
        Dialog::Tabs(dialog) => tabs(app, dialog, room),
        Dialog::Snooze(dialog) => snooze(app, dialog, room),
        Dialog::Send(dialog) => send(theme, &app.now, dialog, room, usize::from(area.height)),
        Dialog::Session(dialog) => session(theme, dialog, room),
        Dialog::Folder(dialog) => {
            let name = app.item_by_id(dialog.item_id).map(Item::short_name).unwrap_or_default();
            folder(theme, dialog, &name, room, usize::from(area.height))
        }
        Dialog::Text(dialog) => text(app, dialog, room, usize::from(area.height)),
        Dialog::Commands(dialog) => commands(theme, dialog, room, usize::from(area.height)),
        Dialog::Notice { text, .. } => notice(theme, text, room),
        Dialog::Confirm(what) => confirm(theme, what, room),
    };

    // The dialog covers the place where problems are told.
    let is_read = matches!(dialog, Dialog::Page { .. });
    if let Some(toast) = app.toast.as_ref().filter(|toast| toast.is_problem || is_read) {
        let (mark, style) =
            if toast.is_problem { ("! ", theme.bad()) } else { ("· ", theme.accent()) };
        let said = wrap(&toast.text, room, vec![Span::styled(mark, style)], style);
        sheet.pinned.splice(0..0, said);
    }

    sheet.hints.sort_by_key(|(key, _)| *key == "Esc");

    // A rule, the title, a gap, the text, a gap, the pinned lines, a gap and the hints.
    let count = |lines: &[Line<'_>]| u16::try_from(lines.len()).unwrap_or(u16::MAX);
    let (text, pinned) = (count(&sheet.text), count(&sheet.pinned));
    let gaps = 2 + u16::from(text > 0 && pinned > 0);
    let fixed = pinned.saturating_add(3);
    let has_gaps =
        text.saturating_add(fixed + gaps) <= area.height || area.height >= fixed + gaps + 4;
    let gap = u16::from(has_gaps);
    let height = text.saturating_add(fixed + gaps * gap).min(area.height);
    let shown = height.saturating_sub(fixed + gaps * gap).min(text);
    let end = text - shown;
    let scroll = sheet.scroll.min(end);

    let area = Rect { y: area.bottom() - height, height, ..area };
    let inside = Rect { x: area.x + 1, width: area.width - 1, ..area };
    let at = |y: u16, height: u16| Rect { y: inside.y + y, height, ..inside }.intersection(inside);
    frame.render_widget(Clear, area);
    frame.render_widget(rule(theme.accent(), width), Rect { height: 1, ..area });
    frame.render_widget(Line::styled(sheet.title, theme.strong()), at(1, 1));
    let below = 2 + gap;
    frame.render_widget(Paragraph::new(sheet.text).scroll((scroll, 0)), at(below, shown));
    let is_readable = fixed <= area.height && (text == 0 || shown > 0);
    let more = match end - scroll {
        _ if !is_readable => None,
        0 => None,
        1 => Some("↓ 1 more line, Space shows it".into()),
        count => Some(format!("↓ {count} more lines, Space shows them")),
    };
    let more = more.map(|more: String| Line::styled(more, theme.accent()));
    if let Some(more) = more.clone().filter(|_| has_gaps) {
        frame.render_widget(more, at(below + shown, 1));
    }
    let below = height.saturating_sub(1 + gap + pinned);
    frame.render_widget(Clear, at(below, pinned));
    frame.render_widget(Paragraph::new(sheet.pinned), at(below, pinned));
    let last = match more {
        _ if !is_readable => Line::styled("Make this window larger to read it", theme.warn()),
        // Without a gap, this is the only line that covers no text.
        Some(more) if !has_gaps => more,
        Some(_) if matches!(app.dialog, Some(Dialog::Send(_))) => {
            // Enter sends only what was on the screen, so the hint must not promise it yet.
            for hint in sheet.hints.iter_mut().filter(|(_, does)| *does == "send") {
                hint.1 = "show the rest";
            }
            Line::from(hints(theme, &sheet.hints, width - 1))
        }
        _ => Line::from(hints(theme, &sheet.hints, width - 1)),
    };
    frame.render_widget(Clear, at(height - 1, 1));
    frame.render_widget(last, at(height - 1, 1));
    app.sizes.dialog_scroll_end = end;
    app.sizes.dialog_page = if is_readable { shown } else { 0 };
}

/// The keys that lead to this many numbered items.
fn places(count: usize) -> Option<Hint> {
    let keys = ["1", "1 2", "1 to 3", "1 to 4", "1 to 5"];
    Some((*keys.get(count.checked_sub(1)?)?, "go there"))
}

/// A page that is only there to be read.
fn read_only(app: &App, page: Page, scroll: u16, room: usize) -> Sheet {
    let theme = app.theme;
    let (title, text) = match page {
        Page::Help => ("Keys", pages::help(app, room)),
        Page::Sources => ("Sources and usage", pages::sources(app, room)),
        Page::ChangeLog => ("What changed in Couplet", pages::change_log(theme, room)),
        Page::Activity => ("What Claude is doing", activity::log(app, room)),
        Page::Brief => ("Your day", pages::brief(app, room)),
        Page::Style => ("This is how you write", pages::style(app, room)),
        Page::Standup => ("What you did and what is next", pages::standup(app, room)),
        Page::Recap => ("Your month", pages::recap(app, room)),
        Page::Usage => ("What Claude used", pages::usage(app, room)),
        Page::Sent => ("Replies that were posted", pages::sent(app, room)),
        Page::Privacy => ("What leaves this machine", pages::privacy(app, room)),
        Page::Prompt => ("What Claude gets, word for word", pages::prompt(app, room)),
        Page::Said => ("What was said at the bottom", pages::said(app, room)),
    };
    let is_log = page == Page::Activity;
    let mut hints = vec![("Space", "next page"), ("j k", "scroll"), ("Esc", "close")];
    if page == Page::Brief {
        hints.splice(0..0, places(app.brief.asks.len()));
    }
    if page == Page::Style && app.style.is_some() {
        hints = vec![("Enter", "keep it"), ("Esc", "not now")];
    }
    if page == Page::Standup {
        hints.insert(0, ("y", "copy it with links"));
    }
    if page == Page::Recap {
        hints.splice(
            0..0,
            [
                ("h l", "another month"),
                ("y", "copy it"),
                ("o", if app.recap_view.is_for_others { "with everything" } else { "for others" }),
            ],
        );
        if !app.own_tabs.is_empty() {
            hints.insert(2, ("Tab", "only one tab"));
        }
    }
    if page == Page::Help {
        hints.push(("/", "find a command"));
    }
    if is_log {
        hints.push(("r", if app.check.is_some() { "stop the check" } else { "check" }));
    }
    Sheet {
        title: title.into(),
        text,
        pinned: if is_log { activity::progress(app, room) } else { Vec::new() },
        hints,
        scroll,
    }
}

fn apps(app: &App, dialog: &AppsDialog, width: usize, height: usize) -> Sheet {
    let theme = app.theme;
    let count = height.saturating_sub(8).max(1);
    let start = (dialog.choice + 1).saturating_sub(count);
    let rows = dialog.rows.iter().enumerate().skip(start).take(count);
    let lines = rows.map(|(index, row)| {
        let is_marked = index == dialog.choice;
        let own = |is_own: &bool| if *is_own { "  your file" } else { "" };
        let (name, aside) = match row {
            AppsRow::App { name, is_on, is_own } => {
                let mark = if *is_on { "[x]" } else { "[ ]" };
                (format!("{mark} {name}"), own(is_own))
            }
            AppsRow::NewApp => (
                "  + New app".into(),
                "  by hand. In a shell, `couplet app NAME` lets Claude do it",
            ),
            AppsRow::Prompt { prompt, is_own } => {
                (format!("    Prompt: {}", prompt.name()), own(is_own))
            }
        };
        Line::from(vec![
            Span::styled(if is_marked { "❯ " } else { "  " }, theme.accent()),
            Span::styled(
                clip(&name, width.saturating_sub(14)),
                if is_marked { theme.strong() } else { theme.text() },
            ),
            Span::styled(clip(aside, width.saturating_sub(name.width() + 2)), theme.faint()),
        ])
    });
    Sheet {
        title: "Apps and prompts".into(),
        text: Vec::new(),
        pinned: lines.collect(),
        hints: vec![("Enter", "on or off"), ("e", "edit"), ("Esc", "close")],
        scroll: 0,
    }
}

fn settings(app: &App, dialog: &SettingsDialog, width: usize, height: usize) -> Sheet {
    let theme = app.theme;
    let place = |path: &Path| shown_path(path, width.saturating_sub(10));
    let claude = match app.workspace.claude.binary() {
        Ok(binary) => place(&binary),
        Err(_) => format!("{} was not found", app.workspace.config.claude.command),
    };
    let mut text = Vec::new();
    for (name, value) in [("Claude", claude), ("File", place(&app.workspace.paths.config_file()))] {
        text.push(Line::from(vec![
            Span::styled(format!("{name:<8}"), theme.faint()),
            Span::styled(value, theme.muted()),
        ]));
    }
    if height < text.len() + SettingsField::ALL.len() + 3 {
        // The keys of this dialog change values, so there is none left for scrolling.
        text.clear();
    }
    let on_off = |on: bool| if on { "on" } else { "off" };
    let (number, name) = dialog.theme();
    let icons = match dialog.look.icons {
        IconSet::Nerd => "Nerd Font",
        IconSet::Plain => "plain, for every font",
    };
    let background = match (dialog.look.theme.as_str(), dialog.look.transparent) {
        (AUTO, _) => "of the terminal, always with this theme",
        (_, true) => "of the terminal",
        (_, false) => "of the theme",
    };
    let markdown = match dialog.markdown.as_str() {
        "" => "off".into(),
        folder => format!("one for each task, in {folder}"),
    };
    let theme_name = format!("{name}  ({number} of {})", dialog.themes.len());
    let pinned = SettingsField::ALL
        .into_iter()
        .map(|field| {
            let (name, value) = match field {
                SettingsField::Theme => ("Theme", theme_name.as_str()),
                SettingsField::Background => ("Background", background),
                SettingsField::Icons => ("Icons", icons),
                SettingsField::OpenIn => ("Sessions open in", dialog.open_in.label()),
                SettingsField::Mode => ("New sessions", dialog.mode.label()),
                SettingsField::Notify => ("Notifications", on_off(dialog.notify)),
                SettingsField::Markdown => ("Markdown files", markdown.as_str()),
            };
            choice(theme, field == dialog.field, name, &clip(value, width.saturating_sub(20)))
        })
        .collect();
    Sheet {
        title: "Settings".into(),
        text,
        pinned,
        hints: vec![
            ("h l", "change"),
            ("Enter", "save"),
            ("Esc", "cancel"),
            ("e", "all settings in your editor"),
        ],
        scroll: 0,
    }
}

/// A field of a dialog with its value.
fn choice(theme: Theme, is_marked: bool, name: &str, value: &str) -> Line<'static> {
    Line::from(vec![
        Span::styled(if is_marked { "❯ " } else { "  " }, theme.accent()),
        Span::styled(format!("{name:<18}"), theme.muted()),
        Span::styled(value.to_owned(), if is_marked { theme.strong() } else { theme.text() }),
    ])
}

/// Why a key did nothing.
fn notice(theme: Theme, text: &str, width: usize) -> Sheet {
    Sheet {
        title: "Nothing was done".into(),
        text: wrap(text, width, Vec::new(), theme.text()),
        pinned: Vec::new(),
        hints: vec![("Esc", "close")],
        scroll: 0,
    }
}

/// A question before something that is hard to take back.
fn confirm(theme: Theme, what: &Confirm, width: usize) -> Sheet {
    let (title, text, does): (String, &str, _) = match what {
        Confirm::Finish(count) => (
            format!("Finish all {count}?"),
            "They move to Done. u brings them back while this window is open.",
            "finish them",
        ),
        Confirm::Mute(count) => (
            format!("Mute all {count}?"),
            "They move to Done, and nothing brings them back by itself. u does, while this window is \
             open.",
            "mute them",
        ),
        Confirm::LearnStyle(count, apps) => (
            format!("Let Claude read {count} messages that you wrote?"),
            &*format!(
                "They are from {apps}, and go to Claude through your own account. It answers with a \
                 few rules on how you write. You see them before they are kept."
            ),
            "let it read them",
        ),
        Confirm::OpenAgain(count) => (
            format!("Open all {count} again?"),
            "They go back to the inbox. u takes that back while this window is open.",
            "open them again",
        ),
        Confirm::Forget(Forget { name, titles, files, .. }) => {
            let own = if files.iter().any(|file| file.has_own_words) {
                " with what you wrote into it"
            } else {
                ""
            };
            let lines = files
                .iter()
                .map(|file| format!("\nThis Markdown file goes too{own}: {}", file.path.display()));
            let files = lines.collect::<Vec<_>>().concat();
            let lines = titles.iter().map(|title| format!("· {}\n", title.trim()));
            let titles = lines.collect::<Vec<_>>().concat();
            (
                format!("Delete {name} for good?"),
                &*format!(
                    "{titles}The messages, the reply and what was written down about it go. Of \
                     replies that you sent, :sent keeps when and where, without the words. A \
                     Claude session stays in Claude Code. A check can bring back what is open in \
                     its app, and :mute keeps that away.{files}"
                ),
                "delete",
            )
        }
    };
    let mut hints = vec![("y", does), ("n", "cancel"), ("Esc", "cancel")];
    if matches!(what, Confirm::Forget(Forget { files, .. }) if !files.is_empty()) {
        hints.insert(1, ("k", "delete, but keep the files"));
    }
    Sheet {
        title,
        text: wrap(text, width, Vec::new(), theme.text()),
        pinned: Vec::new(),
        hints,
        scroll: 0,
    }
}

/// Every command that fits what was typed, with its key.
fn commands(theme: Theme, dialog: &CommandsDialog, width: usize, height: usize) -> Sheet {
    let mut lines = field(theme, &dialog.filter, width, "type what you want to do");
    lines.push(Line::default());
    let found = keys::commands(dialog.filter.text());
    let count = MAX_COMMANDS.min(height.saturating_sub(8)).max(1);
    let start = (dialog.choice + 1).saturating_sub(count);
    for (index, binding) in found.iter().enumerate().skip(start).take(count) {
        let is_marked = index == dialog.choice;
        let key = binding.key();
        lines.push(Line::from(vec![
            Span::styled(if is_marked { "❯ " } else { "  " }, theme.accent()),
            Span::styled(format!("{key:<6}"), theme.accent()),
            Span::styled(
                clip(binding.help, width.saturating_sub(10)),
                if is_marked { theme.strong() } else { theme.text() },
            ),
            Span::styled(
                if binding.uses_claude() {
                    format!(" {}", pages::USES_CLAUDE)
                } else {
                    String::new()
                },
                theme.accent(),
            ),
        ]));
    }
    if found.is_empty() {
        lines.push(Line::styled("  No command like that", theme.muted()));
    }
    Sheet {
        title: "Commands".into(),
        text: Vec::new(),
        pinned: lines,
        hints: vec![("↑↓", "pick"), ("Enter", "run it"), ("Esc", "cancel")],
        scroll: 0,
    }
}

/// The tabs of one's own, and where the chosen items go.
fn tabs(app: &App, dialog: &TabsDialog, width: usize) -> Sheet {
    let tab = dialog.choice.checked_sub(1).and_then(|index| app.own_tabs.get(index));
    if let Some((marked, tab)) = dialog.change.zip(tab) {
        let label = |it: TabChange| clip(it.label(), width.saturating_sub(5));
        let rows = TabChange::ALL.into_iter().enumerate();
        return Sheet {
            title: clip(&format!("The tab {}", tab.name), width),
            text: Vec::new(),
            pinned: rows.map(|(row, it)| option(app.theme, row, marked, &label(it))).collect(),
            hints: vec![("Enter", "do it"), ("←", "back"), ("Esc", "close")],
            scroll: 0,
        };
    }
    let (title, does) = match app.chosen().as_slice() {
        [] => ("Your own tabs".into(), "go there"),
        [item] => (format!("Where does {} belong?", item.short_name()), "put it there"),
        many => (format!("Where do these {} belong?", many.len()), "put them there"),
    };
    let own = (0..app.own_tabs.len()).map(Tab::Own);
    let places = std::iter::once(Tab::Inbox).chain(own).enumerate();
    let mut lines: Vec<_> = places
        .map(|(index, tab)| {
            let label = format!("{:<22}", app.tab_label(tab));
            let mut line = option(app.theme, index, dialog.choice, &label);
            let about = match (tab, app.count(tab)) {
                (Tab::Inbox, _) => "sorts itself by what matters first".into(),
                (_, 1) => "1 task".into(),
                (_, count) => format!("{count} tasks"),
            };
            let words = match tab {
                Tab::Own(index) if !app.own_tabs[index].words.is_empty() => {
                    format!(", and new ones with {}", app.own_tabs[index].words.join(", "))
                }
                _ => String::new(),
            };
            let about = clip(&format!("{about}{words}"), width.saturating_sub(28));
            line.push_span(Span::styled(about, app.theme.faint()));
            line
        })
        .collect();
    lines.push(option(app.theme, lines.len(), dialog.choice, "New tab…"));
    let mut hints = vec![("Enter", does)];
    if (1..=app.own_tabs.len()).contains(&dialog.choice) {
        hints.push(("→", "change the tab"));
    }
    hints.push(("Esc", "cancel"));
    Sheet { title: clip(&title, width), text: Vec::new(), pinned: lines, hints, scroll: 0 }
}

fn snooze(app: &App, dialog: &SnoozeDialog, width: usize) -> Sheet {
    let title = match dialog.items.as_slice() {
        [item] => format!("When should {} come back?", item.short_name()),
        many => format!("When should these {} come back?", many.len()),
    };
    if let Some(typed) = &dialog.typed {
        let mut lines = field(app.theme, typed, width, "17:30, fri, thu 14:00, 3d, 15 jan");
        let until = snooze_until(typed.text(), &app.now, app.workspace.config.morning);
        let says = match until {
            Ok(until) => format!("  Back {}", clock::moment(until, &app.now)),
            Err(_) if typed.text().trim().is_empty() => String::new(),
            Err(reason) => format!("  {reason}"),
        };
        lines.push(Line::styled(says, app.theme.muted()));
        return Sheet {
            title: clip(&title, width),
            text: Vec::new(),
            pinned: lines,
            hints: vec![("Enter", "take it"), ("Esc", "cancel")],
            scroll: 0,
        };
    }
    let mut lines: Vec<_> = Snooze::ALL
        .iter()
        .enumerate()
        .map(|(index, snooze)| {
            let mut line =
                option(app.theme, index, dialog.choice, &format!("{:<18}", snooze.label()));
            let moment =
                clock::moment(snooze.until(&app.now, app.workspace.config.morning), &app.now);
            line.push_span(Span::styled(moment, app.theme.faint()));
            line
        })
        .collect();
    lines.push(option(app.theme, Snooze::ALL.len(), dialog.choice, "Another time…"));
    Sheet {
        title: clip(&title, width),
        text: Vec::new(),
        pinned: lines,
        hints: vec![("Enter", "take it"), ("1 to 5", "or type a time like 3d"), ("Esc", "cancel")],
        scroll: 0,
    }
}

fn send(
    theme: Theme,
    now: &ZonedDateTime,
    dialog: &SendDialog,
    width: usize,
    height: usize,
) -> Sheet {
    let reply = &dialog.reply;
    let mut lines = Vec::new();
    for line in wrap(&reply.preview, width.saturating_sub(2), Vec::new(), theme.text()) {
        let mut spans = vec![Span::styled("│ ", theme.accent())];
        let text: String = line.spans.into_iter().map(|span| span.content).collect();
        spans.extend(with_mentions(theme, &text));
        lines.push(Line::from(spans));
    }

    // What matters most comes first, because a small window cuts off the end.
    let mut pinned = Vec::new();
    if let Some(alert) = dialog.alert {
        pinned.extend(wrap(alert, width, vec![Span::styled("! ", theme.bad())], theme.bad()));
    }
    for warning in &dialog.warnings {
        let mark = Span::styled("! ", theme.warn());
        pinned.extend(wrap(warning, width, vec![mark], theme.warn()));
    }
    let names: Vec<_> = reply
        .notifies
        .iter()
        .take(MAX_NAMES)
        .map(|person| format!("{} ({})", person.name, person.id))
        .collect();
    let notifies = match (names.as_slice(), reply.notifies.len()) {
        ([], _) if !reply.broadcasts.is_empty() => "Mentions everybody there".to_owned(),
        ([], _) => "Mentions nobody".to_owned(),
        (names, all) if all > names.len() => {
            format!("Mentions {} and {} more", names.join(", "), all - names.len())
        }
        (names, _) => format!("Mentions {}", names.join(", ")),
    };
    // The last look at who gets a notification, so it may not look like small print.
    let style = if names.is_empty() { theme.muted() } else { theme.accent() };
    let place = if reply.is_in_thread { "In the thread, not to the whole channel. " } else { "" };
    pinned.extend(wrap(&format!("{place}{notifies}"), width, Vec::new(), style));
    // Facts are good to know, but the reply has to be readable. Next to them it needs the
    // address, the choices, five lines around it all, and two lines for itself.
    let room = height.saturating_sub(pinned.len() + dialog.choices().len() + 9);
    for fact in dialog.facts.iter().take(room.max(usize::from(pinned.len() < 3))) {
        pinned.push(Line::styled(clip(fact, width), theme.muted()));
    }
    if room > 0 {
        // The title first: when the line is cut, the ID is what nobody misses.
        let about = format!("{} · {}", dialog.title, dialog.address);
        pinned.push(Line::styled(clip(&about, width), theme.faint()));
        pinned.push(Line::default());
    }
    let choices = dialog.choices();
    let labels = choices.iter().map(|choice| choice.label(now)).enumerate();
    pinned.extend(labels.map(|(index, label)| option(theme, index, dialog.choice, &label)));
    let does = match choices.get(dialog.choice) {
        Some(SendChoice::Edit) => "edit",
        _ => "send",
    };
    Sheet {
        title: format!("Send this to {}?", dialog.target),
        text: lines,
        pinned,
        hints: vec![
            ("Enter", does),
            ("Esc", "don't send"),
            (if choices.len() > 4 { "1 to 5" } else { "1 to 4" }, "choose"),
        ],
        scroll: dialog.scroll,
    }
}

/// Colours the names that will be notified, so nobody takes a name for a word.
fn with_mentions(theme: Theme, text: &str) -> Vec<Span<'static>> {
    let mut spans = Vec::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once(MENTION.0) {
        let (name, after) = after.split_once(MENTION.1).unwrap_or((after, ""));
        spans.push(Span::styled(before.to_owned(), theme.text()));
        spans.push(Span::styled(name.to_owned(), theme.accent()));
        rest = after;
    }
    spans.push(Span::styled(rest.to_owned(), theme.text()));
    spans
}

fn session(theme: Theme, dialog: &SessionDialog, width: usize) -> Sheet {
    let options = &dialog.options;
    let on_off = |on: bool| if on { "yes" } else { "no" }.to_owned();
    let lines = dialog
        .fields()
        .iter()
        .flat_map(|field| {
            let (name, value) = match field {
                SessionField::Folder => {
                    ("Folder", shown_path(&options.folder, width.saturating_sub(17)))
                }
                SessionField::Worktree if !options.folder.join(".git").exists() => {
                    ("Separate copy", "no, the folder has no git".into())
                }
                SessionField::Worktree => ("Separate copy", on_off(options.worktree)),
                SessionField::Mode => ("Claude", options.mode.label().to_owned()),
                SessionField::OpenIn => ("Opens in", options.open_in.label().to_owned()),
                SessionField::RemoteControl => ("Also on phone", on_off(options.remote_control)),
            };
            let is_marked = *field == dialog.field;
            let style = if is_marked { theme.strong() } else { theme.text() };
            let first = vec![
                Span::styled(if is_marked { "❯ " } else { "  " }, theme.accent()),
                Span::styled(format!("{name:<15}"), theme.muted()),
            ];
            wrap(&value, width, first, style)
        })
        .collect();
    if dialog.is_new {
        return Sheet {
            title: "How should the session start?".into(),
            text: Vec::new(),
            pinned: lines,
            hints: vec![
                ("←→", "change"),
                ("Enter", "start"),
                ("b", "in the background"),
                ("Esc", "cancel"),
            ],
            scroll: 0,
        };
    }
    let folder = shown_path(&options.folder, width.saturating_sub(30));
    let text = format!("It stays in {folder}, where it was started.");
    Sheet {
        title: "How should the session open?".into(),
        text: wrap(&text, width, Vec::new(), theme.muted()),
        pinned: lines,
        hints: vec![("←→", "change"), ("Enter", "open"), ("Esc", "cancel")],
        scroll: 0,
    }
}

fn folder(theme: Theme, dialog: &FolderDialog, name: &str, width: usize, height: usize) -> Sheet {
    let mut lines =
        field(theme, &dialog.filter, width, "type to filter, or a path. ~ is your home folder");
    lines.push(Line::default());
    let matches = dialog.matches();
    let count = MAX_FOLDERS.min(height.saturating_sub(8)).max(1);
    let start = (dialog.choice + 1).saturating_sub(count);
    for (index, folder) in matches.iter().enumerate().skip(start).take(count) {
        let is_marked = index == dialog.choice;
        let style = if is_marked { theme.strong() } else { theme.text() };
        lines.push(Line::from(vec![
            Span::styled(if is_marked { "❯ " } else { "  " }, theme.accent()),
            Span::styled(shown_path(folder, width.saturating_sub(2)), style),
        ]));
    }
    if matches.is_empty() {
        let says = match dialog.picked() {
            Some(_) => "  This folder exists",
            None => "  No folder like that. Type a full path",
        };
        lines.push(Line::styled(says, theme.muted()));
    }
    Sheet {
        title: match dialog.others.len() {
            0 => format!("Which folder is {name} in?"),
            count => format!("Which folder are {name} and {count} more in?"),
        },
        text: Vec::new(),
        pinned: lines,
        hints: vec![("↑↓", "pick"), ("Enter", "use it"), ("Esc", "cancel")],
        scroll: 0,
    }
}

/// The question of a text field, what stands in it while it is empty, and what `Enter` does.
fn asks(app: &App, dialog: &TextDialog) -> (String, &'static str, &'static str) {
    match dialog.purpose {
        Purpose::Wish(id) => {
            let item = app.item_by_id(id);
            let reader = |item| Item::handed_to(item).unwrap_or(&item.from);
            let title = match item.map(reader) {
                Some(from) if !from.is_empty() => format!("What do you want to say to {from}?"),
                _ => "What do you want to say?".into(),
            };
            (title, "rough words are enough", "Claude writes it")
        }
        Purpose::Note => (
            "What do you want to remember?".into(),
            "one line. End with @fri 14:00 to be reminded then",
            "add it",
        ),
        Purpose::HandOver(_) => {
            let what = match dialog.items.as_slice() {
                [item] => item.short_name(),
                many => format!("these {}", many.len()),
            };
            (
                format!("Who has {what} now?"),
                "a name, and a day to ask again: jonas fri",
                "wait for them",
            )
        }
        Purpose::Remember => (
            "What should Claude know about you?".into(),
            "such as: messages from Sam can't wait",
            "tell Claude",
        ),
        Purpose::Ask => {
            let empty = match &app.asked {
                None => "such as: what did I promise Aisha?",
                Some(asked) if asked.answer.is_none() => "Esc goes on working, the answer waits",
                Some(_) => "ask on, or something else",
            };
            ("Ask about your inbox".into(), empty, "ask Claude")
        }
        Purpose::Tell(id) => {
            let item = app.item_by_id(id);
            let name = item.map(Item::short_name).unwrap_or_default();
            let session = item.and_then(|item| item.session.as_ref());
            let is_open = session.is_some_and(|it| it.status != SessionStatus::Closed);
            let title = match session {
                Some(_) => format!("What should Claude do next for {name}?"),
                None => format!("What should Claude do first for {name}?"),
            };
            let empty = if app.kept_words.contains_key(&dialog.purpose) {
                "Up brings back what you typed before"
            } else {
                "it knows the task. / lists your skills"
            };
            let does = match (app.picked(dialog), is_open) {
                (Some(_), _) => "use this skill",
                (None, true) => "tell Claude",
                (None, false) => "open its session with that",
            };
            (title, empty, does)
        }
        Purpose::Topic(_) => {
            let what = match dialog.items.as_slice() {
                [item] => format!("is {}", item.short_name()),
                many => format!("are these {}", many.len()),
            };
            let does = if dialog.editor.text().is_empty() { "no topic" } else { "put it there" };
            (format!("What {what} about?"), "a word or two, such as Checkout", does)
        }
        Purpose::NewTab => ("What is the tab called?".into(), "such as Release", "make it"),
        Purpose::TabWords(index) => {
            let name = app.own_tabs.get(index).map_or("this tab", |tab| tab.name.as_str());
            let title = format!("What goes into {name} by itself?");
            (title, "a place, a person or a reference: #bike-shop, WEB-", "sort it like that")
        }
        Purpose::RenameTab(_) => ("What is the tab called now?".into(), "", "rename it"),
        Purpose::NewApp => ("What is the app called?".into(), "such as asana", "write its file"),
    }
}

fn text(app: &App, dialog: &TextDialog, width: usize, height: usize) -> Sheet {
    let (title, empty, does) = asks(app, dialog);
    let mut lines = field(app.theme, &dialog.editor, width, empty);
    // The end of a long text stays visible, because that is where people type.
    let room = height.saturating_sub(5).max(1);
    lines.drain(..lines.len().saturating_sub(room));
    lines.extend(below_field(app, dialog, width));
    // What is being answered, as far as there is room for it.
    let quoted = match dialog.purpose {
        Purpose::Wish(id) => {
            app.item_by_id(id).and_then(Item::last_from_others).map(|message| message.text.as_str())
        }
        Purpose::Tell(id) => app
            .item_by_id(id)
            .and_then(|item| item.session.as_ref())
            .map(|session| session.last_words.as_str()),
        Purpose::Note
        | Purpose::NewApp
        | Purpose::NewTab
        | Purpose::RenameTab(_)
        | Purpose::TabWords(_)
        | Purpose::HandOver(_)
        | Purpose::Topic(_)
        | Purpose::Remember
        | Purpose::Ask => None,
    };
    let quote = |text| wrap(text, width, vec!["│ ".into()], app.theme.muted());
    let is_wish = matches!(dialog.purpose, Purpose::Wish(_));
    let does = match dialog.purpose {
        // It is ready as it is, so Claude has nothing to write.
        Purpose::Wish(id)
            if app.item_by_id(id).is_some_and(|it| {
                it.quick_replies().iter().any(|it| it == dialog.editor.text())
            }) =>
        {
            "look at it before you send it"
        }
        _ => does,
    };
    if dialog.purpose == Purpose::Ask {
        return asking(app, dialog, width, title, lines);
    }
    let mut hints = vec![("Enter", does), ("Esc", "cancel")];
    if is_wish && !dialog.editor.text().trim().is_empty() {
        hints.insert(1, ("Tab", "use my words as they are"));
    }
    if matches!(dialog.purpose, Purpose::Tell(_) | Purpose::Topic(_)) {
        let is_open = !app.picks(dialog).is_empty();
        if is_open && app.picked(dialog).is_none() {
            hints[0] = ("↑↓", "pick");
        } else if is_open && matches!(dialog.purpose, Purpose::Tell(_)) {
            hints.insert(1, ("Tab", "add words"));
        }
    }
    hints.extend(dialog.purpose.prompt().map(|_| CHANGE_PROMPT));
    let mut quote = quoted.filter(|text| !text.is_empty()).map(quote).unwrap_or_default();
    quote.truncate(MAX_QUOTE.min(height.saturating_sub(lines.len() + 5)));
    Sheet { title, text: quote, pinned: lines, hints, scroll: 0 }
}

/// The field for a question, below the last answer.
fn asking(
    app: &App,
    dialog: &TextDialog,
    width: usize,
    title: String,
    pinned: Vec<Line<'static>>,
) -> Sheet {
    let is_empty = dialog.editor.text().is_empty();
    let mut hints = vec![("Enter", "ask Claude"), ("Esc", "close")];
    match &app.asked {
        Some(asked) if asked.answer.is_none() => hints.insert(0, ("^x", "stop it")),
        Some(asked) => {
            if is_empty && !asked.items.is_empty() {
                hints[0] = ("1 Enter", "go to number 1");
            }
            hints.extend([("↑↓", "scroll"), ("^y", "copy")]);
        }
        None => {}
    }
    if !app.asked_before.is_empty() || !app.asked_after.is_empty() {
        hints.push(("^p ^n", "other questions"));
    }
    hints.push(CHANGE_PROMPT);
    Sheet { title, text: pages::answer(app, width), pinned, hints, scroll: dialog.scroll }
}

/// What the words in a text field would do, or the quick replies to choose from.
fn below_field(app: &App, dialog: &TextDialog, width: usize) -> Vec<Line<'static>> {
    let theme = app.theme;
    let typed = dialog.editor.text();
    let says = match dialog.purpose {
        Purpose::Note => match app.read_reminder(typed) {
            Reminder::At(_, at) => format!("Comes back {}", clock::moment(at, &app.now)),
            Reminder::Unclear(why) => return wrap(why, width, vec!["  ".into()], theme.warn()),
            Reminder::None => return Vec::new(),
        },
        Purpose::HandOver(_) if !typed.trim().is_empty() => {
            let HandOver { name, back, fits, is_new } = match app.read_hand_over(typed) {
                Ok(given) => given,
                Err(why) => return wrap(why, width, vec!["  ".into()], theme.warn()),
            };
            let back = back.map_or_else(
                || match app.workspace.config.follow_up_days {
                    0 => "when there is news".into(),
                    1 => "after a day, or with news".into(),
                    days => format!("after {days} days, or with news"),
                },
                |at| format!("{}, or with news", clock::moment(at, &app.now)),
            );
            let mut says = format!("{name} has it. It comes back {back}. Nobody is told");
            if is_new {
                says = format!("{says}. Nobody in your inbox has that name yet");
            }
            if fits.len() > 1 {
                says = format!("{says}. Did you mean {}?", fits.join(" or "));
            }
            if dialog.items.iter().any(Item::session_asks_you) {
                says += ". Claude still waits for your answer in it, N goes there";
            }
            says
        }
        Purpose::Wish(id) => {
            let replies = app.item_by_id(id).map_or(&[][..], |item| item.quick_replies());
            if !typed.is_empty() && !replies.iter().any(|reply| reply == typed) {
                return Vec::new();
            }
            return replies
                .iter()
                .map(|reply| {
                    let is_marked = reply == typed;
                    let key = if is_marked { "  ❯ " } else { "    " };
                    let style = if is_marked { theme.strong() } else { theme.muted() };
                    Line::from(vec![
                        Span::styled(key, theme.accent()),
                        Span::styled(clip(reply, width.saturating_sub(4)), style),
                    ])
                })
                .collect();
        }
        Purpose::Tell(_) | Purpose::Topic(_) => return picks(app, dialog, width),
        _ => return Vec::new(),
    };
    wrap(&says, width, vec!["  ".into()], theme.muted())
}

/// Lines of a list below a text field.
const MAX_PICKS: usize = 8;

/// The skills or topics that fit what was typed, around the marked one.
fn picks(app: &App, dialog: &TextDialog, width: usize) -> Vec<Line<'static>> {
    let theme = app.theme;
    let picks = app.picks(dialog);
    let picked = app.picked(dialog);
    let marked = picked.and_then(|name| picks.iter().position(|pick| pick.name == name));
    let start = (marked.unwrap_or(0) + 1).saturating_sub(MAX_PICKS);
    let widest = picks.iter().map(|pick| pick.name.width()).max().unwrap_or(0).min(width / 2);
    let mut lines: Vec<_> = picks
        .iter()
        .enumerate()
        .skip(start)
        .take(MAX_PICKS)
        .map(|(index, pick)| {
            let is_marked = marked == Some(index);
            let name = format!("{:<widest$}", clip(&pick.name, widest));
            Line::from(vec![
                Span::styled(if is_marked { "❯ " } else { "  " }, theme.accent()),
                Span::styled(name, if is_marked { theme.strong() } else { theme.text() }),
                Span::styled(
                    format!("  {}", clip(&pick.about, width.saturating_sub(widest + 4))),
                    theme.faint(),
                ),
            ])
        })
        .collect();
    if picks.len() > MAX_PICKS {
        let left = picks.len().saturating_sub(start + MAX_PICKS);
        lines.push(Line::styled(format!("  {left} more. Type a part of the name"), theme.faint()));
    }
    let has_slash = dialog.editor.text().starts_with('/') && !dialog.editor.text().contains(' ');
    if picks.is_empty() && has_slash && app.skills.is_some() {
        let says = "No skill of yours has that name. Enter sends it as it is";
        lines.push(Line::styled(format!("  {says}"), theme.warn()));
    }
    lines
}

/// A folder the way people write it, cut at its start when it is long.
fn shown_path(folder: &Path, width: usize) -> String {
    let home = std::env::home_dir().and_then(|home| Some(folder.strip_prefix(home).ok()?.into()));
    let path = match home {
        Some(rest) => Path::new("~").join::<std::path::PathBuf>(rest),
        None => folder.to_path_buf(),
    };
    clip_start(&path.display().to_string(), width)
}

/// Where the next letter goes.
const CURSOR: char = '▏';

/// A text field that grows with its text.
fn field(theme: Theme, editor: &LineEditor, width: usize, empty: &str) -> Vec<Line<'static>> {
    let (before, after) = editor.split();
    let mark = Span::styled("❯ ", theme.accent());
    if before.is_empty() && after.is_empty() {
        return vec![Line::from(vec![
            mark,
            Span::styled("▏", theme.accent()),
            Span::styled(empty.to_owned(), theme.faint()),
        ])];
    }
    let room = width.saturating_sub(2).max(8);
    let text = format!("{before}{CURSOR}{after}");
    let mut lines = vec![vec![mark]];
    let mut used = 0;
    // The cursor counts as a letter of its word, so it stays with it. A word that is longer
    // than a line breaks anywhere.
    for word in text.split_inclusive(' ') {
        if used > 0 && used + word.trim_end().width() > room {
            lines.push(vec!["  ".into()]);
            used = 0;
        }
        for c in word.chars() {
            let columns = c.width().unwrap_or(0);
            if used + columns > room {
                lines.push(vec!["  ".into()]);
                used = 0;
                if c == ' ' {
                    continue;
                }
            }
            used += columns;
            let style = if c == CURSOR { theme.accent() } else { theme.text() };
            if let Some(line) = lines.last_mut() {
                line.push(Span::styled(c.to_string(), style));
            }
        }
    }
    lines.into_iter().map(Line::from).collect()
}

fn option(theme: Theme, index: usize, choice: usize, label: &str) -> Line<'static> {
    let is_marked = index == choice;
    Line::from(vec![
        Span::styled(if is_marked { "❯ " } else { "  " }, theme.accent()),
        Span::styled(format!("{}. ", index + 1), theme.muted()),
        Span::styled(label.to_owned(), if is_marked { theme.strong() } else { theme.text() }),
    ])
}
