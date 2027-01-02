//! Work that takes longer than a key press. Each job has its own thread and its own
//! database connection, and reports through one channel.

use std::sync::mpsc::Sender;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use jiff::Timestamp;

use super::dialog::SendChoice;
use super::reports::{Counted, RecapView};
use crate::claude::{Answer, Cancel, Doing, ListedSession};
use crate::commands::{USAGE_DAYS, asked, recap_text, usage_report};
use crate::config::Config;
use crate::connector::OutgoingReply;
use crate::engine::{self, CheckReport, Recorder, Trigger};
use crate::error::{Error, Result};
use crate::inbox::Item;
use crate::session::LaunchOptions;
use crate::workspace::Workspace;

/// What a job reports.
#[derive(Debug)]
pub enum JobReport {
    /// What the check is doing right now.
    CheckProgress(Doing),
    /// The check ended.
    Checked(Result<CheckReport>),
    /// A reply was sent, or not.
    Sent {
        /// The item it belongs to.
        item_id: i64,
        /// The words the person confirmed.
        text: String,
        /// What happens to the item now.
        then: SendChoice,
        /// The newest message that was there when it left.
        newest: Timestamp,
        /// Whether it worked.
        result: Result<()>,
    },
    /// Claude wrote a reply from rough words.
    Drafted {
        /// The item it belongs to.
        item_id: i64,
        /// The rough words.
        wish: String,
        /// The newest message that Claude knew.
        newest: Timestamp,
        /// The reply.
        result: Result<String>,
    },
    /// Claude answered a question about the inbox.
    Answered {
        /// When it was asked, see [`Asked`](super::app::Asked).
        asked_at: Instant,
        /// The answer.
        result: Result<Answer>,
    },
    /// A page about usage or a month is ready.
    Counted(Result<Counted>),
    /// Claude looked at how the person writes.
    Learned(Result<Vec<String>>),
    /// A background session started, or not.
    Prepared {
        /// The item it belongs to.
        item_id: i64,
        /// Whether it worked.
        result: Result<()>,
    },
    /// Every Claude Code session on this machine.
    Sessions(Vec<ListedSession>),
}

/// How long a run gets to stop when the inbox closes.
const STOP_WITHIN: Duration = Duration::from_secs(1);

/// Starts jobs.
#[derive(Debug)]
pub struct Jobs {
    reports: Sender<JobReport>,
    /// Stops the replies that Claude is writing.
    cancel_drafts: Cancel,
    /// Stops the answer that Claude is writing.
    cancel_question: Cancel,
    /// Checks and drafts, which end early when the inbox closes.
    stoppable: Vec<JoinHandle<()>>,
}

impl Jobs {
    /// Sends every report to this channel.
    pub fn new(reports: Sender<JobReport>) -> Self {
        Self {
            reports,
            cancel_drafts: Cancel::default(),
            cancel_question: Cancel::default(),
            stoppable: Vec::new(),
        }
    }

