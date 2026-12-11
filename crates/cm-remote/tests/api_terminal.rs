//! A conversation's terminal from both ends: the dispatcher numbers its stream and holds a
//! session to its limits, its switches end it at once, and the phone's client follows it, starts
//! it over after a gap and stops following it once it ends.
#![allow(clippy::unwrap_used)]

mod api_support;

use std::time::{Duration, Instant};

use api_support::terminal::TERMINAL;
use api_support::{FakeComputer, INSTANCE, chat, chat_json};
use cm_remote::api::{
    ApiError, ApiResponse, BusyReason, Delivery, Dispatcher, GetComputer, Method, Missing,
    OpenChatTerminal, PhoneCapabilities, PhoneCapability, PhoneClient, RateLimits, Reply,
    TerminalEndReason, TerminalEvent, TerminalOpened, Watching,
};
use cm_remote::{Event, Message, Request, RequestId, Response, SubscriptionId};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use zeroize::Zeroizing;

struct Session {
    dispatcher: Dispatcher,
    computer: FakeComputer,
    limits: RateLimits,
}

impl Session {
    /// A session of a phone of this version with every switch on.
    fn given() -> Self {
        let mut session = Self {
            dispatcher: Dispatcher::new(PhoneCapabilities::all()),
            computer: FakeComputer::default(),
            limits: RateLimits::new(),
        };
        session
            .ask(Method::GetComputer, api_support::chat::hello())
            .unwrap();
        session
    }

    fn ask(&mut self, method: Method, body: Value) -> Result<ApiResponse, ApiError> {
        self.ask_at(method, body, Instant::now())
    }

    fn ask_at(
        &mut self,
        method: Method,
        body: Value,
        now: Instant,
    ) -> Result<ApiResponse, ApiError> {
        let request = Request {
            id: RequestId(1),
            method: method.name().to_owned(),
            body: Zeroizing::new(body.to_string().into_bytes()),
        };
        match self
            .dispatcher
            .handle(&mut self.computer, &mut self.limits, &request, now)
        {
            Ok(body) => Ok(ApiResponse::decode(method, &body).unwrap()),
            Err(error) => Err(ApiError::from_remote(&error)),
        }
    }

    fn open(&mut self, chat: Value) -> Result<TerminalOpened, ApiError> {
        match self.ask(Method::OpenChatTerminal, json!({ "chat": chat }))? {
            ApiResponse::OpenChatTerminal(opened) => Ok(opened),
            other => panic!("{other:?}"),
        }
    }
}

fn other_chat(session: &str) -> Value {
    json!({ "instance": INSTANCE, "session": session })
}

fn keys(n: u64) -> Value {
    json!({ "terminal": TERMINAL, "generation": 1, "n": n, "keys": vec!["down"; 16] })
}

#[test]
fn opening_numbers_a_stream_and_opening_again_keeps_it() {
    let mut session = Session::given();
    let opened = session.open(chat_json()).unwrap();
    assert_eq!(
        (
            opened.terminal.as_str(),
            opened.generation,
            opened.cols,
            opened.rows
        ),
        (TERMINAL, 1, 120, 40)
    );
    assert!(opened.is_desktop_watching);
    let streams = session.dispatcher.streams();
    let screen = TerminalEvent::Screen {
        generation: 1,
        cols: 120,
        rows: 40,
        part: 1,
        parts: 1,
        data: "G2M=".to_owned(),
    };
    let Some(Message::Event(event)) = streams.terminal_event(TERMINAL, &screen).unwrap() else {
        panic!("no event");
    };
    assert_eq!(
        (event.subscription, event.sequence),
        (opened.subscription_id(), opened.sequence)
    );
    let again = session.open(chat_json()).unwrap();
    assert_eq!(again.subscription, opened.subscription);
    assert_eq!(again.sequence, opened.sequence + 1);
    assert_eq!(session.dispatcher.open_terminals(), [TERMINAL]);
}

