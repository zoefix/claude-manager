//! What the agent is told when a sub-session does not start: a cap's words carry the numbers the
//! account goes by, and those about another agent carry its name.

use cm_chat_proto::{SubSessionRefusal, Timestamp};
use cm_model::Provider;
use cm_proto::{ApiError, ErrorCode, MAX_CHAT_HOSTS};

use super::agents::problem_words;
use super::model::{Caps, START_WINDOW};

/// Why a start was refused, with the number of the cap that refused it where its card shows one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Refused {
    pub(super) refusal: SubSessionRefusal,
    /// With `chatLimit`: how many of the person's conversations may run at once.
    pub(super) limit: Option<u32>,
    /// Whose agent it was to be with, for a refusal that is about one.
    pub(super) agent: Option<Provider>,
    /// With `nearLimit`: when that agent has room again, where that is known.
    pub(super) resets_at: Option<Timestamp>,
}

impl From<SubSessionRefusal> for Refused {
    fn from(refusal: SubSessionRefusal) -> Self {
        Self {
            refusal,
            limit: None,
            agent: None,
            resets_at: None,
        }
    }
}

impl Refused {
    /// `provider` takes no sub-session now, for `refusal`.
    pub(super) fn of_agent(provider: Provider, refusal: SubSessionRefusal) -> Self {
        Self {
            agent: Some(provider),
            ..refusal.into()
        }
    }

    /// No host could be opened for one with `provider`: as many of the person's conversations run
    /// as may, the agent cannot run, or for any other reason its folder, as before.
    pub(super) fn of_opening(provider: Provider, error: &ApiError) -> Self {
        let refusal = match error.code {
            ErrorCode::ChatLimitReached => {
                let limit = error
                    .param("limit")
                    .and_then(|limit| limit.parse().ok())
                    .or_else(|| u32::try_from(MAX_CHAT_HOSTS).ok());
                return Self {
                    limit,
                    ..SubSessionRefusal::ChatLimit.into()
                };
            }
            ErrorCode::ProviderMissing => SubSessionRefusal::ProviderMissing,
            ErrorCode::CodexNotInstalled => SubSessionRefusal::NotInstalled,
            ErrorCode::CodexSignedOut => SubSessionRefusal::SignedOut,
            ErrorCode::CodexServerFailed | ErrorCode::CodexSettingsBroken => {
                SubSessionRefusal::ServerFailed
            }
            _ => return SubSessionRefusal::Folder.into(),
        };
        Self::of_agent(provider, refusal)
    }
}

impl Refused {
    /// One with `provider` was opened and ended before it ran, refused with `code` where its
    /// runner said why.
    pub(super) fn of_end(provider: Provider, code: Option<ErrorCode>) -> Self {
        let refusal = match code {
            Some(ErrorCode::CodexNotInstalled) => SubSessionRefusal::NotInstalled,
            Some(
                ErrorCode::CodexSignedOut
                | ErrorCode::EngineNotAuthorized
                | ErrorCode::EngineSignedOut
                | ErrorCode::EngineSignInEnded,
            ) => SubSessionRefusal::SignedOut,
            _ => SubSessionRefusal::ServerFailed,
        };
        Self::of_agent(provider, refusal)
    }
}

/// The numbers a refusal's words need, as they stood when it was refused.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Counts {
    /// The account's 「同時進行的任務」, when the person set one.
    pub(super) limit: Option<u32>,
    /// Open in the conversation; with a limit set, only those that have not ended.
    pub(super) children: usize,
    /// Open in the account however they nest; counted the same way.
    pub(super) account: usize,
    /// What holds a place in the limit now: sub-sessions and 協作's work.
    pub(super) load: usize,
}

fn plain(refusal: SubSessionRefusal) -> &'static str {
    match refusal {
        SubSessionRefusal::Invalid => {
            "The request was out of bounds: a title and a task of at most 20 000 characters."
        }
        SubSessionRefusal::Folder => "That folder is not shared with this account.",
        SubSessionRefusal::Limit => {
            "This conversation already has as many sub-sessions open as it may; the person can \
             close some."
        }
        SubSessionRefusal::Account => {
            "This account already has as many sub-sessions open as it may; the person can close \
             some."
        }
        SubSessionRefusal::Busy => {
            "This account already runs as much of Claude's own work at once as the person set. \
             Wait for some to finish before starting another, or ask the person."
        }
        SubSessionRefusal::Rate => {
            "Too many sub-sessions were asked for in this account in the last few minutes. Do \
             not ask again now; work on here, or ask the person."
        }
        SubSessionRefusal::Depth => "Sub-sessions cannot be nested any deeper.",
        SubSessionRefusal::Repo => {
            "The folder has no git repository with a commit, so it can't have a worktree."
        }
        SubSessionRefusal::ChatLimit => {
            "Claude Manager already runs as many of the person's conversations at once as it may; \
             ended ones do not count. Ask the person to close the tabs of a few running \
             conversations they no longer need, then try again."
        }
        SubSessionRefusal::ProviderMissing
        | SubSessionRefusal::NotInstalled
        | SubSessionRefusal::SignedOut
        | SubSessionRefusal::ServerFailed
        | SubSessionRefusal::NoWorktree
        | SubSessionRefusal::NearLimit => {
            "That agent takes no such sub-session in this account now. Work on here, or ask the \
             person."
        }
        SubSessionRefusal::Closed | SubSessionRefusal::Unknown => {
            "The conversation is no longer open."
        }
    }
}

