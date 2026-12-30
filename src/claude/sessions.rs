//! The sessions and folders that Claude Code itself knows about.

use std::path::PathBuf;

use serde::Deserialize;

use super::Claude;
use crate::error::Result;
use crate::inbox::SessionStatus;
use crate::text;

/// A session as `claude agents --json` lists it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListedSession {
    /// Full session ID. Missing while a session starts.
    #[serde(default)]
    pub session_id: String,
    /// Name in the prompt bar.
    #[serde(default)]
    pub name: String,
    /// Folder it works in.
    pub cwd: PathBuf,
    /// Its process, while it runs.
    pub pid: Option<u32>,
    /// `busy`, `waiting` or `idle`.
    #[serde(default)]
    pub status: String,
}

impl ListedSession {
    /// Its status in the words of this app.
    pub fn shown_status(&self) -> SessionStatus {
        match self.status.as_str() {
            "busy" => SessionStatus::Working,
            "waiting" => SessionStatus::NeedsYou,
            "idle" => SessionStatus::YourTurn,
            _ => SessionStatus::Closed,
        }
    }
}

impl Claude {
    /// Every session that runs on this machine, whoever started it. Uses no model.
    pub fn sessions(&self) -> Result<Vec<ListedSession>> {
        let list = self.output(["agents", "--json"])?;
        let mut sessions: Vec<ListedSession> = serde_json::from_str(&list)?;
        for session in &mut sessions {
            session.name = text::single_line(&session.name);
        }
        Ok(sessions)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_output_can_be_read() {
        // Printed by Claude Code 2.1.357.
        let text = r#"[
            {"pid": 2192, "cwd": "/repo", "kind": "interactive", "startedAt": 1798028800220,
             "sessionId": "22222222-2222-4333-8444-555555555555", "name": "WEB-1 demo", "status": "idle"},
            {"id": "1a281df1", "cwd": "/repo", "kind": "background", "startedAt": 1798028812623,
             "sessionId": "1a281df1-5b23-4c4e-a15c-7eeafcfeac98", "state": "done"}
        ]"#;
        let sessions: Vec<ListedSession> = serde_json::from_str(text).expect("sessions");
        assert_eq!(sessions[0].pid, Some(2192));
        assert_eq!(sessions[1].shown_status(), SessionStatus::Closed);
    }
}
