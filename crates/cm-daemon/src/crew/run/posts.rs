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
    /// At most [`MAX_POSTS`], in order.
    pub(in crate::crew) posts: Vec<Line>,
    /// Why a post line was not taken, in English, one each.
    pub(in crate::crew) refused: Vec<String>,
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

    /// Posts what its words wrote, as its `board` tool would, marked as read from text. A
    /// question goes to 駕駛員 as its `CM-ASK` line would, unless it reported; what is not
    /// posted is noted on the task.
    pub(super) async fn post_written(self: &Arc<Self>, id: &str, read: &Read, has_report: bool) {
        let mut refused = read.refused.clone();
        let mut has_asked = false;
        for line in &read.posts {
            if line.kind == CrewPostKind::Question {
                if has_report || has_asked {
                    refused.push(
                        "a CM-POST question goes to the pilot only without a report, one a turn"
                            .to_owned(),
                    );
                    continue;
                }
                has_asked = true;
                let asked = self
                    .take_question(id, &line.text, Vec::new(), CrewQuestionTo::Lead, None)
                    .await;
                if let Err(error) = asked {
                    refused.push(error.message);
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
            if let Err(error) = self.board_post_from_text(id, post).await {
                refused.push(error.message);
            }
        }
        for why in refused {
            let text = format!("{MARKER} line not posted: {why}");
            self.note(id, CrewEventKind::Note, None, Some(text)).await;
        }
    }
}

/// Takes the post lines out of `text`.
pub(in crate::crew) fn read(text: &str) -> Read {
    let mut read = Read::default();
    let mut kept: Vec<&str> = Vec::new();
    let mut fence: Option<&str> = None;
    for line in text.lines() {
        let opened = line.trim_start();
        match fence {
            Some(mark) => {
                if opened.starts_with(mark) {
                    fence = None;
                }
                kept.push(line);
                continue;
            }
            None => {
                if let Some(mark) = ["```", "~~~"]
                    .into_iter()
                    .find(|mark| opened.starts_with(mark))
                {
                    fence = Some(mark);
                    kept.push(line);
                    continue;
                }
            }
        }
        let Some(after) = marked(line) else {
            kept.push(line);
            continue;
        };
        match parsed(after) {
            Ok(post) if read.posts.len() < MAX_POSTS => read.posts.push(post),
            Ok(_) => read.refused.push(format!(
                "more than {MAX_POSTS} {MARKER} lines in one turn: the rest were not posted"
            )),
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
        Some(next) if next == ':' || next.is_whitespace() => Some(after),
        Some(_) => None,
    }
}

/// One line's post: `<kind> <targets>: <text>`.
fn parsed(after: &str) -> Result<Line, &'static str> {
    let after = after.trim_start_matches(':').trim();
    let (head, text) = after
        .split_once(':')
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
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn post(kind: CrewPostKind, to: &[&str], paths: &[&str], text: &str) -> Line {
        Line {
            kind,
            to: to.iter().map(|name| (*name).to_owned()).collect(),
            paths: paths.iter().map(|path| (*path).to_owned()).collect(),
            thread: None,
            text: text.to_owned(),
        }
    }

    #[test]
    fn posts_are_taken_out_and_the_rest_is_the_report() {
        let read = read(
            "Fixed it.\nCM-POST warning src/api/users.rs @t00002 @後端: users.rs changes.\n\
             CM-REPORT: succeeded\nAll done.",
        );
        assert_eq!(
            read.posts,
            [post(
                CrewPostKind::Warning,
                &["t00002", "後端"],
                &["src/api/users.rs"],
                "users.rs changes."
            )]
        );
        assert_eq!(read.rest, "Fixed it.\nCM-REPORT: succeeded\nAll done.");
        assert!(read.refused.is_empty());
    }

    #[test]
    fn an_answer_names_its_thread_and_a_question_goes_to_the_pilot() {
        let read = read(
            "cm-post: answer h1a2b3c4: Yes, the old one goes.\n\
             CM-POST question @t00003 src: Which port?",
        );
        let mut answer = post(CrewPostKind::Answer, &[], &[], "Yes, the old one goes.");
        answer.thread = Some("h1a2b3c4".into());
        let question = post(CrewPostKind::Question, &[], &["src"], "Which port?");
        assert_eq!(read.posts, [answer, question]);
    }

    #[test]
    fn lines_in_code_blocks_quotes_or_indented_are_no_posts() {
        let text = "```\nCM-POST warning: in code\n```\n> CM-POST warning: quoted\n  \
                    CM-POST warning: indented\n~~~text\nCM-POST answer h1: fenced\n~~~\n\
                    CM-POSTS are words\nCM-POST warning: real";
        let read = read(text);
        assert_eq!(read.posts, [post(CrewPostKind::Warning, &[], &[], "real")]);
        assert!(
            read.rest.contains("CM-POST warning: in code"),
            "{}",
            read.rest
        );
        assert!(read.rest.contains("> CM-POST warning: quoted"));
        assert!(!read.rest.contains("real"));
    }

    #[test]
    fn two_posts_a_turn_at_most() {
        let read = read("CM-POST warning: one\nCM-POST warning: two\nCM-POST warning: three");
        assert_eq!(read.posts.len(), MAX_POSTS);
        assert_eq!(read.posts[1].text, "two");
        assert_eq!(read.refused.len(), 1, "{:?}", read.refused);
        assert!(read.refused[0].contains("more than 2"));
        assert_eq!(read.rest, "");
    }

    #[test]
    fn malformed_lines_are_taken_out_and_said_why() {
        let read = read(
            "CM-POST warning no colon\nCM-POST note: what kind\nCM-POST answer: whose thread\n\
             CM-POST warning:   \nKept.",
        );
        assert!(read.posts.is_empty());
        assert_eq!(read.refused.len(), 4, "{:?}", read.refused);
        assert!(read.refused[1].contains("warning, answer or question"));
        assert!(read.refused[2].contains("names the thread"));
        assert!(read.refused[3].contains("no text"));
        assert_eq!(read.rest, "Kept.");
    }
}
