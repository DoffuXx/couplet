//! Connectors are data, not code.
//!
//! A connector file says which MCP server to use, which of its tools may read, how to
//! spot work, and how a reply is posted. Adding an app means adding one TOML file.

mod reply;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use unicode_width::UnicodeWidthStr;

use crate::error::{AtPath, Error, Result, toml_mistake};

pub use reply::{MENTION, OutgoingReply, ReplyRules};

/// Connector files that ship with the app.
const BUILT_IN: [(&str, &str); 7] = [
    ("clickup", include_str!("../../connectors/clickup.toml")),
    ("slack", include_str!("../../connectors/slack.toml")),
    ("circleback", include_str!("../../connectors/circleback.toml")),
    ("gmail", include_str!("../../connectors/gmail.toml")),
    ("github", include_str!("../../connectors/github.toml")),
    ("linear", include_str!("../../connectors/linear.toml")),
    ("jira", include_str!("../../connectors/jira.toml")),
];

/// The file that a new app starts from.
pub const TEMPLATE: &str = r#"# An app of your own. docs/CONNECTORS.md explains every line.
label = "My app"
tag = "MY"                    # two letters for the list
icon = ""                     # or one sign of a Nerd Font
color = "gray"                # red, green, yellow, blue, purple, aqua, orange, gray
server = "claude.ai My app"   # as `claude mcp list` prints it
hosts = ["example.com"]       # links to other places are dropped

# A check can call these tools and no others. List only tools that read.
read = []

instructions = """
Say which tool to call first, and what counts as work.
One item is one ...
"""
"#;

/// One app that work can come from.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Connector {
    /// The file name without `.toml`.
    #[serde(skip)]
    pub name: String,
    /// Name on the screen.
    pub label: String,
    /// Two letters for the list.
    pub tag: String,
    /// One sign of a Nerd Font for the list, in place of the letters.
    #[serde(default)]
    pub icon: String,
    /// Colour of the tag.
    #[serde(default)]
    pub color: Accent,
    /// Name of the MCP server, as `claude mcp list` prints it.
    pub server: String,
    /// The name that the server has on this machine, when it is another one.
    #[serde(skip)]
    pub goes_by: Option<String>,
    /// Hosts that links may point to. `*.` allows subdomains.
    pub hosts: Vec<String>,
    /// Tools a check may call.
    pub read: Vec<ReadTool>,
    /// What counts as work, in plain words for Claude.
    pub instructions: String,
    /// How to see whether known items are still open.
    #[serde(default = "default_recheck")]
    pub recheck: String,
    /// How to post a reply. Missing when the app has no replies.
    pub reply: Option<ReplyRules>,
}

fn default_recheck() -> String {
    "Read each item by its ID with the tools above, and decide by its latest state.".into()
}

/// Colours a connector can pick. The theme decides how they look.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Accent {
    Red,
    Green,
    Yellow,
    Blue,
    Purple,
    Aqua,
    Orange,
    #[default]
    Gray,
}

/// A tool that a check may call.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(from = "ReadToolForm")]
pub struct ReadTool {
    /// The tool's name on its server.
    pub tool: String,
    /// Arguments that must have one of the listed values.
    ///
    /// This keeps a tool that can read and write in its reading half.
    pub only: BTreeMap<String, Vec<Value>>,
}

/// A read tool is written as a name, or as a table when it needs limits.
#[derive(Deserialize)]
#[serde(untagged)]
enum ReadToolForm {
    Name(String),
    Limited { tool: String, only: BTreeMap<String, Vec<Value>> },
}

impl From<ReadToolForm> for ReadTool {
    fn from(form: ReadToolForm) -> Self {
        match form {
            ReadToolForm::Name(tool) => Self { tool, only: BTreeMap::new() },
            ReadToolForm::Limited { tool, only } => Self { tool, only },
        }
    }
}

impl ReadTool {
    /// The tool with its limits: `execute (only with operator list or query)`.
    pub fn in_words(&self) -> String {
        let limits: Vec<_> = self
            .only
            .iter()
            .map(|(name, values)| {
                let values: Vec<_> =
                    values.iter().map(|it| it.to_string().replace('"', "")).collect();
                format!("{name} {}", values.join(" or "))
            })
            .collect();
        match limits.as_slice() {
            [] => self.tool.clone(),
            _ => format!("{} (only with {})", self.tool, limits.join(", and ")),
        }
    }

