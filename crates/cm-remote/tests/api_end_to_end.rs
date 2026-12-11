//! A phone remote-controls a fake computer through a real pair of channels: it describes the
//! computer, follows it and a conversation, catches up after a gap, uploads an image in parts,
//! sends and answers, is refused what its switches leave out, and hears the computer part.
#![allow(clippy::unwrap_used)]

mod api_support;
#[allow(dead_code)]
mod support;

use std::time::{Duration, Instant};

use api_support::{FakeComputer, chat, command, from_json, png, send};
use cm_chat_proto::{
    Capability, ChatCommandResult, ChatEventBatch, ChatHello, ChatListQuery, ImageType, OpenChat,
};
use cm_remote::api::{
    ApiError, ApiResponse, Call, CallError, ComputerEvent, Delivery, Dispatcher, GetComputer,
    Method, OutgoingImage, PartingReason, PhoneCapabilities, PhoneCapability, PhoneClient,
    RateLimits, Reply, SessionEvent, WatchComputer, limits,
};
use cm_remote::{Admission, Message};
use pretty_assertions::assert_eq;
use serde_json::json;
use support::{
    Computer, Phone, connect, exchange, pair, take_events, take_requests, take_responses,
};

type Client = PhoneClient<&'static str>;

struct Remote {
    phone: Phone,
    client: Client,
    computer: Computer,
    dispatcher: Dispatcher,
    fake: FakeComputer,
    limits: RateLimits,
}

fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(60)
}

impl Remote {
    fn new() -> Self {
        let (mut phone, mut computer) = pair();
        connect(&mut phone, &mut computer);
        Self {
            phone,
            client: Client::new(),
            computer,
            dispatcher: Dispatcher::new(PhoneCapabilities::default()),
            fake: FakeComputer::default(),
            limits: RateLimits::new(),
        }
    }

    /// The computer answers what it received, through its `Serving` and the dispatcher.
    fn serve(&mut self) {
        for request in take_requests(&mut self.computer.received) {
            assert!(matches!(
                self.computer.serving.admit(&request),
                Admission::Accepted
            ));
            let result =
                self.dispatcher
                    .handle(&mut self.fake, &mut self.limits, &request, Instant::now());
            let response = self.computer.serving.finish(request.id, result).unwrap();
            self.computer.channel().send(&response).unwrap();
        }
    }

    fn deliver(&mut self) -> Vec<Reply<&'static str>> {
        exchange(&mut self.phone, &mut self.computer);
        self.serve();
        exchange(&mut self.phone, &mut self.computer);
        take_responses(&mut self.phone.received)
            .into_iter()
            .filter_map(|response| self.client.on_response(response))
            .collect()
    }

    fn call<R: Call>(&mut self, request: R) -> Result<ApiResponse, CallError> {
        let (_, message) = self.client.call(request, deadline(), "call").unwrap();
        self.phone.channel().send(&message).unwrap();
        match self.deliver().pop() {
            Some(Reply::Answer { result, .. }) => result,
            other => panic!("expected an answer, got {other:?}"),
        }
    }

    /// The computer sends `message`; the phone reads the events it receives.
    fn push(&mut self, message: Option<Message>) -> Vec<Delivery> {
        if let Some(message) = message {
            self.computer.channel().send(&message).unwrap();
        }
        exchange(&mut self.phone, &mut self.computer);
        take_events(&mut self.phone.received)
            .iter()
            .map(|event| self.client.on_event(event, deadline()))
            .collect()
    }
}

fn batch(next: u64) -> ChatEventBatch {
    from_json(json!({
        "chat": chat(), "epoch": "e1", "next": next,
        "events": [{ "seq": next - 1, "at": "2026-11-21T08:00:00Z",
                     "body": { "kind": "textAppended", "id": "a", "text": "嗨" } }],
    }))
}

