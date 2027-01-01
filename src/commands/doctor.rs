//! Looks for everything the app needs.

use std::os::unix::fs::PermissionsExt;
use std::process::{Command, ExitCode};
use std::time::Duration;

use crate::claude::Claude;
use crate::config::{Config, IconSet};
use crate::connector::Connector;
use crate::error::Result;
use crate::inbox::Journal;
use crate::paths::Paths;
use crate::process::{find_program, output_within};
use crate::tui;
use crate::workspace::Workspace;

/// How long tmux may take to answer.
const LIMIT: Duration = Duration::from_secs(5);

/// How a check of the doctor ended.
enum Diagnosis {
    /// All good.
    Good(String),
    /// Something optional is missing.
    Optional(String),
    /// The app does not work like this.
    Broken(String),
}

/// Prints one line for everything that matters, and fails when something is broken.
pub fn doctor(paths: Paths) -> Result<ExitCode> {
    println!("Couplet   {} on {}", env!("CARGO_PKG_VERSION"), std::env::consts::OS);
    println!("Settings  {}", paths.config_file().display());
    println!("Data      {}\n", paths.data_dir.display());
    let workspace = Workspace::open(paths)?;
    let mut diagnoses = claude(&workspace.claude);
    if !diagnoses.iter().any(|it| matches!(it, Diagnosis::Broken(_))) {
        diagnoses.extend(connectors(&workspace));
    }
    diagnoses.push(look(&workspace));
    if !workspace.config.send {
        diagnoses.push(Diagnosis::Optional("Sending replies is off, as the settings say".into()));
    }
    diagnoses.extend(markdown(&workspace.config));
    diagnoses.extend(secret(&workspace));
    diagnoses.extend(broken_items(&workspace)?);
    diagnoses.extend(projects(&workspace.config));
    diagnoses.extend(programs());

    let mut is_broken = false;
    for finding in diagnoses {
        let (mark, text) = match finding {
            Diagnosis::Good(text) => ("✓", text),
            Diagnosis::Optional(text) => ("·", text),
            Diagnosis::Broken(text) => {
                is_broken = true;
                ("✗", text)
            }
        };
        println!("{mark} {text}");
    }
    Ok(if is_broken { ExitCode::FAILURE } else { ExitCode::SUCCESS })
}

fn claude(claude: &Claude) -> Vec<Diagnosis> {
    let version = match claude.version().and_then(|version| Ok((version, claude.binary()?))) {
        Ok((version, binary)) => {
            Diagnosis::Good(format!("Claude Code {version} at {}", binary.display()))
        }
        Err(error) => return vec![Diagnosis::Broken(error.to_string())],
    };
    let login = match claude.is_signed_in() {
        Ok(true) => Diagnosis::Good("Claude Code is signed in".into()),
        Ok(false) => Diagnosis::Broken(format!(
            "Claude Code is not signed in. Run: {} auth login",
            claude.in_shell()
        )),
        Err(error) => Diagnosis::Broken(error.to_string()),
    };
    vec![version, login]
}

/// Asks Claude Code about its servers. This uses no model.
fn connectors(workspace: &Workspace) -> Vec<Diagnosis> {
    let servers = match workspace.claude.servers() {
        Ok(servers) => servers,
        Err(error) => return vec![Diagnosis::Broken(format!("The connectors: {error}"))],
    };
    if workspace.connectors.is_empty() {
        let command = workspace.paths.command();
        return vec![Diagnosis::Optional(format!("No app is on. Run: {command} init"))];
    }
    workspace.connectors.iter().map(|it| connection(workspace, it, &servers)).collect()
}

fn connection(
    workspace: &Workspace,
    connector: &Connector,
    servers: &[(String, String)],
) -> Diagnosis {
    let label = &connector.label;
    let Some((name, state)) = connector.find_server(servers) else {
        let how = connector.how_to_connect(&workspace.claude.folder_servers());
        return Diagnosis::Broken(format!(
            "{label}: {how}. Or press I in the inbox to turn it off"
        ));
    };
    if !connector.is_known_as(name)
        && let Err(error) = workspace.remember_server(connector, name)
    {
        return Diagnosis::Broken(format!("{label}: {error}"));
    }
    if state.ends_with("Connected") {
        let other = if name == connector.server { "" } else { &format!(", as \"{name}\"") };
        Diagnosis::Good(format!("{label} is connected{other}"))
    } else if state.starts_with("Not checked") {
        Diagnosis::Optional(format!("{label}: {state}"))
    } else {
        Diagnosis::Broken(format!("{label}: {state}"))
    }
}

