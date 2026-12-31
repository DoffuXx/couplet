//! The small Claude Code plugin that every launched session loads.
//!
//! It is written to the data folder and passed with `--plugin-dir`, so nothing is
//! installed and the user's own settings stay as they are. It brings two things: hooks
//! that report what the session is doing, and the commands `/couplet:reply` and
//! `/couplet:status`.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::error::{AtPath, Result};
use crate::paths::{Paths, create_private_dir};

const MANIFEST: &str = include_str!("../../plugin/.claude-plugin/plugin.json");
const REPLY_SKILL: &str = include_str!("../../plugin/skills/reply/SKILL.md");
const STATUS_SKILL: &str = include_str!("../../plugin/skills/status/SKILL.md");

/// Events that tell what a session is doing.
const EVENTS: [&str; 8] = [
    "SessionStart",
    "UserPromptSubmit",
    "PreToolUse",
    "PermissionRequest",
    "Notification",
    "PostToolUse",
    "Stop",
    "SessionEnd",
];

/// Writes the plugin and returns its folder.
pub fn install(paths: &Paths) -> Result<PathBuf> {
    let root = paths.plugin_dir();
    let program = std::env::current_exe()?;
    let hooks = serde_json::to_string_pretty(&hooks(&program, paths))?;
    for (name, content) in [
        (".claude-plugin/plugin.json", MANIFEST),
        ("skills/reply/SKILL.md", REPLY_SKILL),
        ("skills/status/SKILL.md", STATUS_SKILL),
        ("hooks/hooks.json", &hooks),
    ] {
        let file = root.join(name);
        // Another session may be reading the same file, so it is only touched when needed.
        if fs::read_to_string(&file).is_ok_and(|old| old == content) {
            continue;
        }
        create_private_dir(file.parent().unwrap_or(&root))?;
        fs::write(&file, content).at(&file)?;
    }
    Ok(root)
}

/// Every event runs `couplet hook session`. The folders are part of the command, because a background session does not inherit this program's environment.
fn hooks(program: &Path, paths: &Paths) -> Value {
    let mut hook = json!({
        "type": "command",
        "command": program,
        "args": [
            "hook", "session", "--data-dir", paths.data_dir, "--config-dir", paths.config_dir
        ],
        "timeout": 10,
    });
    let mut events = serde_json::Map::new();
    for event in EVENTS {
        // The prompt has to wait, because the answer can carry news for Claude. No tool has
        // to wait for the inbox.
        hook["async"] = event.ends_with("ToolUse").into();
        events.insert(event.into(), json!([{ "hooks": [hook] }]));
    }
    json!({ "hooks": events })
}
