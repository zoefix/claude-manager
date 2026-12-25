//! What a phone reads of the daemon's own errors: their category and the names in them, never
//! their sentences, which may hold a path or another detail of the computer.

use cm_chat_proto::limits::cut_bytes;
use cm_chat_proto::{
    CannotStart, CodexBlock, CodexProblem, EngineBlock, EngineId, EngineObstacle, EngineStanding,
};
use cm_model::Provider;
use cm_proto::ErrorCode;
use cm_remote::api::{ApiError, BusyReason, Missing, OpenPlace, mask_email};

/// The most of an MCP server's name that is told.
const SERVER_NAME_BYTES: usize = 128;

/// [`to_phone`] for what was asked of `account`: a sign-in of its own that waits for the person
/// is named, and so is what keeps its Codex from it.
pub(crate) fn to_phone_of(
    error: &cm_proto::ApiError,
    account: cm_chat_proto::InstanceId,
) -> ApiError {
    if let Some(block) = engine_block(error, account) {
        return ApiError::EngineBlocked { block };
    }
    if let Some(block) = codex_block(error, account) {
        return ApiError::CodexBlocked { block };
    }
    match to_phone(error) {
        // Some errors name the account in words of the computer's.
        ApiError::AccountStopped { account: named } if named.as_uuid().is_nil() => {
            ApiError::AccountStopped { account }
        }
        told => told,
    }
}

/// Which sign-in of `account` stands in the way and why, when that is what `error` says; whose
/// it is only masked.
pub(crate) fn engine_block(
    error: &cm_proto::ApiError,
    account: cm_chat_proto::InstanceId,
) -> Option<EngineBlock> {
    let state = match error.code {
        ErrorCode::EngineNotAuthorized => EngineStanding::NeedsAuthorization,
        ErrorCode::EngineSignedOut => EngineStanding::SignedOut,
        ErrorCode::EngineSignInEnded => EngineStanding::Ended,
        _ => return None,
    };
    Some(EngineBlock {
        account,
        engine: match error.param("engine") {
            Some("cli") => EngineId::Cli,
            Some("desktop") => EngineId::Desktop,
            _ => EngineId::Unknown,
        },
        state,
        reason: match error.param("reason") {
            Some("key") => Some(EngineObstacle::Key),
            Some("link") => Some(EngineObstacle::Link),
            Some("taken") => Some(EngineObstacle::Taken),
            _ => None,
        },
        identity: error.param("email").map(mask_email),
    })
}

/// What keeps `account`'s Codex from a conversation, when that is what `error` says. Of its words
/// only the name of an MCP server is told: those of its settings are the person's own.
pub(super) fn codex_block(
    error: &cm_proto::ApiError,
    account: cm_chat_proto::InstanceId,
) -> Option<CodexBlock> {
    let problem = match error.code {
        ErrorCode::CodexNotInstalled => CodexProblem::NotInstalled,
        ErrorCode::ProviderMissing if missing_provider(error) == Some(Provider::Codex) => {
            CodexProblem::NotInstalled
        }
        ErrorCode::CodexSignedOut => CodexProblem::SignedOut,
        ErrorCode::CodexSettingsBroken => CodexProblem::SettingsBroken,
        ErrorCode::CodexServerFailed => CodexProblem::ServerFailed,
        _ => return None,
    };
    Some(CodexBlock {
        account,
        problem,
        server: error
            .param("server")
            .map(|server| cut_bytes(server, SERVER_NAME_BYTES).to_owned()),
    })
}

/// Whom the account does not have, as a `provider_missing` names it.
fn missing_provider(error: &cm_proto::ApiError) -> Option<Provider> {
    let name = error.param("provider")?;
    let mut all = Provider::ALL.into_iter();
    all.find(|provider| provider.name() == name)
}

/// What its account's Linux lacked for a conversation to start, when that is what `error` says.
pub(super) fn cannot_start(error: &cm_proto::ApiError) -> Option<CannotStart> {
    match error.code {
        ErrorCode::DiskMoveInProgress => Some(CannotStart::DiskMoving),
        ErrorCode::DiskMissing => Some(CannotStart::DiskMissing),
        ErrorCode::ConversationsNotMounted => Some(CannotStart::ConversationsNotMounted),
        _ => None,
    }
}

