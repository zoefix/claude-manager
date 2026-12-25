//! The computer's own checks on what a phone asks, after `cm_remote`'s dispatcher has read the
//! request and checked the phone's switches against what the request alone shows. These need
//! what only the computer knows: the conversation's mode as it stands, the cards that wait and
//! what they offer, the queue, the models, and what a notification showed the phone.
//!
//! What a mode or an answer needs of the switches is `cm_remote`'s rule, shared with the phone
//! (`check_in_mode`, `check_start_mode`, `mode_needs_full_access`, `mode_needs_answer`): this
//! file only says which mode the conversation is in now, and checks what only the computer can,
//! with the switches as they are when the work runs.

use cm_chat_proto::{
    Capability, Card, CardAnswer, CardAsk, ChatAction, ChatCommand, ChatControls,
    PermissionDecision, PermissionModeId, PlanDecision, QuestionAnswer, is_slash_command,
};
use cm_model::Provider;
use cm_remote::api::{
    ApiError, Method, Missing, NOT_HOSTED, PhoneCapabilities, SeenDigest, check_in_mode,
    check_start_mode, limits, mode_needs_answer, mode_needs_full_access,
};
use sha2::{Digest, Sha256};

use super::chats::{ChatState, Checked};
use super::deferred::starting;
pub(crate) use super::given::{
    check_card, check_given, check_message, check_reader, check_slash, check_words,
};
use super::notes::Notified;

/// What a phone's action counts as in the audit log, by its code there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Send,
    Stop,
    Answer,
    SetMode,
    FullAccess,
    SetModel,
    StartChat,
    /// Took a conversation up again (`chat.resume`).
    ResumeChat,
    StartAccount,
    StopAccount,
    Unqueue,
    /// In 協作: spoke to 駕駛員 or a member.
    CrewSend,
    CrewStartGoal,
    CrewAnswer,
    CrewStop,
    CrewPause,
    CrewResume,
    /// Held a member, or let it go on.
    CrewHold,
    /// Opened, renamed or archived a goal.
    CrewGoal,
    CrewLand,
    CrewMove,
    CrewMerge,
    CrewClose,
    /// Made, changed or deleted a project, or wrote its handbook.
    CrewProject,
    /// Let an account use a folder.
    CrewFolder,
    /// Added, changed, moved or removed a member card.
    CrewMember,
    /// Had a resting worker tried again.
    CrewRest,
    /// Applied or dismissed a lineup.
    CrewLineup,
    /// In an account's list: gave a conversation a title, or took it away.
    RenameChat,
    PinChat,
    /// Moved a project, or put the projects back in order of activity.
    ArrangeProjects,
    DeleteChat,
    /// Sent a slash command.
    SlashCommand,
    /// Changed a conversation's effort.
    SetEffort,
    /// Changed fast mode, the output style, Ultracode, the sign-in, or reconnected an MCP server.
    Setting,
    /// Stopped a conversation's background task.
    StopTask,
    /// Went back in a conversation, or went on from a copy of it.
    Branch,
    /// Ended a conversation the computer ran for phones.
    EndChat,
    /// Removed a worktree.
    Worktree,
    /// Started or skipped a sub-session Claude asked for.
    SubSession,
    /// Answered or dismissed a question of 駕駛員's.
    CrewAsk,
    /// Sent a task back after its review.
    CrewReview,
    /// Had a task tried another way.
    CrewFork,
    /// Acted on several tasks at once.
    CrewBatch,
    /// Withdrew, let go of or marked a hand-in.
    CrewHandIn,
    /// Cancelled what a task waited on.
    CrewWatch,
    /// Stopped a background job of 協作.
    CrewJob,
    /// Decided on a command a member asked to run.
    CrewApprove,
    /// Removed a worktree of 協作, or cleaned up old ones.
    CrewWorktree,
    /// Changed a local agent's model or effort.
    CrewAgent,
    /// Approved a command a member asked to run, and the same one for the rest of its task.
    CrewApproveAlways,
    /// Had a project's dashboard command run sooner.
    CrewDashboard,
    /// Posted on a goal's board.
    CrewBoardPost,
    /// Decided, closed, reopened or passed up a thread of a goal's board.
    CrewBoardSettle,
    /// Woke a task to answer a thread of a goal's board.
    CrewBoardWake,
    /// Opened a conversation's terminal.
    TerminalOpen,
    /// Closed a conversation's terminal, or the computer ended it.
    TerminalClose,
    /// Pressed keys in a conversation's terminal.
    TerminalKeys,
    /// Pasted text into a conversation's terminal.
    TerminalSend,
    /// Pressed Control+C in a conversation's terminal.
    TerminalInterrupt,
}

