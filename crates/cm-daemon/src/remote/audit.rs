//! The audit log of phone remote control: pairings asked for, allowed, refused and timed out;
//! removals and voiding; sessions; and, from the remote methods, every action that changes
//! something. Kinds and ids only, never content.

use cm_model::InstanceId;
use cm_proto::{RemoteAction, RemoteActivity, RemoteOutcome};
use cm_store::RemoteAuditRecord;
use jiff::Timestamp;

use super::secrets::PhoneId;

/// What this package records; the remote methods add the [`RemoteAction`]s of their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Entry {
    PairingRequested,
    Paired,
    PairingRefused,
    PairingExpired,
    /// Two phones used the same QR code.
    PairingConflict,
    /// The phone that asked gave its request up.
    PairingWithdrawn,
    SessionStarted,
    SessionEnded,
    /// Removed here, or because the server no longer lists it.
    Removed,
    /// A pairing that was never confirmed by a first session.
    Unconfirmed,
    /// Every pairing ended at once: a sign-out, another member, or a reset.
    Voided,
    /// A phone took a new push key.
    PushKeyRotated,
    /// The app showed a new pairing's QR code.
    QrShown,
    /// The person at the computer let a phone use full access, or took it back.
    FullAccessGranted,
    FullAccessRevoked,
    /// A local client other than the app's windows asked to change phone remote control (the
    /// switch, pairing and the QR code, a phone's name and switches, removing or signing out a
    /// phone, a notice), or a connection other than the one that showed the QR code asked to
    /// allow its pairing, and was refused.
    LocalRefused,
    /// The system verified the person before a QR code was shown, phone remote control was
    /// turned on or a phone's switch was turned on.
    PresenceVerified,
    /// This computer had nothing to verify with, so the app's own confirmation alone allowed
    /// what is recorded next.
    PresenceUnavailable,
    /// The person closed the system's verification; nothing changed.
    PresenceCancelled,
    /// The system did not verify the person, or could not ask; nothing changed.
    PresenceFailed,
    /// Nobody answered the system's verification in time; nothing changed.
    PresenceTimedOut,
    /// Too many verifications were missed in a row, so none was shown; nothing changed.
    PresenceThrottled,
    /// The person turned phone remote control on, after the system verified them.
    TurnedOn,
    /// The person let a phone send messages, or took it back.
    SendGranted,
    SendRevoked,
    /// The person let a phone answer permission requests, or took it back.
    AnswerGranted,
    AnswerRevoked,
    /// The person let a phone start and stop accounts, or took it back.
    StartStopGranted,
    StartStopRevoked,
    /// The person let a phone use conversations' terminals, or took it back.
    TerminalGranted,
    TerminalRevoked,
    /// The database claimed more for a phone, or for the switch, than the keychain allows:
    /// something changed it around the daemon. The keychain's, lower, held.
    SwitchesMismatch,
    /// A phone that signed in to the member with this computer's QR code and never paired was
    /// removed from the member at the server.
    UnpairedSignedOut,
}

impl Entry {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::PairingRequested => "pairingRequested",
            Self::Paired => "paired",
            Self::PairingRefused => "pairingRefused",
            Self::PairingExpired => "pairingExpired",
            Self::PairingConflict => "pairingConflict",
            Self::PairingWithdrawn => "pairingWithdrawn",
            Self::SessionStarted => "sessionStarted",
            Self::SessionEnded => "sessionEnded",
            Self::Removed => "removed",
            Self::Unconfirmed => "unconfirmed",
            Self::Voided => "voided",
            Self::PushKeyRotated => "pushKeyRotated",
            Self::QrShown => "qrShown",
            Self::FullAccessGranted => "fullAccessGranted",
            Self::FullAccessRevoked => "fullAccessRevoked",
            Self::LocalRefused => "localRefused",
            Self::PresenceVerified => "presenceVerified",
            Self::PresenceUnavailable => "presenceUnavailable",
            Self::PresenceCancelled => "presenceCancelled",
            Self::PresenceFailed => "presenceFailed",
            Self::PresenceTimedOut => "presenceTimedOut",
            Self::PresenceThrottled => "presenceThrottled",
            Self::TurnedOn => "turnedOn",
            Self::SendGranted => "sendGranted",
            Self::SendRevoked => "sendRevoked",
            Self::AnswerGranted => "answerGranted",
            Self::AnswerRevoked => "answerRevoked",
            Self::StartStopGranted => "startStopGranted",
            Self::StartStopRevoked => "startStopRevoked",
            Self::TerminalGranted => "terminalGranted",
            Self::TerminalRevoked => "terminalRevoked",
            Self::SwitchesMismatch => "switchesMismatch",
            Self::UnpairedSignedOut => "unpairedSignedOut",
        }
    }

    /// How an entry the app's handlers report turned out.
    pub(crate) fn outcome(self) -> RemoteOutcome {
        match self {
            Self::LocalRefused
            | Self::PresenceCancelled
            | Self::PresenceThrottled
            | Self::SwitchesMismatch => RemoteOutcome::Refused,
            Self::PresenceFailed | Self::PresenceTimedOut => RemoteOutcome::Failed,
            _ => RemoteOutcome::Succeeded,
        }
    }
}

