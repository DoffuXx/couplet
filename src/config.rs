//! `config.toml`: every setting has a default, so the file can be empty.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use jiff::SignedDuration;
use jiff::civil::Time;
use serde::{Deserialize, Deserializer, de};

use crate::clock::{Hours, parse_duration};
use crate::connector::Accent;
use crate::error::{AtPath, Error, Result, toml_mistake};
use crate::inbox::Item;
use crate::paths::{create_private_dir, create_private_file};

/// The file that `couplet init` writes.
pub const TEMPLATE: &str = include_str!("../contrib/config.toml");

/// Statuses that mean that a task is over in most teams.
const FINISHED: [&str; 16] = [
    "done",
    "complete",
    "completed",
    "closed",
    "resolved",
    "fixed",
    "deployed",
    "released",
    "shipped",
    "live",
    "rejected",
    "cancelled",
    "canceled",
    "won't do",
    "duplicate",
    "archived",
];

/// All settings.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Colours and signs.
    pub look: Look,
    /// Days without an answer before a waiting item comes back. `0` turns it off.
    pub follow_up_days: u16,
    /// When the day starts, for items that come back in the morning.
    pub morning: Time,
    /// Whether the inbox opens with the morning brief, once a day.
    pub brief: bool,
    /// How the `claude` binary is used.
    pub claude: ClaudeConfig,
    /// What is checked, and when.
    pub check: CheckConfig,
    /// Where sessions open.
    pub tmux: TmuxConfig,
    /// Whether replies can be posted from here at all.
    pub send: bool,
    /// Desktop notifications.
    pub notify: bool,
    /// Keys of the person's own, and the names of what they do.
    pub keys: BTreeMap<String, String>,
    /// Colours that the person chose for people and topics. The others get one by their name.
    pub colors: BTreeMap<String, Accent>,
    /// Lets other apps ring the doorbell. Off when missing.
    pub webhook: Option<WebhookConfig>,
    /// Folders that work can happen in.
    #[serde(rename = "project")]
    pub projects: Vec<Project>,
}

/// Colours and signs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Look {
    /// `auto`, or the name of a theme.
    pub theme: String,
    /// The signs next to words.
    pub icons: IconSet,
    /// Leaves out the background of the theme, so the one of the terminal shows.
    pub transparent: bool,
}

/// Where the signs next to words come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum IconSet {
    /// A Nerd Font, which the terminal has to use.
    #[default]
    Nerd,
    /// Signs and letters that every font has.
    Plain,
}

impl IconSet {
    /// The value in the settings.
    pub fn name(self) -> &'static str {
        match self {
            Self::Nerd => "nerd",
            Self::Plain => "plain",
        }
    }
}

/// How the `claude` binary is used.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClaudeConfig {
    /// Name or path of the binary.
    pub command: String,
    /// Environment variables for it, such as `CLAUDE_CONFIG_DIR` for a second account.
    pub env: BTreeMap<String, String>,
    /// Model that reads the connectors.
    pub check_model: String,
    /// Model that writes a reply from your rough words.
    pub draft_model: String,
    /// Model for sessions. Claude Code's own default when missing.
    pub session_model: Option<String>,
    /// Permission mode a new session starts in.
    pub session_mode: SessionMode,
    /// A check stops when its estimated cost passes this many dollars.
    pub max_usd_per_check: f64,
    /// A check stops after this long.
    #[serde(deserialize_with = "duration")]
    pub timeout: SignedDuration,
}

/// Permission modes that make sense for a session about somebody else's message.
///
/// Modes that skip questions are missing on purpose: the text comes from other people.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "camelCase")]
#[value(rename_all = "camelCase")]
pub enum SessionMode {
    /// Claude reads and plans, and changes nothing before you agree.
    Plan,
    /// Claude asks before each change.
    Manual,
    /// Claude edits files without asking, and asks for the rest.
    AcceptEdits,
}

impl SessionMode {
    /// Every mode, in the order the dialog cycles through them.
    pub const ALL: [Self; 3] = [Self::Plan, Self::Manual, Self::AcceptEdits];

    /// The mode in words.
    pub fn label(self) -> &'static str {
        match self {
            Self::Plan => "plans first, changes nothing",
            Self::Manual => "asks before each change",
            Self::AcceptEdits => "edits files without asking",
        }
    }

    /// The value for `--permission-mode`, and in the settings.
    pub fn flag(self) -> &'static str {
        match self {
            Self::Plan => "plan",
            Self::Manual => "manual",
            Self::AcceptEdits => "acceptEdits",
        }
    }
}

