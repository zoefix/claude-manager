//! The iPhone's Live Activity the whole way (docs/live-activity.md §6.5): a conversation replies
//! and the server is told the computer works; a card waits and, once its notification went, the
//! server is told it is urgent with the answer that notification offered, which the computer
//! takes; the turn ends and `done` follows the grace. What the conversation is called, the
//! command and the account's name go out only sealed: neither the bodies sent to the server nor
//! the daemon's log hold them, and the phone's push key opens them.

use std::io::Write;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use cm_proto::{InstancePatch, UpdateInstance, method};
use cm_remote::api::SeenDigest;
use cm_remote::live::{LiveKey, LiveNeedKind, LivePhase, LiveSummary};
use cm_remote::{ComputerId, PushMessageKind};
use serde_json::{Value, json};

use crate::setup::{Computer, PhoneLink};
use crate::support::{SESSION, event};

/// The conversation's first words, so its title.
const TITLE: &str = "Ttl4Kq9ZmW2xRb7Np3Lc8Vd6Hs1Fy5Ja";
const COMMAND: &str = "Cmd8Wp3QzX6kLm2Rt9Vb4Ny7Hc1Js5Gd";
const ACCOUNT: &str = "Acc2Hn7Tq4Lp9Xw3Zk8Mb6Rv1Gs5Fd0J";
/// What of the account's name fits a summary's 24 bytes beside the three of its "…".
const ACCOUNT_SHOWN: usize = 21;
const PATIENCE: Duration = Duration::from_secs(60);

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Everything the daemon logs in this test program from now on.
fn log() -> &'static Captured {
    static LOG: OnceLock<Captured> = OnceLock::new();
    LOG.get_or_init(|| {
        let captured = Captured::default();
        let writer = captured.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_env_filter("cm_daemon=debug,cm_remote=debug")
            .with_writer(move || writer.clone())
            .with_ansi(false)
            .without_time()
            .finish();
        tracing::subscriber::set_global_default(subscriber).unwrap();
        captured
    })
}

fn logged_since(at: usize) -> String {
    let bytes = log().0.lock().unwrap_or_else(PoisonError::into_inner);
    String::from_utf8_lossy(&bytes[at.min(bytes.len())..]).into_owned()
}

fn logged_len() -> usize {
    log().0.lock().unwrap_or_else(PoisonError::into_inner).len()
}

/// Each submission and this phone's summary in it, opened with its push key.
fn opened(computer: &Computer, phone: &PhoneLink) -> Vec<(Value, Option<LiveSummary>)> {
    let key = LiveKey::derive(&phone.push_key);
    let device = phone.phone.device.to_string();
    computer
        .front
        .recorded()
        .lives
        .iter()
        .map(|submission| {
            let computer = ComputerId::parse(submission["computerId"].as_str().unwrap()).unwrap();
            let summary = submission["phones"]
                .as_array()
                .unwrap()
                .iter()
                .find(|one| one["device"] == device.as_str())
                .and_then(|one| one["state"].as_str())
                .map(|state| key.open(computer, state).expect("the phone opens it"));
            (submission.clone(), summary)
        })
        .collect()
}

