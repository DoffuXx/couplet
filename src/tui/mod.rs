//! The terminal UI.
//!
//! Three things reach the loop below: keys, the engine and jobs. All of them change
//! [`app::App`], and [`view`] draws whatever is in there.

mod actions;
mod app;
mod apps;
mod colors;
mod dialog;
mod dialog_keys;
mod editor;
mod icons;
mod jobs;
mod keys;
mod line_editor;
mod navigation;
mod picks;
mod questions;
mod replies;
mod reports;
mod resume;
mod rows;
mod screen;
mod settings;
mod setup;
mod tabs;
mod theme;
mod undo;
mod view;

pub use setup::{Choice, set_up};

use std::fs::File;
use std::io::{IsTerminal, stdout};
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crossterm::event::{self, Event as Input, KeyEventKind};

use crate::cli::Start;
use crate::config::{Config, create_file};
use crate::error::{Error, Result};
use crate::inbox::DraftOrigin;
use crate::paths::Paths;
use crate::process::{end_signals_on_screen, suspend};
use crate::session;
use crate::workspace::Workspace;
use app::{App, Closing, Request};
use keys::Keymap;
use screen::Screen;
use theme::Theme;

/// Time between two frames while a spinner turns.
const FRAME: Duration = Duration::from_millis(100);
/// Time between two looks at the database and the clock.
const TICK: Duration = Duration::from_millis(500);
/// The ages on the screen are never older than this.
const REDRAW_AFTER: Duration = Duration::from_secs(20);

/// Looks for mistakes in the settings that only the screen would find.
pub fn check_settings(config: &Config, paths: &Paths) -> Result<()> {
    Theme::load(&config.look, &paths.themes_dir(), None)?;
    Keymap::new(&config.keys)?;
    Ok(())
}

/// Shows the inbox until the person quits.
pub fn run(workspace: Workspace, start: &Start, is_popup: bool) -> Result<()> {
    if !stdout().is_terminal() || File::open("/dev/tty").is_err() {
        return Err(Error::other(
            "The inbox needs a terminal. In a script, use `couplet list --json`",
        ));
    }
    let is_ending = end_signals_on_screen()?;
    let (reports, new_reports) = mpsc::channel();
    let (events, new_events) = mpsc::channel();
    workspace.store.start_journal()?;
    let mut app = App::new(workspace, reports, events, is_popup)?;
    // Before the screen opens, so a name that fits nothing is told in the shell.
    app.start_at(start)?;
    if *start == Start::Inbox {
        app.open_brief();
    }
    if app.closing == Closing::Now {
        return Ok(());
    }
    let mut screen = Screen::open()?;
    let mut is_dirty = true;
    let mut last_draw = Instant::now();
    let mut next_tick = Instant::now();
    let mut title = String::new();

    while app.closing != Closing::Now && !is_ending.load(Ordering::Relaxed) {
        if is_dirty || app.is_animated() || last_draw.elapsed() >= REDRAW_AFTER {
            screen.draw(|frame| view::draw(frame, &mut app))?;
            is_dirty = false;
            last_draw = Instant::now();
            let new_title = app.window_title();
            if title != new_title {
                screen::set_title(&new_title)?;
                title = new_title;
            }
        }
        if event::poll(FRAME)? {
            match event::read()? {
                Input::Key(key) if key.kind != KeyEventKind::Release => app.handle_key(key),
                Input::Paste(text) => app.handle_paste(&text),
                _ => {}
            }
            is_dirty = true;
        }
        for report in new_reports.try_iter() {
            app.handle_report(report);
            is_dirty = true;
        }
        for event in new_events.try_iter() {
            app.handle_event(event);
            is_dirty = true;
        }
        if Instant::now() >= next_tick {
            next_tick = Instant::now() + TICK;
            // A busy database is no reason to close the inbox. The next look may work.
            match app.tick() {
                Ok(has_changed) => is_dirty |= has_changed,
                Err(error) => {
                    app.report_problem(Err(error));
                    is_dirty = true;
                }
            }
        }
        if let Some(request) = app.request.take() {
            fulfil(&mut screen, &mut app, request)?;
            // Another program can have set its own.
            title.clear();
            is_dirty = true;
        }
    }
    Ok(())
}

/// Gives the terminal to a session or an editor, and takes it back afterwards.
fn fulfil(screen: &mut Screen, app: &mut App, request: Request) -> Result<()> {
    let workspace = &app.workspace;
    let result = match request {
        Request::Session(id, options) => {
            let result = screen.lend(|| session::run_in_pane(workspace.sessions(), id, options))?;
            result.and_then(|()| {
                app.say("Back in the inbox. a opens the session again");
                app.reload()
            })
        }
        Request::EditToSend(id) => {
            fulfil(screen, app, Request::Edit(id))?;
            // After an editor that failed, its reason has to be read first.
            let is_fine = app.toast.as_ref().is_none_or(|toast| !toast.is_problem);
            match app.item_by_id(id).cloned() {
                Some(item) if is_fine && item.draft.is_some() => app.confirm_send(&item),
                _ => return Ok(()),
            }
        }
        Request::Edit(id) => match workspace.store.item(id) {
            Ok(Some(item)) => {
                let old = item.draft.as_ref().map_or("", |draft| &draft.text).to_owned();
                match screen.lend(|| editor::edit_reply(&workspace.paths, &item))? {
                    // Looking at a draft does not make it the person's own.
                    Ok(text) if text == old => {
                        app.say("Nothing was changed");
                        app.approve_draft(id, item.newest())
                    }
                    Ok(text) => app.save_draft(id, text, DraftOrigin::You, item.newest()),
                    Err(error) => Err(error),
                }
            }
            Ok(None) => Ok(()),
            Err(error) => Err(error),
        },
        Request::EditSettings => {
            let file = workspace.paths.config_file();
            let then = "Press , and then e to go on. The old settings are in use";
            let result =
                create_file(&file).and_then(|_| screen.lend(|| editor::edit(&file, then))?);
            result.and_then(|()| app.load_settings())
        }
        Request::Redraw => screen.clear(),
        Request::Suspend => screen.lend(|| {
            println!("Couplet waits. Type fg to come back. To undo something in there, press u");
            suspend()
        })?,
        Request::Prompts => setup::show_prompts(screen, app.theme, workspace),
        request @ (Request::EditApp(_) | Request::EditPrompt(_)) => {
            match app.file_to_edit(&request) {
                Ok((file, is_new)) => {
                    let then = "Press I to go on";
                    let edited = screen.lend(|| editor::edit(&file, then))?;
                    // Also after a failed editor, so no half made file stays in use.
                    let used = match &request {
                        Request::EditApp(name) => app.edited_app(name, is_new),
                        Request::EditPrompt(prompt) => app.edited_prompt(*prompt),
                        _ => Ok(()),
                    };
                    edited.and(used)
                }
                Err(error) => Err(error),
            }
        }
    };
    app.report_problem(result);
    Ok(())
}