impl Action {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::Send => "send",
            Self::Stop => "stop",
            Self::Answer => "answer",
            Self::SetMode => "setMode",
            Self::FullAccess => "fullAccess",
            Self::SetModel => "setModel",
            Self::StartChat => "startChat",
            Self::ResumeChat => "resumeChat",
            Self::StartAccount => "startAccount",
            Self::StopAccount => "stopAccount",
            Self::Unqueue => "unqueue",
            Self::CrewSend => "crewSend",
            Self::CrewStartGoal => "crewStartGoal",
            Self::CrewAnswer => "crewAnswer",
            Self::CrewStop => "crewStop",
            Self::CrewPause => "crewPause",
            Self::CrewResume => "crewResume",
            Self::CrewHold => "crewHold",
            Self::CrewGoal => "crewGoal",
            Self::CrewLand => "crewLand",
            Self::CrewMove => "crewMove",
            Self::CrewMerge => "crewMerge",
            Self::CrewClose => "crewClose",
            Self::CrewProject => "crewProject",
            Self::CrewFolder => "crewFolder",
            Self::CrewMember => "crewMember",
            Self::CrewRest => "crewRest",
            Self::CrewLineup => "crewLineup",
            Self::RenameChat => "renameChat",
            Self::PinChat => "pinChat",
            Self::ArrangeProjects => "arrangeProjects",
            Self::DeleteChat => "deleteChat",
            Self::SlashCommand => "slashCommand",
            Self::SetEffort => "setEffort",
            Self::Setting => "setting",
            Self::StopTask => "stopTask",
            Self::Branch => "branch",
            Self::EndChat => "endChat",
            Self::Worktree => "worktree",
            Self::SubSession => "subSession",
            Self::CrewAsk => "crewAsk",
            Self::CrewReview => "crewReview",
            Self::CrewFork => "crewFork",
            Self::CrewBatch => "crewBatch",
            Self::CrewHandIn => "crewHandIn",
            Self::CrewWatch => "crewWatch",
            Self::CrewJob => "crewJob",
            Self::CrewApprove => "crewApprove",
            Self::CrewWorktree => "crewWorktree",
            Self::CrewAgent => "crewAgent",
            Self::CrewApproveAlways => "crewApproveAlways",
            Self::CrewDashboard => "crewDashboard",
            Self::CrewBoardPost => "crewBoardPost",
            Self::CrewBoardSettle => "crewBoardSettle",
            Self::CrewBoardWake => "crewBoardWake",
            Self::TerminalOpen => "terminalOpen",
            Self::TerminalClose => "terminalClose",
            Self::TerminalKeys => "terminalKeys",
            Self::TerminalSend => "terminalSend",
            Self::TerminalInterrupt => "terminalInterrupt",
        }
    }

    pub(crate) fn of_command(action: &ChatAction) -> Option<Self> {
        Some(match action {
            ChatAction::Send { text, .. } if is_slash_command(text) => Self::SlashCommand,
            ChatAction::Send { .. } | ChatAction::Retry => Self::Send,
            ChatAction::Stop => Self::Stop,
            ChatAction::Answer {
                answer: CardAnswer::SubSession { .. },
                ..
            } => Self::SubSession,
            ChatAction::Answer { .. } => Self::Answer,
            ChatAction::SetMode { mode, .. } if mode_needs_full_access(*mode) => Self::FullAccess,
            ChatAction::SetMode { .. } => Self::SetMode,
            ChatAction::SetModel { .. } => Self::SetModel,
            ChatAction::SetEffort { .. } => Self::SetEffort,
            ChatAction::Unqueue { .. } => Self::Unqueue,
        })
    }
}

