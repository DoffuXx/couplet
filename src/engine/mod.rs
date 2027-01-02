//! The work that happens without a key press.
//!
//! One process at a time runs it: the open inbox, or `couplet watch` when no inbox is
//! open. A lock file decides which. Nothing here posts anything, and a check starts on
//! its own only when the settings ask for it.

mod check;
mod doorbell;
mod notify;
mod pull_requests;
mod recorder;
mod schedule;
mod upkeep;

use std::fs::{File, TryLockError};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use jiff::ZonedDateTime;

use crate::claude::{Cancel, Doing};
use crate::error::{AtPath, Error, Result};
use crate::inbox::Item;
use crate::workspace::Workspace;
use doorbell::Doorbell;
use pull_requests::PullRequests;

pub use check::{CheckReport, Trigger, check};
pub use notify::notify;
pub use recorder::Recorder;
pub use upkeep::{brief_of_now, items_of_now, lost_after};

/// Time between two looks at what is due.
const TICK: Duration = Duration::from_secs(1);
/// Time between two rounds of upkeep in the local database.
const UPKEEP_EVERY: Duration = Duration::from_secs(15);
/// Time between two looks at open pull requests.
const PULL_REQUESTS_EVERY: Duration = Duration::from_mins(3);

/// How long the engine waits after something went wrong.
const PAUSE_AFTER_PROBLEM: Duration = Duration::from_secs(15);
/// How long a failed check keeps the next automatic one away.
const PAUSE_AFTER_FAILED_CHECK: Duration = Duration::from_mins(5);
/// How long closing the inbox may take.
const STOP_WITHIN: Duration = Duration::from_millis(600);

/// What the engine reports while it works.
#[derive(Debug)]
pub enum News {
    /// What the check is doing.
    CheckProgress(Doing),
    /// The check ended.
    CheckFinished(Result<CheckReport>),
    /// Items changed for another reason, such as a snooze that ended.
    Woke(Vec<Item>),
    /// Something went wrong that the person should know.
    Problem(Error),
}

/// Runs the engine in a thread until it is dropped.
#[derive(Debug)]
pub struct Engine {
    cancel: Cancel,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Engine {
    /// Starts the engine.
    pub fn start(workspace: &Workspace, events: Sender<News>) -> Result<Self> {
        let cancel = Cancel::default();
        let stop = Arc::new(AtomicBool::new(false));
        let mut worker = Worker {
            workspace: workspace.for_thread()?,
            events,
            cancel: cancel.clone(),
            lock: None,
            doorbell: None,
            has_rung: false,
            next_doorbell: Instant::now(),
            next_upkeep: Instant::now(),
            pull_requests: PullRequests::default(),
            next_pull_requests: Instant::now(),
            next_check: Instant::now(),
            last_problem: String::new(),
        };
        let should_stop = Arc::clone(&stop);
        let thread = thread::spawn(move || {
            while !should_stop.load(Ordering::Relaxed) {
                let pause = match worker.tick(&should_stop) {
                    Ok(()) => TICK,
                    Err(error) => {
                        worker.complain(error);
                        PAUSE_AFTER_PROBLEM
                    }
                };
                thread::park_timeout(pause);
            }
        });
        Ok(Self { cancel, stop, thread: Some(thread) })
    }

    /// Stops the automatic check that is running, if there is one.
    pub fn cancel_check(&self) {
        self.cancel.cancel();
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.cancel.cancel();
        let Some(thread) = self.thread.take() else {
            return;
        };
        thread.thread().unpark();
        // Long enough to stop a check. Nobody waits for a slow answer from GitHub.
        let deadline = Instant::now() + STOP_WITHIN;
        while !thread.is_finished() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
    }
}

struct Worker {
    workspace: Workspace,
    events: Sender<News>,
    cancel: Cancel,
    /// Held while this process is the one that runs the engine.
    lock: Option<File>,
    /// The address for webhooks, once it is open.
    doorbell: Option<Doorbell>,
    has_rung: bool,
    next_doorbell: Instant,
    next_upkeep: Instant,
    pull_requests: PullRequests,
    next_pull_requests: Instant,
    /// Not before this moment, because the last automatic check failed.
    next_check: Instant,
    /// The same problem is only told once.
    last_problem: String,
}

impl Worker {
    fn tick(&mut self, should_stop: &AtomicBool) -> Result<()> {
        if self.lock.is_none() {
            self.lock = try_lock(&self.workspace.paths.engine_lock())?;
            if self.lock.is_none() {
                return Ok(());
            }
            upkeep::remove_old_files(&self.workspace.paths);
        }
        self.open_doorbell();
        let now = ZonedDateTime::now();
        if Instant::now() >= self.next_upkeep {
            self.next_upkeep = Instant::now() + UPKEEP_EVERY;
            let woke = upkeep::wake(&self.workspace, now.timestamp())?;
            self.announce(woke);
            upkeep::close_dead_sessions(&self.workspace, now.timestamp())?;
            upkeep::release_lost_replies(&self.workspace, now.timestamp())?;
        }
        if Instant::now() >= self.next_pull_requests {
            self.next_pull_requests = Instant::now() + PULL_REQUESTS_EVERY;
            let woke = self.pull_requests.refresh(&self.workspace)?;
            self.announce(woke);
        }
        self.check_when_due(&now, should_stop)
    }

