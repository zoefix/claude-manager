//! An account that has both, the whole way (`remote.md`, 〈Codex〉): a phone begins a conversation
//! with Claude and one with Codex, is notified of what each of them asks to run and by whom, and
//! allows both. How much of each is used stands apart, and a phone that does not know Codex
//! reads the account as it did before there was one, sends Codex no words, and is told that it
//! has no terminal.

use cm_proto::chat::{ChatListQuery, ConversationState, Provider};
use cm_proto::{InstanceTarget, method};
use cm_remote::api::{ApiError, BusyReason};
use cm_remote::{PushMessage, PushMessageDetail};
use serde_json::{Value, json};

use crate::codex_branches::{Talk, card_asked, session};
use crate::flow::permission;
use crate::support::{commands_until, event, parse_lines};
use crate::terminal::not_hosted;

const TO_CODEX: &str = "Run the tests";
const CODEX_RUNS: &str = "cargo test";
const MORE: &str = "And the docs";
const TO_CLAUDE: &str = "Read the log";
const CLAUDE_RUNS: &str = "tail build.log";

/// The approval that waits there: its card, and what would run.
fn asked(opened: &Value) -> Option<(String, String)> {
    let card = card_asked(opened)?;
    let command = card["body"]["ask"]["subject"].as_str()?;
    Some((card["id"].as_str()?.to_owned(), command.to_owned()))
}

/// The phone is notified that `provider` wants to run `command` in `chat`, reads the card there
/// and says yes.
async fn allows(talk: &mut Talk, chat: &Value, provider: Provider, command: &str) {
    let id = uuid::Uuid::parse_str(session(chat)).unwrap().into_bytes();
    let is_it = |push: &PushMessage| push.conversation == Some(id);
    let push = talk.computer.approval(&mut talk.phone, is_it).await;
    assert_eq!(push.provider, provider);
    let Some(PushMessageDetail::Command { command: told, .. }) = &push.detail else {
        panic!("not a command: {push:?}");
    };
    assert_eq!(told.text, command);

    let opened = talk.reads(chat, |read| asked(read).is_some()).await;
    let (card, told) = asked(&opened).unwrap();
    assert_eq!(told, command);
    assert_eq!(push.card.as_ref(), Some(&card));
    let answer = json!({"kind": "permission", "decision": "allow"});
    let yes = json!({"kind": "answer", "card": card, "answer": answer});
    talk.act(chat, yes).await;
}

/// How the computer's own list has `chat`.
async fn at_the_computer(talk: &Talk, chat: &Value) -> ConversationState {
    let app = &talk.computer.served.app;
    let listed = app.call::<method::ChatList>(ChatListQuery::default());
    let live = listed.await.unwrap().live;
    let row = live.iter().find(|row| row.chat.session == session(chat));
    row.unwrap().state
}

/// An app from before Codex told the person that Claude gets their words. Of any for `codex` it
/// is told that this is done at the computer, and they go nowhere. Nothing says that of the
/// conversation itself: not there, not to a phone that knows Codex, and not at the computer.
async fn sends_it_no_words(talk: &mut Talk, codex: &Value) {
    let shown = at_the_computer(talk, codex).await;
    let send = json!({"kind": "send", "text": MORE});
    for (method, asked) in [
        (
            "chat.command",
            json!({"chat": codex, "key": "older-1", "action": send}),
        ),
        (
            "chat.resume",
            json!({"chat": codex, "key": "older-2", "text": MORE}),
        ),
    ] {
        let told = talk.phone.call(method, asked).await;
        let reason = BusyReason::InTerminal;
        assert_eq!(told, Err(ApiError::Busy { reason }), "{method}");
    }
    for features in [json!([]), json!(["codex"])] {
        let hello = json!({"chat": {"protocol": 1}, "features": features});
        talk.phone.call("computer.get", hello).await.unwrap();
        let read = talk.reads(codex, |_| true).await;
        assert_eq!(read["status"].get("cannotSend"), None, "{read}");
        assert!(!read.to_string().contains(MORE), "{read}");
    }
    assert_eq!(at_the_computer(talk, codex).await, shown);
}

