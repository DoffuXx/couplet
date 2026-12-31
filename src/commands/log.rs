//! `couplet log`: what Claude did for the inbox, as plain lines.

use std::io::{self, Write};
use std::sync::atomic::Ordering;
use std::thread;

use jiff::tz::TimeZone;

use super::LOOK_EVERY;
use crate::cli::LogArgs;
use crate::error::Result;
use crate::inbox::{Activity, ActivityKind, SentReply};
use crate::process::end_signals;
use crate::workspace::Workspace;

/// Lines that are read again while it follows, because a call gets its end later.
const RECENT: usize = 200;

/// Prints the end of the log, and with `--follow` everything that comes after it.
pub fn log(workspace: &Workspace, args: &LogArgs) -> Result<()> {
    let is_ending = end_signals()?;
    let mut out = io::stdout().lock();
    if args.sent {
        let sent = workspace.store.sent(args.lines)?;
        for reply in &sent {
            writeln!(out, "{}", receipt(reply))?;
        }
        if sent.is_empty() {
            writeln!(out, "Nothing was sent yet")?;
        }
        return Ok(());
    }
    let mut last = 0;
    let mut lines = workspace.store.activity(args.lines)?;
    loop {
        for (id, line) in lines {
            // Its place is when it started, so nothing after it is printed before it ended.
            if id > last && args.follow && line.is_running() {
                break;
            }
            if id > last {
                writeln!(out, "{}", plain(&line))?;
                last = id;
            }
        }
        if !args.follow || is_ending.load(Ordering::Relaxed) {
            return Ok(());
        }
        thread::sleep(LOOK_EVERY);
        lines = workspace.store.activity(RECENT)?;
    }
}

/// A posted reply with everything that tells where it went.
pub fn receipt(reply: &SentReply) -> String {
    let at = reply.at.to_zoned_datetime(TimeZone::system()).strftime("%Y-%m-%d %H:%M:%S");
    let link = if reply.url.is_empty() { String::new() } else { format!("  {}", reply.url) };
    let text = match reply.text.as_str() {
        "" => "(you deleted the words)".into(),
        text => text.replace('\n', "\n    "),
    };
    format!("{at}  {}  {}{link}\n    {text}", reply.target, reply.address)
}

/// `17:42:13    ClickUp  filter tasks, assignees me  2.1s`
fn plain(line: &Activity) -> String {
    let at = line.at.to_zoned_datetime(TimeZone::system());
    if line.kind == ActivityKind::Start {
        return format!("{}  {}", at.strftime("%Y-%m-%d %H:%M:%S"), line.text);
    }
    let sign = match (line.kind, &line.problem) {
        (_, Some(_)) | (ActivityKind::Problem, _) => "!",
        (ActivityKind::Words, _) => "\"",
        (ActivityKind::Result, _) => "=",
        _ => " ",
    };
    let app = if line.app.is_empty() { String::new() } else { format!("{:<11} ", line.app) };
    let took = line.seconds.map(|seconds| format!("  {seconds:.1}s")).unwrap_or_default();
    let problem = line.problem.as_ref().map(|why| format!("  {why}")).unwrap_or_default();
    format!("{} {sign} {app}{}{took}{problem}", at.strftime("%H:%M:%S"), line.text)
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;

    use super::*;

    #[test]
    fn a_failed_call_says_why() {
        let line = Activity {
            at: Timestamp::UNIX_EPOCH,
            pid: 1,
            kind: ActivityKind::Call,
            app: "Slack".into(),
            text: "read thread".into(),
            seconds: Some(1.25),
            problem: Some("No access".into()),
        };
        assert!(plain(&line).ends_with(" ! Slack       read thread  1.2s  No access"));
    }
}