/// What is checked, and when.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CheckConfig {
    /// Connectors to read, by file name.
    pub sources: Vec<String>,
    /// Time between automatic checks. Off when missing: then only a key press checks.
    #[serde(deserialize_with = "optional_duration")]
    pub every: Option<SignedDuration>,
    /// Automatic checks only run in these hours.
    #[serde(deserialize_with = "optional_hours")]
    pub during: Option<Hours>,
    /// Automatic checks stop for the day after this many.
    pub max_per_day: u32,
    /// How far the very first check looks back.
    pub first_check_days: u16,
    /// Statuses that mean that a task is over.
    pub finished: Vec<String>,
}

/// Where sessions open.
#[derive(Debug, Clone, Copy, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TmuxConfig {
    /// Pane or window.
    pub open: OpenIn,
}

/// Where a session opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OpenIn {
    /// Beside the inbox when the terminal is wide, otherwise in a new window.
    #[default]
    Auto,
    /// A pane on the right.
    Right,
    /// A pane below.
    Below,
    /// A new window.
    Window,
}

impl OpenIn {
    /// Every choice, in the order the dialog cycles through them.
    pub const ALL: [Self; 4] = [Self::Auto, Self::Right, Self::Below, Self::Window];

    /// The value in the settings.
    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Right => "right",
            Self::Below => "below",
            Self::Window => "window",
        }
    }

    /// The choice in words.
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "automatic",
            Self::Right => "pane on the right",
            Self::Below => "pane below",
            Self::Window => "new window",
        }
    }
}

/// The doorbell for other apps.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebhookConfig {
    /// Address to listen on. Put a tunnel in front of it, never open it to the internet.
    #[serde(default = "default_listen")]
    pub listen: String,
    /// Last part of the address. Whoever knows it can start a check.
    pub secret: String,
    /// Shortest time between two checks that the doorbell starts.
    #[serde(default = "default_gap", deserialize_with = "duration")]
    pub min_gap: SignedDuration,
}

/// A folder that work can happen in.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    /// Name in dialogs.
    pub name: String,
    /// The folder. `~` is allowed.
    #[serde(deserialize_with = "home_path")]
    pub path: PathBuf,
    /// Items belong here when their reference, place or title contains one of these.
    #[serde(default, rename = "match")]
    pub matches: Vec<String>,
}

/// Whether a status is one of the finished ones. Only letters and digits count, because teams
/// like to write `✅ Done`.
pub fn is_finished(status: &str, finished: &[String]) -> bool {
    let plain = |text: &str| -> String {
        text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
    };
    let status = plain(status);
    !status.is_empty() && finished.iter().any(|finished| plain(finished) == status)
}

impl Default for Config {
    fn default() -> Self {
        Self {
            look: Look::default(),
            follow_up_days: 3,
            morning: Time::constant(9, 0, 0, 0),
            brief: true,
            claude: ClaudeConfig::default(),
            check: CheckConfig::default(),
            tmux: TmuxConfig::default(),
            send: true,
            notify: true,
            keys: BTreeMap::new(),
            colors: BTreeMap::new(),
            webhook: None,
            projects: Vec::new(),
        }
    }
}

impl Default for Look {
    fn default() -> Self {
        Self { theme: "auto".into(), icons: IconSet::default(), transparent: false }
    }
}

impl Default for ClaudeConfig {
    fn default() -> Self {
        Self {
            command: "claude".into(),
            env: BTreeMap::new(),
            check_model: "haiku".into(),
            draft_model: "sonnet".into(),
            session_model: None,
            session_mode: SessionMode::Plan,
            max_usd_per_check: 0.5,
            timeout: SignedDuration::from_mins(5),
        }
    }
}

impl Default for CheckConfig {
    fn default() -> Self {
        Self {
            sources: Vec::new(),
            every: None,
            during: None,
            max_per_day: 20,
            first_check_days: 3,
            finished: FINISHED.map(String::from).to_vec(),
        }
    }
}

