//! The screen of `couplet init`: which apps are read, and what Claude is told.
//!
//! It opens at once, while Claude Code still looks at its servers. Choosing an app writes
//! nothing: [`set_up`] returns what was chosen, and only prompts are saved on the way.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Duration;

use crossterm::event::{self, Event as Input, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use super::editor::edit;
use super::screen::Screen;
use super::theme::{Theme, is_terminal_light};
use super::view;
use crate::claude::{Claude, Prompt, Servers, prompt_text};
use crate::config::Config;
use crate::connector::Connector;
use crate::error::Result;
use crate::paths::Paths;
use crate::process::end_signals_on_screen;
use crate::workspace::Workspace;

/// Time between two frames while a spinner turns.
const FRAME: Duration = Duration::from_millis(100);

/// What the person chose.
#[derive(Debug)]
pub struct Choice {
    /// Apps that were listed and are off.
    pub off: Vec<String>,
    /// Apps that are on.
    pub on: Vec<String>,
    /// Servers that need a file first.
    pub new: Vec<String>,
    /// What Claude Code said about its servers.
    pub servers: Servers,
}

/// The two questions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Apps,
    Prompts,
}

/// What is known about the servers of Claude Code.
#[derive(Debug)]
pub enum Answer {
    /// It still looks. That takes a while, because it connects to each of them.
    Waiting,
    Servers(Servers),
    /// Nobody knows what is connected, which is not the same as nothing.
    Failed(String),
}

/// Whether Claude Code can reach an app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Link {
    Unknown,
    Connected,
    /// The server is there and does not work. Claude Code says why.
    Broken(String),
    /// There is no server that checks can use. The words say what to do.
    Missing(String),
}

/// An app to turn on or off.
#[derive(Debug)]
pub struct AppRow {
    /// Nothing for a server that Couplet has no file for.
    pub app: Option<Connector>,
    /// The name of the app, or of the server.
    pub name: String,
    pub link: Link,
    pub is_on: bool,
}

/// A prompt to keep or to change.
#[derive(Debug)]
pub struct PromptRow {
    pub prompt: Prompt,
    pub is_own: bool,
    pub text: String,
}

/// Where the person is in one of the two lists.
#[derive(Debug, Default)]
pub struct Place {
    pub row: usize,
    /// First line of the list on the screen.
    pub offset: usize,
}

/// Everything on the screen.
#[derive(Debug)]
pub struct Setup {
    pub theme: Theme,
    pub profile: Option<String>,
    pub step: Step,
    pub answer: Answer,
    pub apps: Vec<AppRow>,
    pub prompts: Vec<PromptRow>,
    /// In the list of apps, and in the list of prompts. There, the first row ends the setup.
    pub places: [Place; 2],
    /// First line of the details on the screen. Drawing keeps it in its limits.
    pub scroll: usize,
    pub problem: Option<String>,
    /// It was opened from the inbox, to look at the prompts only.
    pub is_from_inbox: bool,
    /// Somebody chose apps before, so nothing is suggested.
    has_chosen: bool,
    folder_servers: Vec<(PathBuf, String)>,
    request: Option<Request>,
}

/// What a key asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Request {
    Edit(Prompt),
    /// Go back to the built-in words.
    BuiltIn(Prompt),
    Finish,
    Leave,
}

/// Asks both questions on the whole screen. Returns nothing when the person left.
pub fn set_up(paths: &Paths, config: Config) -> Result<Option<Choice>> {
    let is_ending = end_signals_on_screen()?;
    let mut setup = Setup::new(paths, &config)?;
    let (sender, answers) = mpsc::channel();
    let claude = Claude::new(config.claude, paths.clone());
    setup.folder_servers = claude.folder_servers();
    thread::spawn(move || sender.send(claude.servers()));

    let mut screen = Screen::open()?;
    let is_finished = play(&mut screen, &mut setup, paths, Some(&answers), &is_ending)?;
    Ok(is_finished.then(|| setup.choice()))
}

