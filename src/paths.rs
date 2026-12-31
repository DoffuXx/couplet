//! Where files live.
//!
//! `COUPLET_HOME` puts everything in one folder. The demo and the tests use it, so
//! they can never touch the real inbox.

use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use directories::ProjectDirs;

use crate::error::{AtPath, Error, Result};

/// Environment variable that overrides every location.
pub const HOME_VARIABLE: &str = "COUPLET_HOME";

/// Environment variable with the name of a profile. `couplet -p` sets it, so that everything
/// that the inbox starts belongs to the same one.
pub const PROFILE_VARIABLE: &str = "COUPLET_PROFILE";

/// The folders this app reads and writes.
#[derive(Debug, Clone)]
pub struct Paths {
    /// Holds `config.toml`, `connectors/`, `prompts/` and `themes/`.
    pub config_dir: PathBuf,
    /// Holds the database and the plugin.
    pub data_dir: PathBuf,
    /// The name of the profile, when it is not the one without a name.
    pub profile: Option<String>,
}

impl Paths {
    /// Finds the folders for this user and the profile that is in use.
    pub fn discover() -> Result<Self> {
        let base = Self::base()?;
        let Some(name) = std::env::var(PROFILE_VARIABLE).ok().filter(|name| !name.is_empty())
        else {
            return Ok(base);
        };
        let profiles = base.profiles();
        // A typing mistake must not open an empty inbox that looks like all is done.
        profiles.iter().find(|paths| paths.profile.as_ref() == Some(&name)).cloned().ok_or_else(
            || {
                let names: Vec<_> = profiles.iter().filter_map(|it| it.profile.clone()).collect();
                let names = if names.is_empty() { "none yet".into() } else { names.join(", ") };
                Error::other(format!(
                    "There is no profile `{name}`. There are: {names}. \
                     Make it with: couplet profile new {name}"
                ))
            },
        )
    }

    /// The folders without a profile, following the XDG rules on Linux.
    pub fn base() -> Result<Self> {
        if let Some(home) = std::env::var_os(HOME_VARIABLE).filter(|home| !home.is_empty()) {
            return Ok(Self::inside(home));
        }
        let dirs = ProjectDirs::from("", "", "couplet")
            .ok_or_else(|| Error::other("No home folder found"))?;
        Ok(Self {
            config_dir: dirs.config_dir().to_path_buf(),
            data_dir: dirs.data_dir().to_path_buf(),
            profile: None,
        })
    }

    /// Keeps everything in one folder.
    pub fn inside(home: impl Into<PathBuf>) -> Self {
        let home = home.into();
        Self { config_dir: home.clone(), data_dir: home, profile: None }
    }

    /// The folders of a profile. Settings, inbox and sessions are all its own.
    pub fn with_profile(&self, name: &str) -> Self {
        let place = Path::new("profiles").join(name);
        Self {
            config_dir: self.config_dir.join(&place),
            data_dir: self.data_dir.join(place),
            profile: Some(name.to_owned()),
        }
    }

    /// How to run Couplet for this profile, for advice that can be copied.
    pub fn command(&self) -> String {
        self.profile.as_ref().map_or("couplet".into(), |name| format!("couplet -p {name}"))
    }

    /// Every profile with a name.
    pub fn profiles(&self) -> Vec<Self> {
        let dirs = fs::read_dir(self.config_dir.join("profiles")).into_iter().flatten().flatten();
        let mut names: Vec<_> = dirs
            .filter(|dir| dir.path().is_dir())
            .filter_map(|dir| dir.file_name().into_string().ok())
            .collect();
        names.sort();
        names.iter().map(|name| self.with_profile(name)).collect()
    }

    /// The configuration file.
    pub fn config_file(&self) -> PathBuf {
        self.config_dir.join("config.toml")
    }

    /// Folder with the user's own connector files.
    pub fn connectors_dir(&self) -> PathBuf {
        self.config_dir.join("connectors")
    }

    /// Folder with the user's own prompts.
    pub fn prompts_dir(&self) -> PathBuf {
        self.config_dir.join("prompts")
    }

    /// Folder with the user's own themes.
    pub fn themes_dir(&self) -> PathBuf {
        self.config_dir.join("themes")
    }

    /// The inbox database.
    pub fn database(&self) -> PathBuf {
        self.data_dir.join("inbox.db")
    }

    /// Folder for the replies that are open in an editor.
    pub fn replies_dir(&self) -> PathBuf {
        self.data_dir.join("replies")
    }

    /// The file for editing the reply to an item. Another draft gets another file, so an
    /// editor that failed never brings old words back over newer ones.
    pub fn reply_file(&self, item_id: i64, draft: &str) -> PathBuf {
        let mut hasher = DefaultHasher::new();
        draft.hash(&mut hasher);
        self.replies_dir().join(format!("{item_id}-{:x}.md", hasher.finish()))
    }

    /// The Claude Code plugin that launched sessions load.
    pub fn plugin_dir(&self) -> PathBuf {
        self.data_dir.join("plugin")
    }

    /// Empty folder that headless runs start in, so no project settings apply.
    pub fn headless_dir(&self) -> PathBuf {
        self.data_dir.join("headless")
    }

    /// Lock file held while a check runs.
    pub fn check_lock(&self) -> PathBuf {
        self.data_dir.join("check.lock")
    }

    /// Lock file held by the one process that runs the background work.
    pub fn engine_lock(&self) -> PathBuf {
        self.data_dir.join("engine.lock")
    }
}

/// Creates an empty file that only the owner can read, unless it is there already.
pub fn create_private_file(path: &Path) -> Result<()> {
    fs::OpenOptions::new().append(true).create(true).mode(0o600).open(path).at(path)?;
    Ok(())
}

/// Creates a folder that only the owner can open, because it holds work messages.
pub fn create_private_dir(dir: &Path) -> Result<()> {
    fs::create_dir_all(dir).at(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).at(dir)
}
