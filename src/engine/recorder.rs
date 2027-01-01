//! Writes down what a run does, for the page that shows it and for `couplet log`.

use std::collections::BTreeMap;
use std::time::Instant;

use crate::claude::Doing;
use crate::error::Error;
use crate::inbox::{ActivityKind, Store};

/// Follows one run. A log is only a help, so a line that cannot be written stops nothing.
#[derive(Debug)]
pub struct Recorder<'a> {
    store: &'a Store,
    /// Calls that wait for their answer.
    open: BTreeMap<String, (i64, Instant)>,
    /// The last line and its words, when it was a phase.
    phase: Option<(i64, String)>,
}

impl<'a> Recorder<'a> {
    /// Starts with a title, such as `Check`.
    pub fn start(store: &'a Store, title: &str) -> Self {
        let _ = store.add_activity(ActivityKind::Start, "", title);
        Self { store, open: BTreeMap::new(), phase: None }
    }

    /// Adds what a run just did.
    pub fn note(&mut self, doing: &Doing) {
        let (kind, app, text) = match doing {
            Doing::Phase(text) => (ActivityKind::Phase, "", text),
            Doing::Call { app, text, .. } => (ActivityKind::Call, app.as_str(), text),
            Doing::Words(text) => (ActivityKind::Words, "", text),
            Doing::Result(text) => (ActivityKind::Result, "", text),
            Doing::Items(_) => return,
            Doing::Answer { id, problem } => {
                if let Some((line, since)) = self.open.remove(id) {
                    self.end_call(line, since, problem.as_deref());
                }
                return;
            }
        };
        // A phase that only counts further stays on its line.
        let words: String = text.chars().filter(|c| !c.is_ascii_digit()).collect();
        if let Some((line, last)) = &self.phase
            && *last == words
        {
            let _ = self.store.replace_activity(*line, text);
            return;
        }
        let line = self.store.add_activity(kind, app, text);
        self.phase =
            line.as_ref().ok().filter(|_| kind == ActivityKind::Phase).map(|id| (*id, words));
        if let (Doing::Call { id, .. }, Ok(line)) = (doing, line) {
            self.open.insert(id.clone(), (line, Instant::now()));
        }
    }

    /// Ends with what came of it.
    pub fn finish<T>(self, result: &Result<T, Error>, describe: impl FnOnce(&T) -> String) {
        let (kind, text) = match result {
            Ok(value) => (ActivityKind::Result, describe(value)),
            Err(error) => (ActivityKind::Problem, error.to_string()),
        };
        let _ = self.store.add_activity(kind, "", &text);
    }

    fn end_call(&self, line: i64, since: Instant, problem: Option<&str>) {
        let _ = self.store.end_activity(line, since.elapsed().as_secs_f64(), problem);
    }
}

impl Drop for Recorder<'_> {
    /// A run that was stopped leaves calls without an answer.
    fn drop(&mut self) {
        for (line, since) in self.open.values() {
            self.end_call(*line, *since, Some("stopped"));
        }
    }
}
