//! Runs one check and puts what it found into the inbox.

use std::time::Instant;

use jiff::{SignedDuration, Timestamp, ZonedDateTime};

use super::recorder::Recorder;
use super::try_lock;
use crate::claude::{
    Cancel, CheckOutcome, CheckRequest, Doing, Finding, Progress, RecheckRequest, Source,
    SourceHealth, Verdict,
};
use crate::config::is_finished;
use crate::error::{Error, Result};
use crate::inbox::{Change, CheckRecord, Item, LogKind, SourceRecord, State};
use crate::text;
use crate::workspace::Workspace;

/// Each check looks a little further back than it has to, because apps can be late.
const OVERLAP: SignedDuration = SignedDuration::from_mins(5);

/// Known items that go into the prompt. More would only cost.
const MAX_KNOWN: usize = 60;

/// Items that one check looks at again when somebody waits for it, and when nobody does.
const RECHECK_FOR_PERSON: usize = 25;
const RECHECK_ALONE: usize = 10;

/// An item that was seen this recently is not looked at again, with and without a person.
const FRESH_FOR_PERSON: SignedDuration = SignedDuration::from_mins(2);
const FRESH_ALONE: SignedDuration = SignedDuration::from_hours(2);

/// How long a check still looks whether a finished task was opened again.
const MAY_REOPEN: SignedDuration = SignedDuration::from_hours(24 * 7);

/// A second look with less money than this would only be stopped.
const LEAST_USD: f64 = 0.02;

/// Longest reason why an item is finished, and longest status.
const MAX_REASON_CHARS: usize = 80;
const MAX_STATUS_CHARS: usize = 40;

/// Who asked for a check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trigger {
    /// The person, for everything.
    Person,
    /// The person, for one item only.
    Item(i64),
    /// The timer or the doorbell.
    Automatic,
    /// `couplet morning`. It looks as far as one that the person starts.
    Morning,
}

/// What a check did to the inbox.
#[derive(Debug, Default)]
pub struct CheckReport {
    /// Items that need the person, and are new or have a new message.
    pub needs_you: Vec<Item>,
    /// How many are new or different, whether they need the person or not.
    pub changed: usize,
    /// Items that were finished in the other app.
    pub finished: Vec<Item>,
    /// How each connector did.
    pub health: Vec<SourceHealth>,
    /// Why an item could not be saved.
    pub trouble: Option<String>,
}

impl CheckReport {
    /// The result in one line.
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();
        match self.needs_you.len() {
            0 => {}
            1 => parts.push(format!("{} needs you", self.needs_you[0].short_name())),
            count => parts.push(format!("{count} items need you")),
        }
        let others = self.changed - self.needs_you.len();
        if others > 0 {
            parts.push(format!("{others} more changed, without work for you"));
        }
        match self.finished.as_slice() {
            [] => {}
            [item] => parts.push(format!("Finished elsewhere: {}", item.short_name())),
            [first, second] => parts.push(format!(
                "Finished elsewhere: {} and {}",
                first.short_name(),
                second.short_name()
            )),
            many => parts.push(format!(
                "Finished elsewhere: {} and {} more, see Done",
                many[0].short_name(),
                many.len() - 1
            )),
        }
        if parts.is_empty() { "Nothing new".into() } else { parts.join(". ") }
    }

    /// The first thing that did not work, as a sentence.
    pub fn problem(&self) -> Option<&str> {
        self.health.iter().find_map(|source| source.problem.as_deref()).or(self.trouble.as_deref())
    }
}

