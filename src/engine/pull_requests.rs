//! Follows linked pull requests through the GitHub CLI, when it is installed.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use jiff::Timestamp;
use serde::Deserialize;

use crate::error::Result;
use crate::inbox::{Item, LogKind, PullRequest, PullState, State};
use crate::process::{find_program, output_within};
use crate::text;
use crate::workspace::Workspace;

/// Pull requests asked about in one round.
const MAX_PER_ROUND: usize = 20;

/// Items whose own folder is looked at in one round.
const MAX_FOLDERS_PER_ROUND: usize = 20;

/// How long one answer may take.
const LIMIT: Duration = Duration::from_secs(15);

/// The fields of `gh pr view --json` that are used.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct View {
    url: String,
    title: String,
    state: String,
    is_draft: bool,
    review_decision: String,
    status_check_rollup: Vec<Check>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Check {
    /// Result of a check run.
    conclusion: String,
    /// Result of an older commit status.
    state: String,
}

/// Remembers where the last round ended.
#[derive(Debug, Default)]
pub(super) struct PullRequests {
    next: usize,
    next_folder: usize,
}

impl PullRequests {
    /// Asks about the open pull requests, a few at a time, and returns the items that need
    /// the person because of the answers.
    pub(super) fn refresh(&mut self, workspace: &Workspace) -> Result<Vec<Item>> {
        if find_program("gh").is_none() {
            return Ok(Vec::new());
        }
        let mut items = workspace.store.items()?;
        items.retain(|item| !item.is_done());
        let start = self.next_folder % items.len().max(1);
        self.next_folder = start + MAX_FOLDERS_PER_ROUND;
        for item in items.iter_mut().skip(start).take(MAX_FOLDERS_PER_ROUND) {
            if let Some(pull) = find_new(item) {
                let changed =
                    workspace.store.change(item.id, |item| item.pull_requests.push(pull))?;
                *item = changed.unwrap_or_else(|| item.clone());
            }
        }

        let mut open: Vec<_> = items
            .iter()
            .flat_map(|item| item.pull_requests.iter().map(move |pull| (item.id, pull)))
            .filter(|(_, pull)| !matches!(pull.state, PullState::Merged | PullState::Closed))
            .collect();
        if open.is_empty() {
            return Ok(Vec::new());
        }
        let start = self.next % open.len();
        open.rotate_left(start);
        open.truncate(MAX_PER_ROUND);
        self.next = start + open.len();

        let mut woke = Vec::new();
        for (item_id, pull) in open {
            let is_different =
                |fresh: &PullRequest| (&fresh.title, fresh.state) != (&pull.title, pull.state);
            if let Some(fresh) = ask(&pull.url, None).filter(is_different) {
                woke.extend(save(workspace, item_id, pull, &fresh)?);
            }
        }
        Ok(woke)
    }
}

/// Finds the pull request that a session opened from its own worktree. In a shared
/// folder, the branch could belong to anything.
fn find_new(item: &Item) -> Option<PullRequest> {
    let session = item.session.as_ref()?;
    let folder = session.worktree_folder().filter(|folder| folder.is_dir())?;
    let pull = ask("", Some(&folder))?;
    let is_known = item.pull_requests.iter().any(|known| known.url == pull.url);
    (!is_known).then_some(pull)
}

/// Saves an answer. Returns the item when the answer is news.
fn save(
    workspace: &Workspace,
    item_id: i64,
    old: &PullRequest,
    fresh: &PullRequest,
) -> Result<Option<Item>> {
    let news = news(old, fresh);
    let is_merged = news.is_some() && fresh.state == PullState::Merged;
    let log: &[LogKind] = if is_merged { &[LogKind::Merged] } else { &[] };
    let item = workspace.store.change_and_log(item_id, log, |item| {
        if let Some(pull) = item.pull_requests.iter_mut().find(|pull| pull.url == fresh.url) {
            pull.clone_from(fresh);
            pull.moved_at = Some(Timestamp::now());
        }
        // It may have been finished since the list was read, and then it stays finished.
        if let Some(news) = news.as_ref().filter(|_| !item.is_done()) {
            item.note.clone_from(news);
            item.state = State::Open;
            item.unread = true;
        }
    })?;
    Ok(item.filter(|item| news.is_some() && !item.is_done()))
}

