//! The settings dialog: what can be changed while the app runs, with a look at the result.

use toml_edit::Value;

use super::app::{App, Request};
use super::dialog::{Dialog, cycle};
use super::keys::Keymap;
use super::theme::{AUTO, Theme, ThemeChoice};
use crate::config::{Config, IconSet, Look, OpenIn, SessionMode, change_file};
use crate::error::Result;
use crate::workspace::Workspace;

/// The settings that the dialog can change. It keeps them until Enter saves them.
#[derive(Debug)]
pub struct SettingsDialog {
    /// Every theme there is.
    pub themes: Vec<ThemeChoice>,
    /// Colours and signs. The screen shows them at once.
    pub look: Look,
    /// Where a session opens.
    pub open_in: OpenIn,
    /// How a new session starts.
    pub mode: SessionMode,
    /// Desktop notifications.
    pub notify: bool,
    /// A Markdown file for each item. The folder, or nothing.
    pub markdown: String,
    /// The folder to offer: the one of the settings, or the usual one.
    folder: String,
    /// The field that is marked.
    pub field: SettingsField,
}

/// The fields of [`SettingsDialog`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsField {
    Theme,
    Background,
    Icons,
    OpenIn,
    Mode,
    Notify,
    Markdown,
}

impl SettingsField {
    /// Every field, from top to bottom.
    pub const ALL: [Self; 7] = [
        Self::Theme,
        Self::Background,
        Self::Icons,
        Self::OpenIn,
        Self::Mode,
        Self::Notify,
        Self::Markdown,
    ];
}

impl SettingsDialog {
    /// The dialog with the settings as they are. Two profiles must not share a folder, because
    /// both count their items from 1.
    pub fn new(config: &Config, themes: Vec<ThemeChoice>, profile: Option<&str>) -> Self {
        let usual =
            || format!("~/couplet{}", profile.map(|it| format!("-{it}")).unwrap_or_default());
        Self {
            markdown: config.markdown.clone(),
            folder: Some(config.markdown.clone()).filter(|it| !it.is_empty()).unwrap_or_else(usual),
            themes,
            look: config.look.clone(),
            open_in: config.tmux.open,
            mode: config.claude.session_mode,
            notify: config.notify,
            field: SettingsField::Theme,
        }
    }

    /// Moves to another field.
    pub fn move_by(&mut self, step: isize) {
        self.field = cycle(&SettingsField::ALL, self.field, step);
    }

    /// Changes the marked field to its next or previous value.
    pub fn change_by(&mut self, step: isize) {
        match self.field {
            SettingsField::Theme => {
                let names: Vec<_> = self.themes.iter().map(|theme| theme.name.as_str()).collect();
                self.look.theme = cycle(&names, self.look.theme.as_str(), step).to_owned();
            }
            SettingsField::Background if self.look.theme == AUTO => {}
            SettingsField::Background => self.look.transparent = !self.look.transparent,
            SettingsField::Icons => {
                self.look.icons = cycle(&[IconSet::Nerd, IconSet::Plain], self.look.icons, step);
            }
            SettingsField::OpenIn => self.open_in = cycle(&OpenIn::ALL, self.open_in, step),
            SettingsField::Mode => self.mode = cycle(&SessionMode::ALL, self.mode, step),
            SettingsField::Notify => self.notify = !self.notify,
            SettingsField::Markdown if self.markdown.is_empty() => {
                self.markdown.clone_from(&self.folder);
            }
            SettingsField::Markdown => self.markdown.clear(),
        }
    }

    /// The place of the theme in the list, counted from 1, and its name on the screen.
    pub fn theme(&self) -> (usize, &str) {
        let place = self.themes.iter().position(|theme| theme.name == self.look.theme);
        place.map_or((0, &self.look.theme), |place| (place + 1, &self.themes[place].label))
    }

