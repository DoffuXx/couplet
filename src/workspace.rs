//! Everything a command needs, opened once.

use std::path::{Path, PathBuf};

use crate::claude::Claude;
use crate::config::{Config, OpenIn};
use crate::connector::{Connector, ReplyRules};
use crate::error::Result;
use crate::inbox::{Item, Store};
use crate::paths::{Paths, create_private_dir};
use crate::session::{self, LaunchOptions, Sessions, Tag};

/// Settings, connectors, the inbox and the `claude` binary.
#[derive(Debug)]
pub struct Workspace {
    /// Where files live.
    pub paths: Paths,
    /// The settings.
    pub config: Config,
    /// The connectors that `check.sources` names.
    pub connectors: Vec<Connector>,
    /// The binary.
    pub claude: Claude,
    /// The inbox.
    pub store: Store,
}

impl Workspace {
    /// Reads the settings and opens the inbox. Creates what is missing.
    pub fn open(paths: Paths) -> Result<Self> {
        let config = Config::load(&paths.config_file())?;
        create_private_dir(&paths.data_dir)?;
        let mut connectors = Connector::load_all(&config.check.sources, &paths.connectors_dir())?;
        let store = Store::open(&paths.database())?.with_journal(config.markdown_folder());
        use_server_names(&mut connectors, &store)?;
        let claude = Claude::new(config.claude.clone(), paths.clone());
        Ok(Self { paths, config, connectors, claude, store })
    }

    /// The same workspace with its own database connection, for another thread.
    pub fn for_thread(&self) -> Result<Self> {
        let mut connectors = self.connectors.clone();
        let store = Store::open(&self.paths.database())?;
        let store = store.with_journal(self.config.markdown_folder());
        // Another check may have found one since.
        use_server_names(&mut connectors, &store)?;
        Ok(Self {
            paths: self.paths.clone(),
            config: self.config.clone(),
            connectors,
            claude: self.claude.clone(),
            store,
        })
    }

    /// Remembers what the server of a connector is called on this machine.
    pub fn remember_server(&self, connector: &Connector, name: &str) -> Result<()> {
        self.store.remember(&server_key(connector), name)
    }

    /// The connector an item came from.
    pub fn connector_of(&self, item: &Item) -> Option<&Connector> {
        self.connectors.iter().find(|connector| connector.name == item.source)
    }

    /// What opens and resumes sessions.
    pub fn sessions(&self) -> Sessions<'_> {
        Sessions { claude: &self.claude, paths: &self.paths, store: &self.store }
    }

    /// How a reply to this item is posted. Nothing when it has no place for one.
    pub fn reply_rules(&self, item: &Item) -> Option<(&Connector, &ReplyRules)> {
        let connector = self.connector_of(item)?;
        Some((connector, connector.reply.as_ref()?))
    }

    /// The folder of an item: where its session is, else its project, else the last one
    /// that was used for the same place. Nothing when it has to be asked for.
    pub fn known_folder(&self, item: &Item) -> Result<Option<PathBuf>> {
        if let Some(session) = &item.session {
            return Ok(Some(session.folder.clone()));
        }
        if let Some(project) = self.config.project_of(item) {
            return Ok(Some(project.path.clone()));
        }
        Ok(self.store.setting(&folder_key(item))?.map(PathBuf::from))
    }

    /// How a session of this item starts in a folder when nobody says otherwise.
    pub fn launch_options(&self, item: &Item, folder: PathBuf) -> LaunchOptions {
        LaunchOptions {
            worktree: item.triage.coding && folder.join(".git").exists(),
            folder,
            remote_control: false,
            mode: self.config.claude.session_mode,
            open_in: self.config.tmux.open,
            words: String::new(),
        }
    }

    /// Goes to the session that waits for the person: those that ask before those that are
    /// ready, and the one after it when one of them is in front already. From the inbox, `last`
    /// is the one that this key went to before, so pressing it again visits all of them. A
    /// session that was prepared in the background opens in `place`. Returns where it went.
    pub fn open_next_session(&self, last: Option<i64>, place: OpenIn) -> Result<Option<i64>> {
        let items = self.store.items()?;
        let mut waiting: Vec<_> = items.iter().filter(|item| item.session_waits()).collect();
        waiting.sort_by_key(|item| (!item.session_asks_you(), item.id));
        let current = session::current_tag()?;
        let is_last = |item: &&Item| match &current {
            Some(tag) => Tag::new(&self.paths, item.id) == *tag,
            None => last == Some(item.id),
        };
        let after = waiting.iter().position(is_last).map_or(0, |at| at + 1);
        let Some(item) = waiting.get(after).or(waiting.first()) else {
            return Ok(None);
        };
        let Some(folder) = self.known_folder(item)? else {
            return Ok(None);
        };
        let options = LaunchOptions { open_in: place, ..self.launch_options(item, folder) };
        self.sessions().open(item, &options)?;
        Ok(Some(item.id))
    }

    /// Folders to choose from: the projects of the settings, the current folder, and what
    /// the person already trusts in Claude Code.
    pub fn folders(&self) -> Vec<PathBuf> {
        let mut folders = Vec::new();
        let projects = self.config.projects.iter().map(|project| project.path.clone());
        for folder in projects.chain(std::env::current_dir()).chain(self.claude.trusted_folders()) {
            if folder.is_dir() && !folders.contains(&folder) {
                folders.push(folder);
            }
        }
        folders
    }

    /// Remembers the folder for the next item from the same place.
    pub fn remember_folder(&self, item: &Item, folder: &Path) -> Result<()> {
        self.store.remember(&folder_key(item), &folder.to_string_lossy())
    }
}

/// The name in the file is part of the key, so a change there always counts.
fn server_key(connector: &Connector) -> String {
    format!("server:{}", connector.server)
}

fn use_server_names(connectors: &mut [Connector], store: &Store) -> Result<()> {
    for connector in connectors {
        connector.goes_by = store.setting(&server_key(connector))?;
    }
    Ok(())
}

fn folder_key(item: &Item) -> String {
    format!("folder:{}:{}", item.source, item.place)
}