/// Reads the connectors and updates the inbox.
pub fn check(
    workspace: &Workspace,
    trigger: Trigger,
    cancel: &Cancel,
    on_progress: Progress<'_>,
) -> Result<CheckReport> {
    let _lock = try_lock(&workspace.paths.check_lock())?.ok_or(Error::CheckRunning)?;
    let now = ZonedDateTime::now();
    let started = Instant::now();
    let title = match trigger {
        Trigger::Item(id) => match workspace.store.item(id)? {
            Some(item) => format!("Reading {} again", item.short_name()),
            None => "Reading an item again".into(),
        },
        Trigger::Person => "Check".into(),
        Trigger::Automatic => "Automatic check".into(),
        Trigger::Morning => "Morning check".into(),
    };
    let mut recorder = Recorder::start(&workspace.store, &title);
    let result = look(workspace, trigger, &now, cancel, &mut |doing| {
        recorder.note(&doing);
        on_progress(doing);
    });
    recorder.finish(&result, |(report, _)| match report.problem() {
        Some(problem) => format!("{}. {problem}", report.summary()),
        None => report.summary(),
    });
    workspace.store.record_check(&CheckRecord {
        at: now.timestamp(),
        // One item that was read again, or a check that was stopped, says nothing about
        // how fresh the inbox is.
        // Without an app there is nothing to read, and that is over once one is on.
        is_whole: !matches!(trigger, Trigger::Item(_))
            && !matches!(result, Err(Error::Cancelled))
            && !workspace.connectors.is_empty(),
        automatic: matches!(trigger, Trigger::Automatic | Trigger::Morning),
        seconds: started.elapsed().as_secs_f64(),
        cost_usd: match &result {
            Ok((_, cost_usd)) => *cost_usd,
            Err(Error::OverBudget) => workspace.config.claude.max_usd_per_check,
            Err(_) => 0.0,
        },
        error: result.as_ref().err().map(ToString::to_string),
    })?;
    result.map(|(report, _)| report)
}

/// Looks for what is new, and then whether the rest is still open. Returns the estimated
/// cost too.
fn look(
    workspace: &Workspace,
    trigger: Trigger,
    now: &ZonedDateTime,
    cancel: &Cancel,
    on_progress: Progress<'_>,
) -> Result<(CheckReport, f64)> {
    let budget = workspace.config.claude.max_usd_per_check;
    if let Trigger::Item(id) = trigger {
        on_progress(Doing::Items(vec![id]));
    }
    let mut outcome = read(workspace, trigger, now, budget, &[], cancel, on_progress)?;
    let renamed = learn_names(workspace, &outcome.health)?;
    let workspace = &workspace.for_thread()?;
    if !renamed.is_empty() && budget - outcome.cost_usd >= LEAST_USD {
        let left = budget - outcome.cost_usd;
        on_progress(Doing::Phase("Reading an app that has another name here".into()));
        // What was found before stays when this fails, and the next check reads the rest.
        if let Ok(rest) = read(workspace, trigger, now, left, &renamed, cancel, on_progress) {
            outcome.add(rest);
        }
    }
    let mut cost_usd = outcome.cost_usd;
    let mut report = save(workspace, outcome, trigger, now.timestamp(), on_progress)?;
    if matches!(trigger, Trigger::Item(_)) {
        return Ok((report, cost_usd));
    }

    // What is new is on the screen by now, so nobody waits for the second look.
    let items = to_recheck(workspace, trigger, &report, now.timestamp())?;
    if items.is_empty() {
        return Ok((report, cost_usd));
    }
    if budget - cost_usd < LEAST_USD {
        report.trouble = Some(
            "Older items were not looked at again, because this check used up \
             claude.max_usd_per_check"
                .into(),
        );
        return Ok((report, cost_usd));
    }
    on_progress(Doing::Phase(match items.len() {
        1 => "Looking whether 1 older item is still open".into(),
        count => format!("Looking whether {count} older items are still open"),
    }));
    on_progress(Doing::Items(items.iter().map(|item| item.id).collect()));
    let of_items = |name: &str| items.iter().any(|item| item.source == name);
    let request = RecheckRequest {
        connectors: workspace.connectors.iter().filter(|it| of_items(&it.name)).collect(),
        items: &items,
        finished: &workspace.config.check.finished,
        now,
        max_usd: budget - cost_usd,
    };
    let result = workspace.claude.recheck(&request, cancel, on_progress);
    // One that cannot be read must not stand in front of the others every time. When Claude
    // itself failed, the items are not the reason, and the next check asks again.
    if matches!(result, Ok(_) | Err(Error::OverBudget | Error::TimedOut(_))) {
        for item in &items {
            workspace.store.change(item.id, |item| item.tried_at = Some(now.timestamp()))?;
        }
    }
    match result {
        Ok((verdicts, cost)) => {
            cost_usd += cost;
            for verdict in &verdicts {
                settle(workspace, verdict, now.timestamp(), &mut report, on_progress)?;
            }
        }
        // What was found before that stays.
        Err(Error::Cancelled) => {
            report.trouble = Some("Stopped before the older items were looked at again".into());
        }
        Err(error) => {
            if matches!(error, Error::OverBudget) {
                cost_usd = budget;
            }
            report.trouble = Some(format!("Older items were not looked at again: {error}"));
        }
    }
    Ok((report, cost_usd))
}