/// What is used of each window, in percent, as the phone reads it.
fn used(quota: &Value) -> Vec<(&str, u64)> {
    let windows = quota["windows"].as_array().unwrap().iter();
    let read = windows.map(|window| {
        let percent = window["usedPercent"].as_u64().unwrap();
        (window["kind"].as_str().unwrap(), percent)
    });
    read.collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_talks_with_both_of_an_account_and_reads_the_usage_of_each_apart() {
    let mut talk = Talk::ready().await;
    let prefs = json!({"language": "zh-Hans", "isDetailed": true, "kinds": ["needsYou"]});
    talk.phone.call("push.setPrefs", prefs).await.unwrap();

    // Each of them wants to run something, in a conversation of its own.
    let codex = talk.start(TO_CODEX, json!({})).await["chat"].take();
    let turn = talk.guest().turn(TO_CODEX).await;
    assert_eq!(turn.thread(), session(&codex));
    let waits = turn.asks_to_run(CODEX_RUNS);
    let started = talk.start(TO_CLAUDE, json!({"provider": "claude"})).await;
    let (claude, host) = (&started["chat"], started["host"].as_str().unwrap());
    let served = &talk.computer.served;
    served.hello(host, 1, session(claude)).await;
    let bridge = served.run.bridge(host);
    commands_until(&bridge, |command| command["type"] == "fill_prompt").await;
    served.run.say(
        host,
        &[
            event(json!({"kind": "turn_start", "turn": "t1", "session": session(claude)})),
            event(json!({"kind": "user", "text": TO_CLAUDE, "origin": "composer", "images": 0})),
            permission("p1", CLAUDE_RUNS),
        ],
    );

    // A yes goes to the one that asked, and to no other.
    let is_answer = |command: &Value| command["type"] == "answer";
    allows(&mut talk, &codex, Provider::Codex, CODEX_RUNS).await;
    assert_eq!(waits.answer().await, json!({"decision": "accept"}));
    let given = std::fs::read(bridge.join("commands.jsonl")).unwrap();
    assert!(!parse_lines(&given).iter().any(is_answer));
    allows(&mut talk, claude, Provider::Claude, CLAUDE_RUNS).await;
    let given = commands_until(&bridge, is_answer).await;
    assert_eq!(given.last().unwrap()["decision"], "allow");

    // The list says whom each is with; of Claude's, as ever, nothing.
    let list = talk.phone.call("chat.list", json!({})).await.unwrap();
    let live = list["live"].as_array().unwrap();
    let whose = |chat: &Value| {
        let entry = live.iter().find(|entry| entry["chat"] == *chat);
        entry.unwrap_or_else(|| panic!("{list}")).get("provider")
    };
    assert_eq!(whose(&codex), Some(&json!("codex")));
    assert_eq!(whose(claude), None);

    // Codex's five hours are used up, and Claude works on.
    let claudes = [("five_hour", 30.0, Some("2030-01-01T00:00:00Z"))];
    let heard = cm_daemon::testing::report_usage(talk.computer.data(), talk.work, &claudes);
    heard.await.unwrap();
    talk.guest().set_used(100);
    let work = InstanceTarget {
        instance: talk.work.to_string(),
    };
    let app = &talk.computer.served.app;
    app.call::<method::CodexRefresh>(work).await.unwrap();
    let account = talk.overview().await;
    let (claudes, codexs) = (&account["quota"], &account["codex"]["quota"]);
    assert_eq!(used(claudes), [("five_hour", 30)]);
    assert_eq!(claudes["state"], "available");
    let expected = [("codex_five_hour", 100), ("codex_weekly", 40)];
    assert_eq!(used(codexs), expected);
    assert_eq!(codexs["state"], "limited");
    assert_eq!(codexs["window"], "codex_five_hour");

    // To the same phone with an app from before that, only Claude's is there, unchanged.
    let older = json!({"chat": {"protocol": 1}});
    talk.phone.call("computer.get", older).await.unwrap();
    let before = talk.overview().await;
    assert_eq!(before.get("codex"), None);
    assert_eq!(before["quota"], *claudes);
    sends_it_no_words(&mut talk, &codex).await;
    not_hosted(&talk.computer, &mut talk.phone, codex).await;
    talk.computer.served.stop().await;
}
