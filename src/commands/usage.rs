//! `couplet usage`: how much Claude read and wrote, by day and by what it was for.

use std::io::{self, Write as _};

use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, ToSpan, ZonedDateTime};

use crate::cli::UsageArgs;
use crate::clock;
use crate::error::Result;
use crate::inbox::{RunKind, Tokens};
use crate::text::clip;
use crate::workspace::Workspace;

/// Days that are shown when nobody says how many.
pub const DAYS: u16 = 14;

/// Days that [`usual_costs`] looks at.
const USUAL_DAYS: i64 = 30;

/// Sessions that are named.
const MAX_SESSIONS: usize = 5;

/// What the tokens were for, in the order of the bars.
pub const PARTS: [&str; 5] = ["Checks", "Replies", "Questions", "Setup", "Sessions"];

/// What their bars are made of, so that nobody needs the colours, and a file keeps them too.
pub const FILLS: [&str; PARTS.len()] = ["█", "▓", "▒", "░", "▚"];

/// New tokens for each of [`PARTS`].
type Parts = [u64; PARTS.len()];

/// The place of the sessions in [`PARTS`]. The others are the kinds of runs.
const SESSIONS: usize = 4;

/// The usage of some days in a row.
#[derive(Debug, Clone, Default)]
pub struct UsageReport {
    /// Every day, and what was new for each of [`PARTS`].
    days: Vec<(Date, Parts)>,
    /// How often each part ran.
    counts: [usize; PARTS.len()],
    /// The items whose sessions used most.
    sessions: Vec<(String, u64)>,
    /// Everything together.
    total: Tokens,
    /// Claude Code's estimate for everything but the sessions.
    cost_usd: f64,
}

/// One line of the report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UsageLine {
    /// Words.
    Text(String),
    /// A title between the parts.
    Title(&'static str),
    /// A bar: its name, its pieces with the part of [`PARTS`] that they belong to, and words.
    Bar(String, Vec<(usize, usize)>, String),
}

impl UsageReport {
    /// Counts from the first day to the last one. Sessions are read from the files of Claude
    /// Code, which can take a moment.
    pub fn gather(workspace: &Workspace, first: Date, last: Date) -> Result<Self> {
        let zone = TimeZone::system();
        let day = |at: Timestamp| at.to_zoned_datetime(zone.clone()).date();
        let since = clock::start_of(first, &zone);
        let mut report = Self {
            days: first
                .series(1.day())
                .take_while(|day| *day <= last)
                .map(|it| (it, Parts::default()))
                .collect(),
            ..Self::default()
        };
        for run in workspace.store.runs_since(since)? {
            let part = RunKind::ALL.iter().position(|kind| *kind == run.kind).unwrap_or_default();
            if report.add(day(run.at), part, run.tokens) {
                report.counts[part] += 1;
                report.cost_usd += run.cost_usd;
            }
        }
        for item in workspace.store.items_with_session()? {
            let Some(session) = &item.session else { continue };
            let mut fresh = 0;
            for (at, tokens) in workspace.claude.session_tokens(&session.id, since) {
                if report.add(day(at), SESSIONS, tokens) {
                    fresh += tokens.fresh();
                }
            }
            if fresh > 0 {
                report.counts[SESSIONS] += 1;
                report.sessions.push((format!("{} {}", item.reference, item.title), fresh));
            }
        }
        report.sessions.sort_by_key(|(_, fresh)| std::cmp::Reverse(*fresh));
        Ok(report)
    }

    /// Adds to a day. Says whether that day is in the report.
    fn add(&mut self, day: Date, part: usize, tokens: Tokens) -> bool {
        let Some((_, parts)) = self.days.iter_mut().find(|(known, _)| *known == day) else {
            return false;
        };
        parts[part] += tokens.fresh();
        self.total += tokens;
        true
    }

    /// `1.2M new tokens, about $2.40`. Nothing when nothing was used.
    pub fn summary(&self) -> Option<String> {
        let fresh = Some(self.total.fresh()).filter(|fresh| *fresh > 0)?;
        // Claude Code says no price for sessions.
        let but = if self.counts[SESSIONS] > 0 { " without the sessions" } else { "" };
        Some(format!("{} new tokens, about ${:.2}{but}", short(fresh), self.cost_usd))
    }

