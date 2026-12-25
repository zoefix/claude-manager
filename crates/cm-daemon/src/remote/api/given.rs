//! What a session of the second contract version (`remote.md`, 第二期契約) asks of a
//! conversation that only the computer checks as the work runs: what its `computer.get` was
//! given, read again, and the slash commands that would leave the conversation waiting in the
//! computer's terminal.

use cm_chat_proto::{Capability, CardAnswer, CardAsk, ChatAction, PlanDecision, is_slash_command};
use cm_model::Provider;
use cm_remote::api::{ApiError, BusyReason, Granted, PhoneFeature, SlashRoute};

use super::slash;
use super::whose::knows_codex;

/// What `unsupported` names for a slash command that opens a screen of Claude Code's in the
/// computer's terminal.
pub(crate) const TERMINAL_MENU: &str = "terminalMenu";

fn unsupported(what: &str) -> ApiError {
    ApiError::Unsupported {
        what: what.to_owned(),
    }
}

/// What of `action` this session's `computer.get` must have given, read again as the work runs:
/// the dispatcher read the request with what was given then. Taking a waiting message out for
/// good (`unqueueDrop`) only the computer checks.
pub(crate) fn check_given(given: &Granted, action: &ChatAction) -> Result<(), ApiError> {
    if is_to_terminal(action) && !given.has_feature(PhoneFeature::ChatTerminal) {
        return Err(unsupported("terminal"));
    }
    let needed = match action {
        ChatAction::Send { text, .. } if is_slash_command(text) => Some(Capability::SlashCommands),
        ChatAction::SetEffort { .. } => Some(Capability::Effort),
        ChatAction::Retry => Some(Capability::Retry),
        ChatAction::Unqueue {
            is_back_to_box: false,
            ..
        } => Some(Capability::UnqueueDrop),
        ChatAction::Answer {
            answer: CardAnswer::Question {
                is_skipped: true, ..
            },
            ..
        } => Some(Capability::SkipQuestions),
        ChatAction::Answer {
            answer: CardAnswer::SubSession { .. },
            ..
        } => Some(Capability::SubSessions),
        ChatAction::Send { .. }
        | ChatAction::Stop
        | ChatAction::Answer { .. }
        | ChatAction::SetMode { .. }
        | ChatAction::SetModel { .. }
        | ChatAction::Unqueue { .. } => None,
    };
    match needed {
        Some(capability) if !given.has(capability) => Err(unsupported(capability_word(capability))),
        _ => Ok(()),
    }
}

/// Whether this session may answer what `ask` asks: some cards of Codex's only one given `codex`
/// can, such as those that ask for a secret ([`CardAsk::is_answerable_by`]).
pub(crate) fn check_card(given: &Granted, ask: &CardAsk) -> Result<(), ApiError> {
    let needs_codex = !ask.is_answerable_away() && ask.is_answerable_by(&[Capability::Codex]);
    if needs_codex && !knows_codex(given) {
        return Err(unsupported("card"));
    }
    Ok(())
}

/// Whether the words and pictures of whoever holds this session's phone may go to `provider`. One
/// not given `codex` told them, before the first message, that Claude is who gets those, and shows
/// no conversation to be with another. `inTerminal` tells such an app only that this is done at
/// the computer, which every one of them says of it: the conversation is in no terminal.
pub(crate) fn check_reader(given: &Granted, provider: Provider) -> Result<(), ApiError> {
    if provider.is_claude() || knows_codex(given) {
        Ok(())
    } else {
        Err(ApiError::Busy {
            reason: BusyReason::InTerminal,
        })
    }
}

/// [`check_reader`] of what `action` carries in a conversation with `provider`. A card there is
/// still answered by what it offers, and refused without a word why. What waits there stays in
/// the queue, or is dropped: back in the phone's box it could not be sent again.
pub(crate) fn check_words(
    given: &Granted,
    provider: Provider,
    action: &ChatAction,
) -> Result<(), ApiError> {
    match action {
        ChatAction::Send { .. }
        | ChatAction::Unqueue {
            is_back_to_box: true,
            ..
        } => check_reader(given, provider),
        ChatAction::Answer { answer, .. } if has_own_words(answer) => {
            check_reader(given, provider).map_err(|_| unsupported("card"))
        }
        _ => Ok(()),
    }
}

/// Whether the person wrote any of `answer` themselves.
fn has_own_words(answer: &CardAnswer) -> bool {
    let is_written = |words: &str| !words.trim().is_empty();
    match answer {
        CardAnswer::Permission { note, .. } => note.as_deref().is_some_and(is_written),
        CardAnswer::Question { answers, .. } => answers
            .iter()
            .filter_map(|answer| answer.other.as_deref())
            .any(is_written),
        CardAnswer::Plan {
            decision: PlanDecision::KeepPlanning { note },
        } => is_written(note),
        CardAnswer::Plan { .. }
        | CardAnswer::SubSession { .. }
        | CardAnswer::Terminal
        | CardAnswer::Unknown => false,
    }
}

/// Whether `action` moves a card to the terminal, which only a session given the terminal may.
pub(crate) fn is_to_terminal(action: &ChatAction) -> bool {
    matches!(
        action,
        ChatAction::Answer {
            answer: CardAnswer::Terminal,
            ..
        }
    )
}

/// How `unsupported` names a capability a session was not given, as the dispatcher does.
fn capability_word(capability: Capability) -> &'static str {
    match capability {
        Capability::SlashCommands => "slashCommands",
        Capability::Effort => "setEffort",
        Capability::Retry => "retry",
        Capability::UnqueueDrop => "unqueueDrop",
        Capability::SkipQuestions => "skipQuestions",
        Capability::SubSessions => "subSession",
        _ => "capability",
    }
}

/// A message a phone sends to a conversation with `provider`, or starts or takes one up with.
/// Codex has no screens of its own here: what is no command of the app's it takes for words.
pub(crate) fn check_message(provider: Provider, text: &str) -> Result<(), ApiError> {
    match provider {
        Provider::Claude => check_slash(text),
        Provider::Codex => Ok(()),
    }
}

/// A slash command that opens a screen of Claude Code's in the computer's terminal is refused,
/// since nothing but that terminal could go on from it.
pub(crate) fn check_slash(text: &str) -> Result<(), ApiError> {
    match slash::route_of_text(text) {
        Some(SlashRoute::Terminal) => Err(unsupported(TERMINAL_MENU)),
        _ => Ok(()),
    }
}
