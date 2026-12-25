//! A phone paired with a daemon through the relay socket of a [`Front`]: its session, what it
//! calls and what it is told, and the notifications the front was asked to send it.

use std::collections::VecDeque;
use std::time::Duration;

use cm_client::Client;
use cm_proto::{AnswerPairing, PairingView, RemoteLinkState, SetRemoteEnabled, method};
use cm_remote::api::ApiError;
use cm_remote::{Message, PushKey, PushKeyRing, PushMessage, Received};
use serde_json::Value;

use crate::common::{WAIT, patience};
use crate::front::Front;
use crate::phone::{Phone, Relay};

/// The relay socket the daemon opens next, greeted as the relay does.
pub async fn relay(front: &mut Front) -> Relay {
    let upgraded = tokio::time::timeout(WAIT, front.sockets.recv())
        .await
        .expect("the daemon connects in time")
        .expect("a socket");
    let mut relay = Relay {
        socket: upgraded.socket,
        computer: cm_remote::DeviceId::parse(&upgraded.device).unwrap(),
    };
    relay.hello().await;
    relay
}

async fn until_connected(app: &Client) {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let status = app.call::<method::RemoteStatusGet>(()).await.unwrap();
        if status.link.state == RemoteLinkState::Connected {
            return;
        }
        assert!(tokio::time::Instant::now() < deadline, "never connected");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Turns phone remote control on, pairs a phone and opens its first session.
pub async fn pair(front: &mut Front, app: &Client) -> PhoneLink {
    app.call::<method::RemoteSetEnabled>(SetRemoteEnabled { enabled: true })
        .await
        .unwrap();
    let qr = app.call::<method::RemotePairBegin>(()).await.unwrap();
    let mut relay = relay(front).await;
    until_connected(app).await;
    let mut phone = Phone::new(1);
    // The member's devices as the server lists them, so that no reconciling removes it.
    front.recorded().devices.push(phone.device.to_string());
    relay
        .deliver(phone.device, &phone.scan(qr.qr.expose(), &front.url()))
        .await;
    // Pairing v2: the computer replies at once, before the person answers.
    phone.read_reply(&relay.next_data().await);
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let status = app.call::<method::RemoteStatusGet>(()).await.unwrap();
        if let Some(PairingView::Requested { check, .. }) = status.pairing {
            assert_eq!(
                check,
                phone.check(),
                "both ends show the code of the whole handshake"
            );
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "never requested");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let view = app
        .call::<method::RemotePairAnswer>(AnswerPairing {
            allow: true,
            can_use_full_access: false,
        })
        .await
        .unwrap();
    let PairingView::Paired {
        phone: id,
        is_unverified,
        ..
    } = view
    else {
        panic!("paired: {view:?}");
    };
    assert!(!is_unverified, "the simulated runtime verifies the person");
    let grant = phone.finish_pairing(&relay.next_data().await);
    let mut link = PhoneLink {
        relay,
        phone,
        id,
        push_key: grant.push_key,
        events: VecDeque::new(),
        heard: Vec::new(),
    };
    link.connect().await;
    link
}

/// What the front was asked to push to the phone, opened as the phone opens it.
pub fn pushes(front: &Front, key: &PushKey) -> Vec<PushMessage> {
    front
        .recorded()
        .pushes
        .iter()
        .map(|push| {
            PushKeyRing::new(key.clone())
                .open_message(push["payload"].as_str().unwrap())
                .expect("the phone opens it")
        })
        .collect()
}

/// A paired phone's side of its session.
pub struct PhoneLink {
    pub relay: Relay,
    pub phone: Phone,
    pub id: String,
    pub push_key: PushKey,
    /// Events that came while an answer was awaited: subscription and body.
    pub events: VecDeque<(u64, Value)>,
    /// Every body the computer sent in a session, as the phone read it.
    pub heard: Vec<String>,
}

impl PhoneLink {
    /// A new session, then `computer.get`, whose answer it returns.
    pub async fn connect(&mut self) -> Value {
        self.events.clear();
        let described = crate::phone::connect(&mut self.relay, &mut self.phone).await;
        serde_json::from_slice(&described.result.expect("described")).unwrap()
    }

    fn hear(&mut self, body: &[u8]) {
        self.heard.push(String::from_utf8_lossy(body).into_owned());
    }

    /// The last bodies the computer sent, each cut to its beginning.
    fn last_heard(&self) -> Vec<String> {
        let begin = |body: &String| body.chars().take(600).collect();
        let first = self.heard.len().saturating_sub(4);
        self.heard[first..].iter().map(begin).collect()
    }

    async fn pong(&mut self) {
        for frame in self.phone.outgoing() {
            self.relay.deliver(self.phone.device, &frame).await;
        }
    }

    /// The next message of the session, pongs sent on the way.
    async fn receive(&mut self) -> Message {
        loop {
            let said = tokio::time::timeout(patience(), self.relay.next_data()).await;
            let Ok(payload) = said else {
                panic!(
                    "the computer says nothing in time, last heard: {:#?}",
                    self.last_heard()
                );
            };
            let received = self.phone.receive(&payload);
            self.pong().await;
            if let Some(Received::Message(message)) = received {
                match &message {
                    Message::Response(response) => match &response.result {
                        Ok(body) => self.hear(body),
                        Err(error) => self.hear(format!("{error:?}").as_bytes()),
                    },
                    Message::Event(event) => self.hear(&event.body),
                    _ => {}
                }
                return message;
            }
        }
    }

    /// Calls `method` with `body`; what it answered.
    pub async fn call(&mut self, method: &str, body: Value) -> Result<Value, ApiError> {
        self.pong().await;
        let frame = self.phone.request(method, &body.to_string());
        self.relay.deliver(self.phone.device, &frame).await;
        loop {
            match self.receive().await {
                Message::Response(response) => {
                    return match response.result {
                        Ok(body) => Ok(serde_json::from_slice(&body).unwrap()),
                        Err(error) => Err(ApiError::from_remote(&error)),
                    };
                }
                Message::Event(event) => {
                    let body = serde_json::from_slice(&event.body).unwrap_or_default();
                    self.events.push_back((event.subscription.0, body));
                }
                _ => {}
            }
        }
    }

    /// Calls each of `calls` at once, before any answer came; their answers in that order.
    pub async fn call_many(&mut self, calls: &[(&str, Value)]) -> Vec<Result<Value, ApiError>> {
        self.pong().await;
        let mut ids = Vec::new();
        for (method, body) in calls {
            let frame = self.phone.request(method, &body.to_string());
            ids.push(self.phone.last_request());
            self.relay.deliver(self.phone.device, &frame).await;
        }
        let mut answers: Vec<Option<Result<Value, ApiError>>> = vec![None; calls.len()];
        while answers.iter().any(Option::is_none) {
            match self.receive().await {
                Message::Response(response) => {
                    let Some(at) = ids.iter().position(|id| *id == response.id) else {
                        continue;
                    };
                    answers[at] = Some(match response.result {
                        Ok(body) => Ok(serde_json::from_slice(&body).unwrap()),
                        Err(error) => Err(ApiError::from_remote(&error)),
                    });
                }
                Message::Event(event) => {
                    let body = serde_json::from_slice(&event.body).unwrap_or_default();
                    self.events.push_back((event.subscription.0, body));
                }
                _ => {}
            }
        }
        answers.into_iter().map(Option::unwrap).collect()
    }

    /// The next event of subscription `subscription`.
    pub async fn next_event(&mut self, subscription: u64) -> Value {
        if let Some(at) = self.events.iter().position(|(of, _)| *of == subscription) {
            return self.events.remove(at).unwrap().1;
        }
        loop {
            if let Message::Event(event) = self.receive().await {
                let body = serde_json::from_slice(&event.body).unwrap_or_default();
                if event.subscription.0 == subscription {
                    return body;
                }
                self.events.push_back((event.subscription.0, body));
            }
        }
    }

    /// The next event of the computer's stream `subscription` that `wanted` takes; the ones
    /// before it are passed over.
    pub async fn computer_event(
        &mut self,
        subscription: u64,
        wanted: impl Fn(&Value) -> bool,
    ) -> Value {
        loop {
            let event = self.next_event(subscription).await;
            if wanted(&event) {
                return event;
            }
        }
    }

    /// The conversation's events on `subscription` until one that `wanted` takes, that one
    /// last; each as its body's JSON.
    pub async fn until(
        &mut self,
        subscription: u64,
        wanted: impl Fn(&Value) -> bool,
    ) -> Vec<Value> {
        let mut seen = Vec::new();
        loop {
            let batch = self.next_event(subscription).await;
            for event in batch["events"].as_array().cloned().unwrap_or_default() {
                let body = event["body"].clone();
                let is_wanted = wanted(&body);
                seen.push(body);
                if is_wanted {
                    return seen;
                }
            }
        }
    }

    /// Lets `wait` pass answering the computer's pings, the events kept.
    pub async fn idle(&mut self, wait: Duration) {
        let until = tokio::time::Instant::now() + wait;
        loop {
            let left = until.saturating_duration_since(tokio::time::Instant::now());
            if left.is_zero() {
                return;
            }
            let Ok(payload) = tokio::time::timeout(left, self.relay.next_data()).await else {
                return;
            };
            if let Some(Received::Message(Message::Event(event))) = self.phone.receive(&payload) {
                self.hear(&event.body);
                let body = serde_json::from_slice(&event.body).unwrap_or_default();
                self.events.push_back((event.subscription.0, body));
            }
            self.pong().await;
        }
    }
}
