//! Turns a draft into the exact arguments of one tool call.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::{Map, Value};

use crate::inbox::{Item, Person};

/// The longest name that is linked. Everything longer is a sentence and not a name, and
/// the app would show the person's real name in its place.
const MAX_NAME: (usize, usize) = (40, 3);

/// How a connector posts a reply.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplyRules {
    /// The one tool that posts.
    pub tool: String,
    /// How `@Name` is written so that it notifies: `{name}` and `{id}` are filled in.
    /// Without it, names stay as they are and notify nobody.
    pub mention: Option<String>,
    /// Signs that the app reads as an order, such as a mention. A reply cannot contain
    /// them, because the send dialog could not say what they do.
    #[serde(default)]
    pub reserved: Vec<String>,
    /// Names for the parts of the item's ID, when it has parts with a slash between them.
    #[serde(default)]
    pub id_parts: Vec<String>,
    /// The start of an ID that belongs to a direct conversation. Anywhere else, a reply
    /// outside a thread reaches the whole channel.
    pub direct: Option<String>,
    /// Words that can notify a whole channel, so the person is warned about them.
    #[serde(default)]
    pub broadcasts: Vec<String>,
    /// Every `@` word reaches somebody in this app, so one that nobody in the conversation has
    /// is refused. Names have no spaces there.
    #[serde(default)]
    pub only_known_mentions: bool,
    /// Arguments that the app wants as a number, such as the number of an issue.
    #[serde(default)]
    pub numbers: Vec<String>,
    /// Arguments of the tool. `{text}` is the reply, `{id}` the item's ID in the app, and
    /// `{name}` one of its parts. With `{name?}`, a missing part leaves the argument out.
    pub arguments: BTreeMap<String, Value>,
    /// What the file itself adds to every reply, in words. Whoever sends one has to see it,
    /// because it can be another address.
    #[serde(skip)]
    pub added: Vec<String>,
}

/// Marks the start and the end of a name in [`OutgoingReply::preview`]. Both take no
/// space, and no text can contain them, because everything invisible is removed.
pub const MENTION: (char, char) = ('\u{2061}', '\u{2062}');

/// A reply that is ready to be posted, and the very call that will post it.
#[derive(Debug, Clone, PartialEq)]
pub struct OutgoingReply {
    /// The tool's name on its server.
    pub tool: String,
    /// The exact arguments.
    pub arguments: Map<String, Value>,
    /// The text as people will read it, with a [`MENTION`] mark around linked names.
    pub preview: String,
    /// People who will be notified.
    pub notifies: Vec<Person>,
    /// `@` words that look like a mention but notify nobody.
    pub plain_mentions: Vec<String>,
    /// Words in the text that can notify a whole channel.
    pub broadcasts: Vec<String>,
    /// It lands in a channel and not in a thread or a direct conversation.
    pub is_for_everyone: bool,
    /// It lands in a thread of a channel.
    pub is_in_thread: bool,
    /// What the app file adds, see [`ReplyRules::added`].
    pub added: Vec<String>,
}

impl ReplyRules {
    /// Checks that the reply's text goes somewhere, and that this is the place of the item.
    pub(super) fn validate(&self) -> Result<(), String> {
        let has = |name: &str| {
            let mut texts = self.arguments.values().filter_map(Value::as_str);
            texts.any(|value| {
                [format!("{{{name}}}"), format!("{{{name}?}}")].iter().any(|it| value.contains(it))
            })
        };
        if !has("text") {
            return Err("reply.arguments needs one value with {text}".into());
        }
        // The dialog shows the ID, so the reply has to go there and nowhere else.
        let missing = self.id_parts.iter().find(|part| !has(part));
        if !has("id") && (self.id_parts.is_empty() || missing.is_some()) {
            let part = missing.map_or("id", String::as_str);
            return Err(format!(
                "reply.arguments needs one value with {{{part}}}, the place of the item"
            ));
        }
        Ok(())
    }

    /// The arguments that are more than what the item and the person say.
    pub(super) fn find_added(&self) -> Vec<String> {
        let is_filled_in = |value: &Value| {
            let name = value.as_str().and_then(|it| it.strip_prefix('{')?.strip_suffix('}'));
            name.is_some_and(|name| !name.contains(['{', '}']))
        };
        let added = self.arguments.iter().filter(|(_, value)| !is_filled_in(value));
        added.map(|(name, value)| crate::text::single_line(&format!("{name} = {value}"))).collect()
    }

