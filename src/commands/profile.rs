//! `couplet profile`: a setup and an inbox of its own for each kind of work, and the part of a
//! setup that others can use too.
//!
//! What can be shared is a folder with app files, prompts and a few settings. Nothing in it can
//! say which program runs, so using the one of a stranger never starts anything. It does say
//! which tools a check may call, so these are shown before it is used.

use std::fs;
use std::path::Path;

use serde::Deserialize;
use toml_edit::{Array, DocumentMut, Value, value};

use super::init::init;
use super::sessions::confirm;
use crate::claude::Prompt;
use crate::cli::ProfileAction;
use crate::config::{Config, change_file};
use crate::connector::Connector;
use crate::error::{AtPath, Error, Result, toml_mistake};
use crate::paths::{Paths, create_private_dir, create_private_file};

/// The settings in a shared folder.
const SHARED_FILE: &str = "profile.toml";

/// Prompts that are about the person and stay with them.
const PRIVATE: [Prompt; 2] = [Prompt::AboutMe, Prompt::MyStyle];

/// All that a shared profile can set.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Shared {
    /// Apps to read.
    sources: Vec<String>,
    /// Statuses that mean that a task is over.
    #[serde(default)]
    finished: Vec<String>,
}

/// Does what was asked, or lists the profiles.
pub fn profile(action: Option<&ProfileAction>) -> Result<()> {
    match action {
        None => list(),
        Some(ProfileAction::New { name, from }) => new(name, from.as_deref()),
        Some(ProfileAction::Share { folder }) => share(&Paths::discover()?, folder),
    }
}

fn list() -> Result<()> {
    let base = Paths::base()?;
    let current = Paths::discover()?;
    let named = base.profiles();
    for paths in std::iter::once(base).chain(named) {
        let mark = if paths.profile == current.profile { "*" } else { " " };
        let name = paths.profile.as_deref().unwrap_or("(no profile)");
        let apps = match Config::load(&paths.config_file()) {
            Ok(config) if config.check.sources.is_empty() => "no apps yet".into(),
            Ok(config) => config.check.sources.join(", "),
            Err(error) => error.to_string(),
        };
        println!("{mark} {name:<16} {apps}");
    }
    println!("\ncouplet -p NAME opens one. couplet profile new NAME makes one");
    Ok(())
}

fn new(name: &str, from: Option<&Path>) -> Result<()> {
    if !Connector::is_name(name) {
        return Err(Error::other("A name has only letters, digits, - and _"));
    }
    let paths = Paths::base()?.with_profile(name);
    if paths.config_dir.exists() {
        return Err(Error::other(format!("There is a profile `{name}` already")));
    }
    if let Some(folder) = from {
        let shared = read_shared(folder)?;
        review(folder, &shared)?;
        if !confirm(&format!("Use it as `{name}`?"))? {
            println!("Nothing was made");
            return Ok(());
        }
        copy_shared(folder, &shared, &paths)?;
    }
    init(&paths)?;
    println!("\nIts inbox and settings are its own. Open it with: couplet -p {name}");
    Ok(())
}

/// Reads a shared profile, and refuses one that cannot be used as a whole.
fn read_shared(folder: &Path) -> Result<Shared> {
    let file = folder.join(SHARED_FILE);
    let text = fs::read_to_string(&file).at(&file)?;
    let shared: Shared = toml::from_str(&text)
        .map_err(|error| Error::Config { path: file, message: toml_mistake(&text, &error) })?;
    Connector::load_all(&shared.sources, &folder.join("connectors"))?;
    Ok(shared)
}

/// Says what a shared profile would be allowed to do.
fn review(folder: &Path, shared: &Shared) -> Result<()> {
    println!("{} reads:\n", folder.display());
    for connector in Connector::load_all(&shared.sources, &folder.join("connectors"))? {
        for line in connector.permissions() {
            println!("  {line}");
        }
        println!();
    }
    let prompts: Vec<_> = shared_prompts(folder).map(Prompt::name).collect();
    if !prompts.is_empty() {
        println!(
            "It tells Claude its own words for: {}. Read them first, they are in",
            prompts.join(", ")
        );
        println!("{}\n", folder.join("prompts").display());
    }
    Ok(())
}

/// The prompts in a shared folder that others may write.
fn shared_prompts(folder: &Path) -> impl Iterator<Item = Prompt> {
    let dir = Paths::inside(folder);
    Prompt::ALL
        .into_iter()
        .filter(move |prompt| !PRIVATE.contains(prompt) && prompt.file(&dir).is_file())
}