/// The items that nobody looked at for the longest time: open ones, and then those that were
/// finished lately, because a task can be opened again.
fn to_recheck(
    workspace: &Workspace,
    trigger: Trigger,
    report: &CheckReport,
    now: Timestamp,
) -> Result<Vec<Item>> {
    let (limit, fresh) = match trigger {
        Trigger::Automatic => (RECHECK_ALONE, FRESH_ALONE),
        Trigger::Person | Trigger::Morning | Trigger::Item(_) => {
            (RECHECK_FOR_PERSON, FRESH_FOR_PERSON)
        }
    };
    let is_broken = |item: &Item| {
        report.health.iter().any(|source| source.source == item.source && source.problem.is_some())
    };
    let is_wanted = |item: &Item| match item.state {
        State::Done { at } => {
            let is_over = was_over(item, &workspace.config.check.finished);
            is_over && !item.status.is_empty() && now.duration_since(at) < MAY_REOPEN
        }
        _ => !item.stays_open,
    };
    let last_look = |item: &Item| item.seen_at.max(item.tried_at);
    let mut items = workspace.store.items()?;
    items.retain(|item| {
        is_wanted(item)
            && !item.is_muted
            && workspace.connector_of(item).is_some()
            && !is_broken(item)
            && last_look(item).is_none_or(|at| now.duration_since(at) > fresh)
    });
    items.sort_by_key(|item| (item.is_done(), last_look(item)));
    items.truncate(limit);
    Ok(items)
}

/// Asks Claude.
///
/// With names in `only`, it reads just these.
fn read(
    workspace: &Workspace,
    trigger: Trigger,
    now: &ZonedDateTime,
    max_usd: f64,
    only: &[String],
    cancel: &Cancel,
    on_progress: Progress<'_>,
) -> Result<CheckOutcome> {
    let focus = match trigger {
        Trigger::Item(id) => workspace.store.item(id)?,
        Trigger::Person | Trigger::Automatic | Trigger::Morning => None,
    };
    let records = workspace.store.sources()?;
    let first_look =
        SignedDuration::from_hours(24 * i64::from(workspace.config.check.first_check_days));
    let sources = workspace
        .connectors
        .iter()
        .filter(|connector| focus.as_ref().is_none_or(|item| item.source == connector.name))
        .filter(|connector| only.is_empty() || only.contains(&connector.name))
        .map(|connector| {
            let read_until = records
                .iter()
                .find(|record| record.name == connector.name)
                .and_then(|record| record.read_until);
            Source {
                connector,
                since: read_until.map_or(now.timestamp() - first_look, |until| until - OVERLAP),
            }
        })
        .collect();
    let mut known = workspace.store.items()?;
    known.retain(|item| !item.is_done());
    known.sort_by_key(|item| std::cmp::Reverse(item.active_at));
    known.truncate(MAX_KNOWN);
    let request = CheckRequest {
        sources,
        now: now.clone(),
        known: if focus.is_some() { &[] } else { &known },
        finished: &workspace.config.check.finished,
        focus: focus.as_ref(),
        max_usd,
    };
    workspace.claude.check(&request, cancel, on_progress)
}

/// Remembers the servers that have another name on this machine, and says whose they are.
fn learn_names(workspace: &Workspace, health: &[SourceHealth]) -> Result<Vec<String>> {
    let mut renamed = Vec::new();
    for source in health {
        let connector = workspace.connectors.iter().find(|it| it.name == source.source);
        if let (Some(connector), Some(name)) = (connector, &source.goes_by) {
            workspace.remember_server(connector, name)?;
            renamed.push(source.source.clone());
        }
    }
    Ok(renamed)
}

