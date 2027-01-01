//! The look: colours and signs.
//!
//! A theme is a TOML file, as a connector is. The built-in ones are in `themes/`, and a file
//! of the user with the same name replaces one.

use std::fs;
use std::path::Path;
use std::time::Duration;

use ratatui::style::{Color, Modifier, Style};
use serde::Deserialize;
use terminal_colorsaurus::{QueryOptions, ThemeMode, theme_mode};

use super::icons::Icons;
use crate::config::{IconSet, Look};
use crate::connector::Accent;
use crate::error::{AtPath, Error, Result, toml_mistake};
use crate::inbox::{PullState, SessionStatus};

/// Follows the terminal, instead of being a theme of its own.
pub const AUTO: &str = "auto";

/// Themes that come with the app, in the order of the dialog.
const BUILT_IN: [(&str, &str); 11] = [
    ("gruvbox-dark", include_str!("../../themes/gruvbox-dark.toml")),
    ("gruvbox-light", include_str!("../../themes/gruvbox-light.toml")),
    ("catppuccin-mocha", include_str!("../../themes/catppuccin-mocha.toml")),
    ("catppuccin-latte", include_str!("../../themes/catppuccin-latte.toml")),
    ("tokyo-night", include_str!("../../themes/tokyo-night.toml")),
    ("rose-pine", include_str!("../../themes/rose-pine.toml")),
    ("kanagawa", include_str!("../../themes/kanagawa.toml")),
    ("everforest", include_str!("../../themes/everforest.toml")),
    ("nord", include_str!("../../themes/nord.toml")),
    ("dracula", include_str!("../../themes/dracula.toml")),
    ("terminal", include_str!("../../themes/terminal.toml")),
];

/// A theme file. Colours are written as `#83a598`, as a name such as `red`, or as a number of
/// the 256-colour palette.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct ThemeFile {
    /// Name on the screen.
    label: String,
    colors: Colors,
}

/// The colours of one theme.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
struct Colors {
    /// Painted behind everything. The terminal's own when missing.
    background: Option<Color>,
    text: Color,
    muted: Color,
    faint: Color,
    rule: Color,
    selection: Color,
    red: Color,
    green: Color,
    yellow: Color,
    blue: Color,
    purple: Color,
    aqua: Color,
    orange: Color,
}

impl Colors {
    /// Changes every colour the same way.
    fn map(self, change: impl Fn(Color) -> Color) -> Self {
        Self {
            background: self.background.map(&change),
            text: change(self.text),
            muted: change(self.muted),
            faint: change(self.faint),
            rule: change(self.rule),
            selection: change(self.selection),
            red: change(self.red),
            green: change(self.green),
            yellow: change(self.yellow),
            blue: change(self.blue),
            purple: change(self.purple),
            aqua: change(self.aqua),
            orange: change(self.orange),
        }
    }
}

/// A theme to choose from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeChoice {
    /// Its name in the settings.
    pub name: String,
    /// Its name on the screen.
    pub label: String,
}

/// What everything on the screen looks like.
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    colors: Colors,
    /// The signs next to words.
    pub icons: &'static Icons,
    /// The background of the terminal is light, whatever the theme is.
    pub is_terminal_light: Option<bool>,
}