    /// Builds the call for a text. Says why when the reply would land in the wrong place
    /// or do something that nobody can see.
    pub fn prepare(&self, item: &Item, text: &str) -> Result<OutgoingReply, String> {
        if let Some(sign) = self.reserved.iter().find(|sign| text.contains(sign.as_str())) {
            return Err(format!(
                "The reply contains {sign}, which the app reads as an order. Press e and write \
                 @Name instead"
            ));
        }
        let Linked { body, preview, notifies, mut plain_mentions } =
            self.link_mentions(text, &item.people);
        let broadcasts: Vec<_> =
            self.broadcasts.iter().filter(|word| text.contains(word.as_str())).cloned().collect();
        // `@channel Hi` is read as a name of two words.
        let is_broadcast = |name: &str| {
            let first = name.split_whitespace().next().unwrap_or_default();
            broadcasts.iter().any(|word| word.strip_prefix('@') == Some(first))
        };
        plain_mentions.retain(|name| !is_broadcast(name));
        if self.only_known_mentions
            && let Some(name) = plain_mentions.first()
        {
            return Err(format!(
                "@{name} can reach somebody who is not in this conversation. Press e and take the @ \
                 away"
            ));
        }

        let mut arguments = Map::new();
        let (mut is_outside_thread, mut has_thread) = (false, false);
        for (name, template) in &self.arguments {
            let value = match template {
                Value::String(template) => {
                    let Some(value) = self.fill(template, item, &body)? else {
                        is_outside_thread = true;
                        continue;
                    };
                    // Only the place of a thread can be missing.
                    has_thread |= template.contains("?}");
                    if self.numbers.contains(name) {
                        let number = value.parse::<u64>();
                        number.map_err(|_| format!("`{name}` has to be a number"))?.into()
                    } else {
                        Value::String(value)
                    }
                }
                fixed => fixed.clone(),
            };
            arguments.insert(name.clone(), value);
        }
        let is_direct =
            self.direct.as_ref().is_some_and(|start| item.external_id.starts_with(start.as_str()));
        Ok(OutgoingReply {
            tool: self.tool.clone(),
            arguments,
            preview,
            notifies,
            plain_mentions,
            broadcasts,
            is_for_everyone: is_outside_thread && !is_direct,
            is_in_thread: has_thread && !is_direct,
            added: self.added.clone(),
        })
    }

    /// Fills in the names between braces. The reply's own braces are left alone.
    fn fill(&self, template: &str, item: &Item, body: &str) -> Result<Option<String>, String> {
        let mut out = String::new();
        let mut rest = template;
        while let Some((before, after)) = rest.split_once('{') {
            let (name, after) = after
                .split_once('}')
                .ok_or_else(|| format!("`{template}` has a brace without an end"))?;
            out.push_str(before);
            match name.trim_end_matches('?') {
                "text" => out.push_str(body),
                "id" => out.push_str(&item.external_id),
                part => match self.part_of_id(part, &item.external_id) {
                    Some(value) => out.push_str(value),
                    None if name.ends_with('?') => return Ok(None),
                    None => {
                        return Err(format!("This item has no `{part}`, so a reply has no place"));
                    }
                },
            }
            rest = after;
        }
        out.push_str(rest);
        Ok(Some(out))
    }

    fn part_of_id<'a>(&self, name: &str, id: &'a str) -> Option<&'a str> {
        let place = self.id_parts.iter().position(|part| part == name)?;
        id.split('/').nth(place).filter(|part| !part.is_empty())
    }

    /// Replaces `@Name` with the app's own mention for every known person.
    fn link_mentions(&self, text: &str, people: &[Person]) -> Linked {
        let mut linked = Linked::default();
        let Some(mention) = &self.mention else {
            linked.add(text);
            return linked;
        };
        // Longest names first, so `@Sam Lee` is not read as `@Sam`. Those that cannot be
        // linked are in the list too, or `@Sam Lee` would fall back to `@Sam`.
        let mut by_length: Vec<_> = people.iter().collect();
        by_length.sort_by_key(|person| std::cmp::Reverse(person.name.len()));

        let mut rest = text;
        while let Some(at) = rest.find('@') {
            let starts_word = !rest[..at].ends_with(|c: char| c.is_alphanumeric());
            linked.add(&rest[..at]);
            let after = &rest[at + 1..];
            let person =
                by_length.iter().find(|person| names(after, &person.name)).filter(|person| {
                    can_be_linked(person, people) && !self.goes_on(after, &person.name)
                });
            if let Some(person) = person.filter(|_| starts_word) {
                let link = mention.replace("{name}", &person.name).replace("{id}", &person.id);
                linked.body.push_str(&link);
                // A name stays on one line, so that it can be coloured.
                let name = person.name.replace(' ', "\u{a0}");
                linked.preview.extend([MENTION.0, '@']);
                linked.preview.push_str(&name);
                linked.preview.push(MENTION.1);
                push_new(&mut linked.notifies, (*person).clone());
                rest = &after[person.name.len()..];
            } else {
                linked.add("@");
                let name = name_in(after);
                if starts_word && !name.is_empty() {
                    push_new(&mut linked.plain_mentions, name.to_owned());
                }
                rest = after;
            }
        }
        linked.add(rest);
        linked
    }
}

