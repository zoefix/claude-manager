//! What a phone hears of a conversation that runs nowhere: that nothing runs it
//! (`cannotSend: notRunning`, unless it gives a reason of its own), so that the phone says so
//! before anyone types; and whether it can take it up again (`cannotResume`, none when it can),
//! as the chat service finds it then (`chat/take_up.rs`). And of one that could not start, why:
//! which sign-in of its account waits for the person at the computer, what keeps its account's
//! Codex from it (told only to a phone that knows Codex), or what its account's Linux lacked.

use cm_chat_proto::{
    CannotResume, CannotSend, Capability, ChatEvent, ChatEventBody, ChatOpened, ChatRef,
    ChatStatus, ConversationState,
};
use cm_proto::ApiError;

use super::errors;
use crate::chat::ChatService;

/// A status that is no longer live says so to a phone, unless it already gives why it cannot
/// send.
fn say_not_running(status: &mut ChatStatus) {
    if !status.is_live && status.cannot_send.is_none() {
        status.cannot_send = Some(CannotSend::NotRunning);
    }
}

fn say_not_running_in(events: &mut [ChatEvent]) {
    for event in events {
        if let ChatEventBody::StatusChanged { status } = &mut event.body {
            say_not_running(status);
        }
    }
}

fn say_not_running_on(opened: &mut ChatOpened) {
    match opened {
        ChatOpened::Snapshot(snapshot) => say_not_running(&mut snapshot.status),
        ChatOpened::Events { events, .. } => say_not_running_in(events),
        ChatOpened::Unknown => {}
    }
}

/// Whether `status` says nothing runs the conversation and leaves why it cannot go on unsaid.
fn may_say_why(status: &ChatStatus) -> bool {
    status.cannot_send == Some(CannotSend::NotRunning) && status.cannot_resume.is_none()
}

/// Why a phone cannot take up again `chat`, which runs nowhere; none when it can.
pub(super) async fn resume_block(service: &ChatService, chat: &ChatRef) -> Option<CannotResume> {
    // 協作's own go on through it (`crew.sendGoal`, `crew.send`) alone; which those are is not
    // known while the daemon starts.
    let is_hidden = service.hidden.is_hidden(&chat.session.to_ascii_lowercase());
    if is_hidden || !service.hidden.is_told() {
        return Some(CannotResume::Unknown);
    }
    service.resume_block(chat).await
}

/// A status that runs nowhere says, besides, whether the phone can take it up again.
async fn say_whether_it_goes_on(service: &ChatService, chat: &ChatRef, status: &mut ChatStatus) {
    if may_say_why(status) {
        status.cannot_resume = resume_block(service, chat).await;
    }
}

async fn say_whether_it_goes_on_in(
    service: &ChatService,
    chat: &ChatRef,
    events: &mut [ChatEvent],
) {
    for event in events {
        if let ChatEventBody::StatusChanged { status } = &mut event.body {
            say_whether_it_goes_on(service, chat, status).await;
        }
    }
}

async fn say_whether_it_goes_on_at(service: &ChatService, chat: &ChatRef, opened: &mut ChatOpened) {
    match opened {
        ChatOpened::Snapshot(snapshot) => {
            say_whether_it_goes_on(service, &snapshot.chat, &mut snapshot.status).await;
        }
        ChatOpened::Events { events, .. } => say_whether_it_goes_on_in(service, chat, events).await,
        ChatOpened::Unknown => {}
    }
}

/// Whether one that stands so has a start that failed to tell of.
fn is_over(status: &ChatStatus) -> bool {
    !status.is_live || status.state == ConversationState::Failed
}

/// Why `chat` broke, for `failure`: what of its account's stood in the way, as far as a phone
/// given `granted` knows it.
fn say_failure(
    failure: Option<&ApiError>,
    chat: &ChatRef,
    granted: &[Capability],
    status: &mut ChatStatus,
) {
    status.cannot_start = failure.and_then(errors::cannot_start);
    status.codex_block = failure
        .and_then(|error| errors::codex_block(error, chat.instance))
        .map(Box::new);
    status.redact_for(granted);
}

/// A conversation whose program could not start says which sign-in waits for the person, what
/// keeps its account's Codex from it, or what its account's Linux lacked.
fn say_why_not_started(
    service: &ChatService,
    chat: &ChatRef,
    granted: &[Capability],
    status: &mut ChatStatus,
) {
    let is_over = is_over(status);
    status.engine_block = service
        .engine_refusal(chat)
        .filter(|_| is_over)
        .and_then(|error| errors::engine_block(&error, chat.instance))
        .map(Box::new);
    let failure = service.failure(chat).filter(|_| is_over);
    say_failure(failure.as_ref(), chat, granted, status);
}

