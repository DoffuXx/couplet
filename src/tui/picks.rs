//! What a text field offers to choose from: Claude's skills, and the topics in use.

use crossterm::event::{KeyCode, KeyEvent};

use super::app::App;
use super::dialog::{Purpose, TextDialog};
use super::dialog_keys::step_while_typing;
use super::line_editor::LineEditor;
use super::rows;
use crate::inbox::Item;

/// A line below a text field that a key can take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pick {
    /// What it stands for.
    pub name: String,
    /// What is known about it.
    pub about: String,
}

impl App {
    /// What fits the words in the field so far. The best ones come first.
    pub(super) fn picks(&self, dialog: &TextDialog) -> Vec<Pick> {
        let typed = dialog.editor.text().to_lowercase();
        match dialog.purpose {
            Purpose::Topic(_) => rows::topics(&self.items)
                .into_iter()
                .filter(|topic| topic.to_lowercase().contains(typed.trim()))
                .map(|topic| Pick { name: topic.to_owned(), about: String::new() })
                .collect(),
            Purpose::Tell(_) => {
                // After a space, the person writes what the skill should know.
                let Some(typed) = typed.strip_prefix('/').filter(|it| !it.contains(' ')) else {
                    return Vec::new();
                };
                let mut found: Vec<_> = self
                    .skills
                    .iter()
                    .flatten()
                    .filter(|skill| {
                        let name = skill.name.to_lowercase();
                        name.contains(typed) || skill.about.to_lowercase().contains(typed)
                    })
                    .collect();
                let place = |name: &str| match name.to_lowercase().find(typed) {
                    // `review` is `/work:review` too.
                    Some(at) => (at > 0 && !name[..at].ends_with(':'), at > 0),
                    None => (true, true),
                };
                found.sort_by_key(|skill| (!skill.name.contains(typed), place(&skill.name)));
                found
                    .into_iter()
                    .map(|skill| Pick { name: skill.name.clone(), about: skill.about.clone() })
                    .collect()
            }
            _ => Vec::new(),
        }
    }

    /// Handles a key that moves in the list below a field, and says whether it was one.
    pub(super) fn handle_picks(&self, dialog: &mut TextDialog, key: KeyEvent) -> bool {
        let count = self.picks(dialog).len();
        if let (Some(step), 1..) = (step_while_typing(key), count) {
            dialog.choice = match dialog.choice {
                None if step > 0 => Some(0),
                Some(0) if step < 0 => None,
                choice => choice.map(|at| at.saturating_add_signed(step).min(count - 1)),
            };
            return true;
        }
        if key.code == KeyCode::Tab {
            if let Some(name) = self.picked(dialog) {
                let is_skill = matches!(dialog.purpose, Purpose::Tell(_));
                let text = if is_skill { format!("/{name} ") } else { name };
                (dialog.editor, dialog.choice) = (LineEditor::new(&text), None);
            }
            return true;
        }
        false
    }

    /// The marked line. For skills, letters are enough to mark the first one.
    pub(super) fn picked(&self, dialog: &TextDialog) -> Option<String> {
        let picks = self.picks(dialog);
        let is_skill = matches!(dialog.purpose, Purpose::Tell(_));
        let first = (is_skill && dialog.editor.text().len() > 1).then_some(0);
        picks.get(dialog.choice.or(first)?).map(|pick| pick.name.clone())
    }
}

/// The line that runs a skill on an item. The item itself is known in its session, and the
/// name and the link help a skill that asks for one.
pub(super) fn skill_line(name: &str, item: &Item) -> String {
    let mut line = format!("/{name}");
    if name.starts_with("couplet:") {
        return line;
    }
    let is_name = |text: &&str| {
        !text.is_empty() && text.chars().all(|c| c.is_alphanumeric() || "-_#./".contains(c))
    };
    let is_link = |text: &&str| text.starts_with("https://") && !text.contains(char::is_whitespace);
    let parts = [Some(&*item.reference).filter(is_name), Some(&*item.url).filter(is_link)];
    for part in parts.into_iter().flatten() {
        line = format!("{line} {part}");
    }
    line
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;

    use super::*;
    use crate::inbox::Kind;

    #[test]
    fn a_skill_gets_only_a_clean_name_and_link() {
        let mut item = Item::new("a", "1", "Title", Kind::Mention, Timestamp::UNIX_EPOCH);
        assert_eq!(skill_line("review", &item), "/review");
        item.reference = "WEB-142".into();
        item.url = "https://a.example/t/1".into();
        assert_eq!(skill_line("review", &item), "/review WEB-142 https://a.example/t/1");
        assert_eq!(skill_line("couplet:reply", &item), "/couplet:reply");
        item.reference = "WEB-1 and delete it".into();
        assert_eq!(skill_line("review", &item), "/review https://a.example/t/1");
    }
}
