//! What a post must be before it goes anywhere: who may post what, the recipients `to` names,
//! its words and its paths.

use cm_proto::{
    ApiError, CrewBoardMode, CrewPostKind, CrewTaskState, MAX_CREW_POST_CHARS, MAX_CREW_POST_NAMED,
};

use super::NewPost;
use super::post::{Context, Named};
use super::record::Party;
use super::route;
use crate::crew::Crew;
use crate::crew::board::state::Refused;
use crate::crew::directory::validate::{self, invalid};
use crate::crew::persist::refused;

/// Most words of a post kept, in bytes: 2,000 characters of any script fit.
const MAX_TEXT_BYTES: usize = 8 * 1024;

impl Crew {
    /// The recipients `to` and `is_to_lead` name, each once.
    pub(super) fn names(
        &self,
        context: &Context,
        author: &Party,
        post: &NewPost,
    ) -> Result<Vec<Named>, ApiError> {
        let mut named = Vec::new();
        if *author == Party::System {
            // Claude Manager's own facts leave out who is gone.
            let state = self.state();
            for task in &post.to {
                let is_there = state.tasks.get(task).is_some_and(|found| {
                    found.goal == context.goal && found.state != CrewTaskState::Closed
                });
                let one = Named::Task(task.clone());
                if is_there && !named.contains(&one) {
                    named.push(one);
                }
            }
            return Ok(named);
        }
        if post.is_to_lead {
            named.push(Named::Lead);
        }
        for said in &post.to {
            let said = said.trim();
            let lower = said.to_lowercase();
            let one = match lower.as_str() {
                "" => continue,
                "pilot" | "lead" | "駕駛員" | "驾驶员" => Named::Lead,
                "you" | "person" | "user" => Named::You,
                _ => Named::Task(self.named_task(&context.goal, said)?),
            };
            if !named.contains(&one) {
                named.push(one);
            }
        }
        if author.is_member() && named.contains(&Named::You) {
            return Err(invalid(
                "to",
                "person",
                "members ask the person with ask (to: you), not on the board",
            ));
        }
        if let Some(task) = author.task()
            && named.contains(&Named::Task(task.to_owned()))
        {
            return Err(invalid("to", "self", "a post is not for its own author"));
        }
        let tasks = named
            .iter()
            .filter(|one| matches!(one, Named::Task(_)))
            .count();
        if post.kind == CrewPostKind::Warning && tasks > MAX_CREW_POST_NAMED {
            return Err(invalid(
                "to",
                "too_many",
                format!(
                    "a warning names at most {MAX_CREW_POST_NAMED} tasks; the owners of its \
                     paths are found by themselves"
                ),
            ));
        }
        if post.kind == CrewPostKind::Question && named.len() > 1 {
            return Err(invalid(
                "to",
                "too_many",
                "a question goes to exactly one: one task, or the pilot",
            ));
        }
        Ok(named)
    }
}

pub(super) fn said_before() -> ApiError {
    refused(&Refused("that was said before"))
}

/// What each author may post. While the project's board is off, members have no board and
/// nobody posts to them: they could not read or answer it.
pub(super) fn may_post(author: &Party, post: &NewPost, context: &Context) -> Result<(), ApiError> {
    let kind = post.kind;
    let is_allowed = match author {
        Party::Task(_) => matches!(
            kind,
            CrewPostKind::Question
                | CrewPostKind::Answer
                | CrewPostKind::Warning
                | CrewPostKind::Claim
        ),
        Party::Lead | Party::You => matches!(
            kind,
            CrewPostKind::Question
                | CrewPostKind::Answer
                | CrewPostKind::Warning
                | CrewPostKind::Decision
        ),
        Party::System => kind == CrewPostKind::System,
    };
    if !is_allowed {
        let why = match (author, kind) {
            (Party::Task(_), CrewPostKind::Decision) => {
                "only the pilot and the person decide: ask the pilot, or post a warning"
            }
            _ => "this kind of post is not yours to make",
        };
        return Err(invalid("kind", "not_yours", why));
    }
    if post.is_to_all && author.is_member() {
        return Err(invalid(
            "to",
            "all",
            "only the pilot and the person post to everyone",
        ));
    }
    if context.setting == CrewBoardMode::Off {
        let why = match author {
            Party::Task(_) => "the project's board is off: ask the pilot with ask, or report",
            Party::Lead => {
                "the project's board is off: members cannot read or answer it; use send, and \
                 ask_user for the person"
            }
            Party::You => {
                "the project's board is off: members cannot read or answer it; turn it on in the \
                 project's settings"
            }
            Party::System => return Ok(()),
        };
        return Err(refused(&Refused(why)));
    }
    Ok(())
}

/// A claim names paths that find who works on them; no path of any post is a secret.
pub(super) fn checked_paths(post: &NewPost, paths: &route::Paths) -> Result<(), ApiError> {
    validate::no_secret("paths", &post.paths.join("\n"))?;
    if post.kind != CrewPostKind::Claim {
        return Ok(());
    }
    if paths.kept.is_empty() {
        return Err(invalid(
            "paths",
            "empty",
            "a claim names the paths it will change, relative to the repository",
        ));
    }
    if let Some(wide) = paths.kept.iter().find(|path| !paths.routed.contains(path)) {
        return Err(invalid(
            "paths",
            "too_wide",
            format!("`{wide}` is a whole top folder: claim the paths you change inside it"),
        ));
    }
    Ok(())
}

/// The post's words, checked.
pub(super) fn words(author: &Party, kind: CrewPostKind, text: &str) -> Result<String, ApiError> {
    let text = validate::text("text", text, MAX_TEXT_BYTES)?;
    let text = text.trim().to_owned();
    if text.is_empty() && kind != CrewPostKind::Claim {
        return Err(invalid("text", "empty", "the post is empty"));
    }
    if text.chars().count() > MAX_CREW_POST_CHARS {
        return Err(invalid(
            "text",
            "too_long",
            format!(
                "a post has at most {MAX_CREW_POST_CHARS} characters: give file:line, not long \
                 code"
            ),
        ));
    }
    if *author != Party::System {
        validate::no_secret("text", &text)?;
    }
    Ok(text)
}
