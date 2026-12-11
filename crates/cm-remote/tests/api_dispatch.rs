//! The computer's dispatcher: each method needs the switches its table entry names, the phone's
//! rates hold across its sessions, and nothing reaches the computer that should not.
#![allow(clippy::unwrap_used)]

mod api_support;

use std::time::Instant;

use api_support::{FakeComputer, chat, chat_json, command, from_json, sound_requests, start};
use cm_chat_proto::{ChatEventBatch, ChatRef, OpenChat};
use cm_remote::api::{
    ApiError, ApiEvent, ApiResponse, BusyReason, Dispatcher, ListFolders, Method, Missing,
    PhoneCapabilities, PhoneCapability, RateLimits, SessionEvent, StreamKind,
};
use cm_remote::{ErrorCode, Event, Message, Request, RequestId};
use pretty_assertions::assert_eq;
use serde_json::json;
use zeroize::Zeroizing;

fn wire(request: &cm_remote::api::ApiRequest) -> Request {
    Request {
        id: RequestId(1),
        method: request.method().name().to_owned(),
        body: request.encode().unwrap(),
    }
}

fn answer(
    dispatcher: &mut Dispatcher,
    computer: &mut FakeComputer,
    limits: &mut RateLimits,
    request: &Request,
) -> Result<ApiResponse, ApiError> {
    let method = Method::from_name(&request.method);
    match dispatcher.handle(computer, limits, request, Instant::now()) {
        Ok(body) => Ok(ApiResponse::decode(method.unwrap(), &body).unwrap()),
        Err(error) => Err(ApiError::from_remote(&error)),
    }
}

fn handle(
    capabilities: PhoneCapabilities,
    request: &cm_remote::api::ApiRequest,
) -> (Result<ApiResponse, ApiError>, FakeComputer) {
    let mut dispatcher = Dispatcher::new(capabilities);
    let mut computer = FakeComputer::default();
    let result = answer(
        &mut dispatcher,
        &mut computer,
        &mut RateLimits::new(),
        &wire(request),
    );
    (result, computer)
}

fn chat_numbered(number: usize) -> ChatRef {
    ChatRef {
        session: format!("33333333-2222-4333-8444-55555555555{number}"),
        ..chat()
    }
}

#[test]
fn every_method_needs_exactly_the_switches_it_declares() {
    let requests = sound_requests();
    let methods: Vec<Method> = requests.iter().map(|request| request.method()).collect();
    assert_eq!(methods, Method::ALL);
    for request in &requests {
        let needed = request.capabilities();
        let (with_all, _) = handle(PhoneCapabilities::all(), request);
        assert!(
            !matches!(with_all, Err(ApiError::NotAllowed { .. })),
            "{:?}: {with_all:?}",
            request.method()
        );
        let (with_needed, _) = handle(PhoneCapabilities::of(&needed), request);
        assert!(!matches!(with_needed, Err(ApiError::NotAllowed { .. })));
        for capability in &needed {
            let lacking = PhoneCapabilities::all().without(*capability);
            let (result, computer) = handle(lacking, request);
            assert_eq!(
                result,
                Err(ApiError::NotAllowed {
                    capability: *capability
                }),
                "{:?}",
                request.method()
            );
            assert!(computer.calls.is_empty(), "the computer was asked");
        }
    }
}

/// Sending needs view as well: a phone acts only on what it may see.
#[test]
fn methods_declare_the_switches_of_the_design() {
    use PhoneCapability::{Send, StartStop, View};
    let expected: [(Method, &[PhoneCapability]); 28] = [
        (Method::GetComputer, &[]),
        (Method::WatchComputer, &[View]),
        (Method::StartAccount, &[View, Send, StartStop]),
        (Method::ListFolders, &[View, Send]),
        (Method::ListChats, &[View]),
        (Method::OpenChat, &[View]),
        (Method::CloseChat, &[]),
        (Method::ChatItems, &[View]),
        (Method::ItemText, &[View]),
        (Method::ChatImage, &[View]),
        (Method::Command, &[]),
        (Method::StartChat, &[View, Send]),
        (Method::BeginImage, &[View, Send]),
        (Method::ImagePart, &[View, Send]),
        (Method::FinishImage, &[View, Send]),
        (Method::CancelImage, &[]),
        (Method::SetVisible, &[]),
        (Method::SetNotifications, &[]),
        (Method::Forget, &[]),
        (Method::AccountOptions, &[View, Send]),
        (Method::MarkSeen, &[View]),
        (Method::AccountsOverview, &[View]),
        (Method::WatchAccounts, &[View]),
        (Method::UnwatchAccounts, &[]),
        (Method::AccountDetail, &[View]),
        (Method::StopAccount, &[View, Send, StartStop]),
        (Method::AccountAvatar, &[View]),
        (Method::ResumeChat, &[View, Send]),
    ];
    for (method, capabilities) in expected {
        assert_eq!(method.capabilities(), capabilities, "{method:?}");
    }
    // 協作's, the list's, what the second phone version added to a conversation and the
    // terminal's are in the table of `api_capabilities.rs`, by kind.
    let others = Method::ALL
        .iter()
        .filter(|method| expected.iter().all(|(known, _)| known != *method));
    for method in others {
        let name = method.name();
        assert!(
            name.starts_with("crew.")
                || name.starts_with("list.")
                || name.starts_with("worktree.")
                || name.starts_with("chatTerminal.")
                || api_support::chat::body(*method).is_some(),
            "{method:?}"
        );
    }
}

