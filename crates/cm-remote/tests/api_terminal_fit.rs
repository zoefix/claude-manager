//! The terminal following the phone's width (`chatTerminalFit`): only a phone given it may give
//! the terminal a size, release it or turn the wheel, the wheel counts apart from keys and
//! requests, and a phone given the terminal alone reads every answer as it did before.
#![allow(clippy::unwrap_used)]

mod api_support;

use std::time::{Duration, Instant};

use api_support::terminal::TERMINAL;
use api_support::{FakeComputer, chat_json};
use cm_chat_proto::Capability;
use cm_remote::api::{
    ApiError, ApiRequest, ApiResponse, ComputerInfo, Dispatcher, Method, PhoneCapabilities,
    PhoneFeature, RateClass, RateLimits, TerminalKey, TerminalOpened, TerminalSize,
};
use cm_remote::{Request, RequestId};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use zeroize::Zeroizing;

const BEFORE_FIT: &[PhoneFeature] = &[
    PhoneFeature::Crew2,
    PhoneFeature::Crew3,
    PhoneFeature::ChatTerminal,
];

struct Session {
    dispatcher: Dispatcher,
    computer: FakeComputer,
    limits: RateLimits,
    info: ComputerInfo,
}

impl Session {
    /// A session of a phone that asked for `features`, every switch on.
    fn asking(features: &[PhoneFeature]) -> Self {
        let mut capabilities: Vec<Capability> = Capability::V1.to_vec();
        capabilities.extend(Capability::PHONE);
        let hello = json!({
            "chat": { "protocol": 1, "capabilities": capabilities },
            "features": features,
        });
        let mut session = Self {
            dispatcher: Dispatcher::new(PhoneCapabilities::all()),
            computer: FakeComputer::default(),
            limits: RateLimits::new(),
            info: placeholder(),
        };
        let Ok(ApiResponse::GetComputer(info)) = session.ask(Method::GetComputer, hello) else {
            panic!("computer.get");
        };
        session.info = info;
        session
    }