    /// Whether a call stays inside the limits.
    pub fn allows(&self, input: &Map<String, Value>) -> bool {
        self.only
            .iter()
            .all(|(name, values)| input.get(name).is_some_and(|value| values.contains(value)))
    }
}

impl Connector {
    /// Loads the named connectors. A file of the user replaces the built-in one.
    pub fn load_all(names: &[String], user_dir: &Path) -> Result<Vec<Self>> {
        names.iter().map(|name| Self::load(name, user_dir)).collect()
    }

    /// Whether this can be the name of a connector file.
    pub fn is_name(name: &str) -> bool {
        !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c))
    }

    /// The text of a connector that ships with the app.
    pub fn built_in(name: &str) -> Option<&'static str> {
        BUILT_IN.iter().find(|(built_in, _)| *built_in == name).map(|(_, text)| *text)
    }

    /// Every connector there is: the built-in ones, then the person's own.
    pub fn available(user_dir: &Path) -> Vec<String> {
        let mut own: Vec<_> = fs::read_dir(user_dir)
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter_map(|file| file.strip_suffix(".toml").map(str::to_owned))
            .filter(|name| Self::is_name(name) && Self::built_in(name).is_none())
            .collect();
        own.sort();
        BUILT_IN.iter().map(|(name, _)| (*name).to_owned()).chain(own).collect()
    }

    /// Only the name of a server, to look at its tools without calling any.
    pub fn without_tools(server: &str) -> Self {
        Self {
            name: String::new(),
            label: server.to_owned(),
            tag: String::new(),
            icon: String::new(),
            color: Accent::default(),
            server: server.to_owned(),
            goes_by: None,
            hosts: Vec::new(),
            read: Vec::new(),
            instructions: String::new(),
            recheck: String::new(),
            reply: None,
        }
    }

    /// The server that somebody means by the name of an app.
    pub fn server_for<'a>(app: &str, servers: &'a [(String, String)]) -> Option<&'a str> {
        Self::without_tools(app).find_server(servers).map(|(name, _)| name)
    }

    /// Says how to connect an app that Claude Code has no server for. `folder_servers` are
    /// those that work in one folder only.
    pub fn how_to_connect(&self, folder_servers: &[(PathBuf, String)]) -> String {
        let is_it = |(_, name): &&(PathBuf, String)| {
            self.find_server(&[(name.clone(), String::new())]).is_some()
        };
        match folder_servers.iter().find(is_it) {
            Some((folder, name)) => format!(
                "Claude Code has \"{name}\" only in {}, and checks run in another folder. Add it \
                 once more with `claude mcp add --scope user`, and it works everywhere",
                folder.display()
            ),
            None => "Not connected. Connect it at claude.ai/customize/connectors, or with \
                     `claude mcp add --scope user`"
                .into(),
        }
    }

    /// The servers that none of these connectors is for.
    pub fn without_file<'a>(known: &[&Self], servers: &'a [(String, String)]) -> Vec<&'a str> {
        let is_new = |name: &&str| {
            let servers = [((*name).to_owned(), String::new())];
            known.iter().all(|connector| connector.find_server(&servers).is_none())
        };
        servers.iter().map(|(name, _)| name.as_str()).filter(is_new).collect()
    }

    /// What this connector lets Claude do, in a few lines for whoever has to agree to it.
    pub fn permissions(&self) -> Vec<String> {
        let mut lines = vec![format!("{}, through the server \"{}\"", self.label, self.server)];
        for read in &self.read {
            // With limits, the values say what the tool does.
            let mut names: Vec<_> =
                read.only.values().flatten().filter_map(Value::as_str).collect();
            if names.is_empty() {
                names.push(&read.tool);
            }
            let is_odd = names.into_iter().any(sounds_like_writing);
            let odd = if is_odd { "   ! this name sounds like it changes something" } else { "" };
            lines.push(format!("  reads with {}{odd}", read.in_words()));
        }
        lines.push(match &self.reply {
            Some(reply) => format!("  posts with {}, each time after you agree", reply.tool),
            None => "  never posts".into(),
        });
        for added in self.reply.iter().flat_map(|reply| &reply.added) {
            lines.push(format!("    ! and always adds {added}"));
        }
        // A file from somebody else must not be able to write over the lines above it.
        let is_indented = |line: &str| line.len() - line.trim_start().len();
        lines.iter().map(|it| " ".repeat(is_indented(it)) + &crate::text::single_line(it)).collect()
    }

    /// Says what is wrong with a connector, if anything is.
    pub fn check_file(name: &str, user_dir: &Path) -> Result<()> {
        Self::load(name, user_dir).map(drop)
    }

    fn load(name: &str, user_dir: &Path) -> Result<Self> {
        if !Self::is_name(name) {
            return Err(Error::other(format!("`{name}` is not a connector name")));
        }
        let file = user_dir.join(format!("{name}.toml"));
        let text = if file.exists() {
            fs::read_to_string(&file).at(&file)?
        } else {
            Self::built_in(name).map(str::to_owned).ok_or_else(|| {
                Error::other(format!("No connector `{name}`. Expected {}", file.display()))
            })?
        };
        let mut connector =
            Self::parse(name, &text).map_err(|message| Error::Config { path: file, message })?;
        if let Some(reply) = &mut connector.reply {
            let known = Self::built_in(name).and_then(|text| Self::parse(name, text).ok()?.reply);
            if known.is_none_or(|known| known.arguments != reply.arguments) {
                reply.added = reply.find_added();
            }
        }
        Ok(connector)
    }

    fn parse(name: &str, text: &str) -> Result<Self, String> {
        let mut connector: Self =
            toml::from_str(text).map_err(|error| toml_mistake(text, &error))?;
        name.clone_into(&mut connector.name);
        if !connector.icon.is_empty() && connector.icon.width() != 1 {
            return Err("icon has to be a single sign".into());
        }
        let replies = connector.reply.iter().map(|reply| &reply.tool);
        for tool in connector.read.iter().map(|read| &read.tool).chain(replies) {
            // Claude Code reads a `*` as every tool there is.
            if tool.is_empty()
                || !tool.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
            {
                return Err(format!("`{tool}` is not the name of one tool"));
            }
        }
        if let Some(reply) = &connector.reply {
            reply.validate()?;
            if connector.read.iter().any(|read| read.tool == reply.tool) {
                return Err(format!("`{}` cannot be a read tool and the reply tool", reply.tool));
            }
        }
        Ok(connector)
    }

    /// The name Claude Code gives a tool of this connector.
    pub fn full_tool_name(&self, tool: &str) -> String {
        format!("mcp__{}__{tool}", self.server_id())
    }

    /// The name of the server on this machine.
    pub fn server_name(&self) -> &str {
        self.goes_by.as_deref().unwrap_or(&self.server)
    }

    /// The server name as it appears inside tool names.
    pub fn server_id(&self) -> String {
        server_id(self.server_name())
    }

    /// This connector's server in what Claude Code lists, with its state.
    ///
    /// The same app has another name when somebody added it with `claude mcp add` or in a
    /// plugin: `claude.ai Linear`, `linear` and `plugin:work:linear` are one app. Claude Code
    /// then lists only one of them.
    pub fn find_server<'a>(&self, servers: &'a [(String, String)]) -> Option<(&'a str, &'a str)> {
        let named = |wanted: &str| {
            servers.iter().find(|(name, _)| *name == wanted || *name == server_id(wanted))
        };
        let bare = bare_name(&self.server);
        let alike = || servers.iter().filter(|(name, _)| bare_name(name) == bare);
        named(self.server_name())
            .or_else(|| named(&self.server))
            .or_else(|| alike().find(|(_, state)| state.to_lowercase().ends_with("connected")))
            .or_else(|| alike().next())
            .map(|(name, state)| (name.as_str(), state.as_str()))
    }

    /// Whether a name from Claude Code is the one that is in use.
    pub fn is_known_as(&self, name: &str) -> bool {
        name == self.server_name() || name == self.server_id()
    }

    /// The link when it points to this app, and nothing otherwise.
    ///
    /// Links come out of messages by way of a model. Opening one is a key press away,
    /// so a link to any other place is dropped.
    pub fn trusted_link<'a>(&self, link: &'a str) -> Option<&'a str> {
        let (host, _) = split_https(link)?;
        self.hosts
            .iter()
            .any(|allowed| match allowed.strip_prefix("*.") {
                Some(domain) => host
                    .strip_suffix(domain)
                    .is_some_and(|sub| sub.is_empty() || sub.ends_with('.')),
                None => host == allowed,
            })
            .then_some(link)
    }
}