impl Theme {
    /// The look that the settings ask for. `dir` holds the themes of the user, and
    /// `is_light` says what the background of the terminal is like, when it is known.
    pub fn load(look: &Look, dir: &Path, is_light: Option<bool>) -> Result<Self> {
        let is_auto = look.theme == AUTO;
        let name = match is_light {
            _ if !is_auto => &look.theme,
            Some(true) => "gruvbox-light",
            Some(false) => "gruvbox-dark",
            // Its own colours can be read on it, whatever it is.
            None => "terminal",
        };
        let mut colors = read(name, dir)?.colors;
        if look.transparent || is_auto {
            colors.background = None;
        }
        if std::env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty()) {
            colors = colors.map(|_| Color::Reset);
        } else if !has_true_color() {
            colors = colors.map(nearest_indexed);
        }
        Ok(Self { colors, icons: Icons::of(look.icons), is_terminal_light: is_light })
    }

    /// Every theme there is: `auto`, the built-in ones, and those of the user.
    pub fn choices(dir: &Path) -> Vec<ThemeChoice> {
        let choice = |name: &str| {
            let label = read(name, dir).map_or_else(|_| name.to_owned(), |file| file.label);
            ThemeChoice { name: name.to_owned(), label }
        };
        let mut own: Vec<_> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|file| Some(file.file_name().to_str()?.strip_suffix(".toml")?.to_owned()))
            .filter(|name| BUILT_IN.iter().all(|(built_in, _)| built_in != name))
            .collect();
        own.sort_unstable();
        let auto = ThemeChoice { name: AUTO.into(), label: "Gruvbox, light or dark".into() };
        std::iter::once(auto)
            .chain(BUILT_IN.iter().map(|(name, _)| choice(name)))
            .chain(own.iter().map(|name| choice(name)))
            .collect()
    }

    /// The colour behind everything, when it is not the terminal's own.
    pub fn background(self) -> Option<Color> {
        self.colors.background
    }

    /// Whether the signs come from a Nerd Font.
    pub fn has_icons(self) -> bool {
        *self.icons == *Icons::of(IconSet::Nerd)
    }

    /// Normal text.
    pub fn text(self) -> Style {
        Style::new().fg(self.colors.text)
    }

    /// Titles.
    pub fn strong(self) -> Style {
        self.text().add_modifier(Modifier::BOLD)
    }

    /// Text that supports the rest.
    pub fn muted(self) -> Style {
        Style::new().fg(self.colors.muted)
    }

    /// Text that should not draw attention.
    pub fn faint(self) -> Style {
        Style::new().fg(self.colors.faint)
    }

    /// Lines between the parts of the screen.
    pub fn rule(self) -> Style {
        Style::new().fg(self.colors.rule)
    }

    /// The one accent: what is selected, and what a key does.
    pub fn accent(self) -> Style {
        let style = Style::new().fg(self.colors.orange);
        // The colours of a terminal can be anything, such as yellow on white.
        match self.colors.background {
            Some(_) => style,
            None => style.add_modifier(Modifier::BOLD),
        }
    }

    /// Section titles.
    pub fn section(self) -> Style {
        self.muted().add_modifier(Modifier::BOLD)
    }

    /// Something went well.
    pub fn good(self) -> Style {
        Style::new().fg(self.colors.green)
    }

    /// Something is wrong or should not be done.
    pub fn bad(self) -> Style {
        Style::new().fg(self.colors.red)
    }

    /// Something needs a look.
    pub fn warn(self) -> Style {
        Style::new().fg(self.colors.yellow)
    }

    /// Something goes on.
    pub fn active(self) -> Style {
        Style::new().fg(self.colors.blue)
    }

    /// Background of the selected row.
    pub fn selection(self) -> Style {
        Style::new().bg(self.colors.selection)
    }

    /// The colour of a connector's tag.
    pub fn tag(self, accent: Accent) -> Style {
        Style::new().fg(match accent {
            Accent::Red => self.colors.red,
            Accent::Green => self.colors.green,
            Accent::Yellow => self.colors.yellow,
            Accent::Blue => self.colors.blue,
            Accent::Purple => self.colors.purple,
            Accent::Aqua => self.colors.aqua,
            Accent::Orange => self.colors.orange,
            Accent::Gray => self.colors.muted,
        })
    }

    /// The sign and colour of a session's status. The sign differs too, so the meaning does
    /// not depend on colour.
    pub fn session(self, status: SessionStatus) -> (&'static str, Style) {
        match status {
            SessionStatus::Starting => (self.icons.starting, self.muted()),
            SessionStatus::Working => (self.icons.working, self.active()),
            SessionStatus::NeedsYou => {
                (self.icons.asks_you, self.bad().add_modifier(Modifier::BOLD))
            }
            SessionStatus::YourTurn => (self.icons.your_turn, self.good()),
            SessionStatus::Closed => (self.icons.closed, self.faint()),
        }
    }

    /// The sign and colour of a pull request's state.
    pub fn pull(self, state: PullState) -> (&'static str, Style) {
        match state {
            PullState::Approved => (self.icons.pull_approved, self.good()),
            PullState::Merged => (self.icons.pull_merged, self.good()),
            PullState::Failing | PullState::ChangesRequested => {
                (self.icons.pull_rejected, self.bad())
            }
            PullState::Open => (self.icons.pull, self.active()),
            PullState::Unknown => (self.icons.pull, self.muted()),
            PullState::Draft => (self.icons.pull_draft, self.muted()),
            PullState::Closed => (self.icons.pull_rejected, self.muted()),
        }
    }
}

/// Reads a theme of the user, or a built-in one.
fn read(name: &str, dir: &Path) -> Result<ThemeFile> {
    let is_plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
    if name.is_empty() || !name.chars().all(is_plain) {
        return Err(Error::other(format!("`{name}` is not a theme name")));
    }
    let file = dir.join(format!("{name}.toml"));
    let text = if file.exists() {
        fs::read_to_string(&file).at(&file)?
    } else {
        let built_in = BUILT_IN.iter().find(|(built_in, _)| *built_in == name);
        built_in.map(|(_, text)| (*text).to_owned()).ok_or_else(|| {
            let names: Vec<_> = BUILT_IN.iter().map(|(name, _)| *name).collect();
            Error::other(format!("No theme `{name}`. There are {AUTO}, {}", names.join(", ")))
        })?
    };
    toml::from_str(&text)
        .map_err(|error| Error::Config { path: file, message: toml_mistake(&text, &error) })
}