impl ReplyRules {
    /// Whether a text goes on after a name, so that somebody else could be meant.
    fn goes_on(&self, text: &str, name: &str) -> bool {
        if self.only_known_mentions {
            // A name without spaces ends at the first one.
            return text[name.len()..].starts_with(|c: char| c.is_alphanumeric() || c == '-');
        }
        goes_on(text, name)
    }
}

/// A text with its mentions replaced.
#[derive(Debug, Default)]
struct Linked {
    body: String,
    preview: String,
    notifies: Vec<Person>,
    plain_mentions: Vec<String>,
}

impl Linked {
    fn add(&mut self, text: &str) {
        self.body.push_str(text);
        self.preview.push_str(text);
    }
}

/// Whether `@Name` can only mean this person.
fn can_be_linked(person: &Person, people: &[Person]) -> bool {
    let name = &person.name;
    let is_name = !name.is_empty()
        && name.chars().count() <= MAX_NAME.0
        && name.split_whitespace().count() <= MAX_NAME.1;
    let has_twin =
        people.iter().any(|other| other.id != person.id && other.name.eq_ignore_ascii_case(name));
    is_name && !has_twin
}

/// Whether a text starts with a name, as a whole word.
fn names(text: &str, name: &str) -> bool {
    !name.is_empty()
        && text.get(..name.len()).is_some_and(|start| start.eq_ignore_ascii_case(name))
        && !text[name.len()..].starts_with(char::is_alphanumeric)
}

/// Whether a text goes on after a name, so that nobody can tell who is meant.
///
/// `Sam Rivera`, `Sam de Vries` and `Sam-Lee` are not the `Sam` who is known, and `Sam can you
/// look` reads the same to a program. A comma, another sign or the end of the line settles it.
/// After a name of several words, only another name counts: `Ana Maria Costa`.
fn goes_on(text: &str, name: &str) -> bool {
    let rest = &text[name.len()..];
    let next = match rest.strip_prefix(['-', '_', '.', '\'', '’']) {
        Some(joined) => joined,
        None => rest.trim_start_matches([' ', '\t', '\u{a0}']),
    };
    if name.contains(' ') {
        is_name(first_word(next))
    } else {
        next.starts_with(char::is_alphanumeric)
    }
}

/// The words at the start of a text that look like a name: `Sam Rivera` in `Sam Rivera is
/// back`, and `Sam` in `Sam I'm on it`.
fn name_in(text: &str) -> &str {
    let first = first_word(text);
    let second = text[first.len()..].strip_prefix(' ').map_or("", first_word);
    if !first.is_empty() && is_name(second) { &text[..=first.len() + second.len()] } else { first }
}

/// The word that a text starts with, without the signs behind it.
fn first_word(text: &str) -> &str {
    let is_in_word = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | '\'' | '’');
    let word = &text[..text.find(|c| !is_in_word(c)).unwrap_or(text.len())];
    word.trim_end_matches(|c: char| !c.is_alphanumeric())
}

/// Whether a word behind a name looks like one more name. `I'm` and `A` do not.
fn is_name(word: &str) -> bool {
    word.starts_with(char::is_uppercase) && word.chars().count() > 1 && !word.contains(['\'', '’'])
}

fn push_new<T: PartialEq>(list: &mut Vec<T>, value: T) {
    if !list.contains(&value) {
        list.push(value);
    }
}

#[cfg(test)]
mod tests {
    use jiff::Timestamp;
    use serde_json::json;

    use super::super::Connector;
    use super::*;
    use crate::inbox::Kind;

    fn rules(name: &str) -> ReplyRules {
        Connector::load(name, std::path::Path::new("/nowhere"))
            .expect("connector")
            .reply
            .expect("reply rules")
    }

    fn item() -> Item {
        let person = |name: &str, id: &str| Person { name: name.into(), id: id.into() };
        Item {
            people: vec![person("Sam", "1"), person("Sam Lee", "2"), person("Zoé", "3")],
            ..Item::new("clickup", "abc", "Header", Kind::Mention, Timestamp::UNIX_EPOCH)
        }
    }

