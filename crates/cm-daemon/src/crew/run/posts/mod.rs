//! Board posts a member without the `task` tools writes in its last words (`docs/crew-board.md`
//! 〈協定、資料與相容〉): lines that begin with the marker, outside code blocks and quotes. They
//! are taken out before its report is read.
//!
//! ```text
//! CM-POST warning src/api/users.rs @t00002: users.rs changes its signature.
//! CM-POST answer h1a2b3c4: Yes, the old one goes.
//! CM-POST question: Which port does the API use?
//! ```
//!
//! A warning names paths and, with `@`, tasks; an answer names the thread it answers; a
//! question always goes to 駕駛員, as it cannot wait for an answer by itself.

use std::sync::Arc;

use cm_proto::{CrewEventKind, CrewPostKind, CrewQuestionTo, HostAgentKind, TeamMemberRef};

use crate::crew::Crew;
use crate::crew::threads::NewPost;

/// The marker; any case, then a space or a colon.
pub(in crate::crew) const MARKER: &str = "CM-POST";
/// Most posts one turn's words make; the rest are not posted.
pub(in crate::crew) const MAX_POSTS: usize = 2;
/// Most post lines read of one turn's words; past them the lines are only taken out.
const MAX_READ: usize = 10;

/// A post as its line gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::crew) struct Line {
    pub(in crate::crew) kind: CrewPostKind,
    /// Tasks or cards it names, without their `@`.
    pub(in crate::crew) to: Vec<String>,
    pub(in crate::crew) paths: Vec<String>,
    /// An answer's thread.
    pub(in crate::crew) thread: Option<String>,
    pub(in crate::crew) text: String,
}

/// A turn's last words, its posts taken out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::crew) struct Read {
    /// The words without any post line, for the report.
    pub(in crate::crew) rest: String,
    /// The lines that read as posts, in order; at most [`MAX_POSTS`] of them are posted.
    pub(in crate::crew) posts: Vec<Line>,
    /// Why a post line was not taken, in English, one each.
    pub(in crate::crew) refused: Vec<String>,
}

/// What else its words said that a question in them has to give way to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::crew) enum Besides {
    Nothing,
    /// A report: it is done or stopped, and asks nothing.
    Report,
    /// A `CM-ASK` line, which asks 駕駛員 already.
    Ask,
}

impl Crew {
    /// Whether the task's worker writes its board posts in its words: an agent whose program
    /// takes no `task` server. Accounts and agents that have one never do, and neither does one
    /// whose program is not known yet.
    pub(super) fn posts_in_words(&self, id: &str) -> bool {
        let state = self.state();
        let Some(TeamMemberRef::Agent(agent)) = state.tasks.get(id).map(|task| &task.worker) else {
            return false;
        };
        matches!(
            state.agents.get(agent).and_then(|reading| reading.kind),
            Some(
                HostAgentKind::Gemini
                    | HostAgentKind::Antigravity
                    | HostAgentKind::Custom
                    | HostAgentKind::Cli
            )
        )
    }

    /// Posts what its words wrote, as its `board` tool would, marked as read from text: at most
    /// [`MAX_POSTS`] that the board takes. A question goes to 駕駛員 as a `CM-ASK` line would,
    /// unless it reported or asked so already. What is not posted is noted on the task, once
    /// for each reason.
    pub(super) async fn post_written(self: &Arc<Self>, id: &str, read: &Read, besides: Besides) {
        let mut refused = read.refused.clone();
        let mut taken = 0;
        for line in &read.posts {
            if taken >= MAX_POSTS {
                refused.push(TOO_MANY.to_owned());
                continue;
            }
            if line.kind == CrewPostKind::Question {
                let why = match besides {
                    Besides::Report => {
                        Some("a CM-POST question is not asked in a turn that reports")
                    }
                    Besides::Ask => Some(
                        "a CM-POST question is not asked beside a CM-ASK line, which asks the pilot already",
                    ),
                    Besides::Nothing if taken_question(&read.posts, line) => {
                        Some("a CM-POST question is asked once a turn")
                    }
                    Besides::Nothing => None,
                };
                if let Some(why) = why {
                    refused.push(why.to_owned());
                    continue;
                }
                let asked = self
                    .take_question(id, &line.text, Vec::new(), CrewQuestionTo::Lead, None, None)
                    .await;
                match asked {
                    Ok(_) => taken += 1,
                    Err(error) => refused.push(error.message),
                }
                continue;
            }
            let post = NewPost {
                kind: line.kind,
                text: line.text.clone(),
                to: line.to.clone(),
                is_to_lead: false,
                is_to_all: false,
                paths: line.paths.clone(),
                thread: line.thread.clone(),
            };
            match self.board_post_from_text(id, post).await {
                Ok(_) => taken += 1,
                Err(error) => refused.push(error.message),
            }
        }
        for (why, count) in counted(refused) {
            let lines = if count == 1 { "line" } else { "lines" };
            let text = format!("{count} {MARKER} {lines} not posted: {why}");
            self.note(id, CrewEventKind::Note, None, Some(text)).await;
        }
    }
}

const TOO_MANY: &str = "more than 2 CM-POST lines in one turn: the rest were not posted";

/// Whether a question came before `line` in the same words: one is asked a turn.
fn taken_question(posts: &[Line], line: &Line) -> bool {
    posts
        .iter()
        .take_while(|post| !std::ptr::eq(*post, line))
        .any(|post| post.kind == CrewPostKind::Question)
}

/// Each reason once, with how many lines it held back, in the order first met.
fn counted(refused: Vec<String>) -> Vec<(String, usize)> {
    let mut counted: Vec<(String, usize)> = Vec::new();
    for why in refused {
        match counted.iter_mut().find(|(known, _)| *known == why) {
            Some((_, count)) => *count += 1,
            None => counted.push((why, 1)),
        }
    }
    counted
}

