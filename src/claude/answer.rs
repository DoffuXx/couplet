//! The answer of a check, and how it becomes inbox items.
//!
//! Everything in an answer is text from outside, or was written by a model that read such
//! text. So nothing is taken over as it is.

use jiff::{Timestamp, ZonedDateTime};
use serde::Deserialize;

use super::check::{CheckRequest, Finding, Source, SourceHealth};
use super::recheck::Verdict;
use crate::config::is_finished;
use crate::connector::{Connector, split_https};
use crate::inbox::{
    Draft, DraftOrigin, Item, Kind, Message, Person, PullRequest, State, Step, Triage, Urgency,
};
use crate::text;

/// Longest topic. It is a heading, and has to fit in a narrow list.
pub const MAX_TOPIC_CHARS: usize = 32;
/// Longest message that is stored.
const MAX_MESSAGE_CHARS: usize = 2000;

/// Longest value that has to fit on a line.
const MAX_LINE_CHARS: usize = 300;

/// Steps, and things to avoid, that are kept.
const MAX_STEPS: usize = 12;

/// Short answers that are kept.
const MAX_REPLIES: usize = 3;

/// Longest reply that is taken over.
const MAX_DRAFT_CHARS: usize = 4000;

/// No app has longer IDs.
const MAX_ID_CHARS: usize = 200;

/// People and pull requests that are kept for one item.
const MAX_LINKED: usize = 20;

/// The answer in the form of `check.schema.json`.
#[derive(Debug, Deserialize)]
pub(super) struct Answer {
    pub(super) sources: Vec<AnswerSource>,
    pub(super) items: Vec<AnswerItem>,
    #[serde(default)]
    pub(super) resolved: Vec<Verdict>,
}

#[derive(Debug, Deserialize)]
pub(super) struct AnswerSource {
    pub(super) name: String,
    pub(super) ok: bool,
    #[serde(default)]
    pub(super) problem: String,
}

