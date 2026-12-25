//! The account's own instructions for Claude Code and for Codex: `~/.claude/CLAUDE.md` and
//! `~/.codex/AGENTS.md` of the user inside Linux. `of` says whose.
//!
//! A Python helper runs as that user over the account's SSH connection, so whatever it
//! creates belongs to the user. It never follows a symbolic link, replaces only regular
//! files, and swaps a complete file in with `rename(2)`. A save names the revision (SHA-256
//! of the bytes) it started from; if the file changed meanwhile, as when Claude Code itself
//! added a memory, nothing is written.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_guest::RunOpts;
use cm_model::Provider;
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::error::{InstanceError, Result};
use crate::machine::Machine;
use crate::runtime::Inner;

/// The largest file accepted, in bytes of UTF-8; the helper holds the same limit.
pub const MAX_INSTRUCTIONS_BYTES: usize = 256 * 1024;
const SCRIPT: &str = include_str!("instructions.py");
const TIMEOUT: Duration = Duration::from_secs(20);
const MAX_HEADER: usize = 4 * 1024;
const MAX_HOME_LEN: usize = 1024;

// What was being done when Linux gave no answer that fits.
const READING: &str = "reading the account's instructions";
const SAVING: &str = "saving the account's instructions";
const TALKING: &str = "talking to the instructions helper";
const LOCATING: &str = "locating the account's instructions";

/// What the file holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instructions {
    /// Inside Linux, such as `/home/george/.claude/CLAUDE.md`.
    pub path: String,
    /// `None` when there is no file.
    pub content: Option<String>,
}