fn sub_sessions(count: usize) -> String {
    format!(
        "{count} {}",
        if count == 1 {
            "sub-session"
        } else {
            "sub-sessions"
        }
    )
}

/// Too many open where `place` names: how many, the most it may have, and whose number that is.
fn open_words(place: &str, count: usize, max: usize, is_set: bool) -> String {
    if is_set {
        format!(
            "{place} already has {} running and may have at most {max} at once, as the person \
             set it; wait for one to end, or the person can close some.",
            sub_sessions(count)
        )
    } else {
        format!(
            "{place} already has {} open, ended ones included, and may have at most {max}; the \
             person can close some.",
            sub_sessions(count)
        )
    }
}

/// The words for `refused`, with the account's numbers where a cap refused it.
pub(super) fn words(refused: impl Into<Refused>, caps: Caps, counts: Counts) -> String {
    let Refused {
        refusal,
        limit,
        agent,
        resets_at,
    } = refused.into();
    if let Some(words) = agent.and_then(|agent| problem_words(agent, refusal, resets_at)) {
        return words;
    }
    let is_set = counts.limit.is_some();
    match refusal {
        SubSessionRefusal::Limit => {
            open_words("This conversation", counts.children, caps.children, is_set)
        }
        SubSessionRefusal::Account => {
            open_words("This account", counts.account, caps.account, is_set)
        }
        SubSessionRefusal::Rate => format!(
            "Too many sub-sessions were asked for in this account in the last few minutes: at \
             most {} may be asked for in {} minutes. Do not ask again now; work on here, or ask \
             the person.",
            caps.starts,
            START_WINDOW.as_secs() / 60
        ),
        SubSessionRefusal::Busy => match counts.limit {
            Some(limit) => format!(
                "This account runs at most {limit} of Claude's own sub-sessions and crew tasks at \
                 once, as the person set it, and {} {} running now. Wait for one to finish \
                 before starting another, or ask the person.",
                counts.load,
                if counts.load == 1 { "is" } else { "are" }
            ),
            None => plain(refusal).to_owned(),
        },
        SubSessionRefusal::ChatLimit => match limit {
            Some(limit) => format!(
                "Claude Manager already runs as many of the person's conversations at once as it \
                 may: at most {limit}, ended ones not counted. Ask the person to close the tabs of \
                 a few running conversations they no longer need, then try again."
            ),
            None => plain(refusal).to_owned(),
        },
        other => plain(other).to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::model::caps;
    use super::*;

    #[test]
    fn a_limit_the_person_set_is_told_with_its_numbers() {
        let set = Counts {
            limit: Some(2),
            children: 2,
            account: 2,
            load: 2,
        };
        assert_eq!(
            words(SubSessionRefusal::Busy, caps(Some(2)), set),
            "This account runs at most 2 of Claude's own sub-sessions and crew tasks at once, as \
             the person set it, and 2 are running now. Wait for one to finish before starting \
             another, or ask the person."
        );
        assert_eq!(
            words(SubSessionRefusal::Limit, caps(Some(2)), set),
            "This conversation already has 2 sub-sessions running and may have at most 2 at \
             once, as the person set it; wait for one to end, or the person can close some."
        );
        assert!(words(SubSessionRefusal::Rate, caps(Some(20)), set).contains("at most 20 may"));
    }

    #[test]
    fn a_full_set_of_running_conversations_is_told_with_its_number_and_what_makes_room() {
        let full = cm_proto::ApiError::new(ErrorCode::ChatLimitReached, "at most 32 chats")
            .with_param("limit", 32);
        let refused = Refused::of_opening(Provider::Claude, &full);
        assert_eq!(
            refused,
            Refused {
                refusal: SubSessionRefusal::ChatLimit,
                limit: Some(32),
                agent: None,
                resets_at: None,
            }
        );
        let said = words(refused, caps(None), Counts::default());
        assert_eq!(
            said,
            "Claude Manager already runs as many of the person's conversations at once as it \
             may: at most 32, ended ones not counted. Ask the person to close the tabs of a few \
             running conversations they no longer need, then try again."
        );
        // The plugin passes on at most 300 characters.
        assert!(said.chars().count() <= 300, "{}", said.chars().count());
        let unnumbered = cm_proto::ApiError::new(ErrorCode::ChatLimitReached, "full");
        assert_eq!(
            Refused::of_opening(Provider::Claude, &unnumbered).limit,
            u32::try_from(MAX_CHAT_HOSTS).ok()
        );
        assert!(
            words(SubSessionRefusal::ChatLimit, caps(None), Counts::default())
                .contains("close the tabs of a few running conversations")
        );
    }

    #[test]
    fn any_other_failure_to_open_is_its_folder_as_before() {
        for error in [
            cm_proto::ApiError::new(ErrorCode::FolderNotShared, "not shared"),
            cm_proto::ApiError::new(ErrorCode::Busy, "plugins keep as many as they may"),
            cm_proto::ApiError::internal("could not keep a chat"),
        ] {
            assert_eq!(
                Refused::of_opening(Provider::Claude, &error),
                Refused {
                    refusal: SubSessionRefusal::Folder,
                    limit: None,
                    agent: None,
                    resets_at: None,
                }
            );
        }
    }

    #[test]
    fn an_agent_that_cannot_run_is_told_by_its_name_with_what_the_person_can_do() {
        for (code, refusal, part) in [
            (
                ErrorCode::ProviderMissing,
                SubSessionRefusal::ProviderMissing,
                "This account does not have Codex",
            ),
            (
                ErrorCode::CodexNotInstalled,
                SubSessionRefusal::NotInstalled,
                "Codex is not installed in this account yet",
            ),
            (
                ErrorCode::CodexSignedOut,
                SubSessionRefusal::SignedOut,
                "Codex is not signed in in this account",
            ),
            (
                ErrorCode::CodexServerFailed,
                SubSessionRefusal::ServerFailed,
                "Codex does not start in this account",
            ),
            (
                ErrorCode::CodexSettingsBroken,
                SubSessionRefusal::ServerFailed,
                "Codex does not start in this account",
            ),
        ] {
            let error = cm_proto::ApiError::new(code, "no");
            let refused = Refused::of_opening(Provider::Codex, &error);
            assert_eq!(refused, Refused::of_agent(Provider::Codex, refusal));
            let said = words(refused, caps(None), Counts::default());
            assert!(said.contains(part), "{said}");
            // With no name to say, it is still told that this is about the agent.
            let unnamed = words(refusal, caps(None), Counts::default());
            assert!(unnamed.starts_with("That agent takes no such"), "{unnamed}");
        }
    }

    #[test]
    fn one_that_ended_before_it_ran_is_told_by_why_its_runner_did() {
        for (provider, code, refusal) in [
            (
                Provider::Codex,
                Some(ErrorCode::CodexSignedOut),
                SubSessionRefusal::SignedOut,
            ),
            (
                Provider::Codex,
                Some(ErrorCode::CodexNotInstalled),
                SubSessionRefusal::NotInstalled,
            ),
            (
                Provider::Claude,
                Some(ErrorCode::EngineSignInEnded),
                SubSessionRefusal::SignedOut,
            ),
            (
                Provider::Claude,
                Some(ErrorCode::EngineNotAuthorized),
                SubSessionRefusal::SignedOut,
            ),
            (Provider::Claude, None, SubSessionRefusal::ServerFailed),
            (
                Provider::Codex,
                Some(ErrorCode::FolderNotShared),
                SubSessionRefusal::ServerFailed,
            ),
        ] {
            let refused = Refused::of_end(provider, code);
            assert_eq!(refused, Refused::of_agent(provider, refusal));
            let said = words(refused, caps(None), Counts::default());
            assert!(said.starts_with(provider.name()), "{said}");
        }
    }

    #[test]
    fn automatic_caps_count_ended_ones_too() {
        let counts = Counts {
            account: 12,
            ..Counts::default()
        };
        assert_eq!(
            words(SubSessionRefusal::Account, caps(None), counts),
            "This account already has 12 sub-sessions open, ended ones included, and may have at \
             most 12; the person can close some."
        );
        assert_eq!(
            words(SubSessionRefusal::Rate, caps(None), counts),
            "Too many sub-sessions were asked for in this account in the last few minutes: at \
             most 8 may be asked for in 10 minutes. Do not ask again now; work on here, or ask \
             the person."
        );
    }
}