#[derive(Debug, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(default)]
pub(super) struct AnswerItem {
    source: String,
    id: String,
    reference: String,
    title: String,
    url: String,
    place: String,
    kind: String,
    from: String,
    status: String,
    due: String,
    needs_me: bool,
    topic: String,
    urgency: String,
    why: String,
    next_step: String,
    steps: Vec<String>,
    avoid: Vec<String>,
    draft: String,
    replies: Vec<String>,
    settled: bool,
    finished: String,
    coding: bool,
    warning: String,
    messages: Vec<AnswerMessage>,
    people: Vec<Person>,
    pull_requests: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[cfg_attr(test, derive(serde::Serialize))]
#[serde(default)]
struct AnswerMessage {
    from: String,
    at: String,
    text: String,
    mine: bool,
    asks_me: bool,
}

/// Trusts what Claude Code says about the connection over what Claude says about it.
pub(super) fn health(
    connector: &Connector,
    servers: &[(String, String)],
    told: &[AnswerSource],
) -> SourceHealth {
    let server = connector.find_server(servers);
    let told = told.iter().find(|source| source.name == connector.name);
    let label = &connector.label;
    let problem = match (server, told) {
        (None, _) => Some(format!(
            "No server \"{}\". Add it at claude.ai/customize/connectors",
            connector.server
        )),
        // The tools were asked for under a name that is not there, so nothing was read.
        (Some((name, _)), _) if !connector.is_known_as(name) => {
            Some(format!("{label} is called \"{name}\" in your Claude Code. Press r to read it"))
        }
        (Some((_, "needs-auth")), _) => {
            Some(format!("{label} needs a new sign-in at claude.ai/customize/connectors"))
        }
        (Some((_, "failed")), _) => {
            Some(format!("{label} could not be reached. It is read again with the next check"))
        }
        (_, Some(source)) if source.ok => None,
        (_, Some(source)) if !source.problem.is_empty() => {
            Some(text::truncate(&text::single_line(&source.problem), 160))
        }
        (Some((_, status)), _) => Some(format!("{label} was not read, its server is {status}")),
    };
    let goes_by = server.map(|(name, _)| name).filter(|name| !connector.is_known_as(name));
    SourceHealth { source: connector.name.clone(), problem, goes_by: goes_by.map(str::to_owned) }
}

/// The moment of a message, or `None` when it makes no sense.
///
/// Claude is asked for a time with an offset. Without one, it is most likely the person's
/// own time.
fn moment(text: &str, now: &ZonedDateTime) -> Option<Timestamp> {
    let at = text.parse::<Timestamp>().ok().or_else(|| {
        let local: jiff::civil::DateTime = text.parse().ok()?;
        Some(local.to_zoned_datetime(now.time_zone().clone()).ok()?.timestamp())
    })?;
    // A message from the future would hide every real one that follows.
    Some(at.min(now.timestamp()))
}

/// Turns one answer into an item. Everything in it is text from outside, so everything
/// is cleaned, and an item without an ID or from an unknown source is dropped.
pub(super) fn convert(answer: AnswerItem, request: &CheckRequest<'_>) -> Option<Finding> {
    let Source { connector, .. } =
        request.sources.iter().find(|source| source.connector.name == answer.source)?;
    let id = text::truncate(&text::single_line(&answer.id), MAX_ID_CHARS);
    let title = text::truncate(&text::single_line(&answer.title), 200);
    if id.is_empty() || title.is_empty() {
        return None;
    }
    let now = request.now.timestamp();
    let messages = messages(answer.messages, &request.now);
    let last_message = messages.last().map_or(now, |message| message.at);
    let draft = text::truncate(&text::sanitize(&answer.draft), MAX_DRAFT_CHARS);
    let mut finished = line(&answer.finished);
    let item = Item {
        reference: line(&answer.reference),
        url: connector.trusted_link(&answer.url).unwrap_or_default().to_owned(),
        place: line(&answer.place),
        from: line(&answer.from),
        status: line(&answer.status),
        due: line(&answer.due),
        needs_me: answer.needs_me,
        triage: Triage {
            topic: text::truncate(&line(&answer.topic), MAX_TOPIC_CHARS),
            urgency: match answer.urgency.as_str() {
                "now" => Urgency::Now,
                "later" => Urgency::Later,
                _ => Urgency::Today,
            },
            why: line(&answer.why),
            next_step: line(&answer.next_step),
            steps: lines(&answer.steps).map(|text| Step { text, done: false }).collect(),
            avoid: lines(&answer.avoid).collect(),
            // Nobody should be offered a quick answer to a scam.
            replies: lines(&answer.replies)
                .take(MAX_REPLIES)
                .filter(|_| connector.reply.is_some() && answer.warning.trim().is_empty())
                .collect(),
            settled: answer.settled,
            coding: answer.coding,
            warning: line(&answer.warning),
        },
        draft: (!draft.is_empty() && connector.reply.is_some()).then_some(Draft {
            text: draft,
            origin: DraftOrigin::Check,
            // The inbox may know more messages, so it fills this in.
            knows_until: Timestamp::default(),
        }),
        people: people(answer.people),
        pull_requests: pull_requests(answer.pull_requests),
        state: State::Open,
        messages,
        seen_at: Some(now),
        ..Item::new(connector.name.clone(), id, title, kind(&answer.kind), last_message)
    };
    // The status says it on its own, unless somebody asked something about the finished task.
    let is_over = is_finished(&item.status, request.finished) && item.open_question().is_none();
    if finished.is_empty() && is_over {
        finished = format!("Its status is {}", item.status);
    }
    Some(Finding { item, finished: (!finished.is_empty()).then_some(finished) })
}

/// One line of a sensible length.
fn line(value: &str) -> String {
    text::truncate(&text::single_line(value), MAX_LINE_CHARS)
}

fn lines(values: &[String]) -> impl Iterator<Item = String> {
    values.iter().map(|value| line(value)).filter(|value| !value.is_empty()).take(MAX_STEPS)
}

/// The messages with a time that makes sense, oldest first.
fn messages(found: Vec<AnswerMessage>, now: &ZonedDateTime) -> Vec<Message> {
    let mut messages: Vec<_> = found
        .into_iter()
        .filter_map(|message| {
            Some(Message {
                from: line(&message.from),
                at: moment(&message.at, now)?,
                text: text::truncate(&text::sanitize(&message.text), MAX_MESSAGE_CHARS),
                mine: message.mine,
                asks_me: message.asks_me,
            })
        })
        .collect();
    messages.sort_by_key(|message| message.at);
    messages
}

/// The people with an ID that cannot be anything but an ID.
fn people(found: Vec<Person>) -> Vec<Person> {
    found
        .into_iter()
        .map(|person| Person { name: line(&person.name), id: text::single_line(&person.id) })
        // Jira and Linear have `-`, `_`, `:` and `.` in theirs. None of these can end a mention.
        .filter(|person| person.id.chars().all(|c| c.is_ascii_alphanumeric() || "-_:.".contains(c)))
        .take(MAX_LINKED)
        .collect()
}

fn pull_requests(links: Vec<String>) -> Vec<PullRequest> {
    links
        .into_iter()
        .filter(|url| is_pull_request(url))
        .map(|url| PullRequest { url, ..PullRequest::default() })
        .take(MAX_LINKED)
        .collect()
}

/// The kind with this name in the schema.
fn kind(name: &str) -> Kind {
    serde_json::from_value(name.into()).unwrap_or(Kind::Update)
}

/// Accepts `https://github.com/owner/repo/pull/12` and nothing around it.
fn is_pull_request(url: &str) -> bool {
    split_https(url).is_some_and(|(host, path)| {
        let parts: Vec<_> = path.split('/').collect();
        host == "github.com"
            && matches!(parts.as_slice(), ["", owner, repo, "pull", number]
                if !owner.is_empty() && !repo.is_empty() && number.parse::<u32>().is_ok())
    })
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::super::check::SCHEMA;
    use super::super::check::tests::{connectors, request};
    use super::*;

    fn found(answer: Value) -> Option<Finding> {
        let connectors = connectors();
        let answer = serde_json::from_value(answer).expect("answer");
        let finished = ["done", "deployed"].map(String::from);
        convert(answer, &CheckRequest { finished: &finished, ..request(&connectors) })
    }

    fn converted(answer: Value) -> Option<Item> {
        found(answer).map(|finding| finding.item)
    }

    #[test]
    fn a_finished_task_is_seen_by_its_status_too() {
        let task = |status, asks| {
            let message = json!({"from": "Sam", "at": "2026-03-01T09:00:00Z", "text": "Ship it?",
                                 "asks_me": asks});
            let answer = json!({"source": "clickup", "id": "1", "title": "x", "status": status,
                                "messages": [message]});
            found(answer).expect("an item").finished
        };
        assert_eq!(task("Deployed", false).as_deref(), Some("Its status is Deployed"));
        assert_eq!(task("in review", false), None);
        assert_eq!(task("deployed", true), None, "a question waits, so Claude has to say it");
        let said =
            json!({"source": "slack", "id": "1", "title": "x", "finished": "Sam said thanks"});
        assert_eq!(found(said).expect("an item").finished.as_deref(), Some("Sam said thanks"));
    }

    #[test]
    fn the_schema_and_the_reader_agree() {
        let schema: Value = serde_json::from_str(SCHEMA).expect("valid JSON");
        let item = &schema["properties"]["items"]["items"]["properties"];
        let names = |value: &Value| -> std::collections::BTreeSet<_> {
            value.as_object().expect("an object").keys().cloned().collect()
        };
        // A field that is missing on one side would get lost without a word.
        let reader = AnswerItem { messages: vec![AnswerMessage::default()], ..Default::default() };
        let reader = serde_json::to_value(reader).expect("JSON");
        assert_eq!(names(item), names(&reader));
        assert_eq!(names(&item["messages"]["items"]["properties"]), names(&reader["messages"][0]));
        for name in item["kind"]["enum"].as_array().expect("kinds") {
            let name = name.as_str().expect("a name");
            assert_eq!(serde_json::to_value(kind(name)).expect("kind"), name);
        }
    }

    #[test]
    fn hostile_text_is_cleaned() {
        let item = converted(json!({
            "source": "clickup", "id": "a1", "title": "Hi\u{1b}[31m\nthere",
            "url": "https://evil.example/t/a1", "kind": "nonsense",
            "messages": [{"from": "x", "at": "2031-01-01T00:00:00Z", "text": "a\u{7}b"},
                         {"from": "y", "at": "yesterday", "text": "no time"}],
            "people": [{"name": "Sam", "id": "12"}, {"name": "Eve", "id": "1) [x](y"}],
            "pull_requests": ["https://github.com/a/b/pull/3", "https://github.com/a/b/pull/3/files",
                              "https://example.com/a/b/pull/3", "--web"],
        }))
        .expect("an item");
        assert_eq!(item.title, "Hi[31m there");
        assert_eq!(item.url, "");
        assert_eq!(item.kind, Kind::Update);
        assert_eq!(item.messages.len(), 1);
        assert_eq!(item.messages[0].text, "ab");
        assert_eq!(item.messages[0].at, "2026-03-02T08:30:00Z".parse().expect("time"));
        assert_eq!(item.people.len(), 1);
        assert_eq!(item.pull_requests.len(), 1);
    }

    #[test]
    fn items_need_a_known_source_and_an_id() {
        assert!(converted(json!({"source": "jira", "id": "1", "title": "x"})).is_none());
        assert!(converted(json!({"source": "slack", "id": " ", "title": "x"})).is_none());
    }

    #[test]
    fn no_draft_where_no_reply_is_possible() {
        let answer = |source| json!({"source": source, "id": "1", "title": "x", "draft": "ok"});
        assert!(converted(answer("slack")).expect("item").draft.is_some());
        assert!(converted(answer("circleback")).expect("item").draft.is_none());
    }

    #[test]
    fn times_are_read_the_way_people_mean_them() {
        let now = "2026-03-02T09:30[Europe/Paris]".parse().expect("time");
        let read = |text| moment(text, &now).map(|at| at.to_string());
        assert_eq!(read("2026-03-02T08:00:00+01:00").as_deref(), Some("2026-03-02T07:00:00Z"));
        assert_eq!(read("2026-03-02T08:00:00").as_deref(), Some("2026-03-02T07:00:00Z"));
        assert_eq!(read("2031-01-01T00:00:00Z").as_deref(), Some("2026-03-02T08:30:00Z"));
        assert_eq!(read("yesterday"), None);
    }

    #[test]
    fn a_broken_connection_wins_over_a_cheerful_answer() {
        let connectors = connectors();
        let told = [AnswerSource { name: "slack".into(), ok: true, problem: String::new() }];
        let problem = |connector, status: &str| {
            let servers = [("claude.ai Slack".to_owned(), status.to_owned())];
            health(connector, &servers, &told).problem
        };
        assert!(problem(&connectors[1], "needs-auth").is_some_and(|why| why.contains("sign-in")));
        assert!(problem(&connectors[1], "failed").is_some());
        assert_eq!(problem(&connectors[1], "connected"), None);
        assert!(problem(&connectors[0], "connected").is_some(), "there is no ClickUp server");
    }

    #[test]
    fn an_app_with_another_name_is_not_missing() {
        let connectors = connectors();
        let told = [AnswerSource { name: "slack".into(), ok: false, problem: "none".into() }];
        let servers = [("slack".to_owned(), "connected".to_owned())];
        let found = health(&connectors[1], &servers, &told);
        assert_eq!(found.goes_by.as_deref(), Some("slack"));
        assert!(found.problem.is_some_and(|why| why.contains("is called \"slack\"")));
    }
}