/// Puts what was found into the inbox.
fn save(
    workspace: &Workspace,
    outcome: CheckOutcome,
    trigger: Trigger,
    now: Timestamp,
    on_progress: Progress<'_>,
) -> Result<CheckReport> {
    let store = &workspace.store;
    let over = &workspace.config.check.finished;
    let mut report = CheckReport::default();
    for Finding { item, finished } in outcome.findings {
        let known = store.find(&item.source, &item.external_id)?;
        let is_open_in_app = finished.is_none();
        if let Some(reason) = finished
            && !known.as_ref().is_some_and(Item::is_kept_open)
        {
            if known.is_none() {
                let left_out = format!("Left out {}: {reason}", item.short_name());
                on_progress(Doing::Result(left_out));
            }
            let Item { source, external_id: id, status, .. } = item;
            let verdict = Verdict { source, id, status, finished: true, reason };
            settle(workspace, &verdict, now, &mut report, on_progress)?;
            continue;
        }
        // One item that cannot be saved must not hold up all the others.
        let (mut item, mut change) = match store.merge(item) {
            Ok(merged) => merged,
            Err(error) => {
                report.trouble = Some(error.to_string());
                continue;
            }
        };
        if item.is_done()
            && known.as_ref().is_some_and(|known| is_open_again(known, &item.status, over))
            && let Some(open) = store.change(item.id, Item::open_again_in_app)?
        {
            (item, change) = (open, Change::Reopened);
        } else if item.is_kept_open()
            && is_open_in_app
            && known.is_some_and(|known| known.has_new_status(&item.status))
        {
            // The app agrees with the person again, so the next time it is finished counts.
            store.change(item.id, |item| item.stays_open = false)?;
        }
        report.changed += usize::from(change != Change::Unchanged);
        let is_news = matches!(change, Change::New | Change::Reopened | Change::News);
        if is_news && item.needs_action() {
            report.needs_you.push(item);
        }
    }

    for resolved in &outcome.resolved {
        let verdict = Verdict { finished: true, ..resolved.clone() };
        settle(workspace, &verdict, now, &mut report, on_progress)?;
    }

    // Looking at one item says nothing about the rest of its app.
    if !matches!(trigger, Trigger::Item(_)) {
        for source in &outcome.health {
            store.record_source(&SourceRecord {
                name: source.source.clone(),
                read_until: source.problem.is_none().then_some(now),
                problem: source.problem.clone(),
            })?;
        }
    }
    report.health = outcome.health;
    Ok(report)
}

/// Whether an item was finished in its app too, at the last look.
fn was_over(item: &Item, finished: &[String]) -> bool {
    item.is_over_in_app || is_finished(&item.status, finished)
}

/// Whether a finished item got a status that is no finished one any more. What the person
/// finished while it was open in its app is not opened again.
fn is_open_again(known: &Item, status: &str, finished: &[String]) -> bool {
    known.is_done()
        && !known.is_muted
        && was_over(known, finished)
        && known.has_new_status(status)
        && !is_finished(status, finished)
}

