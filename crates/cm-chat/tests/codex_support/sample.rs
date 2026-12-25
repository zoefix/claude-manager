//! Recordings of the official server, made small: what each client sent and heard, line by line.
//!
//! The first line of a file holds the ids the rest writes as `#1`, `#2`, …. Each other line is
//! `[ms, "client<" or "client>", method, params, id?, cut?]` for a message, where `<` came from
//! the server and `cut` is what our relay cut from it, or `[ms, …, id, { "result" | "error": … }]`
//! for an answer. Fields that nearly always say the same are left out and stand in
//! `defaults.json`.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use serde_json::{Map, Value, json};

use super::cuts;

/// What every connection hears of every conversation.
const TOLD_TO_ALL: [&str; 8] = [
    "thread/started",
    "thread/status/changed",
    "thread/readState/changed",
    "thread/name/updated",
    "thread/archived",
    "thread/unarchived",
    "thread/deleted",
    "thread/goal/cleared",
];

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// Its number in the file.
    pub number: usize,
    /// Since the recording began.
    pub ms: i64,
    /// The connection: the client's name, with the number of its `initialize` from the second on.
    pub link: String,
    pub is_servers: bool,
    pub message: Value,
}

impl Line {
    pub fn method(&self) -> Option<&str> {
        self.message["method"].as_str()
    }

    pub fn params(&self) -> &Value {
        &self.message["params"]
    }

    pub fn id(&self) -> &Value {
        &self.message["id"]
    }

    /// The conversation it is about.
    pub fn thread(&self) -> Option<&str> {
        let params = self.params();
        let named = params["threadId"].as_str();
        named.or_else(|| params["thread"]["id"].as_str())
    }

    pub fn is_told_to_all(&self) -> bool {
        self.method()
            .is_some_and(|name| TOLD_TO_ALL.contains(&name))
    }

    pub fn is_answer(&self) -> bool {
        self.method().is_none()
    }

    /// Something the server tells and wants no answer to.
    pub fn is_note(&self) -> bool {
        self.is_servers && !self.is_answer() && self.id().is_null()
    }

    /// Something the server asks.
    pub fn is_question(&self) -> bool {
        self.is_servers && !self.is_answer() && !self.id().is_null()
    }

    fn is_request(&self) -> bool {
        !self.is_answer() && !self.id().is_null()
    }
}

#[derive(Debug, Clone)]
pub struct Sample {
    pub name: String,
    pub lines: Vec<Line>,
    /// For each request where its answer is, and the other way round.
    pairs: Vec<Option<usize>>,
}

pub fn folder() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/codex")
}

/// Every recording there is.
pub fn names() -> Vec<String> {
    let files = fs::read_dir(folder().join("samples")).expect("the samples");
    let mut names: Vec<String> = files
        .map(|file| file.expect("a sample").path())
        .filter(|path| path.extension().is_some_and(|end| end == "jsonl"))
        .filter_map(|path| Some(path.file_stem()?.to_str()?.to_owned()))
        .collect();
    names.sort();
    names
}

impl Sample {
    pub fn read(name: &str) -> Self {
        let path = folder().join("samples").join(format!("{name}.jsonl"));
        let text =
            fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let mut rows = text.lines();
        let head: Value = serde_json::from_str(rows.next().expect("a head")).expect("JSON");
        let ids = head["ids"].as_array().expect("the ids").iter();
        let ids: Vec<&str> = ids.filter_map(Value::as_str).collect();
        let usual = Usual::read();
        let mut openings = BTreeMap::new();
        let mut lines = Vec::new();
        for (at, row) in rows.enumerate() {
            let row: Vec<Value> = serde_json::from_str(&with_ids(row, &ids)).expect("a line");
            lines.push(line_of(at + 2, &row, &usual, &mut openings));
        }
        let pairs = pair(&lines);
        Self {
            name: name.to_owned(),
            lines,
            pairs,
        }
    }

    /// Where the answer to the request at `at` is, or the request the answer at `at` is to.
    pub fn other_half(&self, at: usize) -> Option<usize> {
        self.pairs.get(at).copied().flatten()
    }

    /// The request that the line at `at` answers.
    pub fn asked_by(&self, at: usize) -> Option<&Line> {
        if !self.lines[at].is_answer() {
            return None;
        }
        self.other_half(at).map(|asked| &self.lines[asked])
    }

