//! Arbitrary bodies never panic a reader, on either side, nor the dispatcher or the client.
#![allow(clippy::unwrap_used)]

mod api_support;

use std::time::{Duration, Instant};

use api_support::{FakeComputer, chat};
use cm_chat_proto::OpenChat;
use cm_remote::api::{
    ApiError, ApiEvent, ApiRequest, ApiResponse, Call, Dispatcher, FollowCrewTask, GetComputer,
    Method, PhoneCapabilities, PhoneClient, RateLimits, StreamKind, WatchChatPanel, WatchComputer,
    WatchCrew,
};
use cm_remote::{
    ErrorCode, Event, Message, RemoteError, Request, RequestId, Response, SubscriptionId,
};
use proptest::prelude::*;
use serde_json::{Map, Value};
use zeroize::Zeroizing;

fn json_value() -> impl Strategy<Value = Value> {
    let words = prop_oneof![
        Just("kind".to_owned()),
        Just("chat".to_owned()),
        Just("action".to_owned()),
        Just("upload".to_owned()),
        Just("offset".to_owned()),
        Just("sha256".to_owned()),
        Just("mode".to_owned()),
        Just("code".to_owned()),
        Just("params".to_owned()),
        "[a-zA-Z]{0,8}",
    ];
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        any::<i64>().prop_map(Value::from),
        any::<u64>().prop_map(Value::from),
        any::<f64>().prop_map(Value::from),
        prop_oneof![
            Just("send".to_owned()),
            Just("bypass".to_owned()),
            Just("image/png".to_owned()),
            Just("u1".to_owned()),
            Just("0194e3a0-0000-7000-8000-000000000001".to_owned()),
            Just("33333333-2222-4333-8444-555555555555".to_owned()),
            any::<String>(),
        ]
        .prop_map(Value::String),
    ];
    leaf.prop_recursive(5, 64, 6, move |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..6).prop_map(Value::Array),
            prop::collection::vec((words.clone(), inner), 0..6)
                .prop_map(|fields| Value::Object(fields.into_iter().collect::<Map<_, _>>())),
        ]
    })
}

fn body() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        prop::collection::vec(any::<u8>(), 0..256),
        json_value().prop_map(|value| value.to_string().into_bytes()),
    ]
}

/// A client of this version, given all it asks for, that follows the computer (subscription 1),
/// one conversation (2), 協作 (3), a task (4), the conversation's panel (5) and its terminal (6).
fn following_client() -> PhoneClient<()> {
    let mut client = PhoneClient::new();
    let mut dispatcher = Dispatcher::new(PhoneCapabilities::all());
    let mut computer = FakeComputer::default();
    let mut limits = RateLimits::new();
    let mut ask = |client: &mut PhoneClient<()>, request: Result<(RequestId, Message), _>| {
        let (_, Message::Request(request)) = request.unwrap() else {
            panic!("expected a request");
        };
        let result = dispatcher.handle(&mut computer, &mut limits, &request, Instant::now());
        client
            .on_response(Response {
                id: request.id,
                result,
            })
            .unwrap();
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    let hello: GetComputer = serde_json::from_value(chat::hello()).unwrap();
    let request = client.call(hello, deadline, ());
    ask(&mut client, request);
    let request = client.call(WatchComputer {}, deadline, ());
    ask(&mut client, request);
    let open = OpenChat {
        chat: chat(),
        epoch: None,
        after: None,
    };
    assert_eq!(<OpenChat as Call>::METHOD, Method::OpenChat);
    let request = client.call(open, deadline, ());
    ask(&mut client, request);
    let request = client.call(WatchCrew {}, deadline, ());
    ask(&mut client, request);
    let follow = FollowCrewTask {
        task: api_support::crew::TASK.to_owned(),
    };
    let request = client.call(follow, deadline, ());
    ask(&mut client, request);
    let panel = WatchChatPanel {
        chat: api_support::chat(),
    };
    let request = client.call(panel, deadline, ());
    ask(&mut client, request);
    let terminal = cm_remote::api::OpenChatTerminal {
        chat: api_support::chat(),
        size: None,
    };
    let request = client.call(terminal, deadline, ());
    ask(&mut client, request);
    client
}

fn read_everything(body: &[u8]) {
    let granted = api_support::chat::granted();
    for method in Method::ALL {
        let _ = ApiRequest::decode(*method, body).map_err(|error| error.to_api_error());
        let _ = ApiRequest::decode_granted(*method, body, &granted)
            .map_err(|error| error.to_api_error());
        let _ = ApiResponse::decode(*method, body);
    }
    for kind in [
        StreamKind::Session,
        StreamKind::Computer,
        StreamKind::Chat,
        StreamKind::Accounts,
        StreamKind::Crew,
        StreamKind::CrewTask,
        StreamKind::List,
        StreamKind::Panel,
        StreamKind::ChatTerminal,
    ] {
        let _ = ApiEvent::decode(kind, body);
    }
}

proptest! {
    #[test]
    fn arbitrary_bodies_never_panic_a_reader(body in body()) {
        read_everything(&body);
    }

    #[test]
    fn arbitrary_errors_never_panic_the_phone(code in 1u16.., message in ".{0,64}", value in json_value()) {
        let _ = ApiError::from_remote(&RemoteError { code: ErrorCode::Other(code), message });
        let _ = ApiError::from_remote(&RemoteError { code: ErrorCode::Busy, message: value.to_string() });
    }

    #[test]
    fn arbitrary_requests_never_panic_the_dispatcher(
        method in prop_oneof![
            prop::sample::select(Method::ALL.to_vec()).prop_map(|method| method.name().to_owned()),
            "[a-z.]{0,16}",
        ],
        body in body(),
    ) {
        let mut dispatcher = Dispatcher::new(PhoneCapabilities::all());
        let mut computer = FakeComputer::default();
        let mut limits = RateLimits::new();
        let hello = Request {
            id: RequestId(1),
            method: Method::GetComputer.name().to_owned(),
            body: Zeroizing::new(chat::hello().to_string().into_bytes()),
        };
        prop_assert!(dispatcher.handle(&mut computer, &mut limits, &hello, Instant::now()).is_ok());
        let request = Request { id: RequestId(2), method, body: Zeroizing::new(body) };
        let _ = dispatcher.handle(&mut computer, &mut limits, &request, Instant::now());
    }

    #[test]
    fn arbitrary_events_never_panic_the_client(
        subscription in 0u64..8,
        sequence in 0u64..6,
        bodies in prop::collection::vec(body(), 1..6),
    ) {
        let mut client = following_client();
        let deadline = Instant::now() + Duration::from_secs(10);
        for (offset, body) in bodies.into_iter().enumerate() {
            let event = Event {
                subscription: SubscriptionId(subscription),
                sequence: sequence + offset as u64,
                body: Zeroizing::new(body),
            };
            let _ = client.on_event(&event, deadline);
        }
    }
}