fn say_why_not_started_in(
    service: &ChatService,
    chat: &ChatRef,
    granted: &[Capability],
    events: &mut [ChatEvent],
) {
    for event in events {
        if let ChatEventBody::StatusChanged { status } = &mut event.body {
            say_why_not_started(service, chat, granted, status);
        }
    }
}

/// All of it, for what a phone given `granted` is given on opening a conversation.
pub(super) async fn say_on(
    service: &ChatService,
    chat: &ChatRef,
    granted: &[Capability],
    opened: &mut ChatOpened,
) {
    say_not_running_on(opened);
    say_whether_it_goes_on_at(service, chat, opened).await;
    match opened {
        ChatOpened::Snapshot(snapshot) => {
            let chat = snapshot.chat.clone();
            say_why_not_started(service, &chat, granted, &mut snapshot.status);
        }
        ChatOpened::Events { events, .. } => {
            say_why_not_started_in(service, chat, granted, events);
        }
        ChatOpened::Unknown => {}
    }
}

/// All of it, for a batch of a conversation's events.
pub(super) async fn say_in(
    service: &ChatService,
    chat: &ChatRef,
    granted: &[Capability],
    events: &mut [ChatEvent],
) {
    say_not_running_in(events);
    say_whether_it_goes_on_in(service, chat, events).await;
    say_why_not_started_in(service, chat, granted, events);
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::{CannotStart, CodexProblem, ConversationState, Timestamp};
    use cm_proto::ErrorCode;

    use super::*;

    fn status(is_live: bool, cannot_send: Option<CannotSend>) -> ChatStatus {
        ChatStatus {
            state: ConversationState::Finished,
            need: None,
            is_live,
            turn_started_at: None,
            turn_tokens: 0,
            cannot_send,
            cannot_resume: None,
            is_unseen: false,
            engine_block: None,
            cannot_start: None,
            codex_block: None,
        }
    }

    #[test]
    fn a_phone_hears_that_nothing_runs_a_conversation_no_longer_live() {
        let mut ended = status(false, None);
        say_not_running(&mut ended);
        assert_eq!(ended.cannot_send, Some(CannotSend::NotRunning));
        let mut elsewhere = status(false, Some(CannotSend::InUse));
        say_not_running(&mut elsewhere);
        assert_eq!(
            elsewhere.cannot_send,
            Some(CannotSend::InUse),
            "its own reason"
        );
        let mut live = status(true, None);
        say_not_running(&mut live);
        assert_eq!(live.cannot_send, None);
        let mut events = vec![ChatEvent {
            seq: 3,
            at: Timestamp::UNIX_EPOCH,
            body: ChatEventBody::StatusChanged {
                status: status(false, None),
            },
        }];
        say_not_running_in(&mut events);
        assert!(matches!(
            &events[0].body,
            ChatEventBody::StatusChanged { status } if status.cannot_send == Some(CannotSend::NotRunning)
        ));
    }

    #[test]
    fn only_a_conversation_that_runs_nowhere_says_whether_it_goes_on() {
        assert!(may_say_why(&status(false, Some(CannotSend::NotRunning))));
        assert!(
            !may_say_why(&status(false, Some(CannotSend::InUse))),
            "in use says so"
        );
        assert!(!may_say_why(&status(true, None)));
        let mut said = status(false, Some(CannotSend::NotRunning));
        said.cannot_resume = Some(cm_chat_proto::CannotResume::FolderGone);
        assert!(!may_say_why(&said), "said already");
    }

    #[test]
    fn what_kept_codex_from_a_conversation_is_told_to_a_phone_that_knows_codex() {
        let chat = ChatRef {
            instance: uuid::Uuid::from_bytes([7; 16]).into(),
            session: "33333333-2222-4333-8444-555555555555".into(),
        };
        let told = |failure: Option<&ApiError>, granted: &[Capability]| {
            let mut over = status(false, None);
            say_failure(failure, &chat, granted, &mut over);
            over
        };
        let signed_out = ApiError::new(ErrorCode::CodexSignedOut, "nobody is signed in");
        let blocked = told(Some(&signed_out), &[Capability::Codex]);
        let block = blocked.codex_block.unwrap();
        assert_eq!(
            (block.account, block.problem),
            (chat.instance, CodexProblem::SignedOut)
        );
        assert_eq!(told(Some(&signed_out), &[]).codex_block, None);
        let away = ApiError::new(ErrorCode::DiskMissing, "x");
        for granted in [Vec::new(), vec![Capability::Codex]] {
            let lacking = told(Some(&away), &granted);
            assert_eq!(lacking.cannot_start, Some(CannotStart::DiskMissing));
            assert_eq!(lacking.codex_block, None);
        }
        assert_eq!(told(None, &[Capability::Codex]), status(false, None));
    }
}
