//! A recording taken apart: one conversation on one connection, from the request that opened it
//! to the connection's last line.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::sample::{Line, Sample};

const OPENINGS: [&str; 3] = ["thread/start", "thread/resume", "thread/fork"];

#[derive(Debug, Clone)]
pub struct Part {
    /// From 1, in the order the conversations were asked for.
    pub number: usize,
    pub link: String,
    /// The lines that ask for it and that answer, by their place in the recording.
    pub request: usize,
    pub answer: usize,
    /// The last line before the client gives the conversation up, or else the connection's.
    pub last: usize,
    /// None: the server did not open it.
    pub thread: Option<String>,
    pub subagents: BTreeSet<String>,
    /// The lines of its connection that are about it or its subagents, once it is open.
    pub own: Vec<usize>,
    /// The connection's other conversations, and their subagents.
    others: BTreeSet<String>,
}

impl Part {
    /// Whether the engine that has this conversation would hear `line`.
    pub fn feeds(&self, line: &Line) -> bool {
        let is_of_others = line
            .thread()
            .is_some_and(|thread| self.others.contains(thread));
        line.is_told_to_all() || !is_of_others
    }

    pub fn is_main(&self, thread: &str) -> bool {
        self.thread.as_deref() == Some(thread)
    }

    /// Whether `thread` is the conversation or one of its subagents.
    pub fn has(&self, thread: &str) -> bool {
        self.is_main(thread) || self.subagents.contains(thread)
    }

    fn is_own(&self, line: &Line) -> bool {
        line.link == self.link && line.thread().is_some_and(|thread| self.has(thread))
    }
}

pub fn parts_of(sample: &Sample) -> Vec<Part> {
    let parents = parents_of(sample);
    let mut parts: Vec<Part> = Vec::new();
    for (at, line) in sample.lines.iter().enumerate() {
        let is_opening = line.method().is_some_and(|name| OPENINGS.contains(&name));
        let Some(answer) = sample.other_half(at).filter(|_| is_opening) else {
            continue;
        };
        let opened = &sample.lines[answer].message["result"]["thread"]["id"];
        let thread = opened.as_str().map(str::to_owned);
        // Asked for once more on the same connection, it is still the same one; and whoever takes
        // up a conversation takes up its subagents with it.
        let root = thread.as_deref().map(|thread| root_of(&parents, thread));
        let is_open = |part: &Part| part.link == line.link && part.thread.as_deref() == root;
        if root.is_some() && parts.iter().any(is_open) {
            continue;
        }
        let is_given_up = |other: &Line| {
            other.link == line.link
                && other.method() == Some("thread/unsubscribe")
                && other.thread() == thread.as_deref()
        };
        let rest = sample.lines[answer..].iter();
        let rest = rest.take_while(|other| !is_given_up(other));
        let last = rest
            .enumerate()
            .filter(|(_, other)| other.link == line.link);
        let last = last.last().map_or(answer, |(after, _)| answer + after);
        parts.push(Part {
            number: parts.len() + 1,
            link: line.link.clone(),
            request: at,
            answer,
            last,
            thread,
            subagents: BTreeSet::new(),
            own: Vec::new(),
            others: BTreeSet::new(),
        });
    }
    let opened: Vec<(String, String)> = parts
        .iter()
        .filter_map(|part| Some((part.link.clone(), part.thread.clone()?)))
        .collect();
    for part in &mut parts {
        let mates = |thread: &str| {
            let mut opened = opened.iter();
            opened.any(|(link, other)| *link == part.link && other == thread)
        };
        for subagent in parents.keys() {
            let owner = root_of(&parents, subagent);
            if part.thread.as_deref() == Some(owner) {
                part.subagents.insert(subagent.clone());
            } else if mates(owner) {
                part.others.insert(subagent.clone());
            }
        }
        for (link, thread) in &opened {
            if *link == part.link && part.thread.as_ref() != Some(thread) {
                part.others.insert(thread.clone());
            }
        }
        let after = part.answer + 1..=part.last;
        part.own = after.filter(|at| part.is_own(&sample.lines[*at])).collect();
    }
    parts
}

/// Each subagent, and the conversation that started it.
fn parents_of(sample: &Sample) -> BTreeMap<String, String> {
    let mut parents = BTreeMap::new();
    for line in sample.lines.iter().filter(|line| line.is_servers) {
        let Some(thread) = line.thread() else {
            continue;
        };
        let params = line.params();
        if let Some(parent) = params["thread"]["parentThreadId"].as_str() {
            add_parent(&mut parents, thread, parent);
        }
        let item = &params["item"];
        match item["type"].as_str() {
            Some("subAgentActivity") => {
                if let Some(subagent) = item["agentThreadId"].as_str() {
                    add_parent(&mut parents, subagent, thread);
                }
            }
            Some("collabAgentToolCall") => {
                let receivers = item["receiverThreadIds"].as_array().into_iter().flatten();
                for subagent in receivers.filter_map(Value::as_str) {
                    add_parent(&mut parents, subagent, thread);
                }
            }
            _ => {}
        }
    }
    parents
}

fn add_parent(parents: &mut BTreeMap<String, String>, subagent: &str, parent: &str) {
    parents
        .entry(subagent.to_owned())
        .or_insert_with(|| parent.to_owned());
}

fn root_of<'a>(parents: &'a BTreeMap<String, String>, thread: &'a str) -> &'a str {
    let mut root = thread;
    while let Some(parent) = parents.get(root) {
        root = parent;
    }
    root
}
