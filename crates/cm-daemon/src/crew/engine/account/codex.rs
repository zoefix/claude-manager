//! What differs where a member, or a goal's 駕駛員, is an account's Codex: how its account gets
//! ready, and what its failures mean. What Codex says of the person's own settings is theirs, and
//! goes no further than the code it comes with.

use std::time::Duration;

use cm_model::{InstanceId, Provider};
use cm_proto::{ApiError, CodexQuota, CodexSignIn, CodexStatus, CrewProblem, ErrorCode};
use jiff::Timestamp;

use super::super::select::Unfit;
use super::super::{End, ends};
use super::launch::{did_not_start, unfit};
use super::turns::Failure;
use super::{Accounts, words};
use crate::chat::runners::RunnerStatus;
use crate::crew::workers::codex_limited_until;
use crate::mcp::session::is_tools_late;

/// How long a check waits for a Codex that was in trouble. One that is installed anew meanwhile
/// is there at a later check.
const CHECK_WAIT: Duration = Duration::from_secs(10);
/// "Your API key has reached its spend limit.", "You've reached your spend limit. …".
const SPEND_LIMIT: &str = "spend limit";
const LOST: &str = "the connection to its account's Codex was lost";

/// Has the account's Linux up and its Codex listening, unless nobody is signed in to it.
pub(super) async fn ready(accounts: &dyn Accounts, account: InstanceId) -> Result<(), End> {
    let codex = accounts.codex().ok_or_else(|| End::CannotStart {
        detail: "Claude Manager is stopping".into(),
    })?;
    if let Some(problem) = known_problem(codex.status(account).as_ref()) {
        return Err(unfit(Provider::Codex, problem));
    }
    let ready = codex.ready(account).await;
    ready.map_err(|error| of_error(&error))
}

/// Whether the account's Codex could work now. That what kept it from starting is over shows
/// only once it starts: it is tried where Linux runs; elsewhere the next task tries.
pub(in crate::crew::engine) async fn fitness(
    accounts: &dyn Accounts,
    account: InstanceId,
) -> Result<(), Unfit> {
    let cannot = |problem| Unfit {
        problem,
        detail: words(Provider::Codex, problem).into(),
    };
    let codex = accounts
        .codex()
        .ok_or_else(|| cannot(CrewProblem::ProgramMissing))?;
    if let Some(problem) = known_problem(codex.status(account).as_ref()) {
        return Err(cannot(problem));
    }
    if !codex.is_up(account) {
        return Ok(());
    }
    match tokio::time::timeout(CHECK_WAIT, codex.ready(account)).await {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) => Err(match problem_of(error.code) {
            Some(problem) => cannot(problem),
            None => Unfit {
                problem: CrewProblem::CannotStart,
                detail: error.message,
            },
        }),
        Err(_) => Err(Unfit {
            problem: CrewProblem::CannotStart,
            detail: "Codex in this account is still getting ready".into(),
        }),
    }
}

/// What ends a conversation before it begins, without trying: the account has no Codex any
/// more, or nobody is signed in to it. Whether what failed to start does by now is for a try to
/// tell.
pub(in crate::crew) fn known_problem(status: Option<&CodexStatus>) -> Option<CrewProblem> {
    match status {
        None => Some(CrewProblem::ProgramMissing),
        Some(status) => is_signed_out(&status.sign_in).then_some(CrewProblem::SignedOut),
    }
}

fn is_signed_out(sign_in: &CodexSignIn) -> bool {
    matches!(
        sign_in,
        CodexSignIn::SignedOut | CodexSignIn::LeftBehind | CodexSignIn::Ended { .. }
    )
}

fn problem_of(code: ErrorCode) -> Option<CrewProblem> {
    match code {
        ErrorCode::CodexSignedOut => Some(CrewProblem::SignedOut),
        ErrorCode::CodexNotInstalled | ErrorCode::ProviderMissing => {
            Some(CrewProblem::ProgramMissing)
        }
        ErrorCode::CodexSettingsBroken => Some(CrewProblem::CannotStart),
        _ => None,
    }
}

/// What kept a conversation from beginning, as the account or its runner says it.
pub(in crate::crew) fn of_error(error: &ApiError) -> End {
    if let Some(problem) = problem_of(error.code) {
        return unfit(Provider::Codex, problem);
    }
    if is_tools_late(error) {
        // Tried again as it is, with all it was to be told (`run::busy`).
        return End::CannotStart {
            detail: error.message.clone(),
        };
    }
    match error.code {
        // Somebody took it away in a terminal: another goes on from what was done.
        ErrorCode::CodexConversationArchived | ErrorCode::CodexConversationMissing => {
            End::ConversationGone {
                detail: ends::detail(&error.message),
            }
        }
        _ => ends::of_start(&error.message),
    }
}

/// A turn that failed. That a limit is used up is told beside the words, with its end where the
/// server named one; else the account's `quota`, as last read, may know it.
pub(in crate::crew) fn of_turn(failure: &Failure, quota: Option<&CodexQuota>) -> End {
    // What an API key, or a workspace, may spend has codes of its own, which no notice tells.
    let is_spent = failure.words.to_lowercase().contains(SPEND_LIMIT);
    let end = match failure.limit {
        Some(limit) => End::Limit {
            until: limit.until,
            detail: ends::detail(&failure.words),
        },
        None if is_spent => End::Limit {
            until: None,
            detail: ends::detail(&failure.words),
        },
        None => ends::of_turn(&failure.words),
    };
    match end {
        End::Limit {
            until: None,
            detail,
        } => End::Limit {
            until: quota.and_then(|quota| codex_limited_until(quota, Timestamp::now())),
            detail,
        },
        end => end,
    }
}

/// A conversation that ended without being asked to: its server did not open it, or the
/// connection to it is gone, for `failure`. `account`: how the account's Codex stood then.
pub(in crate::crew) fn of_ended(
    conversation: &RunnerStatus,
    failure: Option<ApiError>,
    account: Option<&CodexStatus>,
    went_live: bool,
) -> End {
    if let Some(words) = &conversation.last_words {
        return ends::of_exit("before it was ready", words, went_live);
    }
    if conversation.refused.is_some()
        && let Some(error) = &failure
    {
        return of_error(error);
    }
    if account.is_some_and(|account| is_signed_out(&account.sign_in)) {
        return unfit(Provider::Codex, CrewProblem::SignedOut);
    }
    if went_live {
        // The conversation is there still: it goes on in it.
        return End::Transient {
            detail: LOST.into(),
        };
    }
    did_not_start(failure, "Codex did not start")
}

#[cfg(test)]
#[path = "codex_tests.rs"]
mod tests;