#[test]
fn a_session_holds_two_terminals_and_is_refused_a_third_before_the_computer_hears_of_it() {
    let mut session = Session::given();
    session.open(chat_json()).unwrap();
    // The fake computer names every terminal alike: let it open another under a new id.
    let mut second = api_support::terminal::opening();
    second.terminal = "t2".to_owned();
    let streams = session.dispatcher.streams();
    let other = api_support::chat();
    let other = cm_chat_proto::ChatRef {
        session: "44444444-2222-4333-8444-555555555555".to_owned(),
        ..other
    };
    streams.check_terminal(&other).unwrap();
    streams.open_terminal(other, second).unwrap();
    session.computer.calls.clear();
    let third = session.open(other_chat("55555555-2222-4333-8444-555555555555"));
    assert_eq!(
        third,
        Err(ApiError::Busy {
            reason: BusyReason::Terminals
        })
    );
    assert!(session.computer.calls.is_empty());
    // The one open already opens again.
    assert!(session.open(chat_json()).is_ok());
}

#[test]
fn keys_paste_and_resync_need_the_terminal_open_in_this_session() {
    let mut session = Session::given();
    let missing = Err(ApiError::NotFound {
        what: Missing::Terminal,
    });
    assert_eq!(session.ask(Method::PressTerminalKeys, keys(1)), missing);
    assert_eq!(
        session.ask(Method::ResyncChatTerminal, json!({ "terminal": TERMINAL })),
        missing
    );
    assert!(
        session
            .computer
            .calls
            .iter()
            .all(|call| *call == "describe")
    );
    let opened = session.open(chat_json()).unwrap();
    assert!(session.ask(Method::PressTerminalKeys, keys(1)).is_ok());
    let resynced = session
        .ask(Method::ResyncChatTerminal, json!({ "terminal": TERMINAL }))
        .unwrap();
    assert_eq!(
        resynced,
        ApiResponse::ResyncChatTerminal(Watching {
            subscription: opened.subscription,
            sequence: opened.sequence,
        })
    );
    session
        .ask(Method::CloseChatTerminal, json!({ "terminal": TERMINAL }))
        .unwrap();
    assert!(session.computer.terminals.is_empty());
    assert_eq!(session.ask(Method::PressTerminalKeys, keys(2)), missing);
}

#[test]
fn each_key_counts_and_a_press_that_does_not_fit_presses_none() {
    let mut session = Session::given();
    session.open(chat_json()).unwrap();
    let now = Instant::now();
    for n in 1..=15 {
        assert!(
            session
                .ask_at(Method::PressTerminalKeys, keys(n), now)
                .is_ok()
        );
    }
    let pressed = session.computer.terminal.len();
    let refused = session.ask_at(Method::PressTerminalKeys, keys(16), now);
    assert!(
        matches!(refused, Err(ApiError::RateLimited { .. })),
        "{refused:?}"
    );
    assert_eq!(session.computer.terminal.len(), pressed);
    let one = json!({ "terminal": TERMINAL, "generation": 1, "n": 17, "keys": ["enter"] });
    assert!(matches!(
        session.ask_at(Method::PressTerminalKeys, one, now),
        Err(ApiError::RateLimited { .. })
    ));
    let later = now + Duration::from_secs(61);
    assert!(
        session
            .ask_at(Method::PressTerminalKeys, keys(18), later)
            .is_ok()
    );
}

#[test]
fn a_terminal_ends_once_its_switch_goes_off() {
    for off in [
        PhoneCapability::ChatTerminal,
        PhoneCapability::FullAccess,
        PhoneCapability::Answer,
        PhoneCapability::Send,
        PhoneCapability::View,
    ] {
        let mut session = Session::given();
        let opened = session.open(chat_json()).unwrap();
        let applied = session
            .dispatcher
            .set_capabilities(PhoneCapabilities::all().without(off))
            .unwrap();
        assert_eq!(applied.ended_terminals.len(), 1, "{off:?}");
        let ended = &applied.ended_terminals[0];
        assert_eq!(ended.terminal, TERMINAL);
        let Message::Event(event) = &ended.event else {
            panic!("not an event");
        };
        assert_eq!(event.subscription, opened.subscription_id());
        let read: TerminalEvent = serde_json::from_slice(&event.body).unwrap();
        assert_eq!(
            read,
            TerminalEvent::Ended {
                reason: TerminalEndReason::SwitchOff
            }
        );
        assert!(session.dispatcher.open_terminals().is_empty(), "{off:?}");
    }
    // Another switch leaves it be.
    let mut session = Session::given();
    session.open(chat_json()).unwrap();
    let applied = session
        .dispatcher
        .set_capabilities(PhoneCapabilities::all().without(PhoneCapability::StartStop))
        .unwrap();
    assert!(applied.ended_terminals.is_empty());
    assert_eq!(session.dispatcher.open_terminals(), [TERMINAL]);
}