/// The mode to check a command against ([`mode_of`]). Not live, it may be any.
pub(crate) fn mode_now(state: Option<&ChatState>) -> PermissionModeId {
    state.map_or(PermissionModeId::Unknown, |state| mode_of(&state.controls))
}

/// The more demanding of the mode a conversation works in and one it is switching to. Not known
/// yet, it may be any.
pub(crate) fn mode_of(controls: &ChatControls) -> PermissionModeId {
    let current = controls.mode.unwrap_or(PermissionModeId::Unknown);
    match controls
        .switching
        .as_ref()
        .and_then(|switching| switching.mode)
    {
        Some(switching) if demand(switching) > demand(current) => switching,
        _ => current,
    }
}

/// How much of the phone's switches a mode asks for, as the shared rule says: full access comes
/// with the switch to answer, so it asks for more than the switch to answer alone.
fn demand(mode: PermissionModeId) -> u8 {
    if mode_needs_full_access(mode) {
        2
    } else if mode_needs_answer(mode) {
        1
    } else {
        0
    }
}

/// Where the conversation stood for the check of `command`, for the service to carry it out
/// only while it still stands so: the mode and the switch under way, and the card answered.
pub(crate) fn checked_as(state: Option<&ChatState>, command: &ChatCommand) -> Checked {
    let controls = state.map(|state| &state.controls);
    Checked {
        mode: controls.and_then(|controls| controls.mode),
        switching_to: controls
            .and_then(|controls| controls.switching.as_ref())
            .and_then(|switching| switching.mode),
        card: match &command.action {
            ChatAction::Answer { card, .. } => state
                .and_then(|state| state.waiting(card))
                .map(|waiting| waiting.card.ask.clone()),
            _ => None,
        },
    }
}

/// A conversation of 協作's, whatever mode it is in, sets others to work that run commands without
/// asking: it is commanded as one in full access.
pub(crate) fn check_crews(
    capabilities: &PhoneCapabilities,
    action: &ChatAction,
) -> Result<(), ApiError> {
    check_in_mode(action, PermissionModeId::Bypass, capabilities)
}

/// What `method` needs, against the switches as they are now rather than when it was read.
pub(crate) fn still_allowed(
    capabilities: &PhoneCapabilities,
    method: Method,
) -> Result<(), ApiError> {
    capabilities.require(method.capabilities())
}

fn invalid(field: &str) -> ApiError {
    ApiError::Invalid {
        field: field.to_owned(),
    }
}

fn unsupported(what: &str) -> ApiError {
    ApiError::Unsupported {
        what: what.to_owned(),
    }
}

/// What identifies a card's content: its id and everything it asks. A notification records it,
/// and an answer is checked against it, so that an answer never lands on another card that took
/// the same id (the bridge numbers its requests from 1 on every start).
pub(crate) fn card_digest(id: &str, card: &Card) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"cm-card v1\0");
    hash.update(id.as_bytes());
    hash.update([0]);
    hash.update(serde_json::to_vec(&card.ask).unwrap_or_default());
    hash.finalize().into()
}

