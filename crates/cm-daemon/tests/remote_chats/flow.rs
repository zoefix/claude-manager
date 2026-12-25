//! A phone on a conversation the app started: it lists it, opens it and follows it, sends and
//! sees the reply, answers a card, and takes a queued message back whole with its image; it
//! cannot reach full access without the switch, and follows `/clear` to the conversation that
//! goes on. Nobody at the computer, a card that waits notifies it; with the app showing the
//! conversation and someone at the keyboard, none does, and the app's answer comes first.

use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_proto::ViewerPlace;
use cm_remote::api::{ApiError, BusyReason, PhoneCapability, running_hash};
use cm_remote::{PushMessageDetail, PushMessageKind};
use serde_json::{Value, json};

use crate::served::next;
use crate::setup::{Computer, PhoneLink};
use crate::support::{NEXT, commands_until, event};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01";
/// How long a busy computer may take to notify a phone once it is time to.
const LIMIT: Duration = Duration::from_secs(60);

fn is_added(kind: &'static str) -> impl Fn(&Value) -> bool {
    move |event| event["kind"] == "itemAdded" && event["item"]["body"]["kind"] == kind
}

fn approvals(computer: &Computer, phone: &PhoneLink) -> usize {
    computer
        .pushes(&phone.push_key)
        .iter()
        .filter(|message| message.kind == PushMessageKind::Approval)
        .count()
}

/// Waits until the phone was notified of `count` cards, the last one due within `due`.
async fn until_notified(computer: &Computer, phone: &mut PhoneLink, count: usize, due: Duration) {
    let deadline = tokio::time::Instant::now() + due + LIMIT;
    while approvals(computer, phone) < count {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the phone never heard of card {count}"
        );
        phone.idle(Duration::from_millis(200)).await;
    }
}

fn answer(chat: &Value, key: &str, card: &str, decision: &str) -> Value {
    json!({"chat": chat, "key": key, "action": {"kind": "answer", "card": card,
        "answer": {"kind": "permission", "decision": decision}}})
}

pub fn permission(id: &str, command: &str) -> Value {
    json!({"type": "permission", "id": id, "kind": "permission", "tool": "Bash",
        "input": {"command": command}, "canRemember": false})
}

