//! The dialog for apps and prompts: what is read, and what Claude is told.

use std::fs;
use std::path::PathBuf;

use crossterm::event::{KeyCode, KeyEvent};
use toml_edit::{Array, Value};

use super::app::{App, Request};
use super::dialog::{Dialog, Purpose};
use crate::claude::Prompt;
use crate::config::change_file;
use crate::connector::{Connector, TEMPLATE};
use crate::error::{AtPath, Error, Result};
use crate::paths::{create_private_dir, create_private_file};

/// The apps and the prompts, and the one that is marked.
#[derive(Debug)]
pub struct AppsDialog {
    pub rows: Vec<AppsRow>,
    pub choice: usize,
}

/// One line of [`AppsDialog`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AppsRow {
    /// A connector, whether checks read it, and whether the person has a file for it.
    App { name: String, is_on: bool, is_own: bool },
    /// Adds a connector.
    NewApp,
    /// A prompt, and whether the person has a file for it.
    Prompt { prompt: Prompt, is_own: bool },
}

impl App {
    pub(super) fn open_apps(&mut self, choice: usize) {
        let paths = &self.workspace.paths;
        let dir = paths.connectors_dir();
        let sources = &self.workspace.config.check.sources;
        let mut rows: Vec<_> = Connector::available(&dir)
            .into_iter()
            .map(|name| AppsRow::App {
                is_on: sources.contains(&name),
                is_own: dir.join(format!("{name}.toml")).exists(),
                name,
            })
            .collect();
        rows.push(AppsRow::NewApp);
        rows.extend(Prompt::ALL.map(|it| AppsRow::Prompt {
            prompt: it,
            is_own: fs::read_to_string(it.file(paths)).is_ok_and(|text| text != it.built_in()),
        }));
        let choice = choice.min(rows.len() - 1);
        self.dialog = Some(Dialog::Apps(AppsDialog { rows, choice }));
    }

    pub(super) fn handle_apps(&mut self, mut dialog: AppsDialog, key: KeyEvent) -> Result<()> {
        let choice = dialog.choice;
        let row = dialog.rows[choice].clone();
        match (key.code, row) {
            (KeyCode::Up | KeyCode::Char('k'), _) => dialog.choice = choice.saturating_sub(1),
            (KeyCode::Down | KeyCode::Char('j'), _) => {
                dialog.choice = (choice + 1).min(dialog.rows.len() - 1);
            }
            (KeyCode::Enter | KeyCode::Char(' '), AppsRow::App { name, .. }) => {
                // The list stays open, also when the app cannot be turned on.
                let result = self.toggle_app(&name);
                self.open_apps(choice);
                return result;
            }
            (KeyCode::Enter | KeyCode::Char(' '), AppsRow::NewApp) => {
                self.ask(Purpose::NewApp, "");
                return Ok(());
            }
            (KeyCode::Char('e'), AppsRow::App { name, .. }) => {
                self.request = Some(Request::EditApp(name));
                return Ok(());
            }
            (KeyCode::Enter | KeyCode::Char('e' | ' '), AppsRow::Prompt { prompt, .. }) => {
                self.request = Some(Request::EditPrompt(prompt));
                return Ok(());
            }
            _ => {}
        }
        self.dialog = Some(Dialog::Apps(dialog));
        Ok(())
    }

    /// Writes which apps are read, and uses it.
    fn set_sources(&mut self, sources: &[String]) -> Result<()> {
        let list: Array = sources.iter().map(String::as_str).collect();
        let file = self.workspace.paths.config_file();
        change_file(&file, &[("check", "sources", Value::Array(list))])?;
        self.load_settings()
    }

    fn toggle_app(&mut self, name: &str) -> Result<()> {
        let mut sources = self.workspace.config.check.sources.clone();
        if sources.iter().any(|source| source == name) {
            sources.retain(|source| source != name);
        } else {
            let dir = self.workspace.paths.connectors_dir();
            Connector::check_file(name, &dir)?;
            if Connector::built_in(name).is_none() {
                let app = Connector::load_all(&[name.to_owned()], &dir)?;
                let lines = app.iter().flat_map(Connector::permissions);
                let says: Vec<_> = lines.map(|line| line.trim().to_owned()).collect();
                self.say(says.join(", "));
            }
            sources.push(name.to_owned());
        }
        self.set_sources(&sources)
    }

    pub(super) fn new_app(&mut self, name: &str) -> Result<()> {
        let name = name.to_lowercase();
        if !Connector::is_name(&name) {
            return Err(Error::other("A name has only letters, digits, - and _"));
        }
        self.request = Some(Request::EditApp(name));
        Ok(())
    }

    /// Opens a file of the person for the editor. A new one starts as a copy of `start`.
    fn own_file(file: PathBuf, start: &str) -> Result<(PathBuf, bool)> {
        let is_new = !file.exists();
        if is_new {
            if let Some(dir) = file.parent() {
                create_private_dir(dir)?;
            }
            create_private_file(&file)?;
            fs::write(&file, start).at(&file)?;
        }
        Ok((file, is_new))
    }

    /// The file to edit for a request, and whether it was just made.
    pub(super) fn file_to_edit(&self, request: &Request) -> Result<(PathBuf, bool)> {
        let paths = &self.workspace.paths;
        match request {
            Request::EditApp(name) => {
                let start = Connector::built_in(name).unwrap_or(TEMPLATE);
                Self::own_file(paths.connectors_dir().join(format!("{name}.toml")), start)
            }
            Request::EditPrompt(prompt) => Self::own_file(prompt.file(paths), prompt.built_in()),
            _ => Err(Error::other("Nothing to edit")),
        }
    }

    /// Uses a connector file after the editor closed.
    pub(super) fn edited_app(&mut self, name: &str, is_new: bool) -> Result<()> {
        let dir = self.workspace.paths.connectors_dir();
        let file = dir.join(format!("{name}.toml"));
        let text = fs::read_to_string(&file).at(&file)?;
        let built_in = Connector::built_in(name);
        // A copy that says the same would keep later versions of the app away.
        if text == built_in.unwrap_or(TEMPLATE) {
            fs::remove_file(&file).at(&file)?;
            if built_in.is_none() {
                self.say("Nothing was changed, so no app was added");
                return Ok(());
            }
        }
        let mut sources = self.workspace.config.check.sources.clone();
        let is_on = sources.iter().any(|source| source == name);
        if let Err(mistake) = Connector::check_file(name, &dir) {
            // A broken file of an app that is on would keep Couplet from starting.
            if is_on {
                sources.retain(|source| source != name);
                self.set_sources(&sources)?;
            }
            return Err(Error::other(format!("{name} is off until this is fixed, e: {mistake}")));
        }
        if is_new && built_in.is_none() && !is_on {
            sources.push(name.to_owned());
            return self.set_sources(&sources);
        }
        self.load_settings()
    }

    /// Tells which words are in use after the editor closed.
    pub(super) fn edited_prompt(&mut self, prompt: Prompt) -> Result<()> {
        let file = prompt.file(&self.workspace.paths);
        let text = fs::read_to_string(&file).at(&file)?;
        if text == prompt.built_in() || text.trim().is_empty() {
            self.say(format!("The built-in {} prompt is in use", prompt.name()));
        } else {
            self.say(format!("Your {} prompt is in use", prompt.name()));
        }
        Ok(())
    }
}
