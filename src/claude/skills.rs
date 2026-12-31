//! The skills and commands that a session knows, to choose one for an item.
//!
//! They are read from where Claude Code keeps them, so everything here is best effort. A
//! skill that is missing in the list can still be typed.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use super::Claude;
use crate::text;

/// Characters of a description. The list shows one line of it.
const MAX_ABOUT_CHARS: usize = 200;

/// Something that `/name` runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skill {
    /// What is typed after the slash.
    pub name: String,
    /// What it does.
    pub about: String,
}

impl Claude {
    /// Every skill that the person can run in a folder, sorted by name: their own, those of
    /// the project, and those of plugins.
    pub fn skills(&self, folder: Option<&Path>) -> Vec<Skill> {
        let mut skills = Vec::new();
        for dir in folder.map(|it| it.join(".claude")).into_iter().chain(self.home()) {
            skills.extend(skills_in(&dir, ""));
            // What Claude Code brought from claude.ai has one more folder for the account.
            for account in folders_in(&dir.join("skills/synced")) {
                skills.extend(folders_in(&account).iter().filter_map(|it| skill_at(it, "")));
            }
        }
        skills.extend(skills_in(&self.paths.plugin_dir(), "couplet:"));
        for (name, dir) in self.plugins() {
            skills.extend(skills_in(&dir, &format!("{name}:")));
        }
        // The first one of a name is the one that Claude Code runs.
        let mut names = std::collections::BTreeSet::new();
        skills.retain(|skill| names.insert(skill.name.clone()));
        skills.sort_by(|one, other| one.name.cmp(&other.name));
        skills
    }

    /// The names and folders of the plugins that are on. This uses no model.
    fn plugins(&self) -> Vec<(String, PathBuf)> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Plugin {
            id: String,
            #[serde(default)]
            enabled: bool,
            #[serde(default)]
            install_path: PathBuf,
        }
        #[derive(Deserialize)]
        struct Manifest {
            name: String,
        }
        let list = self.output(["plugin", "list", "--json"]).unwrap_or_default();
        let plugins: Vec<Plugin> = serde_json::from_str(&list).unwrap_or_default();
        plugins
            .into_iter()
            .filter(|plugin| plugin.enabled && plugin.install_path.is_dir())
            .map(|plugin| {
                let manifest = fs::read(plugin.install_path.join(".claude-plugin/plugin.json"));
                let manifest = manifest.ok().and_then(|it| serde_json::from_slice(&it).ok());
                let name = manifest.map_or_else(
                    || plugin.id.split('@').next().unwrap_or_default().to_owned(),
                    |manifest: Manifest| manifest.name,
                );
                (name, plugin.install_path)
            })
            .collect()
    }
}

/// The skills and the older commands in a folder of Claude Code or of a plugin.
fn skills_in(dir: &Path, prefix: &str) -> Vec<Skill> {
    let skills = folders_in(&dir.join("skills"));
    let commands = entries(&dir.join("commands"));
    let commands = commands.into_iter().filter(|file| file.extension() == Some("md".as_ref()));
    skills
        .iter()
        .filter_map(|folder| skill_at(folder, prefix))
        .chain(commands.filter_map(|file| skill(&file, file.file_stem()?.to_str()?, prefix)))
        .collect()
}

fn skill_at(folder: &Path, prefix: &str) -> Option<Skill> {
    skill(&folder.join("SKILL.md"), folder.file_name()?.to_str()?, prefix)
}

/// Reads one file. Nothing when it is not there, or when only Claude may run it.
fn skill(file: &Path, name: &str, prefix: &str) -> Option<Skill> {
    let text = fs::read_to_string(file).ok()?;
    if field(&text, "user-invocable") == Some("false") {
        return None;
    }
    // In a plugin, the folder is the name.
    let own = field(&text, "name").filter(|own| prefix.is_empty() && is_name(own));
    let name = format!("{prefix}{}", own.unwrap_or(name));
    let about = text::single_line(field(&text, "description").unwrap_or_default());
    is_name(&name).then(|| Skill { name, about: text::truncate(&about, MAX_ABOUT_CHARS) })
}

/// A field of the header between two lines with `---`. Of a value over several lines, the
/// first one is enough.
fn field<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let header = text.strip_prefix("---")?.split_once("\n---")?.0;
    let mut lines = header.lines();
    let value = lines.find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))?.trim();
    let is_block = value.is_empty() || value.starts_with(['>', '|']);
    let value = if is_block { lines.next().unwrap_or_default().trim() } else { value };
    Some(value.trim_matches(['"', '\'']))
}

/// It is typed into a terminal, so it is nothing but a name.
fn is_name(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_:.".contains(c))
}

fn folders_in(dir: &Path) -> Vec<PathBuf> {
    let is_hidden =
        |path: &Path| path.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.'));
    entries(dir).into_iter().filter(|path| path.is_dir() && !is_hidden(path)).collect()
}

fn entries(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir).into_iter().flatten().filter_map(|it| Some(it.ok()?.path())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skills_are_found_with_their_names() {
        let dir = tempfile::tempdir().expect("a folder");
        let write = |file: &str, text: &str| {
            let file = dir.path().join(file);
            fs::create_dir_all(file.parent().expect("a parent")).expect("a folder");
            fs::write(file, text).expect("written");
        };
        write("skills/review/SKILL.md", "---\nname: my-review\ndescription: >\n  Reads it\n---\n");
        write("skills/hidden/SKILL.md", "---\nuser-invocable: false\n---\n");
        write("skills/bad name/SKILL.md", "No header");
        write("commands/deploy.md", "---\ndescription: \"Ships it\"\n---\nGo");
        write("commands/notes.txt", "No command");
        let skill = |name: &str, about: &str| Skill { name: name.into(), about: about.into() };
        assert_eq!(
            skills_in(dir.path(), ""),
            [skill("my-review", "Reads it"), skill("deploy", "Ships it")]
        );
        assert_eq!(skills_in(dir.path(), "work:")[0].name, "work:review");
    }
}