impl Config {
    /// The colour of a person or a topic. It comes from the name, so it is the same tomorrow,
    /// in another window and on another computer.
    pub fn color_of(&self, name: &str) -> Accent {
        // Red asks for something, and green is the person at this keyboard.
        const COLORS: [Accent; 5] =
            [Accent::Blue, Accent::Yellow, Accent::Purple, Accent::Aqua, Accent::Orange];
        let name = name.trim().to_lowercase();
        let own = self.colors.iter().find(|(own, _)| own.trim().to_lowercase() == name);
        if let Some((_, color)) = own {
            return *color;
        }
        // FNV-1a. The hasher of Rust may give other numbers in a later version.
        let hash = name
            .bytes()
            .fold(0x811c_9dc5_u32, |hash, byte| (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193));
        COLORS[usize::try_from(hash).unwrap_or(0) % COLORS.len()]
    }

    /// Reads the file. A missing file means defaults.
    pub fn load(file: &Path) -> Result<Self> {
        let text = match fs::read_to_string(file) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self::default());
            }
            Err(error) => return Err(error).at(file),
        };
        let config: Self = toml::from_str(&text).map_err(|error| Error::Config {
            path: file.into(),
            message: toml_mistake(&text, &error),
        })?;
        config
            .validate()
            .map_err(|message| Error::Config { path: file.into(), message: message.into() })?;
        Ok(config)
    }

    fn validate(&self) -> Result<(), &'static str> {
        if let Some(webhook) = &self.webhook {
            let is_plain = webhook.secret.chars().all(|c| c.is_ascii_alphanumeric());
            if webhook.secret.len() < 24 || !is_plain {
                return Err("webhook.secret needs at least 24 letters and digits. \
                            Try: openssl rand -hex 24");
            }
            let is_local = webhook
                .listen
                .parse::<std::net::SocketAddr>()
                .is_ok_and(|address| address.ip().is_loopback());
            if !is_local {
                return Err("webhook.listen has to be a local address such as 127.0.0.1:8787");
            }
        }
        if self.claude.max_usd_per_check.is_nan() || self.claude.max_usd_per_check <= 0.0 {
            return Err("claude.max_usd_per_check has to be more than 0");
        }
        Ok(())
    }

    /// The first project whose `match` words fit an item.
    pub fn project_of(&self, item: &Item) -> Option<&Project> {
        let texts = [&item.reference, &item.place, &item.title].map(|text| text.to_lowercase());
        self.projects.iter().find(|project| {
            project
                .matches
                .iter()
                .map(|word| word.trim().to_lowercase())
                .any(|word| !word.is_empty() && texts.iter().any(|text| text.contains(&word)))
        })
    }
}

/// Writes the settings file with every default in it, unless there is one. Says whether it
/// did.
pub fn create_file(file: &Path) -> Result<bool> {
    if file.exists() {
        return Ok(false);
    }
    // The settings can hold the secret of the webhook.
    if let Some(dir) = file.parent() {
        create_private_dir(dir)?;
    }
    create_private_file(file)?;
    fs::write(file, TEMPLATE).at(file)?;
    Ok(true)
}

/// Changes single settings in the file, and leaves its comments and its order alone. A
/// setting is named by its table, which is empty for the ones at the top, and its key.
pub fn change_file(file: &Path, settings: &[(&str, &str, toml_edit::Value)]) -> Result<()> {
    create_file(file)?;
    let text = fs::read_to_string(file).at(file)?;
    // Written in place, so a file that is a link into somebody's dotfiles stays one.
    fs::write(file, changed(&text, settings)?).at(file)
}

fn changed(text: &str, settings: &[(&str, &str, toml_edit::Value)]) -> Result<String> {
    let mut document: toml_edit::DocumentMut =
        text.parse().map_err(|error| Error::other(format!("config.toml: {error}")))?;
    for (table, key, value) in settings {
        let item = match *table {
            "" => &mut document[key],
            table => &mut document.entry(table).or_insert_with(toml_edit::table)[key],
        };
        match item.as_value_mut() {
            // The spaces and the comment behind the old value belong to the line.
            Some(old) => {
                let decor = old.decor().clone();
                *old = value.clone();
                *old.decor_mut() = decor;
            }
            None => *item = toml_edit::value(value.clone()),
        }
    }
    Ok(document.to_string())
}

/// Replaces a leading `~` with the home folder.
pub fn expand_home(path: &str) -> PathBuf {
    let home = directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf());
    match (path.strip_prefix('~'), home) {
        (Some(""), Some(home)) => home,
        (Some(rest), Some(home)) if rest.starts_with('/') => home.join(&rest[1..]),
        _ => PathBuf::from(path),
    }
}