async fn until<T>(
    computer: &Computer,
    phone: &mut PhoneLink,
    what: &str,
    found: impl Fn(&[(Value, Option<LiveSummary>)]) -> Option<T>,
) -> T {
    let deadline = tokio::time::Instant::now() + PATIENCE;
    loop {
        if let Some(found) = found(&opened(computer, phone)) {
            return found;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "never {what}: {:#?}",
            opened(computer, phone)
        );
        phone.idle(Duration::from_millis(200)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_live_activity_hears_a_conversation_work_wait_and_finish_sealed() {
    log();
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let prefs = json!({"language": "en", "isDetailed": true, "kinds": ["needsYou", "finished"]});
    phone.call("push.setPrefs", prefs).await.unwrap();
    let resume = json!({"resume": {"session": SESSION, "isFork": false}});
    let (host, started) = computer.served.start_chat(resume).await;
    computer.served.hello(&host, 1, SESSION).await;
    // The account is called by a marker from now on.
    let rename = UpdateInstance {
        id: cm_model::InstanceId::from(started.chat.instance.as_uuid()),
        patch: InstancePatch {
            name: Some(ACCOUNT.to_owned()),
            ..InstancePatch::default()
        },
    };
    computer
        .served
        .app
        .call::<method::InstanceUpdate>(rename)
        .await
        .unwrap();
    let bodies_from = computer.front.recorded().bodies.len();
    let logged_from = logged_len();

    // It replies: the computer works.
    computer.served.run.say(
        &host,
        &[
            event(json!({"kind": "user", "text": TITLE, "origin": "composer", "images": 0})),
            event(json!({"kind": "turn_start", "turn": "t1", "session": SESSION})),
        ],
    );
    let working = until(&computer, &mut phone, "working", |lives| {
        lives
            .iter()
            .find(|(submission, _)| submission["active"] == true)
            .cloned()
    })
    .await;
    assert_eq!(working.0["urgent"], false);
    let summary = working.1.unwrap();
    assert_eq!(summary.p, LivePhase::Run);
    assert_eq!(
        summary.i[0].x.as_ref().unwrap().k,
        cm_remote::live::LiveStepKind::Reply
    );

    // A card waits: first its notification, then the urgent summary offering what it offered.
    computer.served.run.say(
        &host,
        &[
            json!({"type": "permission", "id": "p1", "kind": "permission",
            "tool": "Bash", "input": {"command": format!("echo {COMMAND}")},
            "canRemember": false}),
        ],
    );
    let urgent = until(&computer, &mut phone, "urgent", |lives| {
        lives
            .iter()
            .find(|(submission, _)| submission["urgent"] == true)
            .cloned()
    })
    .await;
    let approval = computer
        .pushes(&phone.push_key)
        .into_iter()
        .find(|message| message.kind == PushMessageKind::Approval)
        .expect("the card's notification went first");
    let need = urgent.1.unwrap().y.expect("a need");
    assert_eq!(need.k, LiveNeedKind::Approval);
    assert_eq!(need.q, Some(format!("echo {COMMAND}")));
    let answer = need.ans.expect("its answer");
    assert_eq!(answer.s, Some(SeenDigest::of(&approval).to_hex()));

    // The phone answers from the Live Activity as from the notification.
    let allow = json!({
        "chat": {"instance": answer.a, "session": answer.c}, "key": "live-1",
        "action": {"kind": "answer", "card": answer.k,
            "answer": {"kind": "permission", "decision": "allow"}},
        "seen": answer.s,
    });
    let answered = phone.call("chat.command", allow).await.unwrap();
    assert_eq!(answered["outcome"], "done", "{answered}");

    // The turn ends: after the grace, done.
    computer.served.run.say(
        &host,
        &[
            event(json!({"kind": "text", "turn": "t1", "block": "b1", "text": "All done."})),
            event(json!({"kind": "turn_end", "turn": "t1", "reason": "end_turn", "detail": ""})),
        ],
    );
    let done = until(&computer, &mut phone, "done", |lives| {
        lives
            .iter()
            .find(|(_, summary)| {
                summary
                    .as_ref()
                    .is_some_and(|summary| summary.p == LivePhase::Done)
            })
            .cloned()
    })
    .await;
    assert_eq!(done.0["active"], false);
    assert_eq!(done.0["urgent"], false);
    assert!(done.1.unwrap().d >= 1);

    // Sealed, the markers are there; in the clear, nowhere.
    let lives = opened(&computer, &phone);
    let sealed: String = lives
        .iter()
        .filter_map(|(_, summary)| summary.as_ref())
        .map(|summary| serde_json::to_string(summary).unwrap())
        .collect();
    assert!(sealed.contains(TITLE), "{sealed}");
    assert!(sealed.contains(COMMAND), "{sealed}");
    assert!(sealed.contains(&ACCOUNT[..ACCOUNT_SHOWN]), "{sealed}");
    let bodies: Vec<String> = computer.front.recorded().bodies[bodies_from..]
        .iter()
        .map(|body| String::from_utf8_lossy(body).into_owned())
        .collect();
    let logged = logged_since(logged_from);
    assert!(
        logged.contains("live activity summaries go out"),
        "the log is captured"
    );
    for marker in [TITLE, COMMAND, ACCOUNT, &ACCOUNT[..ACCOUNT_SHOWN]] {
        for body in &bodies {
            assert!(!body.contains(marker), "{marker} went out in {body}");
        }
        assert!(!logged.contains(marker), "{marker} is in the log");
    }
    computer.served.stop().await;
}