/// [`to_phone`] for what was read of a conversation of `account`'s: a record in its Linux that does
/// not answer just now, or is still on its way to this computer, is there to ask for again. What
/// was said with its Codex is read through that, which may be what waits for the person.
pub(super) fn to_phone_of_a_read(
    error: &cm_proto::ApiError,
    account: cm_chat_proto::InstanceId,
) -> ApiError {
    if let Some(block) = codex_block(error, account) {
        return ApiError::CodexBlocked { block };
    }
    match error.code {
        ErrorCode::GuestUnreachable => ApiError::Busy {
            reason: BusyReason::Unknown,
        },
        _ => to_phone(error),
    }
}

pub(crate) fn to_phone(error: &cm_proto::ApiError) -> ApiError {
    let reason = error.param("reason");
    match error.code {
        ErrorCode::NotFound => ApiError::NotFound {
            what: missing(error.param("what").unwrap_or_default()),
        },
        ErrorCode::Busy => ApiError::Busy {
            reason: match reason {
                Some("queueFull") => BusyReason::QueueFull,
                Some("inTerminal") => BusyReason::InTerminal,
                Some("inUse") => BusyReason::InUse,
                Some("expired") => BusyReason::Expired,
                _ => BusyReason::Unknown,
            },
        },
        // Phones have no reason for it yet; they read it as before it had a code of its own.
        ErrorCode::ChatLimitReached => ApiError::Busy {
            reason: BusyReason::Unknown,
        },
        ErrorCode::InstanceNotRunning => ApiError::AccountStopped {
            account: account_of(error),
        },
        // Neither has a name phones know; the account's `start_blocked` says it in words.
        // Its Linux is being moved to another disk: busy now, to be tried again after the move.
        ErrorCode::DiskMoveInProgress => ApiError::Busy {
            reason: BusyReason::Unknown,
        },
        // The disk with its Linux is not connected: somebody has to see to it at the computer.
        ErrorCode::DiskMissing => ApiError::AccountStopped {
            account: account_of(error),
        },
        // A program in a terminal is at work in it, which nothing here ends.
        ErrorCode::ConversationInUse if error.param("place") == Some("terminal") => {
            ApiError::ChatOpen {
                place: OpenPlace::Terminal,
                account: None,
            }
        }
        // Another `claude` runs it: a tab on the app's own engine, or the daemon's.
        ErrorCode::ConversationInUse => ApiError::Busy {
            reason: BusyReason::InUse,
        },
        // Where it would start is no longer a folder the account may start in; which, stays here.
        ErrorCode::FolderNotShared
        | ErrorCode::FolderMissing
        | ErrorCode::FolderChanged
        | ErrorCode::FolderAccessDenied => ApiError::NotFound {
            what: Missing::Folder,
        },
        // It is brought back at the computer alone.
        ErrorCode::CodexConversationArchived => ApiError::ChatArchived,
        ErrorCode::CodexConversationMissing => ApiError::NotFound {
            what: Missing::Conversation,
        },
        ErrorCode::ProviderMissing => ApiError::Invalid {
            field: "provider".to_owned(),
        },
        ErrorCode::InvalidRequest => match reason {
            Some(reason @ ("unsupported" | "slashCommand" | "desktopOnly" | "notOffered")) => {
                ApiError::Unsupported {
                    what: reason.to_owned(),
                }
            }
            Some("ended") => ApiError::NotFound {
                what: Missing::Conversation,
            },
            _ => ApiError::Invalid {
                field: field_of(error).unwrap_or_else(|| "request".to_owned()),
            },
        },
        _ => ApiError::Internal,
    }
}

/// What of the request the error is about, when it says so plainly.
pub(super) fn field_of(error: &cm_proto::ApiError) -> Option<String> {
    error
        .param("field")
        .filter(|field| is_name(field))
        .map(str::to_owned)
}