/// The actions `remote.activity` shows: their codes in the log, and what each is.
const ACTIONS: &[(&str, RemoteAction)] = &[
    ("paired", RemoteAction::Paired),
    ("sessionStarted", RemoteAction::SessionStarted),
    ("sessionEnded", RemoteAction::SessionEnded),
    ("send", RemoteAction::Send),
    ("stop", RemoteAction::Stop),
    ("answer", RemoteAction::Answer),
    ("setMode", RemoteAction::SetMode),
    ("fullAccess", RemoteAction::FullAccess),
    ("setModel", RemoteAction::SetModel),
    ("startChat", RemoteAction::StartChat),
    ("resumeChat", RemoteAction::ResumeChat),
    ("startAccount", RemoteAction::StartAccount),
    ("stopAccount", RemoteAction::StopAccount),
    ("crewSend", RemoteAction::CrewSend),
    ("crewStartGoal", RemoteAction::CrewStartGoal),
    ("crewAnswer", RemoteAction::CrewAnswer),
    ("crewStop", RemoteAction::CrewStop),
    ("crewPause", RemoteAction::CrewPause),
    ("crewResume", RemoteAction::CrewResume),
    ("crewHold", RemoteAction::CrewHold),
    ("crewGoal", RemoteAction::CrewGoal),
    ("crewLand", RemoteAction::CrewLand),
    ("crewMove", RemoteAction::CrewMove),
    ("crewMerge", RemoteAction::CrewMerge),
    ("crewClose", RemoteAction::CrewClose),
    ("crewProject", RemoteAction::CrewProject),
    ("crewFolder", RemoteAction::CrewFolder),
    ("crewMember", RemoteAction::CrewMember),
    ("crewRest", RemoteAction::CrewRest),
    ("crewLineup", RemoteAction::CrewLineup),
    ("renameChat", RemoteAction::RenameChat),
    ("pinChat", RemoteAction::PinChat),
    ("arrangeProjects", RemoteAction::ArrangeProjects),
    ("deleteChat", RemoteAction::DeleteChat),
    ("slashCommand", RemoteAction::SlashCommand),
    ("setEffort", RemoteAction::SetEffort),
    ("setting", RemoteAction::Setting),
    ("stopTask", RemoteAction::StopTask),
    ("branch", RemoteAction::Branch),
    ("endChat", RemoteAction::EndChat),
    ("worktree", RemoteAction::Worktree),
    ("subSession", RemoteAction::SubSession),
    ("crewAsk", RemoteAction::CrewAsk),
    ("crewReview", RemoteAction::CrewReview),
    ("crewFork", RemoteAction::CrewFork),
    ("crewBatch", RemoteAction::CrewBatch),
    ("crewHandIn", RemoteAction::CrewHandIn),
    ("crewWatch", RemoteAction::CrewWatch),
    ("crewJob", RemoteAction::CrewJob),
    ("crewApprove", RemoteAction::CrewApprove),
    ("crewWorktree", RemoteAction::CrewWorktree),
    ("crewAgent", RemoteAction::CrewAgent),
    ("crewApproveAlways", RemoteAction::CrewApproveAlways),
    ("crewDashboard", RemoteAction::CrewDashboard),
    ("terminalOpen", RemoteAction::TerminalOpen),
    ("terminalClose", RemoteAction::TerminalClose),
    ("terminalKeys", RemoteAction::TerminalKeys),
    ("terminalSend", RemoteAction::TerminalSend),
    ("terminalInterrupt", RemoteAction::TerminalInterrupt),
    ("crewBoardPost", RemoteAction::CrewBoardPost),
    ("crewBoardSettle", RemoteAction::CrewBoardSettle),
    ("crewBoardWake", RemoteAction::CrewBoardWake),
];