fn default_listen() -> String {
    "127.0.0.1:8787".into()
}

fn default_gap() -> SignedDuration {
    SignedDuration::from_mins(10)
}

fn home_path<'de, D: Deserializer<'de>>(input: D) -> Result<PathBuf, D::Error> {
    Ok(expand_home(&String::deserialize(input)?))
}

fn duration<'de, D: Deserializer<'de>>(input: D) -> Result<SignedDuration, D::Error> {
    let text = String::deserialize(input)?;
    parse_duration(&text)
        .ok_or_else(|| de::Error::custom(format!("`{text}` is not a time such as 30m or 2h")))
}

fn optional_duration<'de, D>(input: D) -> Result<Option<SignedDuration>, D::Error>
where
    D: Deserializer<'de>,
{
    duration(input).map(Some)
}

fn optional_hours<'de, D: Deserializer<'de>>(input: D) -> Result<Option<Hours>, D::Error> {
    let text = String::deserialize(input)?;
    Hours::parse(&text)
        .map(Some)
        .ok_or_else(|| de::Error::custom(format!("`{text}` is not a range such as 08:00-19:00")))
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;

    use super::*;
    use crate::inbox::Kind;

    fn parse(text: &str) -> Result<Config, String> {
        let config: Config = toml::from_str(text).map_err(|error| error.to_string())?;
        config.validate()?;
        Ok(config)
    }

    #[test]
    fn the_template_is_valid_and_equals_the_defaults() {
        let template = parse(TEMPLATE).expect("template");
        assert_eq!(format!("{template:?}"), format!("{:?}", Config::default()));
    }

    #[test]
    fn changing_a_setting_keeps_the_rest_of_the_file() {
        let look = |text: &str| changed(text, &[("look", "theme", "nord".into())]);
        let file = look(TEMPLATE).expect("changed");
        assert_eq!(file, TEMPLATE.replace("theme = \"auto\"", "theme = \"nord\""));
        let file = look("notify = true # yes\n[look]\ntheme = 'auto' # mine\n[tmux]\n");
        let expected = "notify = true # yes\n[look]\ntheme = \"nord\" # mine\n[tmux]\n";
        assert_eq!(file.expect("changed"), expected);
        let top = changed("[look]\ntheme = 'auto'\n", &[("", "notify", false.into())]);
        assert_eq!(top.expect("changed"), "notify = false\n[look]\ntheme = 'auto'\n");
        assert_eq!(look("").expect("changed"), "[look]\ntheme = \"nord\"\n");
    }

    #[test]
    fn nothing_runs_by_itself_unless_asked() {
        let config = Config::default();
        assert!(config.check.every.is_none());
        assert!(config.webhook.is_none());
    }

    #[test]
    fn typing_mistakes_are_reported() {
        assert!(parse("[check]\nevrey = '15m'").is_err());
        assert!(parse("[check]\nevery = '15'").is_err());
        assert!(parse("[claude]\nsession_mode = 'bypassPermissions'").is_err());
        assert!(parse("[claude]\nmax_usd_per_check = nan").is_err());
    }

    #[test]
    fn the_doorbell_needs_a_real_secret_and_stays_local() {
        let webhook = |listen: &str, secret: &str| {
            parse(&format!("[webhook]\nlisten = '{listen}'\nsecret = '{secret}'"))
        };
        let good = "a1".repeat(12);
        assert!(webhook("127.0.0.1:8787", &good).is_ok());
        assert!(webhook("0.0.0.0:8787", &good).is_err());
        assert!(webhook("127.0.0.1:8787", "short").is_err());
        assert!(webhook("127.0.0.1:8787", &"a/".repeat(12)).is_err());
    }

    #[test]
    fn projects_match_by_words() {
        let config = parse(
            "[[project]]\nname = 'shop'\npath = '/shop'\nmatch = ['WEB-', '#shop']\n\
             [[project]]\nname = 'empty'\npath = '/x'\nmatch = ['']",
        )
        .expect("config");
        let mut item = Item::new("a", "1", "Title", Kind::Mention, Timestamp::UNIX_EPOCH);
        assert_eq!(config.project_of(&item), None);
        item.reference = "web-12".into();
        assert_eq!(config.project_of(&item).map(|project| project.name.as_str()), Some("shop"));
    }
}
