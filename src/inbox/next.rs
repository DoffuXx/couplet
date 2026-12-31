//! The one thing to do next.
//!
//! Claude names it when it reads the item. Facts that came later know better: a pull
//! request that was approved, or a step that is ticked.

use super::item::{Item, PullRequest, PullState, State};

impl Item {
    /// The next step, or nothing when there is none.
    ///
    /// Claude in its session waits first. Then the newest thing that happened counts: a
    /// question, which Claude knew when it named the step, or a pull request that moved.
    pub fn next_step(&self) -> String {
        if self.session_asks_you() {
            return "Answer Claude in its session".into();
        }
        if matches!(self.state, State::Waiting { .. } | State::Done { .. }) {
            // "Answer Aisha" would be wrong right after the person did that.
            return String::new();
        }
        let asked_at =
            self.messages.iter().filter(|it| it.asks_me && !it.mine).map(|it| it.at).max();
        let moved = self.pull_requests.iter().rev().filter(|pull| pull.moved_at >= asked_at);
        if let Some(step) = moved.into_iter().find_map(|pull| self.after(pull)) {
            return step;
        }
        let steps = &self.triage.steps;
        // Claude named its step before the person wrote, so it can be what they just did.
        let is_answered = self.messages.last().is_some_and(|message| message.mine);
        match steps.iter().find(|step| !step.done) {
            Some(step) if is_answered || steps.iter().any(|step| step.done) => step.text.clone(),
            None if !steps.is_empty() => "Every step is done. Finish it, or tell them".into(),
            _ => self.triage.next_step.clone(),
        }
    }

    /// What the state of a pull request asks for.
    fn after(&self, pull: &PullRequest) -> Option<String> {
        let label = pull.label();
        match pull.state {
            PullState::Merged if self.from.is_empty() => {
                Some(format!("{label} is merged. Finish it"))
            }
            PullState::Merged => Some(format!("Tell {} that {label} is merged", self.from)),
            PullState::Approved => Some(format!("Merge {label}, it is approved")),
            PullState::ChangesRequested => Some(format!("Go through the review of {label}")),
            PullState::Failing => Some(format!("Fix the checks of {label}")),
            PullState::Unknown | PullState::Draft | PullState::Open | PullState::Closed => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;

    use super::super::item::{Kind, Message, Step};
    use super::*;

    #[test]
    fn facts_beat_the_plan() {
        let mut item = Item::new("a", "1", "Header", Kind::Mention, Timestamp::UNIX_EPOCH);
        item.from = "Sam".into();
        item.triage.next_step = "Read the code".into();
        assert_eq!(item.next_step(), "Read the code");

        let step = |text: &str, done| Step { text: text.into(), done };
        item.triage.steps = vec![step("one", false), step("two", false)];
        assert_eq!(item.next_step(), "Read the code");
        item.triage.steps[0].done = true;
        assert_eq!(item.next_step(), "two");

        let url = "https://github.com/a/b/pull/8".into();
        item.pull_requests =
            vec![PullRequest { url, title: String::new(), state: PullState::Open, moved_at: None }];
        assert_eq!(item.next_step(), "two");
        item.pull_requests[0].state = PullState::Merged;
        assert_eq!(item.next_step(), "Tell Sam that #8 is merged");

        item.messages.push(Message {
            from: "Sam".into(),
            at: Timestamp::from_second(2).expect("time"),
            text: "Is 15:00 possible?".into(),
            mine: false,
            asks_me: true,
        });
        assert_eq!(item.next_step(), "two", "the question is newer");
        item.pull_requests[0].moved_at = Timestamp::from_second(3).ok();
        assert_eq!(item.next_step(), "Tell Sam that #8 is merged");
        item.state = State::Waiting { since: Timestamp::UNIX_EPOCH };
        assert_eq!(item.next_step(), "", "it is their turn");
        item.state = State::Done { at: Timestamp::UNIX_EPOCH };
        assert_eq!(item.next_step(), "", "nothing is left");
    }
}
