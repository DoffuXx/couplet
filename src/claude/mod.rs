//! Everything that goes through the `claude` binary.
//!
//! This app holds no key of any kind. Claude Code brings the login, the models and the
//! connectors, and this module turns its flags into a small, typed interface.

mod answer;
mod ask;
pub mod brief;
mod check;
mod doing;
mod draft;
mod guard;
pub mod home;
mod prompts;
mod reading;
mod recheck;
mod send;
mod sessions;
mod skills;
mod stream;
mod style;
mod write_app;

use std::ffi::OsStr;
use std::fmt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use crate::config::ClaudeConfig;
use crate::error::{Error, Result};
use crate::paths::{Paths, create_private_dir};
use crate::process::{find_program, output_within};

pub use answer::MAX_TOPIC_CHARS;
pub use ask::Answer;
pub use check::{CheckOutcome, CheckRequest, Finding, Source, SourceHealth};
pub use doing::{Doing, Progress, describe_work};
pub use guard::{Policy, ToolCall};
pub use prompts::{
    Prompt, keep_style, remember, save as save_prompt, unremember, words_of as prompt_text,
};
pub use recheck::{RecheckRequest, Verdict};
pub use sessions::ListedSession;
pub use skills::Skill;
pub use stream::Cancel;
pub use style::own_messages;

/// Oldest Claude Code that works.
///
/// `onFailure: "block"` on hooks decides it: with that, a broken guard stops a tool
/// call instead of letting it pass.
const OLDEST: Version = Version(2, 1, 295);

/// Limit for commands that use no model.
const SHORT: Duration = Duration::from_secs(10);

/// Limit for the list of servers. Claude Code connects to each of them before it answers.
const SERVERS: Duration = Duration::from_secs(60);

/// The servers of Claude Code: each name, and its state in words.
pub type Servers = Vec<(String, String)>;

/// The `claude` binary with the settings to use it.
#[derive(Debug, Clone)]
pub struct Claude {
    config: ClaudeConfig,
    paths: Paths,
    /// Known after the first look. The binary does not change that often.
    version: Arc<OnceLock<Version>>,
}

/// A version such as `2.1.357`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u32, u32, u32);

impl Version {
    /// Reads the first word of `claude --version`.
    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split_whitespace().next()?.split('.').map(str::parse);
        Some(Self(parts.next()?.ok()?, parts.next()?.ok()?, parts.next()?.ok()?))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

impl Claude {
    /// Uses the binary named in the settings.
    pub fn new(config: ClaudeConfig, paths: Paths) -> Self {
        Self { config, paths, version: Arc::default() }
    }

    /// The settings.
    pub fn config(&self) -> &ClaudeConfig {
        &self.config
    }

    /// Full path of the binary, because a tmux server can have another `PATH`.
    pub fn binary(&self) -> Result<PathBuf> {
        let name = crate::config::expand_home(&self.config.command);
        if name.components().count() > 1 {
            return name
                .is_file()
                .then_some(name)
                .ok_or_else(|| Error::ClaudeMissing(self.config.command.clone()));
        }
        find_program(&self.config.command)
            .ok_or_else(|| Error::ClaudeMissing(self.config.command.clone()))
    }

    /// The binary as a command, with the variables that the settings give it.
    pub fn command(&self) -> Result<Command> {
        let mut command = Command::new(self.binary()?);
        let variables = self.config.env.iter();
        command.envs(variables.map(|(name, value)| (name, crate::config::expand_home(value))));
        Ok(command)
    }

    /// The command as somebody would type it, with the account it is for.
    pub fn in_shell(&self) -> String {
        let account = self.config.env.get(home::CONFIG_DIR);
        let account = account.map(|dir| format!("{}={dir} ", home::CONFIG_DIR));
        account.unwrap_or_default() + &self.config.command
    }

    /// Asks the binary for its version and compares it with what is needed.
    pub fn version(&self) -> Result<Version> {
        if let Some(version) = self.version.get() {
            return Ok(*version);
        }
        let text = self.output(["--version"])?;
        let version = Version::parse(&text)
            .ok_or_else(|| Error::Claude(format!("unknown version `{}`", text.trim())))?;
        if version < OLDEST {
            return Err(Error::ClaudeTooOld {
                found: version.to_string(),
                needed: OLDEST.to_string(),
            });
        }
        Ok(*self.version.get_or_init(|| version))
    }

    /// Whether somebody is signed in. This uses no model.
    pub fn is_signed_in(&self) -> Result<bool> {
        // The exit code only repeats the answer, so it is not looked at.
        let output = output_within(self.command()?.args(["auth", "status"]), SHORT)?;
        let status: serde_json::Value = serde_json::from_slice(&output.stdout)?;
        Ok(status["loggedIn"] == true)
    }

    /// Every MCP server that Claude Code knows, with its state in words. This uses no model.
    pub fn servers(&self) -> Result<Servers> {
        // In the folder of the checks, because a server can belong to one folder only.
        let folder = self.paths.headless_dir();
        create_private_dir(&folder)?;
        let list =
            Self::answer(self.command()?.args(["mcp", "list"]).current_dir(folder), SERVERS)?;
        Ok(list.lines().filter_map(server_in).collect())
    }

    /// Runs a short command such as `claude agents --json` and returns what it prints.
    pub fn output<I: IntoIterator<Item = S>, S: AsRef<OsStr>>(&self, args: I) -> Result<String> {
        Self::answer(self.command()?.args(args), SHORT)
    }

    fn answer(command: &mut Command, limit: Duration) -> Result<String> {
        let output = output_within(command, limit)?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).into_owned())
        } else {
            Err(stream::explain(&String::from_utf8_lossy(&output.stderr)))
        }
    }
}

/// Reads `claude.ai Linear: https://… - ✔ Connected`.
fn server_in(line: &str) -> Option<(String, String)> {
    let (name, rest) = line.trim().split_once(": ")?;
    let (_, state) = rest.rsplit_once(" - ")?;
    Some((crate::text::single_line(name), crate::text::single_line(state)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_compare_by_number() {
        let version = |text| Version::parse(text).expect("version");
        assert!(version("2.1.1000 (Claude Code)") > OLDEST);
        assert!(version("2.1.294 (Claude Code)") < OLDEST);
        assert_eq!(Version::parse("claude"), None);
    }
}