/// Shows every prompt in full, and lets the person change them.
pub fn show_prompts(screen: &mut Screen, theme: Theme, workspace: &Workspace) -> Result<()> {
    let mut setup = Setup::new(&workspace.paths, &workspace.config)?;
    (setup.theme, setup.step, setup.is_from_inbox) = (theme, Step::Prompts, true);
    play(screen, &mut setup, &workspace.paths, None, &AtomicBool::new(false)).map(drop)
}

/// Draws and takes keys until the person is through. Says whether they finished.
fn play(
    screen: &mut Screen,
    setup: &mut Setup,
    paths: &Paths,
    answers: Option<&Receiver<Result<Servers>>>,
    is_ending: &AtomicBool,
) -> Result<bool> {
    while !is_ending.load(Ordering::Relaxed) {
        screen.draw(|frame| view::draw_setup(frame, setup))?;
        if event::poll(FRAME)?
            && let Input::Key(key) = event::read()?
            && key.kind != KeyEventKind::Release
        {
            setup.handle_key(key);
        }
        if let Some(Ok(answer)) = answers.map(Receiver::try_recv) {
            setup.hear(answer);
        }
        match setup.request.take() {
            Some(Request::Edit(prompt)) => {
                let edited = prompt.start_edit(paths).and_then(|file| {
                    screen.lend(|| edit(&file, "Choose the prompt again to go on"))?
                });
                // Also after a failed editor, so no copy of the built-in words stays behind.
                let result = edited.and(prompt.end_edit(paths).map(drop));
                setup.problem = result.err().map(|error| error.to_string());
                setup.prompts = prompts(paths)?;
            }
            Some(Request::BuiltIn(prompt)) => {
                setup.problem = prompt.set_aside(paths).err().map(|error| error.to_string());
                setup.prompts = prompts(paths)?;
            }
            Some(Request::Finish) => return Ok(true),
            Some(Request::Leave) => return Ok(false),
            None => {}
        }
    }
    Ok(false)
}

fn prompts(paths: &Paths) -> Result<Vec<PromptRow>> {
    let row = |prompt: Prompt| {
        let is_own = prompt.own_text(paths)?.is_some();
        Ok(PromptRow { prompt, is_own, text: prompt_text(paths, prompt)? })
    };
    Prompt::ALL.into_iter().map(row).collect()
}

impl Setup {
    fn new(paths: &Paths, config: &Config) -> Result<Self> {
        let dir = paths.connectors_dir();
        let sources = &config.check.sources;
        let row = |app: Connector| AppRow {
            name: app.name.clone(),
            link: Link::Unknown,
            is_on: sources.contains(&app.name),
            app: Some(app),
        };
        let apps = Connector::load_all(&Connector::available(&dir), &dir)?;
        Ok(Self {
            theme: Theme::load(&config.look, &paths.themes_dir(), is_terminal_light())?,
            profile: paths.profile.clone(),
            step: Step::Apps,
            answer: Answer::Waiting,
            apps: apps.into_iter().map(row).collect(),
            prompts: prompts(paths)?,
            places: Default::default(),
            scroll: 0,
            problem: None,
            is_from_inbox: false,
            has_chosen: !sources.is_empty(),
            folder_servers: Vec::new(),
            request: None,
        })
    }

    pub fn place(&self) -> &Place {
        &self.places[self.step as usize]
    }

