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
use crate::inbox::{
    CheckRecord, Item, Kind, LogKind, PullState, RunKind, RunRecord, SentReply, Session,
    SessionStatus, State, Store, Tokens,
};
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
    use_claude(&workspace.store)?;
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

    let in_work = store.items()?.into_iter().find(|item| item.reference == "WEB-138");
    if let Some(item) = in_work {
        store.log(LogKind::Session, &item, ago(60 * 30))?;
    }
    for (number, title, from, topic, finished) in FINISHED {
        let external = format!("demo{number}");
        let mut done = Item::new("clickup", &external, title, Kind::Assigned, ago(finished + 600));
        (done.reference, done.from) = (format!("WEB-{number}"), from.into());
        (done.place, done.unread) = ("Bike shop sprint 12".into(), false);
        done.triage.topic = topic.into();
        let (done, _) = store.merge(done)?;
        store.change(done.id, |item| item.state = State::Done { at: ago(finished) })?;
        store.log(LogKind::Replied, &done, ago(finished + 1))?;
        store.record_sent(&SentReply {
            at: ago(finished + 1),
            item_id: done.id,
            target: format!("ClickUp WEB-{number}"),
            address: format!("demo{number}"),
            text: "Done, and live since this morning.".into(),
            url: String::new(),
        })?;
        store.log(LogKind::Done, &done, ago(finished))?;
    }
    // All of it came in with the first check just now. The month should tell when it was written.
    for item in store.items()? {
        store.unlog(LogKind::Arrived, item.id)?;
        let at = item.messages.first().map_or(item.active_at, |message| message.at);
        store.log(LogKind::Arrived, &item, at)?;
    }
    Ok(())
}

/// What Claude did on the days before. Written down ahead of the first check, which is the last
/// one.
fn use_claude(store: &Store) -> Result<()> {
    let ago = |minutes| Timestamp::now() - SignedDuration::from_mins(minutes);
    for (at, run) in (0..).zip(RUNS) {
        for (kind, thousands) in RunKind::ALL.into_iter().zip(run) {
            let fresh = thousands * 1_000;
            if fresh > 0 {
                let tokens = Tokens {
                    output: fresh / 8,
                    cache_write: fresh / 8 * 7,
                    cache_read: fresh * 6,
                    ..Tokens::default()
                };
                let cost_usd = f64::from(u32::try_from(thousands).unwrap_or_default()) / 400.0;
                store.record_run(&RunRecord {
                    at: ago(at * 24 * 60 + 100),
                    kind,
                    tokens,
                    cost_usd,
                })?;
                if kind == RunKind::Check {
                    store.record_check(&CheckRecord {
                        at: ago(at * 24 * 60 + 101),
                        is_whole: true,
                        automatic: false,
                        seconds: 60.0,
                        cost_usd,
                        error: None,
                    })?;
                }
            }
        }
    }
    Ok(())
}

/// Work of the days before: its number, title, who wanted it, what it is about, and how many
/// minutes ago it was finished.
const FINISHED: [(u32, &str, &str, &str, i64); 5] = [
    (117, "Order mail shows the wrong date", "Mina Park", "", 95),
    (109, "Say which discount was used in the cart", "Aisha Bello", "Checkout", 60 * 52),
    (104, "Voucher field is hidden on a phone", "Aisha Bello", "Checkout", 60 * 99),
    (101, "Product list jumps while it loads", "Mina Park", "Product page", 60 * 170),
    (98, "Alt texts for the winter photos", "Jonas Weber", "Product page", 60 * 290),
];

/// Thousands of tokens for each of [`RunKind::ALL`], today first.
const RUNS: [[u64; 4]; 14] = [
    [42, 6, 9, 0],
    [88, 21, 14, 0],
    [74, 9, 0, 0],
    [0, 0, 0, 0],
    [0, 0, 0, 0],
    [96, 31, 12, 18],
    [81, 12, 0, 0],
    [104, 26, 22, 0],
    [67, 8, 6, 0],
    [72, 15, 0, 0],
    [0, 0, 0, 0],
    [0, 0, 0, 0],
    [91, 19, 8, 0],
    [58, 11, 0, 24],
];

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