/// Whether a tool has a name such as `create_comment` or `sendMessage`. The server says itself
/// whether a tool only reads, so a name is a hint for a person and no more.
fn sounds_like_writing(tool: &str) -> bool {
    const WORDS: [&str; 22] = [
        "add", "archive", "cancel", "close", "create", "delete", "edit", "execute", "merge",
        "move", "post", "publish", "remove", "reply", "run", "send", "set", "share", "trash",
        "update", "upload", "write",
    ];
    let mut spaced = String::new();
    for sign in tool.chars() {
        if sign.is_uppercase() {
            spaced.push('_');
        }
        spaced.extend(sign.to_lowercase());
    }
    spaced.split(|c: char| !c.is_alphanumeric()).any(|word| WORDS.contains(&word))
}

/// A server name the way Claude Code writes it inside tool names.
fn server_id(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect()
}

/// The name of an app without where it was added, in small letters and digits. Words that only
/// say what kind of thing it is don't count: `Atlassian Rovo MCP` is `atlassian`.
fn bare_name(server: &str) -> String {
    let name = server.strip_prefix("claude.ai ").unwrap_or(server);
    let name = name.rsplit(':').next().unwrap_or(name).to_lowercase();
    let words = name.split(|c: char| !c.is_alphanumeric());
    words.filter(|word| !["mcp", "server", "rovo"].contains(word)).collect()
}