impl Instructions {
    /// Names this content for a later save; `None` when there is no file.
    pub fn revision(&self) -> Option<String> {
        self.content
            .as_deref()
            .map(|content| revision(content.as_bytes()))
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum Report {
    Missing { home: String },
    Present { home: String },
    Changed { home: String },
    Saved { home: String },
    Refused { home: String, reason: Refusal },
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Refusal {
    /// The file's folder is a link or not a folder.
    Folder,
    /// The file's folder belongs to another user.
    Owner,
    Link,
    /// A folder, pipe, or device where the file should be.
    Special,
    Size,
}

pub(crate) async fn read(inner: &Arc<Inner>, of: Provider) -> Result<Instructions> {
    let client = machine(inner, of)?.connected_client().await?;
    let output = client
        .run_with_input(&command(of, "read"), Bytes::new(), options())
        .await?;
    if !output.status.is_success() || output.truncated {
        return Err(failed(READING, &output.stderr_text()));
    }
    parse_read(of, &output.stdout)
}

/// Replaces the file with `content` if it still holds what `expected` names (`None`: no
/// file). Runs to the end even if the caller gives up, so a save is never cut short.
pub(crate) async fn write(
    inner: &Arc<Inner>,
    of: Provider,
    content: String,
    expected: Option<String>,
) -> Result<Instructions> {
    let input = request(of, &content, expected.as_deref())?;
    let client = machine(inner, of)?.connected_client().await?;
    let hold = inner.activity.hold();
    tokio::spawn(async move {
        let _hold = hold;
        let output = client
            .run_with_input(&command(of, "write"), input, options())
            .await?;
        if !output.status.is_success() || output.truncated {
            return Err(failed(SAVING, &output.stderr_text()));
        }
        parse_write(of, &output.stdout, content)
    })
    .await
    .map_err(InstanceError::join(SAVING))?
}

fn machine(inner: &Inner, of: Provider) -> Result<Arc<Machine>> {
    match of {
        Provider::Claude => inner.claude_machine(),
        Provider::Codex => inner.ready_machine(),
    }
}

/// The file, from the user's home folder.
fn file(of: Provider) -> &'static str {
    match of {
        Provider::Claude => ".claude/CLAUDE.md",
        Provider::Codex => ".codex/AGENTS.md",
    }
}

/// The helper's input: a JSON line naming the expected revision, then the new bytes.
fn request(of: Provider, content: &str, expected: Option<&str>) -> Result<Bytes> {
    if content.len() > MAX_INSTRUCTIONS_BYTES {
        // Linux has not named the user's home folder yet.
        return Err(too_large(format!("~/{}", file(of))));
    }
    if content.contains('\0') {
        return Err(InstanceError::InvalidInstructions(
            "contains a NUL character",
        ));
    }
    if expected.is_some_and(|expected| !is_revision(expected)) {
        return Err(InstanceError::InvalidInstructions("malformed revision"));
    }
    let header = serde_json::json!({ "expected": expected }).to_string();
    let mut input = Vec::with_capacity(header.len() + 1 + content.len());
    input.extend_from_slice(header.as_bytes());
    input.push(b'\n');
    input.extend_from_slice(content.as_bytes());
    Ok(Bytes::from(input))
}

fn parse_read(of: Provider, stdout: &[u8]) -> Result<Instructions> {
    let (report, body) = split_report(stdout)?;
    match report {
        Report::Missing { home } => Ok(Instructions {
            path: path_in(&home, of)?,
            content: None,
        }),
        Report::Present { home } => {
            let path = path_in(&home, of)?;
            if body.len() > MAX_INSTRUCTIONS_BYTES {
                return Err(too_large(path));
            }
            match String::from_utf8(body.to_vec()) {
                Ok(content) if !content.contains('\0') => Ok(Instructions {
                    path,
                    content: Some(content),
                }),
                _ => Err(InstanceError::InstructionsUnsupported {
                    path,
                    reason: "text",
                }),
            }
        }
        Report::Refused { home, reason } => Err(refused(path_in(&home, of)?, reason)),
        Report::Changed { .. } | Report::Saved { .. } => Err(unexpected(READING)),
    }
}

fn parse_write(of: Provider, stdout: &[u8], content: String) -> Result<Instructions> {
    let (report, rest) = split_report(stdout)?;
    if !rest.is_empty() {
        return Err(unexpected(SAVING));
    }
    match report {
        Report::Saved { home } => Ok(Instructions {
            path: path_in(&home, of)?,
            content: Some(content),
        }),
        Report::Changed { home } => Err(InstanceError::InstructionsChanged {
            path: path_in(&home, of)?,
        }),
        Report::Refused { home, reason } => Err(refused(path_in(&home, of)?, reason)),
        Report::Missing { .. } | Report::Present { .. } => Err(unexpected(SAVING)),
    }
}

/// The JSON line the helper starts with, and the bytes after it.
fn split_report(stdout: &[u8]) -> Result<(Report, &[u8])> {
    let end = stdout[..stdout.len().min(MAX_HEADER)]
        .iter()
        .position(|&byte| byte == b'\n')
        .ok_or_else(|| unexpected(TALKING))?;
    let report = serde_json::from_slice(&stdout[..end]).map_err(|_| unexpected(TALKING))?;
    Ok((report, &stdout[end + 1..]))
}

/// The file's path from the home folder Linux reported, which must be a plain absolute path.
fn path_in(home: &str, of: Provider) -> Result<String> {
    let is_plain = home.starts_with('/')
        && home.len() <= MAX_HOME_LEN
        && !home.chars().any(char::is_control)
        && !home.split('/').any(|part| part == "..");
    if !is_plain {
        return Err(unexpected(LOCATING));
    }
    Ok(format!("{}/{}", home.trim_end_matches('/'), file(of)))
}

fn refused(path: String, reason: Refusal) -> InstanceError {
    let reason = match reason {
        Refusal::Size => return too_large(path),
        Refusal::Folder => "folder",
        Refusal::Owner => "owner",
        Refusal::Link => "link",
        Refusal::Special => "special",
    };
    InstanceError::InstructionsUnsupported { path, reason }
}

fn too_large(path: String) -> InstanceError {
    InstanceError::InstructionsTooLarge {
        path,
        limit: MAX_INSTRUCTIONS_BYTES,
    }
}

fn revision(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn is_revision(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn command(of: Provider, operation: &str) -> String {
    format!("python3 -I -c {} {of} {operation}", cm_guest::quote(SCRIPT))
}

fn options() -> RunOpts {
    RunOpts {
        timeout: TIMEOUT,
        max_output: MAX_INSTRUCTIONS_BYTES + MAX_HEADER,
        ..RunOpts::default()
    }
}

fn failed(action: &'static str, stderr: &str) -> InstanceError {
    InstanceError::GuestCommand {
        action,
        detail: cm_guest::excerpt(stderr),
    }
}

fn unexpected(action: &'static str) -> InstanceError {
    InstanceError::GuestCommand {
        action,
        detail: "unexpected answer from Linux".to_owned(),
    }
}

#[cfg(test)]
mod tests;