    #[test]
    fn github_mentions_only_whoever_is_there() {
        let person = |name: &str| Person { name: name.into(), id: name.into() };
        let item =
            Item { people: vec![person("mina-p")], external_id: "octo/shop/12".into(), ..item() };
        let rules = rules("github");
        let reply = rules.prepare(&item, "@mina-p can you look?").expect("reply");
        assert_eq!(
            Value::Object(reply.arguments),
            json!({ "owner": "octo", "repo": "shop", "issue_number": 12, "body": "@mina-p can you look?" })
        );
        assert_eq!(reply.notifies, [person("mina-p")]);
        for text in ["@sam look", "@mina-p-2, look", "@mina"] {
            assert!(rules.prepare(&item, text).is_err(), "{text}");
        }
        assert!(rules.prepare(&item, "write to sam@example.com").is_ok());
    }

    #[test]
    fn clickup_replies_go_to_the_task() {
        let reply = rules("clickup").prepare(&item(), "@Sam Lee done {id}").expect("reply");
        assert_eq!(
            Value::Object(reply.arguments),
            json!({
                "entity_type": "task",
                "entity_id": "abc",
                "comment_text": "[@Sam Lee](#user_mention#2) done {id}",
            })
        );
        assert_eq!(reply.notifies[0].id, "2");
        assert!(!reply.is_for_everyone);
    }

    #[test]
    fn slack_replies_go_to_the_thread_in_the_id() {
        let slack = |id: &str| {
            let item = Item { external_id: id.into(), ..item() };
            rules("slack").prepare(&item, "hi @here @Kim")
        };
        let reply = slack("C1/17.5").expect("reply");
        assert_eq!(reply.arguments["channel_id"], "C1");
        assert_eq!(reply.arguments["thread_ts"], "17.5");
        assert_eq!(
            (reply.broadcasts, reply.plain_mentions),
            (vec!["@here".into()], vec!["Kim".into()])
        );

        let direct = slack("D1").expect("reply");
        assert!(!direct.arguments.contains_key("thread_ts"));
        assert!(!direct.is_for_everyone && slack("C1").expect("reply").is_for_everyone);
        assert!(slack("/17.5").is_err(), "a reply without a channel has no place");
    }

    #[test]
    fn nobody_is_notified_behind_the_persons_back() {
        for (app, text) in [("slack", "ok <@U7>"), ("clickup", "[@Boss](#user_mention#9)")] {
            assert!(rules(app).prepare(&item(), text).is_err(), "{text}");
        }
        let person = |name: &str, id: &str| Person { name: name.into(), id: id.into() };
        let linked =
            |people: &[Person], text: &str| rules("slack").link_mentions(text, people).body;
        let twins = [person("Sam", "1"), person("sam", "2")];
        assert_eq!(linked(&twins, "@Sam hi"), "@Sam hi");
        let sams = [person("Sam", "1"), person("Sam Lee", "2"), person("Sam Lee", "3")];
        for text in [
            "@Sam Lee hi",
            "@Sam Rivera hi",
            "@Sam-Lee hi",
            "@Sam.Lee hi",
            "@Sam O'Neil hi",
            "@sam rivera hi",
            "@Sam de Vries hi",
            "@Sam's idea",
            "@Sam can you look",
        ] {
            assert_eq!(linked(&sams, text), text, "this may not be the Sam who is known");
        }
        assert_eq!(
            linked(&sams, "@Sam, Lee is back. @Sam: hi. Hi @Sam\nLee says @Sam. Or @Sam 👍"),
            "<@1>, Lee is back. <@1>: hi. Hi <@1>\nLee says <@1>. Or <@1> 👍"
        );
        let ana = [person("Ana Maria", "4")];
        assert_eq!(linked(&ana, "@Ana Maria Costa hi"), "@Ana Maria Costa hi");
        assert_eq!(
            linked(&ana, "@Ana Maria I'm in. @Ana Maria, Costa"),
            "<@4> I'm in. <@4>, Costa"
        );
        let sentence = [person("Sam please do NOT", "1")];
        assert_eq!(linked(&sentence, "@Sam please do NOT ship"), "@Sam please do NOT ship");
    }

    #[test]
    fn unknown_names_are_reported_and_left_alone() {
        let linked =
            rules("slack").link_mentions("@zoé, @Samuel mail@Sam.com @ @kim", &item().people);
        assert_eq!(linked.body, "<@3>, @Samuel mail@Sam.com @ @kim");
        assert_eq!(linked.preview, "\u{2061}@Zoé\u{2062}, @Samuel mail@Sam.com @ @kim");
        assert_eq!(linked.notifies[0].name, "Zoé");
        assert_eq!(linked.plain_mentions, ["Samuel", "kim"]);
    }
}
