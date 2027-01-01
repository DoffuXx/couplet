//! What Claude Code keeps in the home folder. The files belong to Claude Code and can
//! change, so everything here is best effort.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::Deserialize;

use super::Claude;
use crate::config::expand_home;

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
        let file = format!("{session_id}.jsonl");
        self.home()
            .and_then(|dir| std::fs::read_dir(dir.join("projects")).ok())
            .into_iter()
            .flatten()
            .flatten()
            .any(|project| project.path().join(&file).is_file())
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