/// Closes a known item that is finished in its app, brings back one that was opened again
/// there, or notes that nothing changed.
fn settle(
    workspace: &Workspace,
    verdict: &Verdict,
    now: Timestamp,
    report: &mut CheckReport,
    on_progress: Progress<'_>,
) -> Result<()> {
    let store = &workspace.store;
    let Some(item) = store.find(&verdict.source, &verdict.id)? else {
        return Ok(());
    };
    if item.is_kept_open() {
        return Ok(());
    }
    let status = text::truncate(&text::single_line(&verdict.status), MAX_STATUS_CHARS);
    let over = &workspace.config.check.finished;
    let is_over =
        verdict.finished || (is_finished(&status, over) && item.open_question().is_none());
    let see = |item: &mut Item| {
        item.seen_at = Some(now);
        item.is_over_in_app = is_over;
        if !status.is_empty() {
            item.status.clone_from(&status);
        }
    };
    match (item.is_done(), is_over) {
        (false, true) => {}
        (true, false) if is_open_again(&item, &status, over) => {
            on_progress(Doing::Result(format!("Open again {}: {status}", item.short_name())));
            let item = store.change(item.id, |item| {
                see(item);
                item.open_again_in_app();
            })?;
            report.changed += 1;
            report.needs_you.extend(item.filter(Item::needs_action));
            return Ok(());
        }
        // The person finished it, and what the app says is no reason to ask again.
        (true, false) => return Ok(()),
        (false, false) | (true, true) => return store.change(item.id, see).map(drop),
    }
    let note = match text::truncate(&text::single_line(&verdict.reason), MAX_REASON_CHARS) {
        reason if reason.is_empty() => format!("Its status is {status}"),
        reason => reason,
    };
    on_progress(Doing::Result(format!("Finished {}: {note}", item.short_name())));
    report.finished.extend(store.change_and_log(item.id, &[LogKind::Closed], |item| {
        see(item);
        item.state = State::Done { at: now };
        item.note = note;
    })?);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inbox::{Kind, Message};
    use crate::paths::Paths;

    const NOW: Timestamp = Timestamp::UNIX_EPOCH;

    /// An inbox in a folder that goes away, with these items.
    fn workspace(ids: &[&str]) -> (tempfile::TempDir, Workspace) {
        let dir = tempfile::tempdir().expect("a folder");
        let paths = Paths::inside(dir.path());
        std::fs::write(paths.config_file(), "[check]\nsources = ['clickup']").expect("settings");
        let workspace = Workspace::open(paths).expect("a workspace");
        for id in ids {
            workspace.store.merge(task(id)).expect("merge");
        }
        (dir, workspace)
    }

    fn task(id: &str) -> Item {
        Item::new("clickup", id, format!("Task {id}"), Kind::Assigned, NOW)
    }

    fn find(workspace: &Workspace, id: &str) -> Option<Item> {
        workspace.store.find("clickup", id).expect("query")
    }

    fn verdict(id: &str, status: &str, finished: bool) -> Verdict {
        let reason = if finished { "Sam closed it".into() } else { String::new() };
        Verdict { source: "clickup".into(), id: id.into(), status: status.into(), finished, reason }
    }

    fn settled(workspace: &Workspace, verdict: &Verdict) -> usize {
        let mut report = CheckReport::default();
        settle(workspace, verdict, NOW, &mut report, &mut |_| {}).expect("settle");
        report.finished.len()
    }

    #[test]
    fn a_task_that_is_over_leaves_the_inbox() {
        let (_dir, workspace) = workspace(&["said", "deployed", "open"]);
        assert_eq!(settled(&workspace, &verdict("said", "", true)), 1);
        assert_eq!(settled(&workspace, &verdict("deployed", "Deployed", false)), 1);
        assert_eq!(settled(&workspace, &verdict("open", "in review", false)), 0);
        assert_eq!(settled(&workspace, &verdict("unknown", "", true)), 0);
        assert_eq!(find(&workspace, "said").expect("item").note, "Sam closed it");
        assert!(find(&workspace, "deployed").expect("item").is_done());
        let open = find(&workspace, "open").expect("item");
        assert_eq!((open.status.as_str(), open.seen_at), ("in review", Some(NOW)));
    }

    #[test]
    fn a_question_about_a_deployed_task_keeps_it() {
        let (_dir, workspace) = workspace(&[]);
        let question = Message {
            from: "Sam".into(),
            at: NOW,
            text: "It is broken again?".into(),
            mine: false,
            asks_me: true,
        };
        workspace.store.merge(Item { messages: vec![question], ..task("1") }).expect("merge");
        assert_eq!(settled(&workspace, &verdict("1", "deployed", false)), 0);
        assert_eq!(settled(&workspace, &verdict("1", "deployed", true)), 1, "Claude read more");
    }

    #[test]
    fn what_the_person_took_back_stays() {
        let (_dir, workspace) = workspace(&["1"]);
        let id = find(&workspace, "1").expect("item").id;
        workspace.store.change(id, |item| item.stays_open = true).expect("change");
        assert_eq!(settled(&workspace, &verdict("1", "deployed", true)), 0);
        let later = NOW + SignedDuration::from_hours(9);
        let again = to_recheck(&workspace, Trigger::Person, &CheckReport::default(), later);
        assert!(again.expect("items").is_empty());
    }

    #[test]
    fn a_task_that_was_opened_again_comes_back() {
        let (_dir, workspace) = workspace(&["app", "person"]);
        let id = |name| find(&workspace, name).expect("item").id;
        let done = |item: &mut Item| item.state = State::Done { at: NOW };
        workspace.store.change(id("person"), done).expect("change");
        settled(&workspace, &verdict("app", "deployed", true));
        settled(&workspace, &verdict("person", "in progress", false));
        assert!(find(&workspace, "person").expect("item").is_done());

        let later = NOW + SignedDuration::from_hours(9);
        let due = to_recheck(&workspace, Trigger::Person, &CheckReport::default(), later);
        let due: Vec<_> = due.expect("items").into_iter().map(|item| item.external_id).collect();
        assert_eq!(due, ["app"], "what the person finished is left alone");

        let mut report = CheckReport::default();
        let open = verdict("app", "in progress", false);
        settle(&workspace, &open, later, &mut report, &mut |_| {}).expect("settle");
        let item = find(&workspace, "app").expect("item");
        assert_eq!((item.state, report.needs_you.len()), (State::Open, 1));
        assert_eq!(item.note, "Open again, its status is in progress");
        assert_eq!(report.summary(), "\"Task app\" needs you");
        assert_eq!(
            settled(&workspace, &verdict("app", "deployed", true)),
            1,
            "and it can go again"
        );
    }

    #[test]
    fn what_opens_a_finished_task_again() {
        let finished = ["deployed".to_owned(), "closed".to_owned()];
        let done = |status: &str, is_over_in_app| Item {
            state: State::Done { at: NOW },
            status: status.into(),
            is_over_in_app,
            ..task("a")
        };
        let opens = |known: &Item, status: &str| is_open_again(known, status, &finished);
        assert!(opens(&done("deployed", true), "in progress"));
        assert!(opens(&done("deployed", false), "in progress"), "the person finished it too");
        assert!(opens(&done("shipped to all", true), "in progress"), "Claude said it is over");
        assert!(!opens(&done("in review", false), "in progress"), "it was never over in its app");
        for status in ["Deployed", "closed", ""] {
            assert!(!opens(&done("deployed", true), status), "{status:?}");
        }
        assert!(!opens(&Item { state: State::Open, ..done("deployed", true) }, "in progress"));
    }

    #[test]
    fn a_task_that_was_brought_back_and_finished_again_can_still_come_back() {
        let look = |workspace: &Workspace, status: &str| {
            settled(workspace, &verdict("a", status, status == "deployed"));
        };
        let find_again = |workspace: &Workspace, status: &str| {
            let item = Item { status: status.into(), ..task("a") };
            let findings = vec![Finding { item, finished: None }];
            let outcome = CheckOutcome { findings, ..CheckOutcome::default() };
            save(workspace, outcome, Trigger::Person, NOW, &mut |_| {}).expect("save");
        };
        for open_again in [look as fn(&Workspace, &str), find_again] {
            let (_dir, workspace) = workspace(&["a"]);
            settled(&workspace, &verdict("a", "deployed", true));
            let id = find(&workspace, "a").expect("item").id;
            // `d` brings it back, and `d` finishes it once more.
            let again = |item: &mut Item| {
                item.stays_open = true;
                item.is_over_in_app = false;
            };
            workspace.store.change(id, again).expect("change");
            open_again(&workspace, "in progress");
            let item = find(&workspace, "a").expect("item");
            assert_eq!((item.state, item.stays_open), (State::Open, false));
        }
    }

    #[test]
    fn items_that_cannot_be_read_wait_behind_the_others() {
        let (_dir, workspace) = workspace(&["gone", "fine"]);
        let gone = find(&workspace, "gone").expect("item").id;
        workspace.store.change(gone, |item| item.tried_at = Some(NOW)).expect("change");
        let later = NOW + SignedDuration::from_hours(9);
        let due = to_recheck(&workspace, Trigger::Automatic, &CheckReport::default(), later);
        let due: Vec<_> = due.expect("items").into_iter().map(|item| item.external_id).collect();
        assert_eq!(due, ["fine", "gone"]);
        let soon = NOW + SignedDuration::from_mins(1);
        let due = to_recheck(&workspace, Trigger::Person, &CheckReport::default(), soon);
        assert_eq!(due.expect("items").len(), 1);
    }

    #[test]
    fn a_finished_finding_never_becomes_an_item() {
        let (_dir, workspace) = workspace(&["known"]);
        let finding = |id| Finding { item: task(id), finished: Some("Deployed".into()) };
        let outcome =
            CheckOutcome { findings: vec![finding("new"), finding("known")], ..Default::default() };
        let mut said = Vec::new();
        let report = save(&workspace, outcome, Trigger::Person, NOW, &mut |doing| said.push(doing));
        let report = report.expect("save");
        assert_eq!((report.changed, report.finished.len()), (0, 1));
        assert_eq!(find(&workspace, "new"), None);
        assert_eq!(said[0], Doing::Result("Left out \"Task new\": Deployed".into()));
    }

    #[test]
    fn the_longest_unseen_items_come_first() {
        let ids: Vec<_> = (0..40).map(|id| id.to_string()).collect();
        let (_dir, workspace) = workspace(&ids.iter().map(String::as_str).collect::<Vec<_>>());
        let hours = |hours| NOW + SignedDuration::from_hours(hours);
        for (id, seen) in [("3", hours(8)), ("4", hours(1))] {
            let id = find(&workspace, id).expect("item").id;
            workspace.store.change(id, |item| item.seen_at = Some(seen)).expect("change");
        }
        let due = |trigger| {
            let report = CheckReport::default();
            to_recheck(&workspace, trigger, &report, hours(8)).expect("items")
        };
        assert_eq!(due(Trigger::Person).len(), RECHECK_FOR_PERSON);
        assert_eq!(due(Trigger::Automatic).len(), RECHECK_ALONE);
        assert!(due(Trigger::Person).iter().all(|item| item.seen_at.is_none()));
    }
}