fn refusal(result: Result<ApiResponse, CallError>) -> ApiError {
    match result {
        Err(CallError::Refused(error)) => error,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[test]
fn a_phone_follows_and_drives_a_conversation_through_the_channel() {
    let mut remote = Remote::new();
    let hello = GetComputer {
        chat: ChatHello {
            protocol: 1,
            capabilities: Capability::V1.to_vec(),
        },
        features: Vec::new(),
    };
    let Ok(ApiResponse::GetComputer(info)) = remote.call(hello) else {
        panic!("expected the description");
    };
    assert_eq!(info.name, "Studio");
    // A method of a feature only to a phone given it: this one asked for none.
    assert!(
        Method::ALL
            .iter()
            .all(|method| remote.client.serves(*method) == method.feature().is_none())
    );
    assert_eq!(
        remote.client.capabilities(),
        Some(&PhoneCapabilities::default())
    );

    let Ok(ApiResponse::WatchComputer(watching)) = remote.call(WatchComputer {}) else {
        panic!("expected to watch the computer");
    };
    let open = OpenChat {
        chat: chat(),
        epoch: None,
        after: None,
    };
    let Ok(ApiResponse::OpenChat(watch)) = remote.call(open) else {
        panic!("expected the conversation to open");
    };
    assert_ne!(watch.subscription, watching.subscription);

    // Events of both streams arrive in order.
    let renamed = ComputerEvent::Renamed {
        name: "書房 iMac".to_owned(),
    };
    let message = remote
        .dispatcher
        .streams()
        .computer_event(&renamed)
        .unwrap();
    assert!(matches!(&remote.push(message)[..], [Delivery::Computer(event)] if *event == renamed));
    let message = remote
        .dispatcher
        .streams()
        .chat_events(&batch(5), 0)
        .unwrap();
    assert!(matches!(&remote.push(message)[..], [Delivery::Chat(got)] if got.next == 5));

    // One batch never leaves the computer: the next shows the gap and the phone catches up.
    remote
        .dispatcher
        .streams()
        .chat_events(&batch(6), 0)
        .unwrap();
    let message = remote
        .dispatcher
        .streams()
        .chat_events(&batch(7), 0)
        .unwrap();
    let deliveries = remote.push(message);
    let [Delivery::Resync(resync)] = &deliveries[..] else {
        panic!("expected a resync, got {deliveries:?}");
    };
    remote.phone.channel().send(resync).unwrap();
    let replies = remote.deliver();
    let [Reply::Resynced(Ok(ApiResponse::OpenChat(again)))] = &replies[..] else {
        panic!("expected the conversation again, got {replies:?}");
    };
    assert_eq!(again.subscription, watch.subscription);
    assert_eq!(again.sequence, 4);
    let message = remote
        .dispatcher
        .streams()
        .chat_events(&batch(8), 0)
        .unwrap();
    assert!(matches!(&remote.push(message)[..], [Delivery::Chat(_)]));

    // An image goes up in parts, never as one message, and a message carries it.
    let original = png(limits::IMAGE_PART_BYTES * 2 + 300);
    let image = OutgoingImage::new(chat().instance, ImageType::Png, original.clone()).unwrap();
    let Ok(ApiResponse::BeginImage(upload)) = remote.call(image.begin()) else {
        panic!("expected the upload to begin");
    };
    for part in image.parts(&upload) {
        assert!(matches!(remote.call(part), Ok(ApiResponse::ImagePart(_))));
    }
    let Ok(ApiResponse::FinishImage(added)) = remote.call(OutgoingImage::finish(&upload)) else {
        panic!("expected the image's id");
    };
    assert_eq!(remote.fake.images[0].bytes, original);
    let sent = remote.call(send("看這張圖", &[added.id.as_str()]));
    assert!(matches!(
        sent,
        Ok(ApiResponse::Command(ChatCommandResult::Queued {
            position: 1
        }))
    ));

    // Answering is allowed; full access is not, until the person at the computer allows it.
    let answer = command(json!({
        "kind": "answer", "card": "request-7",
        "answer": { "kind": "permission", "decision": "allow" },
    }));
    assert!(remote.call(answer).is_ok());
    let bypass = command(json!({ "kind": "setMode", "mode": "bypass", "confirmDangerous": true }));
    assert_eq!(
        refusal(remote.call(bypass)),
        ApiError::NotAllowed {
            capability: PhoneCapability::FullAccess
        }
    );
    assert_eq!(remote.fake.commands.len(), 2);

    // Taking view away stops the streams and tells the phone at once.
    let revoked = remote
        .dispatcher
        .set_capabilities(PhoneCapabilities::default().without(PhoneCapability::View))
        .unwrap();
    assert_eq!(revoked.closed, [chat()]);
    let deliveries = remote.push(Some(revoked.event));
    assert!(matches!(
        &deliveries[..],
        [Delivery::Session(SessionEvent::CapabilitiesChanged { .. })]
    ));
    assert!(
        !remote
            .client
            .capabilities()
            .unwrap()
            .contains(PhoneCapability::View)
    );
    assert_eq!(
        refusal(remote.call(ChatListQuery::default())),
        ApiError::NotAllowed {
            capability: PhoneCapability::View
        }
    );

    // The phone asks to be forgotten; the computer's last word follows.
    assert!(remote.call(cm_remote::api::Forget {}).is_ok());
    assert!(remote.fake.is_forgotten);
    let parting = remote.dispatcher.part(PartingReason::Removed).unwrap();
    assert!(matches!(
        &remote.push(Some(parting))[..],
        [Delivery::Session(SessionEvent::Parting {
            reason: PartingReason::Removed
        })]
    ));
    assert_eq!(remote.dispatcher.end(), Vec::new());
}

#[test]
fn a_request_beyond_the_phones_concurrency_is_answered_busy() {
    let mut remote = Remote::new();
    remote.computer.serving = cm_remote::Serving::new(limits::MAX_CONCURRENT_REQUESTS);
    let hello = GetComputer {
        chat: ChatHello {
            protocol: 1,
            capabilities: Vec::new(),
        },
        features: Vec::new(),
    };
    assert!(remote.call(hello).is_ok());
    for _ in 0..=limits::MAX_CONCURRENT_REQUESTS {
        let (_, message) = remote
            .client
            .call(ChatListQuery::default(), deadline(), "list")
            .unwrap();
        remote.phone.channel().send(&message).unwrap();
    }
    exchange(&mut remote.phone, &mut remote.computer);
    let requests = take_requests(&mut remote.computer.received);
    assert_eq!(requests.len(), limits::MAX_CONCURRENT_REQUESTS + 1);
    for (index, request) in requests.iter().enumerate() {
        match remote.computer.serving.admit(request) {
            Admission::Accepted => assert!(index < limits::MAX_CONCURRENT_REQUESTS),
            Admission::Busy(response) => remote.computer.channel().send(&response).unwrap(),
            Admission::Duplicate => panic!("ids are not reused"),
        }
    }
    exchange(&mut remote.phone, &mut remote.computer);
    let replies: Vec<_> = take_responses(&mut remote.phone.received)
        .into_iter()
        .filter_map(|response| remote.client.on_response(response))
        .collect();
    let [Reply::Answer { result, .. }] = &replies[..] else {
        panic!("expected one answer, got {replies:?}");
    };
    assert!(matches!(
        result,
        Err(CallError::Refused(ApiError::Busy {
            reason: cm_remote::api::BusyReason::Requests
        }))
    ));
}

#[test]
fn a_phone_learns_its_name_sees_who_answered_and_takes_a_queued_message_back() {
    let mut remote = Remote::new();
    let hello = GetComputer {
        chat: ChatHello {
            protocol: 1,
            capabilities: Capability::V1.to_vec(),
        },
        features: Vec::new(),
    };
    let Ok(ApiResponse::GetComputer(info)) = remote.call(hello) else {
        panic!("expected the description");
    };
    let me = info.chat.viewer.expect("the computer names this phone");
    assert_eq!(me.name.as_deref(), Some(api_support::PHONE_NAME));

    // Another phone answered a card first: this one reads its name in the event.
    let open = OpenChat {
        chat: chat(),
        epoch: None,
        after: None,
    };
    assert!(matches!(remote.call(open), Ok(ApiResponse::OpenChat(_))));
    let answered: ChatEventBatch = from_json(json!({
        "chat": chat(), "epoch": "e1", "next": 5,
        "events": [{ "seq": 4, "at": "2026-11-21T08:00:00Z", "body": { "kind": "itemChanged", "item": {
            "id": "request-7", "order": 3, "at": "2026-11-21T08:00:00Z",
            "body": {
                "kind": "card",
                "ask": { "kind": "permission", "tool": "Bash", "subject": "pnpm test" },
                "state": {
                    "state": "answered", "answer": { "kind": "permission", "decision": "allow" },
                    "by": "phone", "at": "2026-11-21T08:00:00Z",
                    "viewer": { "id": "phone-2", "name": "Kai 的 iPhone", "avatar": "k" },
                },
            },
        } } }],
    }));
    let message = remote
        .dispatcher
        .streams()
        .chat_events(&answered, 0)
        .unwrap();
    let deliveries = remote.push(message);
    let [Delivery::Chat(batch)] = &deliveries[..] else {
        panic!("expected the batch, got {deliveries:?}");
    };
    let cm_chat_proto::ChatEventBody::ItemChanged { item } = &batch.events[0].body else {
        panic!("expected the card");
    };
    let cm_chat_proto::ItemBody::Card(card) = &item.body else {
        panic!("expected the card");
    };
    let cm_chat_proto::CardState::Answered {
        viewer: Some(first),
        ..
    } = &card.state
    else {
        panic!("expected who answered");
    };
    assert_eq!(first.name.as_deref(), Some("Kai 的 iPhone"));
    assert_ne!(first.id, me.id);

    // A queued message comes back whole, without the previews a body has no room for.
    let unqueue = command(json!({ "kind": "unqueue", "entry": "queued-1", "isBackToBox": true }));
    let Ok(ApiResponse::Command(ChatCommandResult::Withdrawn { text, images })) =
        remote.call(unqueue)
    else {
        panic!("expected the message back");
    };
    assert_eq!(text, api_support::QUEUED);
    let ids: Vec<&str> = images.iter().map(|image| image.id.as_str()).collect();
    assert_eq!(ids, ["img-q0", "img-q1", "img-q2", "img-q3", "img-q4"]);
    assert!(images[0].thumbnail.is_some());
    assert!(images[4].thumbnail.is_none());
}