    fn fit() -> Self {
        Self::asking(PhoneFeature::ALL)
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

    fn open(&mut self, body: Value) -> Result<TerminalOpened, ApiError> {
        match self.ask(Method::OpenChatTerminal, body)? {
            ApiResponse::OpenChatTerminal(opened) => Ok(opened),
            other => panic!("{other:?}"),
        }
    }
}

fn placeholder() -> ComputerInfo {
    serde_json::from_value(json!({
        "name": "", "platform": "mac", "appVersion": "",
        "chat": { "protocol": 1, "minProtocol": 1, "capabilities": [] },
    }))
    .unwrap()
}

fn unsupported_fit() -> Result<ApiResponse, ApiError> {
    Err(ApiError::Unsupported {
        what: "chatTerminalFit".to_owned(),
    })
}

fn keys(n: u64, keys: &[&str]) -> Value {
    json!({ "terminal": TERMINAL, "generation": 1, "n": n, "keys": keys })
}

#[test]
fn the_feature_comes_only_with_the_terminal() {
    let fit = [PhoneFeature::ChatTerminalFit];
    assert_eq!(PhoneFeature::granted(&fit, PhoneFeature::ALL), []);
    assert_eq!(
        PhoneFeature::granted(&[PhoneFeature::ChatTerminal], PhoneFeature::ALL),
        [PhoneFeature::ChatTerminal]
    );
    assert_eq!(
        PhoneFeature::granted(
            &[PhoneFeature::ChatTerminalFit, PhoneFeature::ChatTerminal],
            PhoneFeature::ALL
        ),
        [PhoneFeature::ChatTerminal, PhoneFeature::ChatTerminalFit]
    );
    assert_eq!(
        serde_json::to_value(PhoneFeature::ChatTerminalFit).unwrap(),
        "chatTerminalFit"
    );
}

#[test]
fn a_phone_given_it_is_listed_its_methods_and_gives_its_size() {
    let mut session = Session::fit();
    assert!(session.info.has(PhoneFeature::ChatTerminalFit));
    assert!(session.info.serves(Method::SizeChatTerminal));
    assert!(session.info.serves(Method::ReleaseChatTerminal));
    let sized = json!({ "chat": chat_json(), "size": { "cols": 46, "rows": 20 } });
    session.open(sized).unwrap();
    let Some(ApiRequest::OpenChatTerminal(open)) = session.computer.terminal.first() else {
        panic!("not opened");
    };
    assert_eq!(open.size, Some(TerminalSize { cols: 46, rows: 20 }));
    let size = json!({ "terminal": TERMINAL, "cols": 30, "rows": 8 });
    assert!(session.ask(Method::SizeChatTerminal, size).is_ok());
    let release = json!({ "terminal": TERMINAL });
    assert!(
        session
            .ask(Method::ReleaseChatTerminal, release.clone())
            .is_ok()
    );
    assert_eq!(
        &session.computer.calls[1..],
        ["openTerminal", "sizeTerminal", "releaseTerminal"]
    );
    session
        .ask(Method::CloseChatTerminal, json!({ "terminal": TERMINAL }))
        .unwrap();
    // Gone already: nothing to give back, and nothing refused.
    assert!(session.ask(Method::ReleaseChatTerminal, release).is_ok());
    assert_eq!(session.computer.calls.last(), Some(&"closeTerminal"));
}

#[test]
fn a_phone_given_the_terminal_alone_may_use_none_of_it() {
    let mut session = Session::asking(BEFORE_FIT);
    assert!(!session.info.has(PhoneFeature::ChatTerminalFit));
    assert!(!session.info.serves(Method::SizeChatTerminal));
    assert!(!session.info.serves(Method::ReleaseChatTerminal));
    let sized = json!({ "chat": chat_json(), "size": { "cols": 46, "rows": 20 } });
    assert_eq!(
        session.open(sized).map(|_| ()),
        unsupported_fit().map(|_| ())
    );
    session.open(json!({ "chat": chat_json() })).unwrap();
    for keys in [keys(1, &["wheelUp"]), keys(1, &["up", "wheelDown"])] {
        assert_eq!(
            session.ask(Method::PressTerminalKeys, keys),
            unsupported_fit()
        );
    }
    let size = json!({ "terminal": TERMINAL, "cols": 46, "rows": 20 });
    assert_eq!(
        session.ask(Method::SizeChatTerminal, size),
        unsupported_fit()
    );
    let release = json!({ "terminal": TERMINAL });
    assert_eq!(
        session.ask(Method::ReleaseChatTerminal, release),
        unsupported_fit()
    );
    assert!(
        session
            .computer
            .calls
            .iter()
            .all(|call| ["describe", "openTerminal"].contains(call)),
        "{:?}",
        session.computer.calls
    );
}

/// What a phone of the third version reads stays as it was: the same methods in the same order,
/// and an opening written the same, byte for byte.
#[test]
fn a_phone_of_the_third_version_reads_the_same_bytes() {
    let session = Session::asking(BEFORE_FIT);
    let before: Vec<&str> = Method::ALL
        .iter()
        .filter(|method| method.feature().is_none())
        .map(|method| method.name())
        .collect();
    assert_eq!(session.info.methods, before);
    let fit = Session::fit();
    assert_eq!(
        &fit.info.methods[before.len()..],
        ["chatTerminal.size", "chatTerminal.release"],
        "the new methods come after every other"
    );
    assert_eq!(&fit.info.methods[..before.len()], before);
    let written = serde_json::to_string(&session.info).unwrap();
    assert!(!written.contains("chatTerminalFit") && !written.contains("chatTerminal.size"));

    let mut session = Session::asking(BEFORE_FIT);
    let opened = session.open(json!({ "chat": chat_json() })).unwrap();
    assert_eq!(
        serde_json::to_string(&opened).unwrap(),
        r#"{"subscription":1,"sequence":1,"terminal":"t1","generation":1,"cols":120,"rows":40,"isDesktopWatching":true}"#
    );
    let Some(ApiRequest::OpenChatTerminal(open)) = session.computer.terminal.first() else {
        panic!("not opened");
    };
    assert_eq!(open.size, None);
}

#[test]
fn wheel_steps_alone_count_only_as_the_wheel() {
    let mut session = Session::fit();
    session.open(json!({ "chat": chat_json() })).unwrap();
    let now = Instant::now();
    let wheel = vec!["wheelUp"; 8];
    let steps = RateClass::TerminalWheel.per_minute() / wheel.len();
    // More wheel requests than requests a minute may number.
    assert!(steps > RateClass::Request.per_minute());
    for n in 1..=steps as u64 {
        let answer = session.ask_at(Method::PressTerminalKeys, keys(n, &wheel), now);
        assert!(answer.is_ok(), "{n}: {answer:?}");
    }
    // The wheel is full...
    let full = session.ask_at(Method::PressTerminalKeys, keys(1000, &wheel), now);
    assert!(
        matches!(full, Err(ApiError::RateLimited { .. })),
        "{full:?}"
    );
    // ...while keys and other requests still go.
    let answer = session.ask_at(Method::PressTerminalKeys, keys(1001, &["enter"]), now);
    assert!(answer.is_ok(), "{answer:?}");
    let later = now + Duration::from_secs(61);
    let answer = session.ask_at(Method::PressTerminalKeys, keys(1002, &wheel), later);
    assert!(answer.is_ok(), "{answer:?}");
}

#[test]
fn a_request_of_keys_and_the_wheel_counts_each_as_its_own() {
    let mut session = Session::fit();
    session.open(json!({ "chat": chat_json() })).unwrap();
    let now = Instant::now();
    let mixed = ["up", "wheelDown", "wheelDown", "wheelDown"];
    // `computer.get` and the opening counted as requests: the rest of the minute's go to keys.
    let left = RateClass::Request.per_minute() - 2;
    for n in 1..=left as u64 {
        let answer = session.ask_at(Method::PressTerminalKeys, keys(n, &mixed), now);
        assert!(answer.is_ok(), "{n}: {answer:?}");
    }
    // Every one of them counted as a request.
    let refused = session.ask_at(
        Method::ResyncChatTerminal,
        json!({ "terminal": TERMINAL }),
        now,
    );
    assert!(
        matches!(refused, Err(ApiError::RateLimited { .. })),
        "{refused:?}"
    );
    let pressed: usize = session
        .computer
        .terminal
        .iter()
        .filter_map(|request| match request {
            ApiRequest::PressTerminalKeys(press) => Some(press.keys.len()),
            _ => None,
        })
        .sum();
    assert_eq!(pressed, 4 * left);
    assert!(TerminalKey::WheelDown.is_wheel());
}