/// Looks at the theme and the keys, and shows a few icons, because only a person can see
/// whether the font has them.
fn look(workspace: &Workspace) -> Diagnosis {
    if let Err(error) = tui::check_settings(&workspace.config, &workspace.paths) {
        return Diagnosis::Broken(error.to_string());
    }
    let icons: Vec<_> = workspace.connectors.iter().map(|it| it.icon.as_str()).collect();
    match workspace.config.look.icons {
        IconSet::Nerd => Diagnosis::Good(format!(
            "Icons: {}  If these are empty boxes, set icons = \"plain\" under [look]",
            icons.join("  ")
        )),
        IconSet::Plain => Diagnosis::Good("Icons are plain signs, as the settings say".into()),
    }
}

/// The Markdown files are written in the background, so a folder that refuses them would only
/// show here.
fn markdown(config: &Config) -> Option<Diagnosis> {
    let folder = config.markdown_folder()?;
    let shown = folder.display().to_string();
    Some(match Journal::new(folder).test() {
        Ok(()) => Diagnosis::Good(format!("Each task has a Markdown file in {shown}")),
        Err(error) => {
            Diagnosis::Broken(format!("No Markdown file can be written to {shown}: {error}"))
        }
    })
}

/// Whoever can read the secret of the doorbell can ring it.
fn secret(workspace: &Workspace) -> Option<Diagnosis> {
    let file = workspace.paths.config_file();
    let mode = file.metadata().ok()?.permissions().mode();
    let is_open = workspace.config.webhook.is_some() && mode & 0o077 != 0;
    is_open.then(|| {
        Diagnosis::Broken(format!(
            "Others on this computer can read webhook.secret. Fix it with: chmod 600 {}",
            file.display()
        ))
    })
}

fn broken_items(workspace: &Workspace) -> Result<Vec<Diagnosis>> {
    let broken = workspace.store.broken_items()?;
    let describe = |id| Diagnosis::Broken(format!("Item {id} in inbox.db cannot be read"));
    Ok(broken.into_iter().map(describe).collect())
}

fn projects(config: &Config) -> Vec<Diagnosis> {
    if config.projects.is_empty() {
        return vec![Diagnosis::Optional(
            "No projects in config.toml. The first time, a session asks which folder to use".into(),
        )];
    }
    config
        .projects
        .iter()
        .map(|project| {
            if project.path.is_dir() {
                Diagnosis::Good(format!("Project {} at {}", project.name, project.path.display()))
            } else {
                Diagnosis::Broken(format!(
                    "Project {}: {} is missing",
                    project.name,
                    project.path.display()
                ))
            }
        })
        .collect()
}

fn programs() -> Vec<Diagnosis> {
    let mut ask = Command::new("tmux");
    let clipboard = output_within(ask.args(["show-options", "-gv", "set-clipboard"]), LIMIT);
    let mut diagnoses = Vec::new();
    for (name, without) in [
        ("tmux", "sessions open in this terminal instead of a pane"),
        ("git", "sessions cannot have their own worktree"),
        ("gh", "pull requests are only links"),
        ("notify-send", "there are no desktop notifications"),
    ] {
        if name == "notify-send" && cfg!(target_os = "macos") {
            continue;
        }
        diagnoses.push(match find_program(name) {
            Some(_) => Diagnosis::Good(format!("{name} is installed")),
            None => Diagnosis::Optional(format!("{name} is missing, so {without}")),
        });
    }
    if clipboard.is_ok_and(|output| output.stdout.trim_ascii() == b"off") {
        diagnoses.push(Diagnosis::Optional(
            "tmux blocks copying. Allow it with: set -g set-clipboard on".into(),
        ));
    }
    diagnoses
}