fn missing(what: &str) -> Missing {
    match what {
        "account" | "instance" => Missing::Account,
        "conversation" | "chat" => Missing::Conversation,
        "item" => Missing::Item,
        "card" => Missing::Card,
        "image" => Missing::Image,
        "folder" => Missing::Folder,
        // `chat.itemText` found the item, but not its whole text as the record holds it now.
        "text" => Missing::Text,
        _ => Missing::Unknown,
    }
}

/// Whose id it holds, under either name; some errors hold the account's own name instead.
fn account_of(error: &cm_proto::ApiError) -> cm_chat_proto::InstanceId {
    ["instance", "account"]
        .into_iter()
        .find_map(|name| error.param(name)?.parse().ok())
        .unwrap_or_else(|| cm_chat_proto::InstanceId::from(uuid::Uuid::nil()))
}

/// A field's name, which a phone may read: short and plain.
fn is_name(text: &str) -> bool {
    (1..=32).contains(&text.len())
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_category_and_drops_the_words() {
        let busy = cm_proto::ApiError::new(ErrorCode::Busy, "/Users/me/x is busy")
            .with_param("reason", "queueFull");
        assert_eq!(
            to_phone(&busy),
            ApiError::Busy {
                reason: BusyReason::QueueFull
            }
        );
        let odd = cm_proto::ApiError::invalid_request("bad").with_param("field", "/etc/passwd");
        assert_eq!(
            to_phone(&odd),
            ApiError::Invalid {
                field: "request".to_owned()
            }
        );
        let message = to_phone(&cm_proto::ApiError::internal("/secret/path")).to_remote();
        assert!(!message.message.contains("secret"));
        assert_eq!(
            to_phone(&cm_proto::ApiError::not_found("card", "?")),
            ApiError::NotFound {
                what: Missing::Card
            }
        );
    }

    #[test]
    fn a_stopped_account_is_named_by_its_id_whichever_word_holds_it() {
        let account = cm_chat_proto::InstanceId::from(uuid::Uuid::from_bytes([7; 16]));
        let stopped = cm_proto::ApiError::new(ErrorCode::InstanceNotRunning, "it is off");
        for name in ["instance", "account"] {
            assert_eq!(
                to_phone_of_a_read(&stopped.clone().with_param(name, account), account),
                ApiError::AccountStopped { account }
            );
        }
        let nobody = cm_chat_proto::InstanceId::from(uuid::Uuid::nil());
        assert_eq!(
            to_phone(&stopped.with_param("account", "Work")),
            ApiError::AccountStopped { account: nobody }
        );
    }

    #[test]
    fn a_record_out_of_reach_for_now_is_there_to_ask_for_again() {
        let away = cm_proto::ApiError::new(ErrorCode::GuestUnreachable, "no answer");
        assert_eq!(
            to_phone_of_a_read(&away, cm_chat_proto::InstanceId::from(uuid::Uuid::nil())),
            ApiError::Busy {
                reason: BusyReason::Unknown
            }
        );
        assert_eq!(to_phone(&away), ApiError::Internal);
    }

    /// Phones have no reason for the limit of the person's conversations: it reads as it did
    /// before it had a code of its own.
    #[test]
    fn a_full_set_of_conversations_is_busy_on_a_phone() {
        let full = cm_proto::ApiError::new(ErrorCode::ChatLimitReached, "at most 32 chats")
            .with_param("limit", 32);
        assert_eq!(
            to_phone(&full),
            ApiError::Busy {
                reason: BusyReason::Unknown
            }
        );
    }

    /// Phones have a name for neither: one is to be tried again later, the other needs somebody at
    /// the computer. Which disk it is stays here.
    #[test]
    fn a_disk_that_moves_is_busy_and_one_that_is_away_keeps_its_account_stopped() {
        let account = cm_chat_proto::InstanceId::from(uuid::Uuid::from_bytes([7; 16]));
        let moving = cm_proto::ApiError::new(ErrorCode::DiskMoveInProgress, "Work moves")
            .with_param("account", "Work");
        let away = cm_proto::ApiError::new(ErrorCode::DiskMissing, "/Volumes/T7 is away")
            .with_param("account", "claude1")
            .with_param("path", "/Volumes/T7")
            .with_param("reason", "not_connected");
        assert_eq!(
            to_phone_of(&moving, account),
            ApiError::Busy {
                reason: BusyReason::Unknown
            }
        );
        let told = to_phone_of(&away, account);
        assert_eq!(told, ApiError::AccountStopped { account });
        let words = told.to_remote().message;
        assert!(
            !words.contains("T7") && !words.contains("claude1"),
            "{words}"
        );
    }

    #[test]
    fn what_a_conversations_linux_lacked_is_told_by_name_alone() {
        for (code, told) in [
            (ErrorCode::DiskMoveInProgress, CannotStart::DiskMoving),
            (ErrorCode::DiskMissing, CannotStart::DiskMissing),
            (
                ErrorCode::ConversationsNotMounted,
                CannotStart::ConversationsNotMounted,
            ),
        ] {
            let error = cm_proto::ApiError::new(code, "/Volumes/T7 is away");
            assert_eq!(cannot_start(&error), Some(told));
        }
        for code in [ErrorCode::EngineSignedOut, ErrorCode::VmCrashed] {
            assert_eq!(cannot_start(&cm_proto::ApiError::new(code, "x")), None);
        }
    }

    /// Taking a conversation up again: another `claude` running it, or a folder that went, say
    /// so without a path.
    #[test]
    fn a_conversation_in_use_or_a_folder_gone_says_so_without_its_path() {
        let elsewhere = crate::chat::claims::runs_on_app();
        assert_eq!(
            to_phone(&elsewhere),
            ApiError::Busy {
                reason: BusyReason::InUse
            }
        );
        for code in [
            ErrorCode::FolderNotShared,
            ErrorCode::FolderMissing,
            ErrorCode::FolderChanged,
            ErrorCode::FolderAccessDenied,
        ] {
            let gone = cm_proto::ApiError::new(code, "/Users/me/app is gone")
                .with_param("path", "/Users/me/app");
            let error = to_phone(&gone);
            assert_eq!(
                error,
                ApiError::NotFound {
                    what: Missing::Folder
                }
            );
            assert!(!error.to_remote().message.contains("zoe"));
        }
    }

    /// An answer to a card that waited too long and moved to the terminal is its own refusal: a
    /// phone keeps the answer and says where to give it.
    #[test]
    fn an_answer_to_a_card_that_moved_to_the_terminal_says_so() {
        let moved = cm_proto::ApiError::new(ErrorCode::Busy, "moved to /home/u terminal")
            .with_param("reason", "expired");
        assert_eq!(
            to_phone(&moved),
            ApiError::Busy {
                reason: BusyReason::Expired
            }
        );
        assert!(!to_phone(&moved).to_remote().message.contains("home"));
    }

    /// `chat.itemText` says `what: text` when the record no longer holds the item's words as it
    /// was given them: a phone tells that from an item that is not there at all.
    #[test]
    fn a_whole_text_not_readable_now_is_its_own_kind_of_missing() {
        let unreadable = cm_proto::ApiError::not_found("text", "/Users/me/.claude/x.jsonl");
        let error = to_phone(&unreadable);
        assert_eq!(
            error,
            ApiError::NotFound {
                what: Missing::Text
            }
        );
        assert!(!error.to_remote().message.contains("zoe"));
        assert_eq!(
            to_phone(&cm_proto::ApiError::not_found("item", "?")),
            ApiError::NotFound {
                what: Missing::Item
            }
        );
    }

    #[test]
    fn a_sign_in_that_waits_for_the_person_is_named_and_its_address_masked() {
        let account = cm_chat_proto::InstanceId::from(uuid::Uuid::from_bytes([7; 16]));
        let refused = cm_proto::ApiError::new(
            ErrorCode::EngineNotAuthorized,
            "a key set in /home/me comes first",
        )
        .with_param("engine", "desktop")
        .with_param("account", "Work")
        .with_param("email", "zoe.li@example.com")
        .with_param("reason", "key");
        let read = to_phone_of(&refused, account);
        let ApiError::EngineBlocked { block } = &read else {
            panic!("{read:?}");
        };
        assert_eq!(block.account, account);
        assert_eq!(block.engine, EngineId::Desktop);
        assert_eq!(block.state, EngineStanding::NeedsAuthorization);
        assert_eq!(block.reason, Some(EngineObstacle::Key));
        assert_eq!(block.identity.as_deref(), Some("z•••@example.com"));
        let written = read.to_remote().message;
        assert!(
            !written.contains("zoe.li") && !written.contains("/home"),
            "{written}"
        );
        for (code, state) in [
            (ErrorCode::EngineSignedOut, EngineStanding::SignedOut),
            (ErrorCode::EngineSignInEnded, EngineStanding::Ended),
        ] {
            let error = cm_proto::ApiError::new(code, "x").with_param("engine", "cli");
            let block = engine_block(&error, account).unwrap();
            assert_eq!((block.engine, block.state), (EngineId::Cli, state));
            assert_eq!((block.reason, block.identity), (None, None));
        }
        assert!(engine_block(&cm_proto::ApiError::internal("x"), account).is_none());
    }

    #[test]
    fn what_keeps_an_accounts_codex_from_a_conversation_is_named_without_its_words() {
        let account = cm_chat_proto::InstanceId::from(uuid::Uuid::from_bytes([7; 16]));
        for (code, problem) in [
            (ErrorCode::CodexNotInstalled, CodexProblem::NotInstalled),
            (ErrorCode::CodexSignedOut, CodexProblem::SignedOut),
            (ErrorCode::CodexSettingsBroken, CodexProblem::SettingsBroken),
            (ErrorCode::CodexServerFailed, CodexProblem::ServerFailed),
        ] {
            let error = cm_proto::ApiError::new(code, "in /home/me/.codex")
                .with_param("reason", "/home/me/.codex/config.toml:3: expected `=`");
            let block = CodexBlock {
                account,
                problem,
                server: None,
            };
            let told = ApiError::CodexBlocked { block };
            // Its past is read through it too.
            assert_eq!(to_phone_of(&error, account), told, "{code:?}");
            assert_eq!(to_phone_of_a_read(&error, account), told, "{code:?}");
            let written = told.to_remote().message;
            assert!(!written.contains("/home"), "{written}");
        }
        let in_two_ways = |name: &str| {
            let error = cm_proto::ApiError::new(ErrorCode::CodexSettingsBroken, "x")
                .with_param("server", name);
            codex_block(&error, account).unwrap().server
        };
        assert_eq!(in_two_ways("tools").as_deref(), Some("tools"));
        let long = in_two_ways(&"x".repeat(2 * SERVER_NAME_BYTES));
        assert_eq!(long.unwrap().len(), SERVER_NAME_BYTES);
    }

    #[test]
    fn whom_an_account_does_not_have_is_named() {
        let account = cm_chat_proto::InstanceId::from(uuid::Uuid::from_bytes([7; 16]));
        let codex = cm_proto::provider::missing(Provider::Codex);
        let ApiError::CodexBlocked { block } = to_phone_of(&codex, account) else {
            panic!("{codex:?}");
        };
        assert_eq!(block.problem, CodexProblem::NotInstalled);
        let claude = cm_proto::provider::missing(Provider::Claude);
        assert_eq!(
            to_phone_of(&claude, account),
            ApiError::Invalid {
                field: "provider".to_owned()
            }
        );
    }

    #[test]
    fn a_conversation_codex_would_not_open_says_why() {
        let account = cm_chat_proto::InstanceId::from(uuid::Uuid::from_bytes([7; 16]));
        let in_terminal = cm_proto::ApiError::new(ErrorCode::ConversationInUse, "it runs")
            .with_param("place", "terminal");
        let put_away = cm_proto::ApiError::new(ErrorCode::CodexConversationArchived, "x");
        let missing = cm_proto::ApiError::new(ErrorCode::CodexConversationMissing, "x");
        for (error, told) in [
            (
                in_terminal,
                ApiError::ChatOpen {
                    place: OpenPlace::Terminal,
                    account: None,
                },
            ),
            (put_away, ApiError::ChatArchived),
            (
                missing,
                ApiError::NotFound {
                    what: Missing::Conversation,
                },
            ),
        ] {
            assert_eq!(to_phone_of(&error, account), told);
            assert_eq!(to_phone_of_a_read(&error, account), told);
        }
    }
}
