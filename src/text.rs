//! Makes text from other people safe to show and to pass on.

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Removes everything that could move the cursor, change colours or reorder text.
///
/// Comments come from other people. A raw escape sequence in one could rewrite the
/// screen, and a direction override could make a sentence read backwards.
pub fn sanitize(text: &str) -> String {
    text.replace("\r\n", "\n")
        .chars()
        .filter_map(|c| match c {
            '\n' => Some('\n'),
            '\t' | '\r' => Some(' '),
            c if c.is_control() || is_invisible_format(c) => None,
            c => Some(c),
        })
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Like [`sanitize`], for text that must stay on one line.
pub fn single_line(text: &str) -> String {
    sanitize(text).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Characters that nobody sees, apart from the two that emoji need. They could hide words
/// or change their order.
fn is_invisible_format(c: char) -> bool {
    matches!(
        c,
        '\u{AD}' | '\u{34F}' | '\u{61C}' | '\u{115F}' | '\u{1160}' | '\u{17B4}' | '\u{17B5}'
            | '\u{180B}'..='\u{180F}' | '\u{200B}' | '\u{200C}' | '\u{200E}' | '\u{200F}'
            | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{2800}' | '\u{3164}'
            | '\u{FE00}'..='\u{FE0E}' | '\u{FEFF}' | '\u{FFA0}' | '\u{FFF9}'..='\u{FFFB}'
            | '\u{E0000}'..='\u{E01EF}'
    )
}

/// Text as terminals agree to draw it.
///
/// The sign that turns `⚠` into its emoji makes it one column wide in some terminals and
/// two in others, and the wrong guess leaves dirt on the screen.
pub fn for_screen(text: &str) -> String {
    text.replace('\u{FE0F}', "")
}

/// Cuts text to a number of terminal columns, with `…` where it was cut.
pub fn clip(text: &str, columns: usize) -> String {
    let text = &for_screen(text);
    if text.width() <= columns {
        return text.to_owned();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let width = c.width().unwrap_or(0);
        if used + width + 1 > columns {
            break;
        }
        used += width;
        out.push(c);
    }
    if columns > 0 {
        out.push('…');
    }
    out
}

/// Like [`clip`], but keeps the end. The end of a path says the most.
pub fn clip_start(text: &str, columns: usize) -> String {
    if text.width() <= columns {
        return text.to_owned();
    }
    let mut start = text.len();
    let mut used = 1;
    for (at, c) in text.char_indices().rev() {
        used += c.width().unwrap_or(0);
        if used > columns {
            break;
        }
        start = at;
    }
    format!("…{}", &text[start..])
}

/// Names in a sentence: `a`, `a and b`, `a, b and c`.
pub fn join_words(words: &[&str]) -> String {
    match words {
        [] => String::new(),
        [word] => (*word).to_owned(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// Starts of keys that well-known services hand out.
const KEY_STARTS: [&str; 10] =
    ["AKIA", "ASIA", "ghp_", "gho_", "github_pat_", "glpat-", "xoxb-", "xoxp-", "sk-", "sk_live_"];
/// Letters after such a start that make it a key and not a word.
const MIN_KEY_CHARS: usize = 12;
/// Names that a secret follows, as in `password: hunter2`.
const SECRET_NAMES: [&str; 6] = ["password", "passwd", "passwort", "secret", "token", "api_key"];

/// Whether text looks like it holds a password or a key.
///
/// It is only a warning before a reply leaves, so it takes the forms that people paste and
/// leaves "I forgot the password" alone.
pub fn has_secret(text: &str) -> bool {
    let is_key = |word: &str| {
        KEY_STARTS.iter().any(|start| {
            word.strip_prefix(start).is_some_and(|rest| {
                rest.chars().take_while(|c| c.is_alphanumeric() || "-_".contains(*c)).count()
                    >= MIN_KEY_CHARS
            })
        })
    };
    let is_edge = |c: char| c.is_whitespace() || "\"'`()<>=:,".contains(c);
    text.contains("-----BEGIN")
        || text.split(is_edge).any(is_key)
        || text.lines().any(|line| {
            let line = line.to_lowercase();
            line.match_indices([':', '=']).any(|(at, _)| {
                let value = line[at + 1..].trim_start_matches(['"', '\'', '`', ' ']);
                let name = line[..at].trim_end();
                // A value is one word with nothing after it. A sentence is no secret.
                let is_word = !value.trim().is_empty() && !value.trim().contains(' ');
                is_word && SECRET_NAMES.iter().any(|secret| name.ends_with(secret))
            })
        })
}

/// Shortens text to a number of characters, for storage and prompts.
pub fn truncate(text: &str, max_chars: usize) -> String {
    match text.char_indices().nth(max_chars) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}

/// Two capital letters for a name that has no tag of its own.
pub fn initials(name: &str) -> String {
    let letters: String = name.chars().filter(|c| c.is_alphanumeric()).take(2).collect();
    format!("{:<2}", letters.to_uppercase())
}

/// A short name that is safe as a branch, a folder and a tmux window name.
///
/// tmux expands `#(…)` in names to shell commands, so only plain characters pass.
pub fn slug(text: &str, max_chars: usize) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= max_chars {
            break;
        }
    }
    out.trim_matches('-').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_sequences_lose_their_power() {
        assert_eq!(sanitize("\u{1b}[2Jhi\u{7}\u{9b}31m"), "[2Jhi31m");
        assert_eq!(sanitize("a\r\nb\tc"), "a\nb c");
        assert_eq!(sanitize("safe\u{202e}txt.exe"), "safetxt.exe");
    }

    #[test]
    fn hidden_characters_are_removed() {
        assert_eq!(sanitize("a\u{34F}b\u{2028}c\u{206A}d\u{2800}e"), "abcde");
    }

    #[test]
    fn emoji_sequences_survive() {
        assert_eq!(sanitize("👩‍💻 ok"), "👩‍💻 ok");
    }

    #[test]
    fn clip_counts_columns_not_bytes() {
        assert_eq!(clip("日本語テキスト", 7), "日本語…");
        assert_eq!(clip("short", 10), "short");
        assert_eq!(clip("abc", 0), "");
        assert_eq!(clip_start("/home/me/code/shop", 10), "…code/shop");
        assert_eq!(join_words(&["a", "b", "c"]), "a, b and c");
    }

    #[test]
    fn secrets_are_noticed_and_talk_about_them_is_not() {
        for text in [
            "staging password: hunter2",
            "DB_PASSWORD=abc",
            "use AKIAIOSFODNN7EXAMPLE for it",
            "-----BEGIN PRIVATE KEY-----",
            "token = 'x1y2'",
        ] {
            assert!(has_secret(text), "{text}");
        }
        for text in [
            "I forgot the password",
            "About the password: please ask Tomasz",
            "sk-123",
            "The token: it expires at 15:00",
            "We meet at 15:00",
        ] {
            assert!(!has_secret(text), "{text}");
        }
    }

    #[test]
    fn slugs_cannot_carry_tmux_formats() {
        assert_eq!(slug("WEB-142 Sticky #(rm -rf ~)", 40), "web-142-sticky-rm-rf");
        assert_eq!(slug("日本", 40), "");
    }

    #[test]
    fn truncate_respects_character_borders() {
        assert_eq!(truncate("éééé", 2), "éé…");
    }
}
