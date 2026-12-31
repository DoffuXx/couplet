//! `couplet demo`: the real app with a made-up team.
//!
//! Only the outside world is replaced. A stand-in for the `claude` binary plays back
//! answers in the same format as the real one, so the demo runs the same code as a real
//! inbox: the checks, the guard, the sending and the hooks.

mod claude;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use jiff::{SignedDuration, Timestamp};
use rustix::process::{Pid, Signal, kill_process};

use crate::claude::Cancel;
use crate::clock::Snooze;
use crate::config::{Config, change_file};
use crate::engine::{self, Trigger};
use crate::error::{AtPath, Result};
use crate::inbox::{Item, LogKind, PullState, Session, SessionStatus, State};
use crate::paths::{HOME_VARIABLE, Paths, create_private_dir};
use crate::process::{end_signals_on_screen, wait_until};
use crate::session;
use crate::workspace::Workspace;

pub use claude::play as play_claude;

/// What the stand-in for `gh` says about every pull request.
const GH_ANSWER: &str = r#"{"title": "Open the menu above the header", "state": "OPEN",
    "reviewDecision": "APPROVED", "isDraft": false, "statusCheckRollup": []}"#;

/// Skills that the made-up person has.
const SKILLS: [(&str, &str); 3] = [
    ("code-review", "Reviews a change for bugs, speed and safety"),
    ("test-plan", "Writes the steps to test a change by hand"),
    ("explain-to-client", "Says what a change means in words for a client"),
];

/// Opens the inbox with made-up data in a folder of its own, and removes it afterwards.
pub fn run() -> Result<ExitCode> {
    let home = std::env::temp_dir().join(format!("couplet-demo-{}", uuid::Uuid::new_v4().simple()));
    let result = play(&home);
    if session::is_inside_tmux() {
        let _ = session::close_all(&Paths::inside(&home));
    }
    let _ = fs::remove_dir_all(&home);
    result
}

fn play(home: &Path) -> Result<ExitCode> {
    furnish(home)?;
    // The variable has to be there for the panes and the hooks too, so the inbox runs as
    // a process of its own.
    let path = std::env::var_os("PATH").unwrap_or_default();
    let dirs = std::iter::once(home.join("bin")).chain(std::env::split_paths(&path));
    let is_ending = end_signals_on_screen()?;
    let mut inbox = Command::new(std::env::current_exe()?)
        .env(HOME_VARIABLE, home)
        .env("PATH", std::env::join_paths(dirs).unwrap_or(path.clone()))
        .spawn()?;
    // The folder is only removed once the inbox no longer uses it.
    let status = loop {
        let soon = Instant::now() + Duration::from_millis(100);
        if let Some(status) = wait_until(&mut inbox, soon)? {
            break status;
        }
        if is_ending.load(Ordering::Relaxed) {
            let _ = kill_process(Pid::from_child(&inbox), Signal::TERM);
        }
    };
    Ok(if status.success() { ExitCode::SUCCESS } else { ExitCode::FAILURE })
}

/// Sets up settings, programs, folders and an inbox in the middle of a working day.
fn furnish(home: &Path) -> Result<()> {
    create_private_dir(home)?;
    let program = std::env::current_exe()?;
    let bin = home.join("bin");
    let shop = home.join("bike-shop");
    for dir in [&bin, &shop] {
        create_private_dir(dir)?;
    }
    let claude = bin.join("claude");
    script(&claude, &format!("exec '{}' demo-claude -- \"$@\"", quoted(&program)))?;
    script(&bin.join("gh"), &format!("cat <<'END'\n{GH_ANSWER}\nEND"))?;
    // The person's own conversations and skills have no place in made-up work.
    let own = home.join("claude");
    for (name, about) in SKILLS {
        let dir = own.join("skills").join(name);
        create_private_dir(&dir)?;
        let file = dir.join("SKILL.md");
        fs::write(&file, format!("---\ndescription: {about}\n---\n")).at(&file)?;
    }
    let config = format!(
        "notify = false\n[check]\nsources = ['clickup', 'slack', 'circleback']\n[claude]\ncommand = {}\n[claude.env]\nCLAUDE_CONFIG_DIR = {}\n\
         [[project]]\nname = 'bike-shop'\npath = {}\nmatch = ['WEB-', '#bike-shop']\n",
        in_toml(&claude),
        in_toml(&own),
        in_toml(&shop)
    );
    let paths = Paths::inside(home);
    fs::write(paths.config_file(), config).at(paths.config_file())?;
    dress(&paths)?;

    let workspace = Workspace::open(paths)?;
    engine::check(&workspace, Trigger::Person, &Cancel::default(), &mut |_| {})?;
    live_a_little(&workspace, &shop)
}