    /// Opens the address for webhooks. Everything else goes on without it.
    fn open_doorbell(&mut self) {
        let Some(webhook) = &self.workspace.config.webhook else {
            return;
        };
        if self.doorbell.is_some() || Instant::now() < self.next_doorbell {
            return;
        }
        match doorbell::open(webhook) {
            Ok(doorbell) => self.doorbell = Some(doorbell),
            Err(error) => {
                self.next_doorbell = Instant::now() + PAUSE_AFTER_PROBLEM;
                self.complain(error);
            }
        }
    }

    fn check_when_due(&mut self, now: &ZonedDateTime, should_stop: &AtomicBool) -> Result<()> {
        self.has_rung |= self.doorbell.as_ref().is_some_and(Doorbell::has_rung);
        if Instant::now() < self.next_check
            || !schedule::is_due(&self.workspace, self.has_rung, now)?
        {
            return Ok(());
        }
        // Somebody may have stopped an earlier check. After this line, only the inbox that
        // closes can still have asked.
        self.cancel.reset();
        if should_stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        let events = self.events.clone();
        let result = check(&self.workspace, Trigger::Automatic, &self.cancel, &mut |doing| {
            let _ = events.send(News::CheckProgress(doing));
        });
        if matches!(result, Err(Error::CheckRunning)) {
            // The person was faster. A ring still counts, because theirs may have missed it.
            self.next_check = Instant::now() + TICK * 10;
            return Ok(());
        }
        self.has_rung = false;
        match &result {
            Ok(report) => self.notify(&report.needs_you),
            Err(_) => self.next_check = Instant::now() + PAUSE_AFTER_FAILED_CHECK,
        }
        self.report(News::CheckFinished(result));
        Ok(())
    }

    fn announce(&self, items: Vec<Item>) {
        if !items.is_empty() {
            self.notify(&items);
            self.report(News::Woke(items));
        }
    }

    fn notify(&self, items: &[Item]) {
        if !self.workspace.config.notify {
            return;
        }
        match items {
            [] => {}
            [item] => notify(&item.title, item.headline()),
            many => {
                let names: Vec<_> = many.iter().map(|item| format!("• {}", item.title)).collect();
                notify(&format!("{} items need you", many.len()), &names.join("\n"));
            }
        }
    }

    fn complain(&mut self, error: Error) {
        let problem = error.to_string();
        if self.last_problem != problem {
            self.last_problem = problem;
            self.report(News::Problem(error));
        }
    }

    fn report(&self, event: News) {
        // Nobody listens any more when the inbox is closing.
        let _ = self.events.send(event);
    }
}

/// Takes a lock file, or says `None` when another process has it. The system frees it
/// when the process ends, whatever the reason.
fn try_lock(path: &std::path::Path) -> Result<Option<File>> {
    let file = File::options().create(true).append(true).open(path).at(path)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error).at(path),
    }
}