/// Checks what `action` needs in the mode the conversation is in. While that is not known yet, as
/// `claude` starts, a phone whose switches may do for it is to try again shortly, rather than to
/// be given full access.
fn check_mode(
    capabilities: &PhoneCapabilities,
    state: Option<&ChatState>,
    action: &ChatAction,
) -> Result<(), ApiError> {
    check_in_mode(action, mode_now(state), capabilities).map_err(|refused| {
        let is_awaited = state.is_some_and(|state| state.controls.mode.is_none());
        let may_do = || check_in_mode(action, PermissionModeId::Default, capabilities).is_ok();
        if is_awaited && may_do() {
            starting()
        } else {
            refused
        }
    })
}

/// Checks `command` against the conversation as it stands (`None` when it is not live), the
/// phone's switches now, and what a notification showed the phone of the card it answers:
/// `notified` as this computer recorded it, `seen` as the phone says it showed it, when it does.
pub(crate) fn check_command(
    capabilities: &PhoneCapabilities,
    state: Option<&ChatState>,
    notified: Option<&Notified>,
    seen: Option<SeenDigest>,
    command: &ChatCommand,
) -> Result<(), ApiError> {
    check_mode(capabilities, state, &command.action)?;
    let live = || {
        state.ok_or(ApiError::NotFound {
            what: Missing::Conversation,
        })
    };
    match &command.action {
        ChatAction::Send { text, .. } => {
            check_message(state.map_or(Provider::Claude, |state| state.provider), text)
        }
        ChatAction::Stop => Ok(()),
        ChatAction::SetModel { model } => {
            if live()?
                .controls
                .models
                .iter()
                .any(|offered| offered.id == *model)
            {
                Ok(())
            } else {
                Err(unsupported("model"))
            }
        }
        ChatAction::SetMode { mode, .. } => {
            if *mode == PermissionModeId::Unknown || !live()?.controls.modes.contains(mode) {
                Err(unsupported("mode"))
            } else {
                Ok(())
            }
        }
        ChatAction::Answer { card, answer } => {
            let state = state.ok_or(ApiError::NotFound {
                what: Missing::Card,
            })?;
            check_answer(state, notified, seen, card, answer)
        }
        // The answer is the message's only copy: one a phone could not take back whole stays in
        // the queue.
        ChatAction::Unqueue {
            entry,
            is_back_to_box: true,
        } => {
            let queued = live()?
                .queued
                .iter()
                .find(|queued| queued.id == *entry)
                .ok_or(ApiError::NotFound {
                    what: Missing::Item,
                })?;
            if limits::withdrawal_fits(&queued.text, &queued.images) {
                Ok(())
            } else {
                Err(ApiError::TooLarge {
                    field: "text".to_owned(),
                    limit: u64::try_from(limits::MAX_BODY_BYTES).unwrap_or(u64::MAX),
                })
            }
        }
        ChatAction::Unqueue { entry, .. } => {
            if live()?.queued.iter().any(|queued| queued.id == *entry) {
                Ok(())
            } else {
                Err(ApiError::NotFound {
                    what: Missing::Item,
                })
            }
        }
        ChatAction::SetEffort { level } => {
            if live()?
                .controls
                .efforts
                .iter()
                .any(|offered| offered == level)
            {
                Ok(())
            } else {
                Err(unsupported("effort"))
            }
        }
        ChatAction::Retry => live().map(|_| ()),
    }
}

