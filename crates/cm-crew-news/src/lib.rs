//! The news the daemon types into a goal's pilot conversation (`[Crew update]`, cm-daemon
//! `crew/news/text.rs`), read back into what each piece says, so that whoever shows it can word
//! it in the person's language while Claude reads the English. The rules are those of the
//! desktop app's `claudeChat/crew/newsLines.ts`; both are held to `newsLines.json` beside this
//! crate, which has each kind as the daemon says it. A piece that reads otherwise is left as it
//! came.

mod board;
mod entry;
mod js;
mod named;
mod posts;
mod readers;
mod said;
mod verify;

pub use said::{
    Files, PassUp, Rest, Role, Said, Standing, StopReason, Variant, Verdict, VerifyStep, Window,
};

use std::sync::LazyLock;

use regex::Regex;

use crate::entry::Piece;
use crate::js::pattern;

/// The words a command the person sets is read by to say what of it crew members can change
/// (`command_risk.json` beside this crate): the desktop app's `commandRisk.ts` reads the same
/// table, so that a phone warns of what the app warns of.
pub const COMMAND_RISK_RULES: &str = include_str!("../command_risk.json");

/// A `[Crew update]` message as its pieces of news.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct News {
    pub entries: Vec<Entry>,
    /// How many more come in a later message.
    pub more: u32,
}

/// One piece of news.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// What it says; none where the daemon's words are not known here.
    pub said: Option<Said>,
    /// The words that came with it, in order; none where it is not known.
    pub parts: Vec<Part>,
    /// As it came, without task ids and what Claude is to do next: for one not known here, and
    /// to show what the pilot read.
    pub original: String,
}

/// Words that came with a piece of news: a member's, a program's, the person's. They are
/// whatever their writer wrote, not words of the daemon's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// What they are; none where they are only as they came.
    pub label: Option<Label>,
    pub text: String,
}

/// What words that came with a piece of news are.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Label {
    Question,
    Options,
    Command,
    Why,
    Conclusion,
    /// What a member's report says for the pilot.
    ForLead,
    /// What a member's report says for the person.
    ForBoss,
    Report,
    Detail,
    /// A job's last lines of output.
    LastLines,
    /// What the pilot watched.
    Watched,
    Seen,
    /// The pilot's own note to itself.
    Note,
    /// A silent member's last step.
    Step,
    Files,
    Reason,
    /// The person's own words.
    Answer,
    /// A member's summary of the command it asks to run.
    Summary,
    Disks,
    /// Paths a board post names.
    Paths,
    /// A member's board post.
    Post,
}

const ABOUT: &str = "News of this goal's tasks.";

static HEAD: LazyLock<Regex> = LazyLock::new(|| pattern(r"^\s*\[Crew update\]\n"));
static MORE: LazyLock<Regex> = LazyLock::new(|| pattern(r"^(\d+) more come after this\.$"));
static DATA_OPEN: LazyLock<Regex> = LazyLock::new(|| pattern(r"^<data ([\da-f]+)>$"));

/// Words between a pair of data markers, still open.
struct Data<'a> {
    end: String,
    lines: Vec<&'a str>,
}

/// One of Claude Manager's own board posts (`system`) as what it says, read as a piece of news
/// is: what is not known here stays as it came.
pub fn read_post(text: &str) -> Entry {
    let normal = text.replace("\r\n", "\n").replace('\r', "\n");
    let pieces: Vec<Piece> = normal
        .split('\n')
        .filter(|line| !js::trim(line).is_empty())
        .map(|line| Piece {
            is_data: false,
            text: line.to_owned(),
        })
        .collect();
    entry::entry(&pieces)
}

/// A `[Crew update]` message as its pieces of news; none for any other text.
pub fn read(text: &str) -> Option<News> {
    let normal = text.replace("\r\n", "\n").replace('\r', "\n");
    let body = normal.get(HEAD.find(&normal)?.end()..)?;
    let mut entries: Vec<Entry> = Vec::new();
    let mut more = 0;
    let mut pieces: Vec<Piece> = Vec::new();
    let mut data: Option<Data<'_>> = None;
    for line in body.split('\n') {
        if let Some(open) = data.as_mut() {
            if line == open.end {
                let text = js::trim(&open.lines.join("\n")).to_owned();
                pieces.push(Piece {
                    is_data: true,
                    text,
                });
                data = None;
            } else {
                open.lines.push(line);
            }
            continue;
        }
        if let Some(opened) = DATA_OPEN.captures(line) {
            data = Some(Data {
                end: format!("</data {}>", js::at(&opened, 1)),
                lines: Vec::new(),
            });
        } else if js::trim(line).is_empty() {
            close(&mut entries, &mut pieces);
        } else if let Some(count) = MORE.captures(line) {
            // A count past what this holds is as many as it holds.
            more = js::at(&count, 1).parse().unwrap_or(u32::MAX);
        } else if !(entries.is_empty() && pieces.is_empty() && line.starts_with(ABOUT)) {
            pieces.push(Piece {
                is_data: false,
                text: line.to_owned(),
            });
        }
    }
    if let Some(open) = data {
        pieces.push(Piece {
            is_data: true,
            text: js::trim(&open.lines.join("\n")).to_owned(),
        });
    }
    close(&mut entries, &mut pieces);
    Some(News { entries, more })
}

fn close(entries: &mut Vec<Entry>, pieces: &mut Vec<Piece>) {
    if !pieces.is_empty() {
        entries.push(entry::entry(pieces));
        pieces.clear();
    }
}