#[test]
fn an_ended_terminal_says_nothing_more() {
    let mut session = Session::given();
    session.open(chat_json()).unwrap();
    let streams = session.dispatcher.streams();
    let ended = TerminalEvent::Ended {
        reason: TerminalEndReason::TimeUp,
    };
    assert!(streams.terminal_event(TERMINAL, &ended).unwrap().is_some());
    assert!(
        streams
            .terminal_event(TERMINAL, &TerminalEvent::Relaunching)
            .unwrap()
            .is_none()
    );
    assert!(session.dispatcher.open_terminals().is_empty());
}

/// Hands the client's request to the session and its answer back to the client.
fn exchange(
    session: &mut Session,
    client: &mut PhoneClient<()>,
    message: Message,
) -> Option<Reply<()>> {
    let Message::Request(request) = message else {
        panic!("expected a request");
    };
    let result = session.dispatcher.handle(
        &mut session.computer,
        &mut session.limits,
        &request,
        Instant::now(),
    );
    client.on_response(Response {
        id: request.id,
        result,
    })
}

/// The next event of the fake computer's terminal.
fn next(session: &mut Session, event: &TerminalEvent) -> Event {
    let Some(Message::Event(event)) = session
        .dispatcher
        .streams()
        .terminal_event(TERMINAL, event)
        .unwrap()
    else {
        panic!("no event");
    };
    event
}

/// The phone's side: a terminal it opened comes with its id, a gap brings a resync of its own,
/// and after `ended` nothing more is delivered.
#[test]
fn the_client_follows_a_terminal_until_it_ends() {
    let mut client: PhoneClient<()> = PhoneClient::new();
    let mut session = Session {
        dispatcher: Dispatcher::new(PhoneCapabilities::all()),
        computer: FakeComputer::default(),
        limits: RateLimits::new(),
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    let hello: GetComputer = serde_json::from_value(api_support::chat::hello()).unwrap();
    let (_, message) = client.call(hello, deadline, ()).unwrap();
    exchange(&mut session, &mut client, message);
    let (_, message) = client
        .call(
            OpenChatTerminal {
                chat: chat(),
                size: None,
            },
            deadline,
            (),
        )
        .unwrap();
    let reply = exchange(&mut session, &mut client, message);
    let Some(Reply::Answer {
        result: Ok(ApiResponse::OpenChatTerminal(opened)),
        ..
    }) = reply
    else {
        panic!("{reply:?}");
    };
    let output = TerminalEvent::Output {
        generation: 1,
        at: 0,
        data: "aGk=".to_owned(),
    };
    let first = next(&mut session, &output);
    match client.on_event(&first, deadline) {
        Delivery::ChatTerminal { terminal, event } => {
            assert_eq!((terminal.as_str(), event), (TERMINAL, output.clone()));
        }
        other => panic!("{other:?}"),
    }
    // One goes missing: the client asks for a resync itself.
    let _lost = next(&mut session, &output);
    let after = next(&mut session, &output);
    let Delivery::Resync(message) = client.on_event(&after, deadline) else {
        panic!("no resync");
    };
    let Message::Request(resync) = &message else {
        panic!("not a request");
    };
    assert_eq!(resync.method, Method::ResyncChatTerminal.name());
    let reply = exchange(&mut session, &mut client, message);
    assert!(matches!(
        reply,
        Some(Reply::Resynced(Ok(ApiResponse::ResyncChatTerminal(_))))
    ));
    let screen = TerminalEvent::Screen {
        generation: 1,
        cols: 120,
        rows: 40,
        part: 1,
        parts: 1,
        data: String::new(),
    };
    let fresh = next(&mut session, &screen);
    assert!(matches!(
        client.on_event(&fresh, deadline),
        Delivery::ChatTerminal { .. }
    ));
    let ended = TerminalEvent::Ended {
        reason: TerminalEndReason::Exited,
    };
    let last = next(&mut session, &ended);
    assert!(matches!(
        client.on_event(&last, deadline),
        Delivery::ChatTerminal {
            event: TerminalEvent::Ended { .. },
            ..
        }
    ));
    let stray = Event {
        subscription: SubscriptionId(opened.subscription),
        sequence: last.sequence + 1,
        body: Zeroizing::new(serde_json::to_vec(&output).unwrap()),
    };
    assert!(matches!(
        client.on_event(&stray, deadline),
        Delivery::Dropped
    ));
}
