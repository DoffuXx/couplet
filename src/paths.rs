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

/// The folders this app reads and writes.
#[derive(Debug, Clone)]
pub struct Paths {
    /// Holds `config.toml`, `connectors/`, `prompts/` and `themes/`.
    pub config_dir: PathBuf,
    /// Holds the database and the plugin.
    pub data_dir: PathBuf,
}

impl Paths {
    /// Finds the folders for this user, following the XDG rules on Linux.
    pub fn discover() -> Result<Self> {
        if let Some(home) = std::env::var_os(HOME_VARIABLE).filter(|home| !home.is_empty()) {
            return Ok(Self::inside(home));
        }
        let dirs = ProjectDirs::from("", "", "couplet")
            .ok_or_else(|| Error::other("No home folder found"))?;
        Ok(Self {
            config_dir: dirs.config_dir().to_path_buf(),
            data_dir: dirs.data_dir().to_path_buf(),
        })
    }

    /// Keeps everything in one folder.
    pub fn inside(home: impl Into<PathBuf>) -> Self {
        let home = home.into();
        Self { config_dir: home.clone(), data_dir: home }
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
