//! How the computer reads the requests of the board (`crew4`, `docs/crew-board.md`): strictly,
//! as every other, and only from a session `computer.get` gave [`PhoneFeature::Crew4`]. What
//! only the computer knows (whether the board is on, who owns a path, what a task may answer)
//! it checks itself.

use super::checks::plain;
use super::validate::{bytes, check, goal, key, member, task, thread};
use super::{
    CrewBoardQuery, CrewPostKind, CrewSettleTo, GetCrewThread, PostCrewBoard, SettleCrewThread,
    WakeCrewThread,
};
use crate::api::codec::{DecodeError, PhoneRequest, parse};
use crate::api::computer::PhoneFeature;
use crate::api::error::ApiError;
use crate::api::granted::Granted;
use crate::api::limits::{
    CREW_PATH_BYTES, MAX_CREW_LINE_BYTES, MAX_CREW_POST_CHARS, MAX_CREW_POST_NAMED,
    MAX_CREW_POST_PATHS,
};

/// What `unsupported` names for a session not given `crew4`.
const CREW4: &str = "crew4";

fn require_crew4(granted: &Granted) -> Result<(), ApiError> {
    if granted.has_feature(PhoneFeature::Crew4) {
        Ok(())
    } else {
        Err(ApiError::unsupported(CREW4))
    }
}

/// What the person writes on the board: something, plain, at most [`MAX_CREW_POST_CHARS`].
fn post_text(field: &str, text: &str) -> Result<(), ApiError> {
    if text.chars().count() > MAX_CREW_POST_CHARS {
        return Err(ApiError::too_large(field, MAX_CREW_POST_CHARS));
    }
    check(!text.trim().is_empty(), field)?;
    plain(field, text)
}

/// Relative to the repository, on one line, inside it.
fn paths(paths: &[String]) -> Result<(), ApiError> {
    check(paths.len() <= MAX_CREW_POST_PATHS, "paths")?;
    for path in paths {
        bytes("paths", path, CREW_PATH_BYTES)?;
        plain("paths", path)?;
        let is_relative = !path.trim().is_empty()
            && !path.contains(['\n', '\t', '\\'])
            && !path.starts_with(['/', '~'])
            && path.as_bytes().get(1) != Some(&b':')
            && path.split('/').all(|part| part != "..");
        check(is_relative, "paths")?;
    }
    Ok(())
}

impl PhoneRequest for CrewBoardQuery {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let query: Self = parse(body)?;
        goal(&query.goal)?;
        if let Some(filter) = &query.filter {
            check(
                filter.kind.is_none_or(|kind| kind != CrewPostKind::Unknown),
                "filter",
            )?;
            filter
                .member
                .as_deref()
                .map_or(Ok(()), |id| member("filter", id))?;
        }
        // The computer's own cursor: one line of its, not a key.
        if let Some(after) = &query.after {
            bytes("after", after, MAX_CREW_LINE_BYTES)?;
            check(!after.is_empty(), "after")?;
            plain("after", after)?;
            check(!after.contains(['\n', '\t']), "after")?;
        }
        require_crew4(granted)?;
        Ok(query)
    }
}

impl PhoneRequest for GetCrewThread {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let get: Self = parse(body)?;
        thread(&get.thread)?;
        require_crew4(granted)?;
        Ok(get)
    }
}

impl PhoneRequest for WakeCrewThread {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let wake: Self = parse(body)?;
        thread(&wake.thread)?;
        require_crew4(granted)?;
        Ok(wake)
    }
}

/// The person may ask, answer, warn and decide; claims are a member's and system posts the
/// computer's. An answer goes in a thread; only a warning or a decision is for all.
impl PhoneRequest for PostCrewBoard {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let post: Self = parse(body)?;
        key("key", &post.key)?;
        goal(&post.goal)?;
        post.thread.as_deref().map_or(Ok(()), thread)?;
        check(
            matches!(
                post.kind,
                CrewPostKind::Question
                    | CrewPostKind::Answer
                    | CrewPostKind::Warning
                    | CrewPostKind::Decision
            ),
            "kind",
        )?;
        check(
            post.kind != CrewPostKind::Answer || post.thread.is_some(),
            "thread",
        )?;
        check(
            !post.is_to_all || matches!(post.kind, CrewPostKind::Warning | CrewPostKind::Decision),
            "isToAll",
        )?;
        check(post.to.len() <= MAX_CREW_POST_NAMED, "to")?;
        for id in &post.to {
            task(id).map_err(|_| ApiError::invalid("to"))?;
        }
        check(
            post.to
                .iter()
                .enumerate()
                .all(|(at, id)| !post.to[..at].contains(id)),
            "to",
        )?;
        paths(&post.paths)?;
        post_text("text", &post.text)?;
        require_crew4(granted)?;
        Ok(post)
    }
}

impl PhoneRequest for SettleCrewThread {
    fn parse(body: &[u8]) -> Result<Self, DecodeError> {
        Self::parse_granted(body, &Granted::none())
    }

    fn parse_granted(body: &[u8], granted: &Granted) -> Result<Self, DecodeError> {
        let settle: Self = parse(body)?;
        thread(&settle.thread)?;
        check(settle.to != CrewSettleTo::Unknown, "to")?;
        match &settle.text {
            Some(text) => post_text("text", text)?,
            None => check(settle.to != CrewSettleTo::Decided, "text")?,
        }
        require_crew4(granted)?;
        Ok(settle)
    }
}

#[cfg(test)]
#[path = "checks4_tests.rs"]
mod tests;