    /// The report for a window with this many columns.
    pub fn lines(&self, width: usize) -> Vec<UsageLine> {
        let Some(summary) = self.summary() else {
            let text = "Nothing is counted yet. It starts with the next check";
            return vec![UsageLine::Text(text.into())];
        };
        let sum = |part: usize| self.days.iter().map(|(_, parts)| parts[part]).sum::<u64>();
        let parts: Vec<_> = (0..PARTS.len()).map(|part| (part, sum(part))).collect();
        let room = width.saturating_sub(44).clamp(8, 60);

        let mut lines = vec![UsageLine::Text(summary), UsageLine::Title("By day")];
        let most = self.days.iter().map(|(_, parts)| parts.iter().sum()).max().unwrap_or(0);
        // Days before the first use say nothing, and in a small window they are all there is.
        let used = self.days.iter().skip_while(|(_, parts)| parts.iter().all(|used| *used == 0));
        lines.extend(used.map(|(day, parts)| {
            let used: u64 = parts.iter().sum();
            let words = if used == 0 { String::new() } else { short(used) };
            UsageLine::Bar(day.strftime("%a %b %e").to_string(), bar(parts, most, room), words)
        }));

        lines.push(UsageLine::Title("By what it was for"));
        let most = parts.iter().map(|(_, used)| *used).max().unwrap_or(0);
        lines.extend(parts.into_iter().filter(|(_, used)| *used > 0).map(|(part, used)| {
            let mut pieces = Parts::default();
            pieces[part] = used;
            let what = if part == SESSIONS { "session" } else { "run" };
            let (count, end) = (self.counts[part], if self.counts[part] == 1 { "" } else { "s" });
            let each = match (part, count) {
                (SESSIONS, _) | (_, 0 | 1) => String::new(),
                (_, count) => format!(", about {} each", short(used / count as u64)),
            };
            let words = format!("{}, {count} {what}{end}{each}", short(used));
            UsageLine::Bar(PARTS[part].into(), bar(&pieces, most, room), words)
        }));

        if !self.sessions.is_empty() {
            lines.push(UsageLine::Title("The sessions that used most"));
        }
        lines.extend(self.sessions.iter().take(MAX_SESSIONS).map(|(name, used)| {
            let name = clip(name.trim(), width.saturating_sub(12));
            UsageLine::Text(format!("{:>6}  {name}", short(*used)))
        }));
        lines.push(UsageLine::Title("What is counted"));
        lines.push(UsageLine::Text(format!(
            "New tokens: what Claude read for the first time ({}) and wrote ({}). Another {} came \
             from its cache, which costs about a tenth. A check can be two runs: one for what is new, \
             and one for older items.",
            short(self.total.input + self.total.cache_write),
            short(self.total.output),
            short(self.total.cache_read),
        )));
        lines.push(UsageLine::Text(
            "The dollars are Claude Code's own estimate. On a subscription they are not a bill. \
             Sessions that you start without Couplet are not in here."
                .into(),
        ));
        lines
    }
}

/// The pieces of a bar that is `room` long when it stands for `most`. What is there always
/// shows, even when it is small.
fn bar(parts: &Parts, most: u64, room: usize) -> Vec<(usize, usize)> {
    let room = room as u64;
    let length = |used: u64| (used * room).div_ceil(most.max(1));
    let mut end = 0;
    let mut pieces = Vec::new();
    for (part, used) in parts.iter().enumerate().filter(|(_, used)| **used > 0) {
        // Measured from the start, so that small pieces don't make the bar longer.
        let start = length(end);
        end += used;
        let columns = usize::try_from(length(end) - start).unwrap_or_default();
        if columns > 0 {
            pieces.push((part, columns));
        }
    }
    pieces
}

/// `950`, `12k` or `1.2M`.
pub fn short(count: u64) -> String {
    match count {
        0..1_000 => count.to_string(),
        1_000..999_500 => format!("{}k", (count + 500) / 1_000),
        _ => {
            let tenths = (count + 50_000) / 100_000;
            format!("{}.{}M", tenths / 10, tenths % 10)
        }
    }
}

/// The usage of the last days, today included.
pub fn usage_report(workspace: &Workspace, days: u16) -> Result<UsageReport> {
    let today = ZonedDateTime::now().date();
    let first = today.saturating_sub(i64::from(days.max(1) - 1).days());
    UsageReport::gather(workspace, first, today)
}

/// What a check, a reply and a question usually take, in new tokens. Without those that nobody
/// counted yet.
pub fn usual_costs(workspace: &Workspace) -> Result<Vec<(&'static str, u64)>> {
    let since = Timestamp::now() - SignedDuration::from_hours(24 * USUAL_DAYS);
    let runs = workspace.store.runs_since(since)?;
    let mut costs = Vec::new();
    for (kind, name) in [
        (RunKind::Check, "a check"),
        (RunKind::Reply, "a reply"),
        (RunKind::Question, "a question"),
    ] {
        let of_kind: Vec<_> = runs.iter().filter(|run| run.kind == kind).collect();
        let Some(first) = of_kind.first() else { continue };
        let count = match kind {
            // One of them can be two runs. It is written down with the time of its start.
            RunKind::Check => {
                let start = first.at - SignedDuration::from_hours(1);
                u64::from(workspace.store.usage_since(start)?.checks)
            }
            _ => of_kind.len() as u64,
        };
        let sum = of_kind.iter().map(|run| run.tokens.fresh()).sum::<u64>();
        costs.push((name, sum / count.max(1)));
    }
    Ok(costs)
}

/// Prints the usage.
pub fn usage(workspace: &Workspace, args: &UsageArgs) -> Result<()> {
    let mut out = io::stdout().lock();
    for line in usage_report(workspace, args.days)?.lines(80) {
        match line {
            UsageLine::Text(text) => writeln!(out, "{text}")?,
            UsageLine::Title(title) => writeln!(out, "\n{title}")?,
            UsageLine::Bar(name, pieces, words) => {
                let bar = pieces.iter().map(|(part, columns)| FILLS[*part].repeat(*columns));
                let bar: String = bar.collect();
                writeln!(out, "{}", format!("  {name:<11}{bar} {words}").trim_end())?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bars_share_one_scale_and_show_what_is_small() {
        assert_eq!(bar(&[50, 0, 0, 0, 50], 100, 10), [(0, 5), (4, 5)]);
        assert_eq!(bar(&[1, 0, 0, 0, 0], 1_000, 10), [(0, 1)]);
        assert_eq!(bar(&[0; 5], 0, 10), []);
        // Pieces never add up to more than the whole.
        let pieces = bar(&[33, 33, 33, 1, 0], 100, 10);
        assert_eq!(pieces.iter().map(|(_, columns)| columns).sum::<usize>(), 10);
    }

    #[test]
    fn counts_are_short() {
        assert_eq!([950, 12_900, 1_250_000].map(short), ["950", "13k", "1.3M"]);
    }
}