/// Asks the terminal whether its background is light. Most answer at once. Without an answer it is taken
/// for a dark one.
pub fn is_terminal_light() -> Option<bool> {
    let mut options = QueryOptions::default();
    options.timeout = Duration::from_millis(300);
    match theme_mode(options) {
        Ok(mode) => Some(mode == ThemeMode::Light),
        // Some terminals do not answer, and some of those say it here: `15;0` is dark.
        Err(_) => std::env::var("COLORFGBG").ok().and_then(|colors| is_light_index(&colors)),
    }
}

/// Reads the background of `COLORFGBG`, a number of the 16 basic colours.
fn is_light_index(colors: &str) -> Option<bool> {
    let background: u8 = colors.rsplit(';').next()?.parse().ok()?;
    Some(matches!(background, 7 | 9..=15))
}

/// Whether exact colours arrive. tmux takes them from everybody, and turns them into what its
/// terminal can show.
fn has_true_color() -> bool {
    let says_so = std::env::var("COLORTERM").is_ok_and(|it| it == "truecolor" || it == "24bit");
    says_so || std::env::var_os("TMUX").is_some_and(|value| !value.is_empty())
}

/// The colour of the 256-colour palette that comes closest.
fn nearest_indexed(color: Color) -> Color {
    let Color::Rgb(red, green, blue) = color else {
        return color;
    };
    let distance = |index: &u8| {
        let (r, g, b) = indexed(*index);
        let apart = |a: u8, b: u8| u32::from(a.abs_diff(b)).pow(2);
        apart(red, r) + apart(green, g) + apart(blue, b)
    };
    (16..=255).min_by_key(distance).map_or(color, Color::Indexed)
}

/// What the numbers from 16 on look like: a cube of colours, then grays.
fn indexed(index: u8) -> (u8, u8, u8) {
    let level = |step: u8| if step == 0 { 0 } else { 55 + 40 * step };
    if index >= 232 {
        let gray = 8 + 10 * (index - 232);
        return (gray, gray, gray);
    }
    let cube = index.saturating_sub(16);
    (level(cube / 36), level(cube / 6 % 6), level(cube % 6))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How much two colours differ in brightness, from 1 to 21, as WCAG counts it.
    fn contrast(one: Color, other: Color) -> f64 {
        let brightness = |color| {
            let Color::Rgb(red, green, blue) = color else { panic!("{color:?} is not exact") };
            let [red, green, blue] = [red, green, blue].map(|part| {
                let part = f64::from(part) / 255.0;
                if part <= 0.03928 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) }
            });
            0.2126 * red + 0.7152 * green + 0.0722 * blue + 0.05
        };
        let (one, other) = (brightness(one), brightness(other));
        one.max(other) / one.min(other)
    }

    #[test]
    fn every_theme_can_be_read_by_everybody() {
        for (name, _) in BUILT_IN.iter().filter(|(name, _)| *name != "terminal") {
            let colors = read(name, Path::new("/nowhere")).expect(name).colors;
            let background = colors.background.expect("a background");
            let Colors { text, muted, faint, red, green, yellow, .. } = colors;
            let Colors { blue, purple, aqua, orange, selection, .. } = colors;
            for color in [text, muted, faint, red, green, yellow, blue, purple, aqua, orange] {
                for behind in [background, selection] {
                    let contrast = contrast(color, behind);
                    assert!(contrast >= 4.5, "{name}: {color} on {behind} has {contrast:.1}");
                }
            }
        }
    }

    #[test]
    fn a_theme_of_the_user_is_found_and_checked() {
        let dir = tempfile::tempdir().expect("a folder");
        let nord = BUILT_IN.iter().find(|(name, _)| *name == "nord").expect("nord").1;
        fs::write(dir.path().join("mine.toml"), nord.replace("Nord", "Mine")).expect("written");
        fs::write(dir.path().join("broken.toml"), nord.replace("#eceff4", "snow"))
            .expect("written");
        let choices = Theme::choices(dir.path());
        assert_eq!(choices.last().map(|choice| choice.label.as_str()), Some("Mine"));
        let mistake = read("broken", dir.path()).expect_err("a mistake").to_string();
        assert!(mistake.contains("line 5") && mistake.contains("snow"), "{mistake}");
        assert!(read("../config", dir.path()).is_err());
        assert!(read("none", dir.path()).is_err_and(|it| it.to_string().contains("tokyo-night")));
    }

    #[test]
    fn older_terminals_get_the_nearest_colour() {
        assert_eq!(nearest_indexed(Color::Rgb(255, 135, 0)), Color::Indexed(208));
        assert_eq!(nearest_indexed(Color::Rgb(40, 40, 40)), Color::Indexed(235));
        assert_eq!(nearest_indexed(Color::Red), Color::Red);
    }
}