/// Asks GitHub about an address, or about the branch of a folder.
fn ask(url: &str, folder: Option<&Path>) -> Option<PullRequest> {
    let mut command = Command::new("gh");
    command.args(["pr", "view"]).env("GH_PROMPT_DISABLED", "1");
    match folder {
        Some(folder) => command.current_dir(folder),
        None => command.arg(url),
    };
    command.args(["--json", "url,title,state,isDraft,reviewDecision,statusCheckRollup"]);
    let output =
        output_within(&mut command, LIMIT).ok().filter(|output| output.status.success())?;
    let view: View = serde_json::from_slice(&output.stdout).ok()?;
    Some(PullRequest {
        state: view.pull_state(),
        title: text::single_line(&view.title),
        url: if url.is_empty() { view.url } else { url.to_owned() },
        moved_at: None,
    })
}

impl View {
    fn pull_state(&self) -> PullState {
        let is_failing = self.status_check_rollup.iter().any(|check| {
            let failed = ["FAILURE", "TIMED_OUT", "STARTUP_FAILURE", "ERROR"];
            failed.contains(&check.conclusion.as_str()) || failed.contains(&check.state.as_str())
        });
        match (self.state.as_str(), self.review_decision.as_str()) {
            ("MERGED", _) => PullState::Merged,
            ("CLOSED", _) => PullState::Closed,
            (_, "CHANGES_REQUESTED") => PullState::ChangesRequested,
            _ if is_failing => PullState::Failing,
            _ if self.is_draft => PullState::Draft,
            (_, "APPROVED") => PullState::Approved,
            _ => PullState::Open,
        }
    }
}

/// Changes that call for a next step. The first answer is not a change.
fn news(old: &PullRequest, new: &PullRequest) -> Option<String> {
    let label = new.label();
    match new.state {
        _ if old.state == PullState::Unknown => None,
        PullState::Merged => Some(format!("Pull request {label} was merged")),
        PullState::Approved => Some(format!("Pull request {label} was approved")),
        PullState::ChangesRequested => Some(format!("Pull request {label}: changes requested")),
        PullState::Failing => Some(format!("Pull request {label}: checks fail")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(json: &str) -> PullState {
        serde_json::from_str::<View>(json).expect("view").pull_state()
    }

    #[test]
    fn answers_of_gh_are_understood() {
        assert_eq!(state(r#"{"state":"MERGED","reviewDecision":"APPROVED"}"#), PullState::Merged);
        let failing = r#"{"state":"OPEN","statusCheckRollup":[
            {"__typename":"CheckRun","conclusion":"SUCCESS"},
            {"__typename":"StatusContext","state":"FAILURE"}]}"#;
        assert_eq!(state(failing), PullState::Failing);
        assert_eq!(state(r#"{"state":"OPEN","reviewDecision":"APPROVED"}"#), PullState::Approved);
        assert_eq!(state(r#"{"state":"OPEN","isDraft":true}"#), PullState::Draft);
    }

    #[test]
    fn the_first_answer_is_not_news() {
        let pull = |state| PullRequest {
            url: "https://github.com/a/b/pull/8".into(),
            state,
            ..PullRequest::default()
        };
        assert_eq!(news(&pull(PullState::Unknown), &pull(PullState::Merged)), None);
        assert_eq!(
            news(&pull(PullState::Open), &pull(PullState::Merged)).as_deref(),
            Some("Pull request #8 was merged")
        );
        assert_eq!(news(&pull(PullState::Failing), &pull(PullState::Open)), None);
    }
}