    /// Takes in what Claude Code is connected to: that comes first, then what Claude can
    /// write a file for, then the rest.
    fn hear(&mut self, answer: Result<Servers>) {
        let servers = match answer {
            Ok(servers) => servers,
            Err(error) => {
                self.answer = Answer::Failed(error.to_string());
                return;
            }
        };
        // Whoever moved already stays on the same app.
        let row = self.places[0].row;
        let marked = (row > 0).then(|| self.apps[row].name.clone());
        for row in &mut self.apps {
            let Some(app) = &row.app else { continue };
            row.link = match app.find_server(&servers) {
                None => Link::Missing(app.how_to_connect(&self.folder_servers)),
                Some((_, state)) if state.to_lowercase().ends_with("connected") => Link::Connected,
                Some((_, state)) => Link::Broken(state.to_owned()),
            };
            if !self.has_chosen {
                row.is_on = row.link == Link::Connected;
            }
        }
        let known: Vec<_> = self.apps.iter().filter_map(|row| row.app.as_ref()).collect();
        let new = Connector::without_file(&known, &servers).into_iter().map(|name| AppRow {
            app: None,
            name: name.to_owned(),
            link: Link::Connected,
            is_on: false,
        });
        let new: Vec<_> = new.collect();
        self.apps.extend(new);
        self.apps.sort_by_key(|row| (row.link != Link::Connected, row.app.is_none()));
        if let Some(name) = marked {
            self.places[0].row = self.apps.iter().position(|row| row.name == name).unwrap_or(0);
        }
        self.answer = Answer::Servers(servers);
    }

