use cm_chat_proto::{
    CardAsk, CardWords, ChatControls, ChatStatus, ConversationState, PermissionModeId, Timestamp,
};

use super::*;
use crate::chat::current::{QueuedWhole as Whole, WaitingCard as Waiting};

fn status(state: ConversationState) -> ChatStatus {
    ChatStatus {
        state,
        need: None,
        is_live: true,
        turn_started_at: None,
        turn_tokens: 0,
        cannot_send: None,
        cannot_resume: None,
        is_unseen: false,
        engine_block: None,
        cannot_start: None,
        codex_block: None,
    }
}

#[test]
fn where_a_conversation_stands_reads_as_the_checks_take_it() {
    let ask = CardAsk::Question {
        questions: Vec::new(),
        is_in_passing: false,
    };
    let asks = CardWords {
        code: Some("codex_card_asks".into()),
        params: std::collections::BTreeMap::new(),
        text: "子代理问：".into(),
        place: None,
    };
    let now = ChatNow {
        chat: ChatRef {
            instance: uuid::Uuid::nil().into(),
            session: "33333333-2222-4333-8444-555555555555".into(),
        },
        provider: Provider::Claude,
        title: "Fix login".into(),
        folder: "/Users/me/app".into(),
        status: status(ConversationState::NeedsAnswer),
        mode: Some(PermissionModeId::Plan),
        model: None,
        controls: ChatControls {
            mode: Some(PermissionModeId::Plan),
            ..ChatControls::default()
        },
        cards: vec![Waiting {
            card: "c1".into(),
            ask: ask.clone(),
            words: vec![asks.clone()],
            since: Timestamp::UNIX_EPOCH,
        }],
        settled: vec!["c0".into()],
        queued: vec![Whole {
            id: "q1".into(),
            text: "the whole message".into(),
            images: Vec::new(),
        }],
        last_line: Some("Done.".into()),
        is_watched: false,
    };
    let state = state_of(now);
    assert_eq!(state.folder, "/Users/me/app");
    let waiting = state.waiting("c1").expect("still waits");
    assert_eq!(waiting.card.ask, ask);
    assert_eq!(waiting.card.words, [asks]);
    assert_eq!(waiting.since, Some(Timestamp::UNIX_EPOCH));
    assert!(state.is_settled("c0") && !state.is_settled("c1"));
    assert_eq!(state.queued[0].text, "the whole message");
    assert_eq!(state.controls.mode, Some(PermissionModeId::Plan));
    assert_eq!(state.last_line.as_deref(), Some("Done."));
}

/// A push names the card the conversation is held up by, though a newer one can be answered too.
#[test]
fn a_question_asked_in_passing_is_not_the_card_a_push_names() {
    let asks = |id: &str, is_in_passing: bool| WaitingCard {
        id: id.into(),
        card: Card {
            ask: CardAsk::Question {
                questions: Vec::new(),
                is_in_passing,
            },
            state: CardState::Pending,
            words: Vec::new(),
        },
        since: None,
    };
    let mut state = ChatState {
        title: String::new(),
        provider: Provider::Claude,
        folder: String::new(),
        status: status(ConversationState::Idle),
        controls: ChatControls::default(),
        cards: vec![asks("held", false), asks("passing", true)],
        settled: Vec::new(),
        queued: Vec::new(),
        last_line: None,
    };
    let named = |state: &ChatState| state.first_card().map(|waiting| waiting.id.clone());
    assert_eq!(named(&state).as_deref(), Some("held"));
    state.cards.remove(0);
    assert_eq!(named(&state), None);
    assert!(state.waiting("passing").is_some(), "it takes an answer");
}

#[test]
fn a_phone_is_the_viewer_its_pairing_named() {
    let phone = PhoneViewer {
        phone: uuid::Uuid::from_bytes([7; 16]),
        name: "Zoe 的 iPhone".into(),
        capabilities: super::super::chats::viewer_capabilities(false),
    };
    let seen = viewer(&phone);
    assert_eq!(seen.id, phone.id());
    assert_eq!(seen.reference(), phone.reference());
    assert!(!seen.is_desktop());
    assert!(!seen.has(cm_chat_proto::Capability::FullAccess));
}