#[test]
fn each_action_of_a_command_needs_its_own_switch() {
    use PhoneCapability::{Answer, FullAccess, Send, View};
    let cases: [(serde_json::Value, &[PhoneCapability]); 11] = [
        (json!({ "kind": "send", "text": "hi" }), &[View, Send]),
        (json!({ "kind": "stop" }), &[View, Send]),
        (
            json!({ "kind": "setModel", "model": "opus" }),
            &[View, Send],
        ),
        (json!({ "kind": "setMode", "mode": "plan" }), &[View, Send]),
        (
            json!({ "kind": "setMode", "mode": "acceptEdits" }),
            &[View, Send, Answer],
        ),
        (
            json!({ "kind": "setMode", "mode": "auto" }),
            &[View, Send, Answer, FullAccess],
        ),
        (
            json!({ "kind": "setMode", "mode": "bypass", "confirmDangerous": true }),
            &[View, Send, Answer, FullAccess],
        ),
        (
            json!({ "kind": "answer", "card": "c", "answer": { "kind": "permission", "decision": "deny", "note": "no" } }),
            &[View, Answer],
        ),
        (
            json!({ "kind": "answer", "card": "c", "answer": { "kind": "question", "answers": [{ "labels": ["A"] }] } }),
            &[View, Answer],
        ),
        (
            json!({ "kind": "answer", "card": "c", "answer": { "kind": "plan", "decision": { "kind": "approve", "then": "acceptEdits" } } }),
            &[View, Answer],
        ),
        (
            json!({ "kind": "answer", "card": "c", "answer": { "kind": "plan", "decision": { "kind": "approve", "then": "auto" } } }),
            &[View, Answer, FullAccess],
        ),
    ];
    for (action, needed) in cases {
        let request = cm_remote::api::ApiRequest::Command(command(action.clone()).into());
        assert_eq!(request.capabilities(), needed, "{action}");
        let (allowed, computer) = handle(PhoneCapabilities::of(needed), &request);
        assert!(allowed.is_ok(), "{action}: {allowed:?}");
        assert_eq!(computer.commands.len(), 1);
    }
}

#[test]
fn full_access_is_off_for_a_new_phone_in_a_conversation_and_at_its_start() {
    let bypass = command(json!({ "kind": "setMode", "mode": "bypass", "confirmDangerous": true }));
    let refused = Err(ApiError::NotAllowed {
        capability: PhoneCapability::FullAccess,
    });
    let request = cm_remote::api::ApiRequest::Command(bypass.into());
    assert_eq!(handle(PhoneCapabilities::default(), &request).0, refused);
    let start_in_bypass = cm_remote::api::ApiRequest::StartChat(start(Some("bypass"), true));
    assert_eq!(
        handle(PhoneCapabilities::default(), &start_in_bypass).0,
        refused
    );
    let with_switch = PhoneCapabilities::default().with(PhoneCapability::FullAccess);
    assert!(handle(with_switch, &start_in_bypass).0.is_ok());
}

#[test]
fn what_the_computer_is_never_asked_for_is_refused_first() {
    let mut dispatcher = Dispatcher::new(PhoneCapabilities::all());
    let mut computer = FakeComputer::default();
    let mut limits = RateLimits::new();
    let unknown = Request {
        id: RequestId(1),
        method: "terminal.attach".to_owned(),
        body: Zeroizing::new(b"{}".to_vec()),
    };
    let error = dispatcher
        .handle(&mut computer, &mut limits, &unknown, Instant::now())
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::UnknownMethod);
    let huge = Request {
        method: "chat.list".to_owned(),
        body: Zeroizing::new(vec![b' '; cm_remote::api::limits::MAX_BODY_BYTES + 1]),
        ..unknown.clone()
    };
    assert_eq!(
        answer(&mut dispatcher, &mut computer, &mut limits, &huge),
        Err(ApiError::TooLarge {
            field: "body".to_owned(),
            limit: 262_144
        })
    );
    let rewind = cm_remote::api::ApiRequest::Command(
        from_json::<cm_chat_proto::ChatCommand>(json!({
            "chat": chat_json(), "key": "k", "action": { "kind": "send", "text": "/rewind" },
        }))
        .into(),
    );
    assert_eq!(
        answer(&mut dispatcher, &mut computer, &mut limits, &wire(&rewind)),
        Err(ApiError::Unsupported {
            what: "slashCommand".to_owned()
        })
    );
    assert!(computer.calls.is_empty());
}