    fn handle_key(&mut self, key: KeyEvent) {
        self.problem = None;
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            if key.code == KeyCode::Char('c') {
                self.request = Some(Request::Leave);
            }
            return;
        }
        let last = match self.step {
            Step::Apps => self.apps.len().saturating_sub(1),
            Step::Prompts => self.prompts.len(),
        };
        let row = self.place().row;
        match key.code {
            KeyCode::Up | KeyCode::Char('k') => self.go_to(row.saturating_sub(1)),
            KeyCode::Down | KeyCode::Char('j') => self.go_to((row + 1).min(last)),
            KeyCode::Home | KeyCode::Char('g') => self.go_to(0),
            KeyCode::End | KeyCode::Char('G') => self.go_to(last),
            KeyCode::PageDown | KeyCode::Char('J') => self.scroll += 5,
            KeyCode::PageUp | KeyCode::Char('K') => self.scroll = self.scroll.saturating_sub(5),
            KeyCode::Tab | KeyCode::Right | KeyCode::Char('l') => self.show(Step::Prompts),
            KeyCode::BackTab | KeyCode::Left | KeyCode::Char('h') | KeyCode::Esc
                if self.step == Step::Prompts && !self.is_from_inbox =>
            {
                self.show(Step::Apps);
            }
            KeyCode::Esc | KeyCode::Char('q') => self.request = Some(Request::Leave),
            KeyCode::Char(' ') if self.step == Step::Apps => {
                if let Some(app) = self.apps.get_mut(row) {
                    app.is_on = !app.is_on;
                    self.has_chosen = true;
                }
            }
            KeyCode::Enter if self.step == Step::Apps => self.show(Step::Prompts),
            KeyCode::Char('b') if self.step == Step::Prompts => {
                let chosen = row.checked_sub(1).and_then(|index| self.prompts.get(index));
                let own = chosen.filter(|row| row.is_own).map(|row| row.prompt);
                self.request = own.map(Request::BuiltIn);
            }
            KeyCode::Enter | KeyCode::Char(' ' | 'e') if self.step == Step::Prompts => {
                // The first row is the end of the setup, and only Enter presses it.
                self.request = match row.checked_sub(1) {
                    Some(prompt) => Some(Request::Edit(self.prompts[prompt].prompt)),
                    None if key.code == KeyCode::Enter => Some(Request::Finish),
                    None => None,
                };
            }
            _ => {}
        }
    }

    fn go_to(&mut self, row: usize) {
        self.places[self.step as usize].row = row;
        self.scroll = 0;
    }

    fn show(&mut self, step: Step) {
        self.step = step;
        self.scroll = 0;
    }

    fn choice(self) -> Choice {
        let names = |is_on: bool, is_known: bool| {
            let rows = self.apps.iter();
            rows.filter(|row| row.is_on == is_on && row.app.is_some() == is_known)
                .map(|row| row.name.clone())
                .collect()
        };
        Choice {
            off: names(false, true),
            on: names(true, true),
            new: names(true, false),
            servers: match self.answer {
                Answer::Servers(servers) => servers,
                Answer::Waiting | Answer::Failed(_) => Vec::new(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::Error;

    fn setup(sources: &[&str]) -> (Setup, tempfile::TempDir) {
        let dir = tempfile::tempdir().expect("a folder");
        let paths = Paths::inside(dir.path());
        let mut config = Config::default();
        config.check.sources = sources.iter().map(|name| (*name).to_owned()).collect();
        (Setup::new(&paths, &config).expect("a setup"), dir)
    }

    fn servers() -> Servers {
        let states = [
            ("claude.ai Slack", "✔ Connected"),
            ("gmail", "✔ Connected"),
            ("claude.ai Asana", "✔ Connected"),
            ("claude.ai ClickUp", "! Needs authentication"),
        ];
        states.map(|(name, state)| (name.to_owned(), state.to_owned())).to_vec()
    }

    fn press(setup: &mut Setup, keys: &[KeyCode]) {
        for key in keys {
            setup.handle_key(KeyEvent::from(*key));
        }
    }

    fn names(setup: &Setup) -> Vec<&str> {
        setup.apps.iter().map(|row| row.name.as_str()).collect()
    }

    #[test]
    fn what_is_connected_comes_first_and_is_suggested() {
        let (mut setup, _dir) = setup(&[]);
        setup.hear(Ok(servers()));
        assert_eq!(names(&setup)[..3], ["slack", "gmail", "claude.ai Asana"]);
        let clickup = setup.apps.iter().find(|row| row.name == "clickup").expect("listed");
        assert_eq!(clickup.link, Link::Broken("! Needs authentication".into()));
        let choice = setup.choice();
        assert_eq!((choice.on, choice.new), (vec!["slack".into(), "gmail".into()], Vec::new()));
    }

    #[test]
    fn whoever_chose_before_is_only_asked() {
        let (mut setup, _dir) = setup(&["clickup"]);
        setup.hear(Ok(servers()));
        assert_eq!(setup.choice().on, ["clickup"]);
    }

    #[test]
    fn the_answer_moves_nobody_and_undoes_nothing() {
        let (mut setup, _dir) = setup(&[]);
        press(&mut setup, &[KeyCode::End, KeyCode::Char(' ')]);
        let marked = setup.apps[setup.place().row].name.clone();
        setup.hear(Ok(servers()));
        assert_eq!(setup.apps[setup.place().row].name, marked);
        assert_eq!(setup.choice().on, [marked]);
    }

    #[test]
    fn no_answer_is_not_the_same_as_not_connected() {
        let (mut setup, _dir) = setup(&["slack"]);
        setup.hear(Err(Error::other("too slow")));
        assert!(setup.apps.iter().all(|row| row.link == Link::Unknown));
        assert_eq!(setup.choice().on, ["slack"]);
    }

    #[test]
    fn enter_goes_on_and_only_the_first_row_ends_it() {
        let (mut setup, _dir) = setup(&[]);
        press(&mut setup, &[KeyCode::Enter, KeyCode::Char(' ')]);
        assert_eq!((setup.step, setup.request), (Step::Prompts, None));
        press(&mut setup, &[KeyCode::Down, KeyCode::Enter]);
        assert_eq!(setup.request.take(), Some(Request::Edit(Prompt::ALL[0])));
        press(&mut setup, &[KeyCode::Home, KeyCode::Enter]);
        assert_eq!(setup.request.take(), Some(Request::Finish));
        press(&mut setup, &[KeyCode::Esc]);
        assert_eq!((setup.step, setup.request), (Step::Apps, None));
        press(&mut setup, &[KeyCode::Esc]);
        assert_eq!(setup.request, Some(Request::Leave));
    }
}
