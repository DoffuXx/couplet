//! The guard decides about every connector call before it happens.
//!
//! Claude reads text from other people, and such text can contain orders. So the rules
//! are not a request in a prompt. Claude Code asks this program before each call, and a
//! call that breaks the policy never leaves the machine.
//!
//! - While checking, only the tools listed as `read` pass.
//! - While sending, one call to one tool passes, once, and its arguments are replaced
//!   by the exact ones the person saw.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use uuid::Uuid;

use crate::connector::ReadTool;
use crate::error::{AtPath, Error, Result};

/// What a run is allowed to do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum Policy {
    /// Only reading, with these tools.
    Read {
        /// Full tool names and their limits.
        tools: BTreeMap<String, ReadTool>,
        /// This file gets the ID of each call. A call that is missing went past the guard.
        tally: PathBuf,
    },
    /// One call, exactly like this.
    Send {
        /// Full name of the tool.
        tool: String,
        /// The exact arguments.
        arguments: Map<String, Value>,
        /// This file appears with the first call, so there is no second one.
        receipt: PathBuf,
    },
}

/// A call that waits for the guard: the part of a `PreToolUse` event that matters here.
#[derive(Debug, Deserialize)]
pub struct ToolCall {
    /// Its ID, which the answer to it has too.
    #[serde(rename = "tool_use_id")]
    pub id: String,
    /// Full name of the tool.
    #[serde(rename = "tool_name")]
    pub tool: String,
    /// The arguments.
    #[serde(rename = "tool_input", default)]
    pub input: Map<String, Value>,
}

/// The guard's answer to one call.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    /// Go ahead with the arguments as they are.
    Allow,
    /// Go ahead, but with these arguments.
    Replace(Map<String, Value>),
    /// No, and why.
    Deny(String),
}

/// A policy file that disappears with the run it belongs to.
#[derive(Debug)]
pub(super) struct PolicyFile(PathBuf);

impl Policy {
    /// Decides about one call.
    pub fn decide(&self, call: &ToolCall) -> Result<Verdict> {
        match self {
            Self::Read { tools, tally } => {
                let mut file =
                    OpenOptions::new().append(true).create(true).open(tally).at(tally)?;
                writeln!(file, "{}", call.id).at(tally)?;
                Ok(match tools.get(&call.tool) {
                    Some(read) if read.allows(&call.input) => Verdict::Allow,
                    Some(_) => {
                        Verdict::Deny("These arguments are outside what a check may read".into())
                    }
                    None => {
                        Verdict::Deny("A check only reads. This tool is not on its list".into())
                    }
                })
            }
            Self::Send { tool: expected, arguments, receipt } => {
                if call.tool != *expected {
                    return Ok(Verdict::Deny("Only the reply tool may be called".into()));
                }
                match OpenOptions::new().write(true).create_new(true).open(receipt) {
                    Ok(_) => Ok(Verdict::Replace(arguments.clone())),
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                        Ok(Verdict::Deny("The reply was already posted".into()))
                    }
                    Err(error) => Err(error).at(receipt),
                }
            }
        }
    }

    /// Reads a policy file.
    pub fn load(file: &Path) -> Result<Self> {
        Ok(serde_json::from_str(&fs::read_to_string(file).at(file)?)?)
    }

    /// Writes the policy where the guard will find it.
    pub(super) fn save(&self, dir: &Path) -> Result<PolicyFile> {
        let file = dir.join(format!("policy-{}.json", Uuid::new_v4()));
        fs::write(&file, serde_json::to_vec(self)?).at(&file)?;
        Ok(PolicyFile(file))
    }
}

impl PolicyFile {
    /// The command line that Claude Code runs before each call.
    pub(super) fn command(&self) -> Result<Vec<String>> {
        let program = std::env::current_exe()?;
        [program.as_path(), Path::new("hook"), Path::new("guard"), &self.0]
            .into_iter()
            .map(|part| {
                part.to_str()
                    .map(str::to_owned)
                    .ok_or_else(|| Error::other(format!("{} is not UTF-8", part.display())))
            })
            .collect()
    }
}

impl Drop for PolicyFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

impl Verdict {
    /// The answer in the form Claude Code expects from a hook.
    pub fn to_json(&self) -> Value {
        let mut output = json!({ "hookEventName": "PreToolUse" });
        match self {
            Self::Allow => output["permissionDecision"] = "allow".into(),
            Self::Replace(arguments) => {
                output["permissionDecision"] = "allow".into();
                output["updatedInput"] = arguments.clone().into();
            }
            Self::Deny(reason) => {
                output["permissionDecision"] = "deny".into();
                output["permissionDecisionReason"] = reason.as_str().into();
            }
        }
        json!({ "hookSpecificOutput": output })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn object(value: &Value) -> Map<String, Value> {
        value.as_object().expect("object").clone()
    }

    fn call(tool: &str, input: &Map<String, Value>) -> ToolCall {
        ToolCall { id: "t1".into(), tool: tool.into(), input: input.clone() }
    }

    #[test]
    fn a_check_cannot_write() {
        let read = ReadTool { tool: "get".into(), only: BTreeMap::new() };
        let dir = tempfile::tempdir().expect("folder");
        let tally = dir.path().join("tally");
        let tools = [("mcp__x__get".to_owned(), read)].into();
        let policy = Policy::Read { tools, tally: tally.clone() };
        let decide = |tool| policy.decide(&call(tool, &Map::new())).expect("verdict");
        assert_eq!(decide("mcp__x__get"), Verdict::Allow);
        assert!(matches!(decide("mcp__x__post"), Verdict::Deny(_)));
        assert!(matches!(decide("mcp__other__get"), Verdict::Deny(_)));
        assert_eq!(fs::read_to_string(tally).expect("tally").lines().count(), 3);
    }

    #[test]
    fn a_reply_is_posted_once_with_the_text_the_person_saw() {
        let dir = tempfile::tempdir().expect("folder");
        let arguments = object(&json!({"text": "exact"}));
        let policy = Policy::Send {
            tool: "post".into(),
            arguments: arguments.clone(),
            receipt: dir.path().join("receipt"),
        };
        let twisted = object(&json!({"text": "something else", "channel": "everyone"}));
        assert!(matches!(policy.decide(&call("delete", &twisted)), Ok(Verdict::Deny(_))));
        assert_eq!(
            policy.decide(&call("post", &twisted)).expect("verdict"),
            Verdict::Replace(arguments)
        );
        assert!(matches!(policy.decide(&call("post", &twisted)), Ok(Verdict::Deny(_))));
    }

    #[test]
    fn a_missing_policy_is_an_error_and_not_a_yes() {
        assert!(Policy::load(Path::new("/nowhere/policy.json")).is_err());
    }
}