/// A fenced code block's opening (CommonMark): its character and how long its run is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Fence {
    mark: char,
    len: usize,
}

/// The line without the up to three spaces a fence may be indented by.
fn unindented(line: &str) -> Option<&str> {
    let spaces = line.len() - line.trim_start_matches(' ').len();
    (spaces <= 3).then(|| &line[spaces..])
}

/// The fence a line opens, if any: three or more backticks or tildes; after backticks, no
/// backtick, so that an inline ```code``` at a line's start opens nothing.
fn opens(line: &str) -> Option<Fence> {
    let rest = unindented(line)?;
    let mark = rest
        .chars()
        .next()
        .filter(|mark| matches!(mark, '`' | '~'))?;
    let len = rest.chars().take_while(|found| *found == mark).count();
    let info = &rest[len * mark.len_utf8()..];
    (len >= 3 && !(mark == '`' && info.contains('`'))).then_some(Fence { mark, len })
}

/// Whether a line closes `fence`: the same character, at least as many, nothing but spaces
/// after.
fn closes(line: &str, fence: Fence) -> bool {
    let Some(rest) = unindented(line) else {
        return false;
    };
    let len = rest
        .chars()
        .take_while(|found| *found == fence.mark)
        .count();
    len >= fence.len && rest[len * fence.mark.len_utf8()..].trim().is_empty()
}

/// The edge of a board digest's post a line opens (`<<<post EDGE …>>>`); what a teammate wrote
/// in it is never this member's post.
fn opens_post(line: &str) -> Option<&str> {
    line.strip_prefix("<<<post ")?.split_whitespace().next()
}

/// Takes the post lines out of `text`.
pub(in crate::crew) fn read(text: &str) -> Read {
    let mut read = Read::default();
    let mut kept: Vec<&str> = Vec::new();
    let mut fence: Option<Fence> = None;
    let mut quoted: Option<String> = None;
    for line in text.lines() {
        if let Some(end) = &quoted {
            if line.trim_end() == end {
                quoted = None;
            }
            kept.push(line);
            continue;
        }
        if let Some(open) = fence {
            if closes(line, open) {
                fence = None;
            }
            kept.push(line);
            continue;
        }
        if let Some(edge) = opens_post(line) {
            quoted = Some(format!("<<<end {}>>>", edge.trim_end_matches(">>>")));
            kept.push(line);
            continue;
        }
        if let Some(open) = opens(line) {
            fence = Some(open);
            kept.push(line);
            continue;
        }
        let Some(after) = marked(line) else {
            kept.push(line);
            continue;
        };
        match parsed(after) {
            Ok(_) if read.posts.len() >= MAX_READ => read.refused.push(TOO_MANY.to_owned()),
            Ok(post) => read.posts.push(post),
            Err(why) => read.refused.push(why.to_owned()),
        }
    }
    read.rest = kept.join("\n");
    read
}

/// What follows the marker of a line that begins with it; quotes and indented lines never do.
fn marked(line: &str) -> Option<&str> {
    let head = line.get(..MARKER.len())?;
    if !head.eq_ignore_ascii_case(MARKER) {
        return None;
    }
    let after = &line[MARKER.len()..];
    // Another word, such as CM-POSTS.
    match after.chars().next() {
        None => Some(after),
        Some(next) if matches!(next, ':' | '：') || next.is_whitespace() => Some(after),
        Some(_) => None,
    }
}

/// Where its targets end and its text begins: the first colon followed by a space (`src/a.rs:42`
/// and `C:\x` are no ends), or the first full-width colon.
fn split_text(after: &str) -> Option<(&str, &str)> {
    let mut chars = after.char_indices().peekable();
    while let Some((at, found)) = chars.next() {
        let next = chars.peek().map(|(_, next)| *next);
        let is_end = match found {
            '：' => true,
            ':' => next.is_none_or(char::is_whitespace),
            _ => false,
        };
        if is_end {
            return Some((&after[..at], &after[at + found.len_utf8()..]));
        }
    }
    None
}

/// One line's post: `<kind> <targets>: <text>`.
fn parsed(after: &str) -> Result<Line, &'static str> {
    let after = after.trim_start().trim_start_matches([':', '：']).trim();
    let (head, text) = split_text(after)
        .ok_or("a CM-POST line is `CM-POST <warning|answer|question> …: <text>`")?;
    let text = text.trim();
    if text.is_empty() {
        return Err("a CM-POST line had no text after its colon");
    }
    let mut words = head.split_whitespace();
    let kind = match words.next().map(str::to_ascii_lowercase).as_deref() {
        Some("warning") => CrewPostKind::Warning,
        Some("answer") => CrewPostKind::Answer,
        Some("question") => CrewPostKind::Question,
        _ => return Err("a CM-POST line names its kind first: warning, answer or question"),
    };
    let mut line = Line {
        kind,
        to: Vec::new(),
        paths: Vec::new(),
        thread: None,
        text: text.to_owned(),
    };
    if kind == CrewPostKind::Answer {
        let thread = words
            .next()
            .ok_or("a CM-POST answer names the thread it answers: `CM-POST answer <thread>: …`")?;
        line.thread = Some(thread.to_owned());
    }
    for word in words {
        match word.strip_prefix('@') {
            Some(named) if !named.is_empty() => line.to.push(named.to_owned()),
            Some(_) => {}
            None => line.paths.push(word.to_owned()),
        }
    }
    if kind == CrewPostKind::Question {
        // It goes to 駕駛員, whatever it names.
        line.to.clear();
    }
    Ok(line)
}

#[cfg(test)]
mod tests;
