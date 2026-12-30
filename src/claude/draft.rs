//! Turns the person's rough words into a reply.

use serde_json::json;

use super::prompts::{self, Prompt};
use super::stream::{Cancel, Run};
use super::{Claude, brief};
use crate::error::{Error, Result};
use crate::inbox::Item;
use crate::text;

impl Claude {
    /// Writes a reply that says what the person wants to say.
    ///
    /// This run has no tools at all. It gets text and gives text back.
    pub fn draft(&self, item: &Item, wish: &str, cancel: &Cancel) -> Result<String> {
        self.version()?;
        let schema = json!({
            "type": "object",
            "properties": { "reply": { "type": "string" } },
            "required": ["reply"],
        });
        let system = prompts::system(&self.paths, &[Prompt::Draft])?;
        let run = Run {
            guard: None,
            prompt: format!("{}\n# What the user wants to say\n\n{wish}\n", brief::render(item)),
            args: [
                "--model",
                &self.config.draft_model,
                "--system-prompt",
                &system,
                "--tools",
                "",
                "--strict-mcp-config",
                "--json-schema",
                &schema.to_string(),
            ]
            .map(str::to_owned)
            .to_vec(),
        };
        let outcome = self.run(run, cancel, |_| {})?;
        outcome
            .answer
            .as_ref()
            .and_then(|answer| answer["reply"].as_str())
            .map(text::sanitize)
            .filter(|reply| !reply.is_empty())
            .ok_or_else(|| Error::Claude("it wrote no reply".into()))
    }
}