fn check_answer(
    state: &ChatState,
    notified: Option<&Notified>,
    seen: Option<SeenDigest>,
    card: &str,
    answer: &CardAnswer,
) -> Result<(), ApiError> {
    let Some(waiting) = state.waiting(card) else {
        // Answered first elsewhere, or no longer asked: the service changes nothing and says how
        // it stands, and who answered.
        if state.is_settled(card) {
            return Ok(());
        }
        return Err(ApiError::NotFound {
            what: Missing::Card,
        });
    };
    // As its engine takes answers; whether this phone may give this one, [`check_card`] told.
    let is_taken = match state.provider {
        Provider::Claude => waiting.card.ask.is_answerable_away(),
        Provider::Codex => waiting.card.ask.is_answerable_by(&[Capability::Codex]),
    };
    if !is_taken {
        return Err(unsupported("card"));
    }
    // A card this phone was notified of is answered only as it was then, however the phone
    // came to answer it; the service holds it to the card as checked here.
    if let Some(notified) = notified {
        let came_after = waiting.since.is_some_and(|since| since > notified.at);
        if came_after || card_digest(card, &waiting.card) != notified.digest {
            return Err(invalid("seen"));
        }
    }
    // An answer given on a notification lands only when that is the one this computer sent.
    if let Some(seen) = seen
        && notified.is_none_or(|notified| notified.shown != seen)
    {
        return Err(invalid("seen"));
    }
    match (&waiting.card.ask, answer) {
        (
            CardAsk::Permission { options, .. },
            CardAnswer::Permission {
                decision, option, ..
            },
        ) => {
            if *decision == PermissionDecision::Unknown {
                return Err(invalid("decision"));
            }
            match option {
                Some(_) if *decision == PermissionDecision::Deny => Err(invalid("option")),
                Some(index) if !options.iter().any(|offered| offered.index == *index) => {
                    Err(invalid("option"))
                }
                _ => Ok(()),
            }
        }
        (
            CardAsk::Question { questions, .. },
            CardAnswer::Question {
                answers,
                is_skipped,
            },
        ) => {
            // Declined whole: the session was given `skipQuestions`, and the chat contract
            // took no answers with it.
            if *is_skipped {
                return Ok(());
            }
            if answers.len() != questions.len() {
                return Err(invalid("answers"));
            }
            for (question, answer) in questions.iter().zip(answers) {
                check_question(question, answer)?;
            }
            Ok(())
        }
        (CardAsk::PlanReview { then, .. }, CardAnswer::Plan { decision }) => match decision {
            PlanDecision::Approve { then: mode } => {
                if *mode == PermissionModeId::Unknown || !then.contains(mode) {
                    Err(invalid("then"))
                } else {
                    Ok(())
                }
            }
            PlanDecision::KeepPlanning { .. } => Ok(()),
            PlanDecision::Unknown => Err(invalid("decision")),
        },
        // Start or skip: the sub-session rules check the start again as it is carried out.
        (CardAsk::SubSession { .. }, CardAnswer::SubSession { .. }) => Ok(()),
        // To the terminal, where Claude Code asks it again: any card it can answer there.
        (_, CardAnswer::Terminal) => match state.provider {
            Provider::Claude => Ok(()),
            Provider::Codex => Err(unsupported(NOT_HOSTED)),
        },
        _ => Err(invalid("answer")),
    }
}

fn check_question(
    question: &cm_chat_proto::Question,
    answer: &QuestionAnswer,
) -> Result<(), ApiError> {
    let is_offered = answer
        .labels
        .iter()
        .all(|label| question.options.iter().any(|option| option.label == *label));
    let has_other = answer
        .other
        .as_deref()
        .is_some_and(|other| !other.trim().is_empty());
    if !is_offered || (!question.is_multi && answer.labels.len() > 1) {
        return Err(invalid("labels"));
    }
    if answer.labels.is_empty() && !has_other {
        return Err(invalid("answers"));
    }
    Ok(())
}

/// Checks a new conversation's mode and model: `mode` is the one it will start in, `models`
/// those the account offers (`None` when the computer does not know them, and then only the
/// default is taken).
pub(crate) fn check_start(
    capabilities: &PhoneCapabilities,
    mode: PermissionModeId,
    model: Option<&str>,
    models: Option<&[String]>,
) -> Result<(), ApiError> {
    check_start_mode(mode, capabilities)?;
    if mode == PermissionModeId::Unknown {
        return Err(unsupported("mode"));
    }
    if let Some(model) = model {
        let is_offered = models.is_some_and(|models| models.iter().any(|offered| offered == model));
        if !is_offered {
            return Err(unsupported("model"));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "gate_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "gate_do_tests.rs"]
mod do_tests;
