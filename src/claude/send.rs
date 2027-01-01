//! Posts one reply through a connector.

use super::Claude;
use super::guard::Policy;
use super::stream::{Cancel, Run, StreamEvent};
use crate::connector::{Connector, OutgoingReply};
use crate::error::{Error, Result};
use crate::inbox::RunKind;
use crate::paths::create_private_dir;

const PROMPT: &str = "Post the reply that the user approved. Call the tool below once with \
the arguments below, without changes. Then stop. Do not call anything else.\n";

impl Claude {
    /// Posts a reply that the person confirmed.
    ///
    /// The guard fills in the exact arguments, so what Claude types does not matter. The
    /// call counts as sent only when the connector's own answer says so.
    pub fn send(&self, connector: &Connector, reply: &OutgoingReply) -> Result<()> {
        self.version()?;
        let folder = self.paths.headless_dir();
        create_private_dir(&folder)?;
        let receipt = folder.join(format!("receipt-{}", uuid::Uuid::new_v4()));
        let tool = connector.full_tool_name(&reply.tool);
        let policy = Policy::Send {
            tool: tool.clone(),
            arguments: reply.arguments.clone(),
            receipt: receipt.clone(),
        };
        let policy_file = policy.save(&folder)?;

        let run = Run {
            kind: RunKind::Reply,
            guard: Some(policy_file.command()?),
            prompt: format!(
                "{PROMPT}\nTool: {tool}\nArguments: {}\n",
                serde_json::to_string_pretty(&reply.arguments)?
            ),
            args: [
                "--model",
                "haiku",
                "--max-turns",
                "6",
                "--tools",
                "ToolSearch",
                "--allowedTools",
                &tool,
            ]
            .map(str::to_owned)
            .to_vec(),
        };

        let mut calls = Vec::new();
        let mut is_posted = false;
        let end = self.run(run, &Cancel::default(), |event| match event {
            StreamEvent::ToolCall { id, name, .. } if name == tool => calls.push(id),
            StreamEvent::ToolAnswer { id, problem: None } if calls.contains(&id) => {
                is_posted = true;
            }
            _ => {}
        });
        // The receipt exists from the moment the guard let the call through.
        let was_called = receipt.exists();
        let _ = std::fs::remove_file(&receipt);
        match (is_posted, was_called, end) {
            (true, true, _) => Ok(()),
            (true, false, _) => Err(Error::SentPastGuard),
            (false, true, _) => Err(Error::SendUnconfirmed),
            (false, false, Err(error)) => Err(error),
            (false, false, Ok(_)) => Err(Error::Claude(format!(
                "{} did not offer its reply tool. Nothing was posted",
                connector.label
            ))),
        }
    }
}
