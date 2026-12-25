//! The Claude Code conversations an account keeps on its Linux's own disk, for its conversation
//! list while Linux uses them: conversation sync off, or its view not mounted
//! (`docs/conversation-sync.md` 〈對話列表〉).
//!
//! A Python helper runs as the account's user and walks `~/.claude/projects` (or
//! `$CLAUDE_CONFIG_DIR/projects`), newest first. The caller says which transcripts it already
//! read, by id, time and size, so a repeated listing only reads what changed. What Linux answers
//! is checked and bounded here before anyone uses it; titles are made from it by
//! `cm-conversations`, the same way as for this computer's copies. Whether one only ever ran
//! headless is decided by the helper, by the rule of `cm_conversations::Launch`. The account's
//! query helper runs it (`guest_queries`); when that cannot, the one-shot command does, with the
//! same bounds and timeout.

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_conversations::{
    Launch, MAX_CWD, MAX_TITLE, MAX_TITLE_SCAN, Titles, Transcript, command_title, one_line,
    prompt_title,
};
use cm_guest::RunOpts;
use serde::Deserialize;

use crate::error::{InstanceError, Result};
use crate::guest_queries::{self, Query};
use crate::runtime::Inner;

pub(crate) const SCRIPT: &str = include_str!("list.py");
/// The helper stops reading after 8 seconds and answers with what it has.
const TIMEOUT: Duration = Duration::from_secs(15);
const MAX_OUTPUT: usize = 8 * 1024 * 1024;
/// Transcripts one listing names, as the helper bounds them.
pub const MAX_LISTED_TRANSCRIPTS: usize = 10_000;
const MAX_PROJECT_NAME: usize = 255;
const MAX_TIMESTAMP: usize = 64;

/// A transcript the caller already read, as the last listing gave it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownTranscript {
    pub session: String,
    pub mtime_ms: i64,
    pub size: u64,
}

/// One transcript of a listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListedTranscript {
    /// One of the known ones, unchanged.
    Same { session: String },
    /// New or changed, and read.
    Read {
        file: TranscriptFile,
        transcript: Transcript,
    },
    /// New or changed, but not read: time ran out, or it could not be read.
    Unread { file: TranscriptFile },
}

/// A transcript file in Linux.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptFile {
    /// Claude Code's session id, in lower case.
    pub session: String,
    /// The name of its project folder.
    pub project: String,
    pub mtime_ms: i64,
    pub size: u64,
}

/// Every transcript on Linux's disk, newest first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TranscriptListing {
    pub transcripts: Vec<ListedTranscript>,
    /// Some were left out or not read.
    pub is_partial: bool,
}

/// Fails when Linux could not list them, and without Claude: those it left are still there.
pub(crate) async fn list(
    inner: &Arc<Inner>,
    known: &[KnownTranscript],
) -> Result<TranscriptListing> {
    let machine = inner.claude_machine()?;
    let client = machine.connected_client().await?;
    let options = RunOpts {
        timeout: TIMEOUT,
        max_output: MAX_OUTPUT,
        ..RunOpts::default()
    };
    let input = Bytes::from(known_input(known));
    let bounds = (options.timeout, options.max_output);
    let output = match guest_queries::ask(&machine, &client, Query::List, &input, bounds).await {
        Some(output) => output,
        None => client.run_with_input(&command(), input, options).await?,
    };
    if !output.status.is_success() {
        return Err(InstanceError::GuestCommand {
            action: "listing the conversations",
            detail: cm_guest::excerpt(&output.stderr_text()),
        });
    }
    let mut listing = parse(&output.stdout);
    listing.is_partial |= output.truncated;
    Ok(listing)
}

pub(crate) fn command() -> String {
    format!("python3 -I -c {}", cm_guest::quote(SCRIPT))
}

/// One `<id> <mtime ms> <size>` line per known transcript.
fn known_input(known: &[KnownTranscript]) -> String {
    let mut input = String::new();
    for transcript in known.iter().take(MAX_LISTED_TRANSCRIPTS) {
        if is_session(&transcript.session) {
            let _ = writeln!(
                input,
                "{} {} {}",
                transcript.session, transcript.mtime_ms, transcript.size
            );
        }
    }
    input
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Line {
    session: Option<String>,
    project: Option<String>,
    mtime: Option<i64>,
    size: Option<u64>,
    #[serde(default)]
    unread: bool,
    cwd: Option<String>,
    created_at: Option<String>,
    prompt: Option<String>,
    /// With no `prompt`, the command Claude answered, as Claude Code wrote it down.
    command: Option<String>,
    custom_title: Option<String>,
    ai_title: Option<String>,
    summary: Option<String>,
    #[serde(default)]
    headless: bool,
    #[serde(default)]
    done: bool,
    #[serde(default)]
    partial: bool,
}

/// The helper's lines. Anything that is not a valid line is skipped; an answer without its
/// last line was cut, so it is partial.
pub(crate) fn parse(stdout: &[u8]) -> TranscriptListing {
    let mut listing = TranscriptListing {
        transcripts: Vec::new(),
        is_partial: true,
    };
    for line in stdout.split(|byte| *byte == b'\n') {
        let Ok(line) = serde_json::from_slice::<Line>(line) else {
            continue;
        };
        if line.done {
            listing.is_partial = line.partial;
            break;
        }
        if listing.transcripts.len() >= MAX_LISTED_TRANSCRIPTS {
            listing.is_partial = true;
            break;
        }
        if let Some(transcript) = listed(line) {
            listing.transcripts.push(transcript);
        }
    }
    listing
}

fn listed(line: Line) -> Option<ListedTranscript> {
    let session = line.session.filter(|session| is_session(session))?;
    let session = session.to_ascii_lowercase();
    let (Some(project), Some(mtime_ms), Some(size)) = (line.project, line.mtime, line.size) else {
        return Some(ListedTranscript::Same { session });
    };
    if project.is_empty() || project.len() > MAX_PROJECT_NAME || project.contains('/') {
        return None;
    }
    let file = TranscriptFile {
        session,
        project,
        mtime_ms,
        size,
    };
    if line.unread {
        return Some(ListedTranscript::Unread { file });
    }
    let title = |title: Option<String>| {
        title
            .map(|title| one_line(&title, MAX_TITLE))
            .filter(|title| !title.is_empty())
    };
    let head = |text: String| text.chars().take(MAX_TITLE_SCAN).collect::<String>();
    let transcript = Transcript {
        cwd: line
            .cwd
            .filter(|cwd| !cwd.is_empty() && cwd.len() <= MAX_CWD),
        created_at: line
            .created_at
            .filter(|at| !at.is_empty() && at.len() <= MAX_TIMESTAMP),
        prompt: match (line.prompt, line.command) {
            (Some(prompt), _) => Some(prompt_title(&head(prompt))),
            (None, command) => command.and_then(|command| command_title(&head(command))),
        },
        titles: Titles {
            custom: title(line.custom_title),
            ai: title(line.ai_title),
            summary: title(line.summary),
        },
        launch: if line.headless {
            Launch::Headless
        } else {
            Launch::default()
        },
    };
    Some(ListedTranscript::Read { file, transcript })
}

fn is_session(id: &str) -> bool {
    cm_conversations::session_of(&format!("{id}.jsonl")).is_some()
}

#[cfg(test)]
#[cfg(unix)]
mod tests;