/// The id of the next card the phone's stream adds.
async fn next_card(phone: &mut PhoneLink, stream: u64) -> String {
    let seen = phone.until(stream, is_added("card")).await;
    seen.last().unwrap()["item"]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

async fn upload(phone: &mut PhoneLink, account: &Value) -> String {
    let begun = phone
        .call(
            "image.begin",
            json!({"account": account, "mediaType": "image/png", "bytes": PNG.len()}),
        )
        .await
        .unwrap();
    let upload = begun["upload"].clone();
    phone
        .call(
            "image.part",
            json!({"upload": upload, "offset": 0, "data": STANDARD.encode(PNG),
                "sha256": running_hash(PNG)}),
        )
        .await
        .unwrap();
    let added = phone
        .call("image.finish", json!({"upload": upload}))
        .await
        .unwrap();
    added["id"].as_str().unwrap().to_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_follows_answers_and_takes_back_on_a_conversation_of_the_daemons() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let prefs = json!({"language": "zh-Hant-TW", "isDetailed": true,
        "kinds": ["needsYou", "finished", "failed"]});
    phone.call("push.setPrefs", prefs).await.unwrap();

    let (host, started) = computer.served.start_chat(json!({})).await;
    let session = started.chat.session.clone();
    computer.served.hello(&host, 1, &session).await;
    let chat = serde_json::to_value(&started.chat).unwrap();
    let bridge = computer.served.run.bridge(&host);

    let list = phone.call("chat.list", json!({})).await.unwrap();
    let listed = list["live"].as_array().unwrap();
    assert!(listed.iter().any(|entry| entry["chat"] == chat), "{list}");
    let opened = phone
        .call("chat.open", json!({"chat": chat}))
        .await
        .unwrap();
    assert_eq!(opened["opened"]["kind"], "snapshot");
    let stream = opened["subscription"].as_u64().unwrap();

    // A message from the phone goes in, and Claude's reply comes down its stream.
    let send = json!({"chat": chat, "key": "p-send",
        "action": {"kind": "send", "text": "hello from the phone"}});
    let sent = phone.call("chat.command", send).await.unwrap();
    assert_eq!(sent["outcome"], "done");
    let commands = commands_until(&bridge, |command| command["type"] == "fill_prompt").await;
    assert_eq!(commands.last().unwrap()["text"], "hello from the phone ");
    computer.served.run.say(
        &host,
        &[
            event(json!({"kind": "turn_start", "turn": "t1", "session": session})),
            event(
                json!({"kind": "user", "text": "hello from the phone", "origin": "composer", "images": 0}),
            ),
            event(json!({"kind": "text", "turn": "t1", "block": "b1", "text": "Hi, phone!"})),
            event(json!({"kind": "turn_end", "turn": "t1", "reason": "end_turn", "detail": ""})),
        ],
    );
    let seen = phone.until(stream, is_added("turnEnd")).await;
    let reply = seen
        .iter()
        .find(|event| is_added("assistant")(event))
        .expect("Claude's reply")["item"]["id"]
        .clone();
    let said = Value::Array(seen).to_string();
    assert!(said.contains("hello from the phone") && said.contains("Hi, phone!"));

    // Its history and a whole text, as a phone may read them.
    let page = phone
        .call(
            "chat.items",
            json!({"chat": chat, "cursor": format!("o{}", u64::MAX)}),
        )
        .await
        .unwrap();
    let items = page["items"].as_array().unwrap();
    assert!(items.iter().any(|item| item["id"] == reply), "{page}");
    assert!(items.len() <= 50 && !page.to_string().contains("\"ref\""));
    let whole = phone
        .call("chat.itemText", json!({"chat": chat, "item": reply}))
        .await
        .unwrap();
    assert_eq!(whole["text"], "Hi, phone!");

    // Its mode, from those it offers.
    let modes = opened["opened"]["controls"]["modes"].clone();
    assert!(
        modes
            .as_array()
            .is_some_and(|modes| modes.contains(&json!("plan"))),
        "{modes}"
    );
    let plan = json!({"chat": chat, "key": "p-plan",
        "action": {"kind": "setMode", "mode": "plan"}});
    let switched = phone.call("chat.command", plan).await.unwrap();
    assert_eq!(switched["outcome"], "done");

    // Nobody at the computer: the card waits five seconds, then the phone hears of it.
    let five_seconds = Duration::from_secs(5);
    let asked = tokio::time::Instant::now();
    computer.served.run.say(
        &host,
        &[
            event(json!({"kind": "turn_start", "turn": "t2", "session": session})),
            permission("p1", "pnpm test"),
        ],
    );
    let card = next_card(&mut phone, stream).await;
    until_notified(&computer, &mut phone, 1, five_seconds).await;
    assert!(asked.elapsed() >= five_seconds, "not before five seconds");
    let pushed = computer.pushes(&phone.push_key);
    let approval = pushed
        .iter()
        .find(|message| message.kind == PushMessageKind::Approval)
        .expect("a needs-you notification");
    assert_eq!(approval.card.as_deref(), Some(card.as_str()));
    assert!(matches!(&approval.detail,
        Some(PushMessageDetail::Command { command, .. }) if command.text == "pnpm test"));
    let answered = phone
        .call("chat.command", answer(&chat, "p-a1", &card, "allow"))
        .await
        .unwrap();
    assert_eq!(answered["outcome"], "done");
    let commands = commands_until(&bridge, |command| command["type"] == "answer").await;
    assert_eq!(commands.last().unwrap()["decision"], "allow");
    let by_phone = format!("phone-{}", phone.id);
    phone
        .until(stream, |event| {
            event["kind"] == "itemChanged"
                && event["item"]["body"]["state"]["viewer"]["id"] == by_phone.as_str()
        })
        .await;

    // The app shows it and someone is at the keyboard: the card reaches the phone all the same
    // (once the conversation's 30 seconds since its last notification passed), and the app's
    // answer counts first.
    let mut tab = computer
        .served
        .watch(&started.chat, "main", ViewerPlace::Tab)
        .await;
    next(&mut tab).await;
    cm_daemon::testing::touch_the_computer(computer.data(), true).unwrap();
    computer.served.run.say(&host, &[permission("p2", "ls")]);
    let second = next_card(&mut phone, stream).await;
    assert_ne!(second, card);
    until_notified(&computer, &mut phone, 2, Duration::from_secs(30)).await;
    let deny = json!({"kind": "answer", "card": second,
        "answer": {"kind": "permission", "decision": "deny"}});
    computer
        .served
        .command(&started.chat, "d-a2", deny, Some(tab.viewer()))
        .await
        .unwrap();
    let late = phone
        .call("chat.command", answer(&chat, "p-a2", &second, "allow"))
        .await
        .unwrap();
    assert_eq!(late["outcome"], "alreadyAnswered");
    assert_eq!(late["item"]["body"]["state"]["viewer"]["id"], "main:tab");
    cm_daemon::testing::touch_the_computer(computer.data(), false).unwrap();
    drop(tab);
    computer.served.run.say(
        &host,
        &[event(
            json!({"kind": "turn_end", "turn": "t2", "reason": "end_turn", "detail": ""}),
        )],
    );
    // The answer let this turn go on: that reply is over before the next one is waited for.
    phone.until(stream, is_added("turnEnd")).await;

    // A message queued while Claude works comes back whole, with its image, to the phone.
    computer.served.run.say(
        &host,
        &[event(
            json!({"kind": "turn_start", "turn": "t3", "session": session}),
        )],
    );
    phone
        .until(stream, |event| {
            event["kind"] == "statusChanged" && event["status"]["state"] == "replying"
        })
        .await;
    let image = upload(&mut phone, &chat["instance"]).await;
    let long = "長".repeat(3000);
    let queue = json!({"chat": chat, "key": "p-queue",
        "action": {"kind": "send", "text": long, "images": [image]}});
    let queued = phone.call("chat.command", queue).await.unwrap();
    assert_eq!(queued["outcome"], "queued");
    let changed = phone
        .until(stream, |event| {
            event["kind"] == "queueChanged"
                && event["queue"]
                    .as_array()
                    .is_some_and(|queue| !queue.is_empty())
        })
        .await;
    let entry = changed.last().unwrap()["queue"][0].clone();
    assert!(
        entry["text"].as_str().unwrap().chars().count() < 3000,
        "a preview"
    );
    let back = json!({"chat": chat, "key": "p-back",
        "action": {"kind": "unqueue", "entry": entry["id"], "isBackToBox": true}});
    let taken = phone.call("chat.command", back).await.unwrap();
    assert_eq!(taken["outcome"], "withdrawn");
    assert_eq!(taken["text"], long.as_str(), "the whole message");
    assert_eq!(taken["images"].as_array().unwrap().len(), 1);
    let stop = json!({"chat": chat, "key": "p-stop", "action": {"kind": "stop"}});
    let stopped = phone.call("chat.command", stop).await.unwrap();
    assert_eq!(stopped["outcome"], "done");
    computer.served.run.say(
        &host,
        &[event(
            json!({"kind": "turn_end", "turn": "t3", "reason": "end_turn", "detail": ""}),
        )],
    );

    // Without full access, no way to the modes that skip asking.
    for mode in ["bypass", "auto"] {
        let dangerous = json!({"chat": chat, "key": format!("p-{mode}"),
            "action": {"kind": "setMode", "mode": mode, "confirmDangerous": true}});
        let refused = phone.call("chat.command", dangerous).await.unwrap_err();
        assert_eq!(
            refused,
            ApiError::NotAllowed {
                capability: PhoneCapability::FullAccess
            }
        );
    }

    // `/clear`: the old log says where it went, and the list names what it took the place of.
    computer.served.run.say(
        &host,
        &[
            event(json!({"kind": "command_output", "name": "clear", "args": "", "text": ""})),
            event(json!({"kind": "turn_start", "turn": "t4", "session": NEXT})),
        ],
    );
    let cleared = phone
        .until(stream, |event| event["kind"] == "cleared")
        .await;
    assert_eq!(cleared.last().unwrap()["next"]["session"], NEXT);
    let deadline = tokio::time::Instant::now() + crate::common::patience();
    let successor = loop {
        let list = phone.call("chat.list", json!({})).await.unwrap();
        let found = list["live"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["chat"]["session"] == NEXT)
            .cloned();
        if let Some(found) = found {
            break found;
        }
        assert!(tokio::time::Instant::now() < deadline, "{list}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(successor["previous"], json!([session]));
    assert!(successor.get("parent").is_none(), "not a sub-session");
    let next_chat = successor["chat"].clone();
    let reopened = phone
        .call("chat.open", json!({"chat": next_chat}))
        .await
        .unwrap();
    assert_eq!(reopened["opened"]["chat"]["session"], NEXT);
    computer.served.run.say(
        &host,
        &[event(
            json!({"kind": "turn_end", "turn": "t4", "reason": "end_turn", "detail": ""}),
        )],
    );
    computer.served.stop().await;
}

/// Started at the computer with no mode named, a conversation says none until its `claude` shows
/// it: a phone that sends before that is to try again, and is not told it lacks full access.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_sent_before_the_mode_is_known_goes_once_it_is() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let (host, started) = computer.served.start_chat(json!({})).await;
    let send = json!({"chat": started.chat, "key": "p-early",
        "action": {"kind": "send", "text": "hello from the phone"}});
    let early = phone.call("chat.command", send.clone()).await.unwrap_err();
    let reason = BusyReason::Unknown;
    assert_eq!(early, ApiError::Busy { reason });

    let session = started.chat.session.clone();
    computer.served.hello(&host, 1, &session).await;
    let sent = phone.call("chat.command", send).await.unwrap();
    assert_eq!(sent["outcome"], "done");
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_starts_a_conversation_whose_host_goes_once_it_is_let_go() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let accounts = phone
        .call("computer.get", json!({"chat": {"protocol": 1}}))
        .await
        .unwrap();
    let account = accounts["accounts"][0]["id"].clone();
    let folders = phone
        .call("folder.list", json!({"account": account}))
        .await
        .unwrap();
    let folder = folders["folders"][0]["id"].clone();
    let start = json!({"account": account, "folder": folder, "key": "p-start",
        "text": "start from the phone"});
    let started = phone.call("chat.start", start).await.unwrap();
    let session = started["chat"]["session"].as_str().unwrap().to_owned();
    let host = started["host"].as_str().unwrap().to_owned();

    let hosts = computer.served.run.hosts().await;
    let made = hosts.iter().find(|listed| listed.id == host).unwrap();
    assert_eq!(made.record.0, json!({"madeFor": "phone"}));
    assert_eq!(
        made.cwd,
        crate::common::canonical(computer.served.run.project.path())
            .to_str()
            .unwrap()
    );
    computer.served.hello(&host, 1, &session).await;
    let bridge = computer.served.run.bridge(&host);
    let commands = commands_until(&bridge, |command| command["type"] == "fill_prompt").await;
    assert_eq!(commands.last().unwrap()["text"], "start from the phone ");
    let list = phone.call("chat.list", json!({})).await.unwrap();
    assert!(
        list["live"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["chat"]["session"] == session.as_str())
    );

    // Once its `claude` ended and nobody watched it a while, the host goes with it.
    std::fs::write(computer.served.run.ctl_file("claude-1.exit"), "0").unwrap();
    crate::served::eventually(|| async {
        !computer
            .served
            .run
            .hosts()
            .await
            .iter()
            .any(|listed| listed.id == host)
    })
    .await;
    computer.served.stop().await;
}