/// The codes of [`ACTIONS`], to read from the log.
pub(crate) const SHOWN: [&str; ACTIONS.len()] = codes();

const fn codes<const N: usize>() -> [&'static str; N] {
    let mut codes = [""; N];
    let mut at = 0;
    while at < N {
        codes[at] = ACTIONS[at].0;
        at += 1;
    }
    codes
}

pub(crate) fn record(
    entry: Entry,
    phone: Option<PhoneId>,
    outcome: RemoteOutcome,
) -> RemoteAuditRecord {
    RemoteAuditRecord {
        at: Timestamp::now(),
        phone: phone.map(|phone| phone.to_string()),
        action: entry.code().to_owned(),
        instance: None,
        conversation: None,
        outcome: outcome_code(outcome).to_owned(),
        amount: None,
    }
}

/// One of a phone's own actions (`super::api::gate::Action`), in `instance`'s conversation
/// `conversation`.
pub(crate) fn action(
    code: &str,
    phone: PhoneId,
    instance: Option<cm_chat_proto::InstanceId>,
    conversation: Option<String>,
    outcome: RemoteOutcome,
) -> RemoteAuditRecord {
    RemoteAuditRecord {
        at: Timestamp::now(),
        phone: Some(phone.to_string()),
        action: code.to_owned(),
        instance: instance.map(|instance| instance.to_string()),
        conversation,
        outcome: outcome_code(outcome).to_owned(),
        amount: None,
    }
}

/// An entry of the log as `remote.activity` shows it; `None` for what it does not show.
pub(crate) fn activity(record: RemoteAuditRecord) -> Option<RemoteActivity> {
    let action = ACTIONS
        .iter()
        .find(|(code, _)| *code == record.action)
        .map(|(_, action)| *action)?;
    let outcome = match record.outcome.as_str() {
        "succeeded" => RemoteOutcome::Succeeded,
        "refused" => RemoteOutcome::Refused,
        _ => RemoteOutcome::Failed,
    };
    Some(RemoteActivity {
        at: record.at,
        action,
        instance: record
            .instance
            .as_deref()
            .and_then(|instance| instance.parse::<InstanceId>().ok()),
        conversation: record.conversation,
        outcome,
        amount: record
            .amount
            .map(|amount| u32::try_from(amount).unwrap_or(u32::MAX)),
    })
}

fn outcome_code(outcome: RemoteOutcome) -> &'static str {
    match outcome {
        RemoteOutcome::Succeeded => "succeeded",
        RemoteOutcome::Refused => "refused",
        RemoteOutcome::Failed => "failed",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_only_what_phones_did() {
        let phone = PhoneId::new_v4();
        let shown = activity(record(Entry::Paired, Some(phone), RemoteOutcome::Succeeded));
        assert_eq!(shown.unwrap().action, RemoteAction::Paired);
        for code in ["slashCommand", "setting", "branch", "worktree"] {
            let mut done = record(Entry::Paired, Some(phone), RemoteOutcome::Succeeded);
            done.action = code.to_owned();
            assert!(SHOWN.contains(&code) && activity(done).is_some(), "{code}");
        }
        for hidden in [Entry::Removed, Entry::Voided, Entry::PairingRequested] {
            assert!(SHOWN.iter().all(|code| *code != hidden.code()));
            assert!(activity(record(hidden, Some(phone), RemoteOutcome::Refused)).is_none());
        }
    }

    #[test]
    fn shows_every_action_it_can_name() {
        let phone = PhoneId::new_v4();
        for code in [
            "subSession",
            "crewAsk",
            "crewReview",
            "crewFork",
            "crewBatch",
            "crewHandIn",
            "crewWatch",
            "crewJob",
            "crewApprove",
            "crewWorktree",
            "crewAgent",
            "crewApproveAlways",
            "crewDashboard",
            "terminalOpen",
            "terminalClose",
            "terminalKeys",
            "terminalSend",
            "terminalInterrupt",
            "crewBoardPost",
            "crewBoardSettle",
            "crewBoardWake",
        ] {
            let mut done = record(Entry::Paired, Some(phone), RemoteOutcome::Succeeded);
            done.action = code.to_owned();
            assert!(activity(done).is_some(), "{code} is named");
            assert!(SHOWN.contains(&code), "{code} is read from the log");
        }
    }
}