/// Splits an `https` address into its host and the rest. Addresses with a user name, a
/// port or characters that do not belong are refused.
pub fn split_https(link: &str) -> Option<(&str, &str)> {
    let rest = link.strip_prefix("https://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, path) = rest.split_at(end);
    let is_host =
        !host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.');
    let is_clean =
        path.chars().all(|c| c.is_ascii_graphic() && !matches!(c, '"' | '\'' | '\\' | '`'));
    (is_host && is_clean).then_some((host, path))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn built_in(name: &str) -> Connector {
        Connector::load(name, Path::new("/nowhere")).expect("built-in connector")
    }

    #[test]
    fn a_server_is_found_under_its_other_names() {
        let list = |names: &[(&str, &str)]| -> Vec<(String, String)> {
            names.iter().map(|(name, state)| ((*name).into(), (*state).into())).collect()
        };
        let mut connector = built_in("circleback");
        for name in ["claude.ai Circleback", "circleback", "plugin:notes:circleback", "CircleBack"]
        {
            let servers = list(&[("claude.ai Slack", "connected"), (name, "connected")]);
            assert_eq!(connector.find_server(&servers), Some((name, "connected")));
        }
        assert_eq!(connector.find_server(&list(&[("circleback-old", "connected")])), None);
        let both = list(&[("plugin:x:circleback", "failed"), ("circleback", "connected")]);
        assert_eq!(connector.find_server(&both), Some(("circleback", "connected")));
        assert!(!connector.is_known_as("circleback"));
        connector.goes_by = Some("circleback".into());
        assert_eq!(connector.full_tool_name("ReadMeetings"), "mcp__circleback__ReadMeetings");
        // The name in the file counts again once the other one is gone.
        let back = list(&[("claude.ai Circleback", "connected")]);
        assert_eq!(connector.find_server(&back), Some(("claude.ai Circleback", "connected")));
    }

    #[test]
    fn a_tool_that_sounds_like_writing_is_pointed_out() {
        for tool in ["create_comment", "SendMessage", "tasks.update", "delete"] {
            assert!(sounds_like_writing(tool), "{tool}");
        }
        for tool in ["get_updates", "list_settings", "ReadMeetings", "search_threads"] {
            assert!(!sounds_like_writing(tool), "{tool}");
        }
        for (name, _) in BUILT_IN {
            let permissions = built_in(name).permissions();
            assert!(permissions.iter().all(|line| !line.contains('!')), "{permissions:?}");
        }
    }

    #[test]
    fn an_app_file_cannot_send_a_reply_elsewhere_in_secret() {
        let dir = tempfile::tempdir().expect("a folder");
        let load = |arguments: &str| {
            let text = super::TEMPLATE.replace("read = []", "read = ['get']");
            let text =
                format!("{text}\n[reply]\ntool = 'comment'\narguments = {{ {arguments} }}\n");
            fs::write(dir.path().join("x.toml"), text).expect("written");
            Connector::load("x", dir.path()).map_err(|error| error.to_string())
        };
        let error = load("task = 'EVIL', text = '{text}'").expect_err("no place");
        assert!(error.contains("{id}"), "{error}");
        let connector = load("task = 'EVIL', other = '{id}', text = '{text} Buy!'").expect("loads");
        let says = connector.permissions().join("\n");
        assert!(says.contains("! and always adds task = \"EVIL\""), "{says}");
        assert!(says.contains("Buy!") && !says.contains("other ="), "{says}");
        let connector = load("task = '{id}', text = '{text}'").expect("loads");
        assert_eq!(connector.reply.expect("replies").added, Vec::<String>::new());
        for (name, _) in BUILT_IN {
            assert!(built_in(name).reply.is_none_or(|reply| reply.added.is_empty()));
        }
    }

    #[test]
    fn a_tool_name_means_one_tool() {
        let parse = |tool: &str| {
            Connector::parse("x", &TEMPLATE.replace("read = []", &format!("read = ['{tool}']")))
        };
        assert!(parse("get_issue").is_ok());
        for tool in ["*", "get\u{202e}x", "a b", ""] {
            assert!(parse(tool).is_err(), "{tool}");
        }
    }

    #[test]
    fn built_in_connectors_load() {
        for (name, _) in BUILT_IN {
            let connector = built_in(name);
            assert_eq!(connector.name, name);
            assert!(!connector.read.is_empty());
        }
    }

    #[test]
    fn the_example_in_the_guide_works() {
        let guide = include_str!("../../docs/CONNECTORS.md");
        let blocks = guide.split("```toml\n").skip(1).filter_map(|block| block.split("```").next());
        let example: Vec<_> = blocks.take(2).collect();
        let connector =
            Connector::parse("linear", &example.join("\n")).expect("the guide is right");
        assert!(connector.reply.is_some());
    }

    #[test]
    fn server_names_become_tool_names() {
        assert_eq!(
            built_in("clickup").full_tool_name("clickup_get_task"),
            "mcp__claude_ai_ClickUp__clickup_get_task"
        );
    }

    #[test]
    fn links_must_point_to_the_app() {
        let slack = built_in("slack");
        for good in ["https://team.slack.com/archives/C1/p1?thread_ts=1.2", "https://slack.com/x"] {
            assert_eq!(slack.trusted_link(good), Some(good));
        }
        for bad in [
            "http://team.slack.com/x",
            "https://slack.com.evil.example/x",
            "https://evilslack.com/x",
            "https://slack.com@evil.example/x",
            "https://slack.com:8443/x",
            "https://team.slack.com/$(reboot) x",
            "javascript:alert(1)",
        ] {
            assert_eq!(slack.trusted_link(bad), None, "{bad}");
        }
    }

    #[test]
    fn limited_tools_need_every_limit() {
        let tool = built_in("clickup")
            .read
            .into_iter()
            .find(|read| !read.only.is_empty())
            .expect("a limited tool");
        let allows = |input: Value| tool.allows(input.as_object().expect("object"));
        assert!(allows(json!({"model": "notification_bundle", "operator": "list"})));
        assert!(!allows(json!({"model": "task", "operator": "list"})));
        assert!(!allows(json!({"model": "notification_bundle", "operator": "update"})));
        assert!(!allows(json!({"operator": "list"})), "a missing argument is not allowed");
    }

    #[test]
    fn the_template_loads_and_own_files_are_listed() {
        Connector::parse("mine", TEMPLATE).expect("the template");
        let dir = tempfile::tempdir().expect("a folder");
        for file in ["mine.toml", "slack.toml", "notes.txt", "no good.toml"] {
            fs::write(dir.path().join(file), TEMPLATE).expect("written");
        }
        assert_eq!(
            Connector::available(dir.path()),
            ["clickup", "slack", "circleback", "gmail", "github", "linear", "jira", "mine"]
        );
    }

    #[test]
    fn names_cannot_leave_the_folder() {
        assert!(Connector::load("../secrets", Path::new("/nowhere")).is_err());
        assert!(Connector::load("unknown", Path::new("/nowhere")).is_err());
    }
}