    /// What differs from the settings, as the file wants it.
    fn changes(&self, config: &Config) -> Vec<(&'static str, &'static str, Value)> {
        let (old, new) = (&config.look, &self.look);
        [
            (old.theme != new.theme, "look", "theme", new.theme.as_str().into()),
            (old.icons != new.icons, "look", "icons", new.icons.name().into()),
            (old.transparent != new.transparent, "look", "transparent", new.transparent.into()),
            (config.tmux.open != self.open_in, "tmux", "open", self.open_in.name().into()),
            (
                config.claude.session_mode != self.mode,
                "claude",
                "session_mode",
                self.mode.flag().into(),
            ),
            (config.notify != self.notify, "", "notify", self.notify.into()),
            (config.markdown != self.markdown, "", "markdown", self.markdown.as_str().into()),
        ]
        .into_iter()
        .filter(|(is_new, ..)| *is_new)
        .map(|(_, table, key, value)| (table, key, value))
        .collect()
    }
}

impl App {
    pub(super) fn open_settings(&mut self) {
        let themes = Theme::choices(&self.workspace.paths.themes_dir());
        let dialog = SettingsDialog::new(
            &self.workspace.config,
            themes,
            self.workspace.paths.profile.as_deref(),
        );
        self.dialog = Some(Dialog::Settings(Box::new(dialog)));
    }

    /// Shows a look that is not saved yet.
    pub(super) fn try_look(&mut self, look: &Look) -> Result<()> {
        self.theme =
            Theme::load(look, &self.workspace.paths.themes_dir(), self.theme.is_terminal_light)?;
        Ok(())
    }

    /// Goes back to the look that is saved.
    pub(super) fn restore_look(&mut self) -> Result<()> {
        let look = self.workspace.config.look.clone();
        self.try_look(&look)
    }

    /// Writes what changed, and uses it. A look with a mistake in it is not saved, and the
    /// dialog stays open.
    pub(super) fn save_settings(&mut self, dialog: Box<SettingsDialog>) -> Result<()> {
        if let Err(mistake) = self.try_look(&dialog.look) {
            self.dialog = Some(Dialog::Settings(dialog));
            return Err(mistake);
        }
        let changes = dialog.changes(&self.workspace.config);
        if changes.is_empty() {
            return Ok(());
        }
        let saved = change_file(&self.workspace.paths.config_file(), &changes);
        saved.and_then(|()| self.load_settings()).inspect_err(|_| {
            // Whatever went wrong, the screen shows what is in force.
            let _ = self.restore_look();
        })
    }

    /// Opens the settings file in the person's editor, with what they just chose in it.
    pub(super) fn edit_settings(&mut self, dialog: Box<SettingsDialog>) -> Result<()> {
        self.save_settings(dialog)?;
        self.request = Some(Request::EditSettings);
        Ok(())
    }

    /// Uses the settings as they are in the file now. A mistake in it changes nothing.
    pub(super) fn load_settings(&mut self) -> Result<()> {
        let workspace = Workspace::open(self.workspace.paths.clone())?;
        let config = &workspace.config;
        let keys = Keymap::new(&config.keys)?;
        let theme =
            Theme::load(&config.look, &workspace.paths.themes_dir(), self.theme.is_terminal_light)?;
        workspace.store.start_journal()?;
        (self.workspace, self.keys, self.theme) = (workspace, keys, theme);
        self.restart_engine()?;
        self.reload()?;
        self.say("The new settings are in use");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_changed_is_written() {
        let config = Config::default();
        let choice = |name: &str| ThemeChoice { name: name.into(), label: name.to_uppercase() };
        let mut dialog = SettingsDialog::new(&config, vec![choice("auto"), choice("nord")], None);
        assert!(dialog.changes(&config).is_empty());
        dialog.change_by(-1);
        assert_eq!(dialog.theme(), (2, "NORD"));
        dialog.move_by(-1);
        dialog.change_by(1);
        let changes: Vec<_> = dialog.changes(&config).iter().map(|it| (it.0, it.1)).collect();
        assert_eq!(changes, [("look", "theme"), ("", "markdown")]);
    }
}
