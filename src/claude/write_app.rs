//! Writes the file for an app that Couplet does not know yet.

use serde_json::json;

use super::Claude;
use super::doing::Progress;
use super::reading::Reading;
use super::stream::Cancel;
use crate::connector::Connector;
use crate::error::{Error, Result};
use crate::inbox::RunKind;

/// Steps it may take. Loading the tools takes one or two.
const MAX_TURNS: &str = "12";

impl Claude {
    /// Lets Claude look at the tools of a server and describe them as a connector file.
    ///
    /// The guard refuses every call to an app, so nothing is read and nothing changes.
    pub fn write_app(
        &self,
        server: &str,
        cancel: &Cancel,
        on_progress: Progress<'_>,
    ) -> Result<String> {
        let connector = Connector::without_tools(server);
        let schema = json!({
            "type": "object",
            "properties": { "file": { "type": "string" } },
            "required": ["file"],
        });
        let reading = Reading {
            kind: RunKind::Other,
            connectors: vec![&connector],
            system: concat!(
                include_str!("../../prompts/new-app.md"),
                "\n\n",
                include_str!("../../docs/CONNECTORS.md"),
                "\n\n# An example that works\n\n",
                include_str!("../../connectors/slack.toml"),
            ),
            prompt: format!(
                "Write the file for the server \"{server}\". The names of its tools start with \
                 \"{}\". In the file they stand without that.\n",
                connector.full_tool_name("")
            ),
            schema: &schema.to_string(),
            max_turns: MAX_TURNS,
            max_usd: self.config.max_usd_per_check,
            counts: "file",
            writing: &|_| "Writing the file".into(),
        };
        let read = self.read(reading, cancel, on_progress)?;
        let text = read.answer["file"].as_str().unwrap_or_default();
        let mut file: toml_edit::DocumentMut = text
            .parse()
            .map_err(|error| Error::Claude(format!("it wrote a file with a mistake: {error}")))?;
        // The one line that has to be exact.
        file["server"] = toml_edit::value(server);
        Ok(file.to_string())
    }
}
