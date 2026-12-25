//! What a phone reads of 協作's refusals: a reason the app's own page has words for, and what of
//! the request it is about. Never a sentence, which may name a place of this computer.

use cm_proto::ErrorCode;
use cm_remote::api::{ApiError, CrewRefusal, Missing};

use super::super::errors;

pub(super) fn to_phone(error: &cm_proto::ApiError) -> ApiError {
    let reason = error
        .param("reason")
        .and_then(refusal_of)
        .filter(|_| matches!(error.code, ErrorCode::InvalidRequest | ErrorCode::Internal));
    if let Some(reason) = reason {
        let limit = error.param("limit").and_then(|limit| limit.parse().ok());
        if let (CrewRefusal::TooLong, Some(limit)) = (reason, limit) {
            return ApiError::TooLarge {
                field: errors::field_of(error).unwrap_or_else(|| "request".to_owned()),
                limit,
            };
        }
        return ApiError::Crew {
            reason,
            field: errors::field_of(error),
            line: error.param("line").and_then(|line| line.parse().ok()),
        };
    }
    if let Some(account) = error.param("instance").or_else(|| error.param("account"))
        && let Ok(account) = account.parse()
    {
        if let Some(block) = errors::engine_block(error, account) {
            return ApiError::EngineBlocked { block };
        }
        if let Some(block) = errors::codex_block(error, account) {
            return ApiError::CodexBlocked { block };
        }
    }
    match (error.code, error.param("what").and_then(missing)) {
        (ErrorCode::NotFound, Some(what)) => ApiError::NotFound { what },
        _ => errors::to_phone(error),
    }
}

/// A word of the crew's own.
pub(super) fn refusal_of(word: &str) -> Option<CrewRefusal> {
    // A command is approved only where all of it is shown: at the computer.
    if word == "needs_approval" {
        return Some(CrewRefusal::NeedsPerson);
    }
    let reason: CrewRefusal = serde_json::from_value(serde_json::Value::from(word)).ok()?;
    (reason != CrewRefusal::Unknown).then_some(reason)
}

fn missing(what: &str) -> Option<Missing> {
    Some(match what {
        "project" => Missing::Project,
        "member" => Missing::Member,
        "worker" => Missing::Worker,
        "goal" => Missing::Goal,
        "task" => Missing::Task,
        "lineup" => Missing::Lineup,
        "ask" => Missing::Ask,
        "watch" => Missing::Watch,
        "job" => Missing::Job,
        "worktree" => Missing::Worktree,
        "agent" => Missing::Agent,
        "file" | "path" => Missing::File,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::{CodexBlock, CodexProblem, InstanceId};
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn what_keeps_an_accounts_codex_from_work_is_named_with_the_account() {
        let account = InstanceId::from(uuid::Uuid::from_bytes([7; 16]));
        let of =
            |code| cm_proto::ApiError::new(code, "in /home/me").with_param("instance", account);
        assert_eq!(
            to_phone(&of(ErrorCode::CodexSignedOut)),
            ApiError::CodexBlocked {
                block: CodexBlock {
                    account,
                    problem: CodexProblem::SignedOut,
                    server: None,
                }
            }
        );
        let claudes = to_phone(&of(ErrorCode::EngineSignedOut));
        assert!(
            matches!(claudes, ApiError::EngineBlocked { .. }),
            "{claudes:?}"
        );
    }

    #[test]
    fn a_reason_the_page_has_words_for_goes_without_its_sentence() {
        let paused = cm_proto::ApiError::invalid_request("/Users/me/app is paused")
            .with_param("reason", "paused");
        let read = to_phone(&paused);
        assert_eq!(
            read,
            ApiError::Crew {
                reason: CrewRefusal::Paused,
                field: None,
                line: None
            }
        );
        assert!(!read.to_remote().message.contains("Users"));
        let secret = cm_proto::ApiError::invalid_request("line 3 looks like a key")
            .with_param("field", "note")
            .with_param("reason", "secret")
            .with_param("line", 3);
        assert_eq!(
            to_phone(&secret),
            ApiError::Crew {
                reason: CrewRefusal::Secret,
                field: Some("note".into()),
                line: Some(3)
            }
        );
        let long = cm_proto::ApiError::invalid_request("too long")
            .with_param("field", "text")
            .with_param("reason", "too_long")
            .with_param("limit", 16384);
        assert_eq!(
            to_phone(&long),
            ApiError::TooLarge {
                field: "text".into(),
                limit: 16384
            }
        );
    }

    #[test]
    fn a_command_is_approved_at_the_computer_only() {
        let approval = cm_proto::ApiError::invalid_request("approve it on the computer")
            .with_param("reason", "needs_approval");
        assert_eq!(
            to_phone(&approval),
            ApiError::Crew {
                reason: CrewRefusal::NeedsPerson,
                field: None,
                line: None
            }
        );
    }

    #[test]
    fn a_crew_that_could_not_be_read_is_not_taken_for_an_empty_one() {
        let unreadable =
            cm_proto::ApiError::internal("協作 cannot run").with_param("reason", "crew_unreadable");
        assert_eq!(
            to_phone(&unreadable),
            ApiError::Crew {
                reason: CrewRefusal::CrewUnreadable,
                field: None,
                line: None
            }
        );
    }

    #[test]
    fn what_is_missing_is_named_and_any_other_word_is_not() {
        for (what, read) in [
            ("goal", Missing::Goal),
            ("task", Missing::Task),
            ("project", Missing::Project),
            ("member", Missing::Member),
            ("lineup", Missing::Lineup),
        ] {
            assert_eq!(
                to_phone(&cm_proto::ApiError::not_found(what, "x")),
                ApiError::NotFound { what: read }
            );
        }
        let odd = cm_proto::ApiError::invalid_request("x").with_param("reason", "brand_new");
        assert_eq!(
            to_phone(&odd),
            ApiError::Invalid {
                field: "request".into()
            }
        );
        assert_eq!(
            to_phone(&cm_proto::ApiError::internal("/secret")),
            ApiError::Internal
        );
    }
}