#[test]
fn a_phones_rates_hold_across_its_sessions() {
    let mut limits = RateLimits::new();
    let mut computer = FakeComputer::default();
    let request = wire(&cm_remote::api::ApiRequest::StartChat(start(None, false)));
    for _ in 0..10 {
        let mut session = Dispatcher::new(PhoneCapabilities::default());
        assert!(answer(&mut session, &mut computer, &mut limits, &request).is_ok());
    }
    let mut next_session = Dispatcher::new(PhoneCapabilities::default());
    let refused = answer(&mut next_session, &mut computer, &mut limits, &request);
    assert!(matches!(refused, Err(ApiError::RateLimited { .. })));
    let other = wire(&cm_remote::api::ApiRequest::ListFolders(ListFolders {
        account: chat().instance,
    }));
    assert!(answer(&mut next_session, &mut computer, &mut limits, &other).is_ok());
}

#[test]
fn the_description_lists_every_method_and_this_phones_switches() {
    let request = &sound_requests()[0];
    let (result, _) = handle(PhoneCapabilities::default(), request);
    let Ok(ApiResponse::GetComputer(info)) = result else {
        panic!("expected the description, got {result:?}");
    };
    // A method of a feature only to a phone given it.
    assert!(Method::ALL.iter().all(|method| {
        info.serves(*method) == method.feature().is_none_or(|feature| info.has(feature))
    }));
    assert_eq!(info.capabilities, PhoneCapabilities::default());
}

#[test]
fn a_session_follows_at_most_eight_conversations() {
    let mut dispatcher = Dispatcher::new(PhoneCapabilities::default());
    let mut computer = FakeComputer::default();
    let mut limits = RateLimits::new();
    let mut open = |dispatcher: &mut Dispatcher, chat: ChatRef| {
        let request = cm_remote::api::ApiRequest::OpenChat(OpenChat {
            chat,
            epoch: None,
            after: None,
        });
        answer(dispatcher, &mut computer, &mut limits, &wire(&request))
    };
    let mut subscriptions = Vec::new();
    for number in 0..8 {
        let Ok(ApiResponse::OpenChat(watch)) = open(&mut dispatcher, chat_numbered(number)) else {
            panic!("expected the conversation to open");
        };
        subscriptions.push(watch.subscription);
    }
    assert_eq!(subscriptions, (1..=8).collect::<Vec<u64>>());
    assert_eq!(
        open(&mut dispatcher, chat_numbered(8)),
        Err(ApiError::Busy {
            reason: BusyReason::Subscriptions
        })
    );
    let Ok(ApiResponse::OpenChat(again)) = open(&mut dispatcher, chat_numbered(3)) else {
        panic!("an open conversation opens again");
    };
    assert_eq!(again.subscription, 4);
}

#[test]
fn taking_view_away_stops_every_stream_at_once() {
    let mut dispatcher = Dispatcher::new(PhoneCapabilities::default());
    let mut computer = FakeComputer::default();
    let mut limits = RateLimits::new();
    for request in [&sound_requests()[1], &sound_requests()[5]] {
        assert!(answer(&mut dispatcher, &mut computer, &mut limits, &wire(request)).is_ok());
    }
    let revoked = dispatcher
        .set_capabilities(PhoneCapabilities::default().without(PhoneCapability::View))
        .unwrap();
    assert_eq!(revoked.closed, [chat()]);
    let Message::Event(Event {
        subscription,
        sequence,
        body,
    }) = revoked.event
    else {
        panic!("expected a session event");
    };
    assert_eq!(
        (subscription, sequence),
        (cm_remote::api::SESSION_STREAM, 1)
    );
    assert!(matches!(
        ApiEvent::decode(StreamKind::Session, &body).unwrap(),
        ApiEvent::Session(SessionEvent::CapabilitiesChanged { .. })
    ));
    let batch: ChatEventBatch =
        from_json(json!({ "chat": chat_json(), "epoch": "e1", "next": 5, "events": [] }));
    assert!(
        dispatcher
            .streams()
            .chat_events(&batch, 0)
            .unwrap()
            .is_none()
    );
    let list = wire(&sound_requests()[4]);
    assert_eq!(
        answer(&mut dispatcher, &mut computer, &mut limits, &list),
        Err(ApiError::NotAllowed {
            capability: PhoneCapability::View
        })
    );
}

#[test]
fn the_computers_refusals_reach_the_phone_typed() {
    let mut elsewhere = start(None, false);
    elsewhere.folder = "f9".to_owned();
    let request = cm_remote::api::ApiRequest::StartChat(elsewhere);
    assert_eq!(
        handle(PhoneCapabilities::default(), &request).0,
        Err(ApiError::NotFound {
            what: Missing::Folder
        })
    );
}
