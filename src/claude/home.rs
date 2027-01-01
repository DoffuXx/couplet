//! What Claude Code keeps in the home folder. The files belong to Claude Code and can
//! change, so everything here is best effort.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;

use jiff::Timestamp;
use serde::Deserialize;

use super::Claude;
use super::stream::read_tokens;
use crate::config::expand_home;
use crate::inbox::Tokens;

/// Moves everything that Claude Code keeps to another folder.
pub(super) const CONFIG_DIR: &str = "CLAUDE_CONFIG_DIR";

/// The part of `.claude.json` that matters here.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Settings {
    projects: BTreeMap<PathBuf, Project>,
}

/// What Claude Code knows about one folder.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Project {
    has_trust_dialog_accepted: bool,
    mcp_servers: serde_json::Map<String, serde_json::Value>,
}

/// Reads one line of a conversation: the name of an answer, its time, and what it used.
fn answer(line: &str) -> Option<(String, (Timestamp, Tokens))> {
    // Most lines are something else, and some of them are long.
    if !line.contains(r#""usage""#) {
        return None;
    }
    let line: serde_json::Value = serde_json::from_str(line).ok()?;
    if line["type"] != "assistant" {
        return None;
    }
    let message = &line["message"];
    let tokens = read_tokens(&message["usage"]);
    Some((message["id"].as_str()?.into(), (line["timestamp"].as_str()?.parse().ok()?, tokens)))
}

impl Claude {
    /// Folders that the person already trusts in Claude Code, so a session starts there
    /// without a question.
    pub fn trusted_folders(&self) -> Vec<PathBuf> {
        let projects = self.settings().projects.into_iter();
        projects
            .filter(|(_, project)| project.has_trust_dialog_accepted)
            .map(|(folder, _)| folder)
            .collect()
    }

    /// Servers that work in one folder only. That is what `claude mcp add` makes when nobody
    /// says `--scope user`.
    pub fn folder_servers(&self) -> Vec<(PathBuf, String)> {
        let projects = self.settings().projects.into_iter();
        projects
            .flat_map(|(folder, project)| {
                project.mcp_servers.into_iter().map(move |(name, _)| (folder.clone(), name))
            })
            .collect()
    }

    fn settings(&self) -> Settings {
        let home = || directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf());
        self.config_dir()
            .or_else(home)
            .and_then(|dir| std::fs::read(dir.join(".claude.json")).ok())
            .and_then(|text| serde_json::from_slice(&text).ok())
            .unwrap_or_default()
    }

    /// Whether there is a conversation to resume. Before the first message there is none.
    pub fn has_conversation(&self, session_id: &str) -> bool {
        self.conversation(session_id).is_some()
    }

    /// The file that Claude Code keeps a conversation in.
    fn conversation(&self, session_id: &str) -> Option<PathBuf> {
        let file = format!("{session_id}.jsonl");
        let projects = std::fs::read_dir(self.home()?.join("projects")).ok()?;
        projects.flatten().map(|project| project.path().join(&file)).find(|file| file.is_file())
    }

    /// What each answer in a session used since a moment, with the ones of its helpers.
    pub fn session_tokens(&self, session_id: &str, since: Timestamp) -> Vec<(Timestamp, Tokens)> {
        let Some(file) = self.conversation(session_id) else { return Vec::new() };
        let helpers = std::fs::read_dir(file.with_extension("").join("subagents"));
        let helpers = helpers.into_iter().flatten().flatten().map(|helper| helper.path());
        // One answer stands on several lines, and the last one has the whole count.
        let mut answers = BTreeMap::new();
        for file in std::iter::once(file).chain(helpers) {
            let changed = std::fs::metadata(&file).and_then(|data| data.modified()).ok();
            if changed.and_then(|at| Timestamp::try_from(at).ok()).is_some_and(|at| at < since) {
                continue;
            }
            let Ok(text) = File::open(&file) else { continue };
            let lines = BufReader::new(text).lines().map_while(std::io::Result::ok);
            answers
                .extend(lines.filter_map(|line| answer(&line)).filter(|(_, (at, _))| *at >= since));
        }
        answers.into_values().collect()
    }

    /// Where Claude Code keeps conversations and skills.
    pub(super) fn home(&self) -> Option<PathBuf> {
        let home = || directories::BaseDirs::new().map(|dirs| dirs.home_dir().join(".claude"));
        self.config_dir().or_else(home)
    }

    /// The folder that [`CONFIG_DIR`] names, when it is set.
    fn config_dir(&self) -> Option<PathBuf> {
        match self.config.env.get(CONFIG_DIR) {
            Some(dir) => Some(expand_home(dir)),
            None => std::env::var_os(CONFIG_DIR).filter(|dir| !dir.is_empty()).map(PathBuf::from),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ClaudeConfig;
    use crate::paths::Paths;

    #[test]
    fn an_answer_of_a_session_counts_once_and_helpers_count_too() {
        let dir = tempfile::tempdir().expect("dir");
        let project = dir.path().join("projects/-shop");
        std::fs::create_dir_all(project.join("s1/subagents")).expect("folders");
        let line = |id: &str, day: u8, output: u64| {
            format!(
                r#"{{"type":"assistant","timestamp":"2026-12-{day:02}T10:00:00Z","message":{{"id":"{id}","usage":{{"input_tokens":1,"output_tokens":{output}}}}}}}"#
            )
        };
        let said = r#"{"type":"user","message":{"content":"what about \"usage\"?"}}"#;
        let lines = [line("a", 1, 9), line("b", 20, 1), line("b", 20, 5), said.into()];
        std::fs::write(project.join("s1.jsonl"), lines.join("\n")).expect("session");
        std::fs::write(project.join("s1/subagents/x.jsonl"), line("c", 21, 3)).expect("helper");

        let env = [(CONFIG_DIR.into(), dir.path().display().to_string())].into();
        let claude =
            Claude::new(ClaudeConfig { env, ..ClaudeConfig::default() }, Paths::inside("/x"));
        let since = "2026-12-10T00:00:00Z".parse().expect("time");
        let used = claude.session_tokens("s1", since);
        assert_eq!(used.iter().map(|(_, tokens)| tokens.output).collect::<Vec<_>>(), [5, 3]);
        assert!(claude.session_tokens("s2", since).is_empty());
    }
}