    /// Stops what Claude is writing, and waits a moment until every run that was asked to
    /// stop has ended. A reply on its way is left alone.
    pub fn stop(&self) {
        self.cancel_drafts.cancel();
        self.stop_asking();
        let deadline = Instant::now() + STOP_WITHIN;
        while self.stoppable.iter().any(|job| !job.is_finished()) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// Checks the apps.
    pub fn check(&mut self, workspace: &Workspace, trigger: Trigger, cancel: Cancel) -> Result<()> {
        let reports = self.reports.clone();
        let job = self.spawn(workspace, move |workspace| {
            let result = engine::check(workspace, trigger, &cancel, &mut |doing| {
                let _ = reports.send(JobReport::CheckProgress(doing));
            });
            JobReport::Checked(result)
        })?;
        self.stoppable.push(job);
        Ok(())
    }

    /// Posts a reply that the person confirmed.
    pub fn send(
        &self,
        workspace: &Workspace,
        item: Item,
        reply: OutgoingReply,
        text: String,
        then: SendChoice,
    ) -> Result<()> {
        self.spawn(workspace, move |workspace| {
            let title = format!("Sending the reply to {}", item.short_name());
            let recorder = Recorder::start(&workspace.store, &title);
            let result = workspace
                .connector_of(&item)
                .ok_or_else(|| Error::other(format!("No connector for {}", item.source)))
                .and_then(|connector| {
                    // Read again, because somebody may have turned it off while this inbox is open.
                    if Config::load(&workspace.paths.config_file())?.send {
                        Ok(connector)
                    } else {
                        Err(Error::other("Sending is off in config.toml. Nothing was posted"))
                    }
                })
                .and_then(|connector| workspace.claude.send(connector, &reply));
            recorder.finish(&result, |()| "Posted".into());
            JobReport::Sent { item_id: item.id, text, then, newest: item.newest(), result }
        })
        .map(drop)
    }

    /// Lets Claude write a reply from rough words.
    pub fn draft(&mut self, workspace: &Workspace, item: Item, wish: String) -> Result<()> {
        let cancel = self.cancel_drafts.clone();
        let job = self.spawn(workspace, move |workspace| {
            let title = format!("Writing a reply for {}", item.short_name());
            let recorder = Recorder::start(&workspace.store, &title);
            let result = workspace.claude.draft(&item, &wish, &cancel);
            recorder.finish(&result, |_| "The reply is written. It is not sent".into());
            JobReport::Drafted { item_id: item.id, newest: item.newest(), result, wish }
        })?;
        self.stoppable.push(job);
        Ok(())
    }

    /// Lets Claude answer a question about these items. Only one runs at a time.
    pub fn ask(
        &mut self,
        workspace: &Workspace,
        items: Vec<Item>,
        question: String,
        asked_at: Instant,
        before: Option<(String, String)>,
    ) -> Result<()> {
        self.stop_asking();
        self.cancel_question = Cancel::default();
        let cancel = self.cancel_question.clone();
        let job = self.spawn(workspace, move |workspace| {
            let recorder = Recorder::start(&workspace.store, &asked(&question, items.len()));
            let result = workspace.claude.ask(&items, &question, before.as_ref(), &cancel);
            recorder.finish(&result, |_| "Answered".into());
            JobReport::Answered { asked_at, result }
        })?;
        self.stoppable.push(job);
        Ok(())
    }

    /// Stops the question that Claude is answering.
    pub fn stop_asking(&self) {
        self.cancel_question.cancel();
    }

    /// Lets Claude describe how these messages are written.
    pub fn learn_style(&mut self, workspace: &Workspace, messages: Vec<String>) -> Result<()> {
        let cancel = self.cancel_drafts.clone();
        let job = self.spawn(workspace, move |workspace| {
            let title = format!("Looking at {} messages of yours", messages.len());
            let recorder = Recorder::start(&workspace.store, &title);
            let result = workspace.claude.learn_style(&messages, &cancel);
            recorder.finish(&result, |_| "Nothing is kept before you say so".into());
            JobReport::Learned(result)
        })?;
        self.stoppable.push(job);
        Ok(())
    }

    /// Counts the tokens of the last days.
    pub fn count_usage(&self, workspace: &Workspace) -> Result<()> {
        let count = |workspace: &Workspace| {
            JobReport::Counted(usage_report(workspace, USAGE_DAYS).map(Counted::Usage))
        };
        self.spawn(workspace, count).map(drop)
    }

    /// Puts a month together.
    pub fn count_month(
        &self,
        workspace: &Workspace,
        view: RecapView,
        tab: Option<String>,
    ) -> Result<()> {
        let count = move |workspace: &Workspace| {
            JobReport::Counted(
                recap_text(workspace, view.month, tab.as_deref(), view.is_for_others)
                    .map(|text| Counted::Recap(view, text)),
            )
        };
        self.spawn(workspace, count).map(drop)
    }

    /// Starts a session in the background.
    pub fn prepare(&self, workspace: &Workspace, item: Item, options: LaunchOptions) -> Result<()> {
        self.spawn(workspace, move |workspace| JobReport::Prepared {
            item_id: item.id,
            result: workspace.sessions().prepare(&item, &options),
        })
        .map(drop)
    }

    /// Lists every session on this machine. Without an agent view, the list is empty.
    pub fn list_sessions(&self, workspace: &Workspace) -> Result<()> {
        self.spawn(workspace, |workspace| {
            JobReport::Sessions(workspace.claude.sessions().unwrap_or_default())
        })
        .map(drop)
    }

    fn spawn(
        &self,
        workspace: &Workspace,
        job: impl FnOnce(&Workspace) -> JobReport + Send + 'static,
    ) -> Result<JoinHandle<()>> {
        let workspace = workspace.for_thread()?;
        let reports = self.reports.clone();
        Ok(thread::spawn(move || {
            // The inbox may have been closed in the meantime.
            let _ = reports.send(job(&workspace));
        }))
    }
}