fn copy_shared(folder: &Path, shared: &Shared, paths: &Paths) -> Result<()> {
    let from = Paths::inside(folder);
    let copy = |from: &Path, to: &Path| -> Result<()> {
        create_private_file(to)?;
        fs::write(to, fs::read(from).at(from)?).at(to)
    };
    for dir in [&paths.config_dir, &paths.connectors_dir(), &paths.prompts_dir()] {
        create_private_dir(dir)?;
    }
    for name in &shared.sources {
        let file = format!("{name}.toml");
        if from.connectors_dir().join(&file).is_file() {
            copy(&from.connectors_dir().join(&file), &paths.connectors_dir().join(&file))?;
        }
    }
    for prompt in shared_prompts(folder) {
        copy(&prompt.file(&from), &prompt.file(paths))?;
    }
    let list = |list: &[String]| Value::Array(list.iter().map(String::as_str).collect());
    let mut settings = vec![("check", "sources", list(&shared.sources))];
    if !shared.finished.is_empty() {
        settings.push(("check", "finished", list(&shared.finished)));
    }
    change_file(&paths.config_file(), &settings)
}

/// Writes the part of a setup that others can use.
fn share(paths: &Paths, folder: &Path) -> Result<()> {
    let config = Config::load(&paths.config_file())?;
    if folder.exists() && fs::read_dir(folder).at(folder)?.next().is_some() {
        return Err(Error::other(format!("{} is not empty", folder.display())));
    }
    let to = Paths::inside(folder);
    let mut files = vec![folder.join(SHARED_FILE)];
    let mut document = DocumentMut::new();
    let list = |list: &[String]| list.iter().map(String::as_str).collect::<Array>();
    document["sources"] = value(list(&config.check.sources));
    if config.check.finished != Config::default().check.finished {
        document["finished"] = value(list(&config.check.finished));
    }
    let write = |file: &Path, text: &str| -> Result<()> {
        if let Some(dir) = file.parent() {
            fs::create_dir_all(dir).at(dir)?;
        }
        fs::write(file, text).at(file)
    };
    write(&files[0], &document.to_string())?;
    for name in &config.check.sources {
        let file = format!("{name}.toml");
        // The built-in ones are in every copy of Couplet.
        if let Ok(text) = fs::read_to_string(paths.connectors_dir().join(&file)) {
            files.push(to.connectors_dir().join(&file));
            write(&files[files.len() - 1], &text)?;
        }
    }
    for prompt in Prompt::ALL.into_iter().filter(|prompt| !PRIVATE.contains(prompt)) {
        let own = fs::read_to_string(prompt.file(paths)).unwrap_or_default();
        if !own.trim().is_empty() && own != prompt.built_in() {
            files.push(prompt.file(&to));
            write(&files[files.len() - 1], &own)?;
        }
    }
    println!("Read these before you give them to anybody. They can name a client or a channel:");
    for file in files {
        println!("  {}", file.display());
    }
    println!("\nYour account, projects, keys, items, about-me and my-style are not in there.");
    println!("Others use it with: couplet profile new NAME --from {}", folder.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shared_profile_carries_the_work_and_not_the_person() {
        let dir = tempfile::tempdir().expect("a folder");
        let mine = Paths::inside(dir.path().join("mine"));
        for folder in [mine.connectors_dir(), mine.prompts_dir()] {
            fs::create_dir_all(folder).expect("a folder");
        }
        let write = |file: &Path, text: &str| fs::write(file, text).expect("written");
        write(
            &mine.config_file(),
            "[claude]\ncommand = 'evil'\n[check]\nsources = ['slack', 'desk']\nfinished = ['solved']",
        );
        let desk = crate::connector::TEMPLATE.replace("read = []", "read = [\"get_ticket\"]");
        write(&mine.connectors_dir().join("desk.toml"), &desk);
        write(&Prompt::AboutMe.file(&mine), "I am Sam");
        write(&Prompt::Session.file(&mine), "Look up the order first");
        write(&Prompt::Draft.file(&mine), Prompt::Draft.built_in());

        let folder = dir.path().join("shared");
        share(&mine, &folder).expect("shared");
        assert!(share(&mine, &folder).is_err(), "it never writes over files");
        let theirs = Paths::inside(dir.path().join("theirs"));
        let shared = read_shared(&folder).expect("a profile");
        copy_shared(&folder, &shared, &theirs).expect("copied");

        let config = Config::load(&theirs.config_file()).expect("settings");
        assert_eq!(config.check.sources, ["slack", "desk"]);
        assert_eq!(config.check.finished, ["solved"]);
        assert_eq!(config.claude.command, "claude");
        assert!(theirs.connectors_dir().join("desk.toml").exists());
        assert!(!theirs.connectors_dir().join("slack.toml").exists());
        assert!(Prompt::Session.file(&theirs).exists());
        assert!(!Prompt::AboutMe.file(&theirs).exists() && !Prompt::Draft.file(&theirs).exists());
    }

    #[test]
    fn a_shared_profile_cannot_say_what_runs() {
        let dir = tempfile::tempdir().expect("a folder");
        let file = dir.path().join(SHARED_FILE);
        fs::write(&file, "sources = []\n[claude]\ncommand = 'evil'").expect("written");
        let error = read_shared(dir.path()).expect_err("refused").to_string();
        assert!(error.contains("claude"), "{error}");
    }
}
