//! The daemon's log never holds what is said in a conversation, nor what the server says of the
//! account: an address, or what an official page was opened with.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use cm_chat::wire::BridgeCommand;
use cm_proto::chat::PermissionDecision;
use serde_json::{Value, json};
use tracing::subscriber::NoSubscriber;

use super::replay::{Recording, TALK, play_out};
use super::rig::{Rig, new};

const ADDRESS: &str = "someone@example.com";
const PAGE: &str = "https://auth.example.com/callback?code=secret-code-77&state=secret-state-88";

/// Everything every subscriber layer writes, at every level.
#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// What people, Codex and its commands said in a recording.
fn contents(value: &Value, found: &mut BTreeSet<String>) {
    match value {
        Value::Object(fields) => {
            for (name, value) in fields {
                let is_said = matches!(
                    name.as_str(),
                    "text" | "delta" | "command" | "reason" | "aggregatedOutput" | "query"
                );
                match value.as_str().map(str::trim) {
                    Some(said) if is_said && said.len() > 4 => {
                        found.insert(said.to_owned());
                    }
                    _ => contents(value, found),
                }
            }
        }
        Value::Array(values) => values.iter().for_each(|value| contents(value, found)),
        _ => {}
    }
}

/// A whole conversation, with everything a server may say that nobody expects.
async fn talk_it_through() {
    let mut rig = Rig::new();
    let recording =
        Recording::of(TALK).up_to(|asked| asked["id"] == 1 && asked["method"].is_null());
    let talk = rig.start(new());
    let playing = tokio::spawn(play_out(rig.relay().await, recording));
    talk.is_open().await;
    talk.say("k1", "hello").await;
    talk.after(1).await;
    talk.say("k2", "write first.txt").await;
    talk.decide("a1", PermissionDecision::Allow).await;
    talk.after(2).await;
    talk.say("k3", "write second.txt").await;
    talk.decide("a2", PermissionDecision::Deny).await;
    talk.after(3).await;
    let mut relay = playing.await.unwrap();

    relay.say(&[
        json!({ "method": ADDRESS, "params": { "url": PAGE } }),
        json!({ "method": "account/heard/of", "params": { "email": ADDRESS, "url": PAGE } }),
        json!({ "id": 70, "method": "item/never/heardOf", "params": { "url": PAGE } }),
        json!({ "id": 71, "method": format!("open {PAGE}"), "params": { "email": ADDRESS } }),
        json!({ "type": "never_heard_of", "words": ADDRESS }),
    ]);
    relay.print(&[format!("not a message at all: {ADDRESS} {PAGE}")]);
    for id in [70, 71] {
        let answer = relay.next().await.unwrap();
        assert_eq!(
            (&answer["id"], &answer["error"]["code"]),
            (&json!(id), &json!(-32601))
        );
    }
    let question = Box::new(|_| BridgeCommand::ReadMcp);
    let mut answers = talk.runner.ask(question).await.unwrap();
    let asked = relay.next().await.unwrap();
    let words = format!("{ADDRESS} may not open {PAGE}");
    let error = json!({ "code": -32000, "message": words });
    relay.say(&[json!({ "id": asked["id"], "error": error })]);
    assert!(answers.recv().await.is_none(), "nobody can say");

    relay.say(&[json!({ "type": "closed" })]);
    relay.end();
    let mut relay = rig.relay().await;
    relay.begin().await;
    relay.say(&[json!({ "type": "ready", "version": "0.180.0", "home": "/home/me/.codex" })]);
    let asked = relay.next().await.unwrap();
    let words = format!("failed to load configuration: {ADDRESS} {PAGE}");
    let error = json!({ "code": -32600, "message": words });
    relay.say(&[json!({ "id": asked["id"], "error": error })]);
    talk.until(|status| status.ended.is_some()).await;
    talk.runner.close().await;
}

/// One whose relay does not get to the server, and says why in words of its own.
async fn fail_to_begin() {
    let mut rig = Rig::new();
    let talk = rig.start(new());
    let mut relay = rig.relay().await;
    relay.begin().await;
    let words = format!("{ADDRESS} may not open {PAGE}");
    relay.say(&[json!({ "type": "failed", "reason": "handshake", "message": words })]);
    talk.until(|status| status.ended.is_some()).await;
}

#[tokio::test(start_paused = true)]
async fn nothing_said_and_no_address_reaches_the_log() {
    let capture = Capture::default();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer({
            let capture = capture.clone();
            move || capture.clone()
        })
        .finish();
    // Were this the only subscriber, a line that a test on another thread reaches first would be
    // taken to have no listener, from then on.
    let _second = tracing::Dispatch::new(NoSubscriber::new());
    let _guard = tracing::subscriber::set_default(subscriber);
    talk_it_through().await;
    fail_to_begin().await;

    let logs = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();
    for told in [
        "running a conversation with Codex",
        "item/never/heardOf",
        "rebuilding it",
    ] {
        assert!(logs.contains(told), "the capture works: {logs}");
    }
    let mut private = BTreeSet::from([ADDRESS, "example.com", "secret-"].map(str::to_owned));
    Recording::of(TALK)
        .lines()
        .for_each(|line| contents(line, &mut private));
    for said in ["hello", "write first.txt", "A brown square."] {
        assert!(private.contains(said), "{private:?}");
    }
    for said in &private {
        assert!(
            !logs.contains(said.as_str()),
            "{said:?} is in the log: {logs}"
        );
    }
}