    /// Whether the server took the request at `at`.
    pub fn is_taken(&self, at: usize) -> bool {
        let answer = self.other_half(at).map(|answer| &self.lines[answer]);
        answer.is_some_and(|answer| answer.message.get("result").is_some())
    }
}

fn line_of(
    number: usize,
    row: &[Value],
    usual: &Usual,
    openings: &mut BTreeMap<String, u32>,
) -> Line {
    let from = row[1].as_str().expect("a client");
    let (client, way) = from.split_at(from.len() - 1);
    let message = message_of(row, usual);
    if message["method"] == "initialize" {
        *openings.entry(client.to_owned()).or_default() += 1;
    }
    let link = match openings.get(client) {
        Some(times) if *times > 1 => format!("{client}{times}"),
        _ => client.to_owned(),
    };
    Line {
        number,
        ms: row[0].as_i64().expect("a time"),
        link,
        is_servers: way == "<",
        message,
    }
}

fn message_of(row: &[Value], usual: &Usual) -> Value {
    let Some(method) = row[2].as_str() else {
        let mut answer = usual.whole(&row[3], "");
        answer["id"] = row[2].clone();
        cuts::hand_down(&mut answer);
        return answer;
    };
    let mut message = json!({ "method": method });
    if !row[3].is_null() {
        let mut params = usual.whole(&row[3], "");
        add_moment(method, &mut params);
        message["params"] = params;
    }
    for more in row.iter().skip(4) {
        let name = if more.is_array() { cuts::NAME } else { "id" };
        message[name] = more.clone();
    }
    cuts::hand_down(&mut message);
    message
}

/// The message of an item says when, as the item does.
fn add_moment(method: &str, params: &mut Value) {
    let name = match method {
        "item/started" => "startedAtMs",
        "item/completed" => "completedAtMs",
        _ => return,
    };
    if params.get(name).is_none() {
        params[name] = params["item"][name].clone();
    }
}

/// What the samples leave out.
struct Usual {
    keys: Map<String, Value>,
    types: Map<String, Value>,
}

impl Usual {
    fn read() -> Self {
        let text = fs::read_to_string(folder().join("defaults.json")).expect("the defaults");
        let usual: Value = serde_json::from_str(&text).expect("JSON");
        let map = |name: &str| usual[name].as_object().expect("a map").clone();
        Self {
            keys: map("keys"),
            types: map("types"),
        }
    }

    fn of(&self, key: &str, fields: &Map<String, Value>) -> Option<&Map<String, Value>> {
        let is_turn = fields.contains_key("itemsView") && fields.contains_key("id");
        let kind = fields.get("type").and_then(Value::as_str);
        let by_key = self.keys.get(if is_turn { "turn" } else { key });
        by_key.or_else(|| self.types.get(kind?))?.as_object()
    }

    fn whole(&self, value: &Value, key: &str) -> Value {
        match value {
            Value::Array(entries) => entries.iter().map(|entry| self.whole(entry, "")).collect(),
            Value::Object(fields) => {
                let mut whole = self.of(key, fields).cloned().unwrap_or_default();
                for (name, entry) in fields {
                    whole.insert(name.clone(), self.whole(entry, name));
                }
                Value::Object(whole)
            }
            other => other.clone(),
        }
    }
}

fn with_ids(text: &str, ids: &[&str]) -> String {
    let mut parts = text.split('#');
    let mut whole = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        let digits = part.len() - part.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let (number, rest) = part.split_at(digits);
        let at = number
            .parse::<usize>()
            .ok()
            .and_then(|at| at.checked_sub(1));
        match at.and_then(|at| ids.get(at)) {
            Some(id) => whole.push_str(id),
            None => {
                whole.push('#');
                whole.push_str(number);
            }
        }
        whole.push_str(rest);
    }
    whole
}

fn pair(lines: &[Line]) -> Vec<Option<usize>> {
    let mut pairs = vec![None; lines.len()];
    let mut open: BTreeMap<(&str, bool, String), usize> = BTreeMap::new();
    for (at, line) in lines.iter().enumerate() {
        // An answer goes the other way than what it answers.
        let key = |is_servers| (line.link.as_str(), is_servers, line.id().to_string());
        if line.is_request() {
            open.insert(key(line.is_servers), at);
        } else if line.is_answer()
            && let Some(asked) = open.remove(&key(!line.is_servers))
        {
            pairs[asked] = Some(at);
            pairs[at] = Some(asked);
        }
    }
    pairs
}
