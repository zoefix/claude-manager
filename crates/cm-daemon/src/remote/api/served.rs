//! What this computer serves of the phone's second and third contract versions (remote.md,
//! 第二期契約 and 第三期契約), in one place: the methods it does not serve yet, which
//! `computer.get` leaves out and which answer `unsupported{notYet}`, and the chat capabilities and
//! features it gives a phone that asks.
//!
//! The part that serves a group takes its methods out of `NOT_YET` and adds what it gives to
//! `CAPABILITIES` or `FEATURES`, keeping the comment lines, so that parts done apart merge
//! cleanly.

use cm_chat_proto::Capability;
use cm_remote::api::{ApiError, Method, NOT_YET as NOT_YET_WORD, PhoneFeature};

const NOT_YET: &[Method] = &[
    // Seeing a conversation whole (P1).
    // Doing more in a conversation (P2).
    // 協作 (P4): served.
    // 協作 of the third version (Q4): served.
    // A conversation's terminal (Q1): served.
];

/// The chat contract's capabilities beyond version 1 this computer gives a phone that asks.
pub(crate) const CAPABILITIES: &[Capability] = &[
    // Seeing a conversation whole (P1): `FullItems`.
    Capability::FullItems,
    // Doing more in a conversation (P2): `SlashCommands`, `SkipQuestions`, `Retry`,
    // `UnqueueDrop`, `Effort`, `WorktreeStart`.
    Capability::SlashCommands,
    Capability::SkipQuestions,
    Capability::Retry,
    Capability::UnqueueDrop,
    Capability::Effort,
    Capability::WorktreeStart,
    // Sub-sessions (P3): `SubSessions`.
    Capability::SubSessions,
];

/// The features of `computer.get` this computer gives a phone that asks.
pub(crate) const FEATURES: &[PhoneFeature] = &[
    // 協作 (P4): `Crew2`.
    PhoneFeature::Crew2,
    // 協作 of the third version (Q4): `Crew3`.
    PhoneFeature::Crew3,
    // 協作's board (`docs/crew-board.md`): `Crew4`.
    PhoneFeature::Crew4,
    // A conversation's terminal (Q1): `ChatTerminal`.
    PhoneFeature::ChatTerminal,
    // The terminal following the phone's width: `ChatTerminalFit`.
    PhoneFeature::ChatTerminalFit,
    // An account's Codex: `Codex`.
    PhoneFeature::Codex,
];

pub(crate) fn serves(method: Method) -> bool {
    !NOT_YET.contains(&method)
}

/// The answer to a method this computer does not serve yet.
pub(crate) fn not_yet() -> ApiError {
    ApiError::Unsupported {
        what: NOT_YET_WORD.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serves_every_method_of_the_first_version_and_none_it_has_not_built() {
        for method in [
            Method::GetComputer,
            Method::Command,
            Method::StartInProject,
            Method::CrewOverview,
            Method::CrewInbox,
            Method::CleanCrewOldWorktrees,
        ] {
            assert!(serves(method), "{method:?}");
        }
        for method in [
            Method::ChatSetting,
            Method::StopChatTask,
            Method::ChatFiles,
            Method::BranchChat,
            Method::EndChat,
            Method::ListWorktrees,
            Method::WorktreeStatus,
            Method::RemoveWorktree,
        ] {
            assert!(serves(method), "{method:?}");
        }
        assert!(
            CAPABILITIES
                .iter()
                .all(|capability| Capability::PHONE.contains(capability))
        );
    }

    /// A feature of the third version is given exactly when all of its methods are served, so
    /// that no phone is told of one it cannot use.
    #[test]
    fn gives_a_feature_of_the_third_version_with_all_of_its_methods() {
        let terminal: Vec<Method> = Method::ALL
            .iter()
            .copied()
            .filter(|method| method.name().starts_with("chatTerminal."))
            .collect();
        assert_eq!(terminal.len(), 7);
        for method in terminal {
            let feature = method.feature().unwrap_or(PhoneFeature::ChatTerminal);
            assert_eq!(serves(method), FEATURES.contains(&feature), "{method:?}");
        }
        assert!(
            !FEATURES.contains(&PhoneFeature::ChatTerminalFit)
                || FEATURES.contains(&PhoneFeature::ChatTerminal),
            "fitting comes only with the terminal"
        );
        let is_given = FEATURES.contains(&PhoneFeature::Crew3);
        for method in [
            Method::CrewHandover,
            Method::CrewFlow,
            Method::CrewDashboard,
            Method::CrewDecisions,
        ] {
            assert_eq!(serves(method), is_given, "{method:?}");
        }
        let is_given = FEATURES.contains(&PhoneFeature::Crew4);
        for method in [
            Method::CrewBoard,
            Method::CrewThread,
            Method::PostCrewBoard,
            Method::SettleCrewThread,
            Method::WakeCrewThread,
        ] {
            assert_eq!(serves(method), is_given, "{method:?}");
        }
        assert_eq!(
            not_yet(),
            ApiError::Unsupported {
                what: "notYet".to_owned()
            }
        );
    }
}