/// Gives the demo the colours and signs of the person's own settings, when there are any.
fn dress(paths: &Paths) -> Result<()> {
    let own = Paths::discover()?;
    let Ok(Config { look, .. }) = Config::load(&own.config_file()) else {
        return Ok(());
    };
    let theme = format!("{}.toml", look.theme);
    if own.themes_dir().join(&theme).is_file() {
        create_private_dir(&paths.themes_dir())?;
        let copy = paths.themes_dir().join(&theme);
        fs::copy(own.themes_dir().join(&theme), &copy).at(&copy)?;
    }
    let settings = [
        ("look", "theme", look.theme.into()),
        ("look", "icons", look.icons.name().into()),
        ("look", "transparent", look.transparent.into()),
    ];
    change_file(&paths.config_file(), &settings)
}

/// Makes the fresh inbox look like one that is in use.
fn live_a_little(workspace: &Workspace, shop: &Path) -> Result<()> {
    let store = &workspace.store;
    let now = Timestamp::now();
    let ago = |minutes| now - SignedDuration::from_mins(minutes);
    for item in store.items()? {
        let edit: Box<dyn FnOnce(&mut Item)> = match item.reference.as_str() {
            "WEB-142" => Box::new(|item| {
                item.pull_requests[0].state = PullState::Open;
                item.pull_requests[0].title = "Open the menu above the header".into();
                let last = item.triage.steps.len() - 1;
                item.triage.steps[..last].iter_mut().for_each(|step| step.done = true);
            }),
            "WEB-138" => Box::new(|item| {
                item.triage.steps[0].done = true;
                item.unread = false;
                item.session = Some(Session {
                    status: SessionStatus::NeedsYou,
                    last_words:
                        "The first photo waits for three scripts. I would load it with high \
                                 priority and move the scripts below it. May I edit product.html?"
                            .into(),
                    told_until: ago(30),
                    ..Session::new(
                        "0c0a7000-0000-4000-8000-000000000138".into(),
                        shop.into(),
                        ago(60 * 30),
                    )
                });
            }),
            "WEB-131" => Box::new(|item| {
                let now = jiff::ZonedDateTime::now();
                item.state =
                    State::Snoozed { until: Snooze::Monday.until(&now, workspace.config.morning) };
                item.unread = false;
            }),
            "WEB-120" => Box::new(|item| item.unread = false),
            _ => Box::new(|_| {}),
        };
        store.change(item.id, |item| {
            // Long enough ago for the next check to look again.
            item.seen_at = Some(ago(45));
            edit(item);
        })?;
    }

    let mut done = Item::new(
        "clickup",
        "demo117",
        "Order mail shows the wrong date",
        crate::inbox::Kind::Assigned,
        ago(700),
    );
    done.reference = "WEB-117".into();
    done.place = "Bike shop sprint 12".into();
    done.unread = false;
    let (done, _) = store.merge(done)?;
    store.change(done.id, |item| item.state = State::Done { at: ago(95) })?;
    store.log(LogKind::Replied, &done, ago(96))?;
    store.log(LogKind::Done, &done, ago(95))
}

fn script(file: &Path, body: &str) -> Result<()> {
    fs::write(file, format!("#!/bin/sh\n{body}\n")).at(file)?;
    fs::set_permissions(file, fs::Permissions::from_mode(0o700)).at(file)
}

/// A path as a TOML string, whatever signs are in it.
fn in_toml(path: &Path) -> toml::Value {
    toml::Value::String(path.to_string_lossy().into_owned())
}

/// A path for use between single quotes in a shell script.
fn quoted(path: &Path) -> String {
    let path: PathBuf = path.into();
    path.to_string_lossy().replace('\'', r"'\''")
}
