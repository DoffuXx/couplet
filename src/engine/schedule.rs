//! Decides when a check may start without a key press.

use jiff::{SignedDuration, Timestamp, ZonedDateTime};

use crate::config::Config;
use crate::error::Result;
use crate::workspace::Workspace;

/// What is known about earlier checks.
#[derive(Debug, Clone, Copy)]
struct History {
    /// Time since the last check, whoever started it.
    since_last: Option<SignedDuration>,
    /// Automatic checks today.
    automatic_today: u32,
}

/// Whether an automatic check should start now.
pub(super) fn is_due(workspace: &Workspace, has_rung: bool, now: &ZonedDateTime) -> Result<bool> {
    let config = &workspace.config;
    if config.check.every.is_none() && !has_rung {
        return Ok(false);
    }
    let last = workspace.store.last_check()?;
    let history = History {
        since_last: last.map(|check| now.timestamp().duration_since(check.at)),
        automatic_today: workspace.store.usage_since(start_of_day(now))?.automatic,
    };
    Ok(is_time(config, history, has_rung, now))
}

fn is_time(config: &Config, history: History, has_rung: bool, now: &ZonedDateTime) -> bool {
    let check = &config.check;
    let is_allowed = history.automatic_today < check.max_per_day
        && check.during.is_none_or(|hours| hours.contains(now.time()));
    let has_passed = |gap: SignedDuration| history.since_last.is_none_or(|passed| passed >= gap);
    let timer = check.every.is_some_and(has_passed);
    let bell =
        has_rung && config.webhook.as_ref().is_some_and(|webhook| has_passed(webhook.min_gap));
    is_allowed && (timer || bell)
}

/// Midnight today, where the person is.
fn start_of_day(now: &ZonedDateTime) -> Timestamp {
    now.start_of_day().map_or_else(|_| now.timestamp(), |midnight| midnight.timestamp())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(text: &str) -> Config {
        let secret = "a".repeat(24);
        toml::from_str(&text.replace("SECRET", &secret)).expect("config")
    }

    fn at(time: &str) -> ZonedDateTime {
        format!("2026-03-02T{time}[UTC]").parse().expect("time")
    }

    fn after(minutes: i64) -> History {
        History { since_last: Some(SignedDuration::from_mins(minutes)), automatic_today: 0 }
    }

    #[test]
    fn nothing_starts_on_its_own_by_default() {
        let never = History { since_last: None, automatic_today: 0 };
        assert!(!is_time(&Config::default(), never, false, &at("10:00")));
        assert!(!is_time(&Config::default(), never, true, &at("10:00")), "no webhook is set");
    }

    #[test]
    fn the_timer_respects_interval_hours_and_limit() {
        let config = config("[check]\nevery = '30m'\nduring = '08:00-19:00'\nmax_per_day = 5");
        assert!(is_time(&config, after(30), false, &at("10:00")));
        assert!(!is_time(&config, after(29), false, &at("10:00")));
        assert!(!is_time(&config, after(600), false, &at("19:00")));
        let used_up = History { automatic_today: 5, ..after(30) };
        assert!(!is_time(&config, used_up, false, &at("10:00")));
    }

    #[test]
    fn the_doorbell_keeps_its_distance() {
        let config = config("[webhook]\nsecret = 'SECRET'\nmin_gap = '10m'");
        assert!(is_time(&config, after(10), true, &at("10:00")));
        assert!(!is_time(&config, after(9), true, &at("10:00")));
        assert!(!is_time(&config, after(60), false, &at("10:00")));
    }
}
