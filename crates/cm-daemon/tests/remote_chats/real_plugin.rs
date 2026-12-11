//! What Claude asks in a conversation the daemon runs, through the real `cm` plugin and the real
//! bridge (`real_linux.rs`), never the scripts the other tests drive: a question, a plan and a
//! permission request each reach the phone and the computer as a card, the answer given on either
//! goes back to the plugin and becomes its hook's answer to Claude Code, and nothing is left to
//! the terminal's own dialog. In conversations a phone started (in auto mode and with manual
//! approval) and in one the computer's tab started, each in a Linux laid out as Claude Manager
//! lays out an account's at boot. And in an organization's Linux, whose managed settings seat
//! Claude Code's security plugin above the plugin: what the phone and the computer are told
//! instead of a card, and that the terminal still answers it (`docs/organizations.md`).

use std::time::Duration;

use bytes::Bytes;
use cm_client::{ChatWatch, ChatWatchItem, HeldEvent};
use cm_daemon::testing::chat_now;
use cm_proto::chat::{AttentionReason, ChatNeed, ChatRef, ConversationState};
use cm_proto::{UpdatePairedPhone, ViewerPlace, method};
use serde_json::{Value, json};

use crate::common::WAIT;
use crate::real_linux::{RealLinux, bridge_lines, outcome_of, outcomes, trouble};
use crate::served::next;
use crate::setup::{Computer, PhoneLink};

pub(crate) const QUESTION: &str = "Which database?";

pub(crate) async fn allow_full_access(computer: &Computer, phone: &PhoneLink) {
    let update = UpdatePairedPhone {
        phone: phone.id.clone(),
        name: None,
        can_send: None,
        can_answer: None,
        can_use_full_access: Some(true),
        can_start_stop: None,
        can_use_terminal: None,
    };
    computer
        .served
        .app
        .call::<method::RemotePhoneSet>(update)
        .await
        .unwrap();
}

/// The phone starts a conversation in `mode` with `text`, which names the call Claude makes: its
/// host and the conversation.
pub(crate) async fn phone_starts(
    phone: &mut PhoneLink,
    mode: &str,
    text: &str,
) -> (String, ChatRef) {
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
    let start = json!({"account": account, "folder": folder, "key": "p-start", "text": text,
        "mode": mode});
    let started = phone.call("chat.start", start).await.unwrap();
    let host = started["host"].as_str().unwrap().to_owned();
    (
        host,
        serde_json::from_value(started["chat"].clone()).unwrap(),
    )
}

/// The card `chat` waits on, once it waits on one: its item's id. Says what Claude Code did
/// instead when none comes.
pub(crate) async fn waiting_card(computer: &Computer, chat: &ChatRef) -> String {
    let data = computer.data();
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let now = chat_now(data, chat).await.unwrap().unwrap();
        if let Some(card) = now.cards.first() {
            return card.card.clone();
        }
        let ctl = computer.served.run.ctl.path();
        assert!(
            tokio::time::Instant::now() < deadline,
            "no card; the conversation stands at {:?}, Claude Code did {:?} and said {:?}, \
             and the bridge said:\n{}",
            now.status,
            outcomes(ctl, 1),
            trouble(ctl, 1),
            bridge_lines(data)
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// What the computer's tab opens with, as JSON.
async fn tab_opened(computer: &Computer, chat: &ChatRef) -> (ChatWatch, String) {
    let mut tab = computer.served.watch(chat, "main", ViewerPlace::Tab).await;
    let ChatWatchItem::Opened(opened) = next(&mut tab).await else {
        panic!("a watch opens first");
    };
    (tab, serde_json::to_string(&opened).unwrap())
}

/// The phone's snapshot of `chat`, as JSON.
pub(crate) async fn phone_opened(phone: &mut PhoneLink, chat: &ChatRef) -> Value {
    let chat = serde_json::to_value(chat).unwrap();
    phone
        .call("chat.open", json!({"chat": chat}))
        .await
        .unwrap()
}

pub(crate) fn answer(chat: &ChatRef, key: &str, card: &str, answer: Value) -> Value {
    json!({"chat": chat, "key": key, "action": {"kind": "answer", "card": card, "answer": answer}})
}

fn no_dialog(computer: &Computer) {
    let done = outcomes(computer.served.run.ctl.path(), 1);
    assert!(
        done.iter().all(|entry| entry.get("dialog").is_none()),
        "nothing was left to the terminal: {done:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_question_in_a_conversation_a_phone_started_in_auto_mode_is_a_card_on_both() {
    let linux = RealLinux::new();
    let mut computer = Computer::start_with(linux.players()).await;
    let mut phone = computer.pair().await;
    allow_full_access(&computer, &phone).await;
    let (_, chat) = phone_starts(&mut phone, "auto", "ask me a question").await;

    let card = waiting_card(&computer, &chat).await;
    let now = chat_now(computer.data(), &chat).await.unwrap().unwrap();
    assert_eq!(now.status.state, ConversationState::NeedsAnswer);
    assert_eq!(now.status.need, Some(ChatNeed::Questions { count: 1 }));
    let away = phone_opened(&mut phone, &chat).await.to_string();
    assert!(away.contains(&card) && away.contains(QUESTION), "{away}");
    // The computer takes it up as a tab: the same card.
    let (_tab, shown) = tab_opened(&computer, &chat).await;
    assert!(shown.contains(&card) && shown.contains(QUESTION), "{shown}");

    let picked = json!({"kind": "question", "answers": [{"labels": ["Postgres"]}]});
    phone
        .call("chat.command", answer(&chat, "p-answer", &card, picked))
        .await
        .unwrap();
    let ctl = computer.served.run.ctl.path();
    let ran = outcome_of(ctl, 1, "AskUserQuestion").await;
    assert_eq!(
        ran["ran"]["answers"],
        json!({ QUESTION: "Postgres" }),
        "{ran}"
    );
    no_dialog(&computer);
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_permission_and_a_plan_with_manual_approval_are_cards_the_phone_answers() {
    let linux = RealLinux::new();
    let mut computer = Computer::start_with(linux.players()).await;
    let mut phone = computer.pair().await;
    let (_, chat) = phone_starts(&mut phone, "default", "touch notes.txt").await;

    let card = waiting_card(&computer, &chat).await;
    let now = chat_now(computer.data(), &chat).await.unwrap().unwrap();
    assert_eq!(now.status.state, ConversationState::NeedsApproval);
    assert!(
        matches!(&now.status.need, Some(ChatNeed::Approval { subject, .. }) if subject == "touch notes.txt"),
        "{:?}",
        now.status.need
    );
    let allow = json!({"kind": "permission", "decision": "allow"});
    phone
        .call("chat.command", answer(&chat, "p-allow", &card, allow))
        .await
        .unwrap();
    let ctl = computer.served.run.ctl.path().to_owned();
    let ran = outcome_of(&ctl, 1, "Bash").await;
    assert_eq!(ran["ran"]["command"], "touch notes.txt", "{ran}");

    let wire = serde_json::to_value(&chat).unwrap();
    let send =
        json!({"chat": wire, "key": "p-plan", "action": {"kind": "send", "text": "plan it"}});
    phone.call("chat.command", send).await.unwrap();
    let plan = waiting_card(&computer, &chat).await;
    let now = chat_now(computer.data(), &chat).await.unwrap().unwrap();
    assert_eq!(now.status.state, ConversationState::NeedsPlanReview);
    let approve = json!({"kind": "plan", "decision": {"kind": "approve", "then": "default"}});
    phone
        .call("chat.command", answer(&chat, "p-approve", &plan, approve))
        .await
        .unwrap();
    let ran = outcome_of(&ctl, 1, "ExitPlanMode").await;
    assert!(ran.get("ran").is_some(), "{ran}");
    no_dialog(&computer);
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_question_in_a_conversation_the_computer_started_in_auto_mode_is_a_card_it_answers() {
    let linux = RealLinux::new();
    let computer = Computer::start_with(linux.players()).await;
    let served = &computer.served;
    let (_, started) = served
        .start_chat(json!({"mode": "auto", "text": "ask me a question"}))
        .await;
    let chat = started.chat;

    let card = waiting_card(&computer, &chat).await;
    let (_tab, shown) = tab_opened(&computer, &chat).await;
    assert!(shown.contains(&card) && shown.contains(QUESTION), "{shown}");
    let picked = json!({"kind": "question", "answers": [{"labels": ["SQLite"]}]});
    let action = json!({"kind": "answer", "card": card, "answer": picked});
    served
        .command(&chat, "t-answer", action, None)
        .await
        .unwrap();
    let ctl = served.run.ctl.path();
    let ran = outcome_of(ctl, 1, "AskUserQuestion").await;
    assert_eq!(
        ran["ran"]["answers"],
        json!({ QUESTION: "SQLite" }),
        "{ran}"
    );
    no_dialog(&computer);
    computer.served.stop().await;
}

/// The conversation's need once `wanted` takes it; says where it stands instead when it never
/// does.
pub(crate) async fn need_until(
    computer: &Computer,
    chat: &ChatRef,
    wanted: impl Fn(Option<&ChatNeed>) -> bool,
) -> Option<ChatNeed> {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let now = chat_now(computer.data(), chat).await.unwrap().unwrap();
        if wanted(now.status.need.as_ref()) {
            return now.status.need;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the conversation stands at {:?}; the bridge said:\n{}",
            now.status,
            bridge_lines(computer.data())
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_question_sent_past_the_plugin_waits_in_the_terminal_and_is_answered_there() {
    let linux = RealLinux::new();
    // An organization's managed settings, which seat Claude Code's security plugin outermost.
    let drops = linux.root().join("etc/claude-code/managed-settings.d");
    std::fs::create_dir_all(&drops).unwrap();
    std::fs::write(
        drops.join("90-organization.json"),
        r#"{"cleanupPeriodDays": 30}"#,
    )
    .unwrap();
    let mut computer = Computer::start_with(linux.players()).await;
    let ctl = computer.served.run.ctl.path().to_owned();
    let mut phone = computer.pair().await;
    allow_full_access(&computer, &phone).await;
    let (host, chat) = phone_starts(&mut phone, "auto", "ask me a question").await;

    // No card: the plugin saw the call start, never its question, and says it waits there.
    let need = need_until(&computer, &chat, |need| need.is_some()).await;
    assert_eq!(
        need,
        Some(ChatNeed::Terminal {
            reason: AttentionReason::Question,
            is_expired: false,
            prompt: None,
        })
    );
    let now = chat_now(computer.data(), &chat).await.unwrap().unwrap();
    assert!(now.cards.is_empty(), "{:?}", now.cards);
    let away = phone_opened(&mut phone, &chat).await;
    assert_eq!(
        away["opened"]["status"]["need"]["kind"], "terminal",
        "{away}"
    );
    let asked = outcome_of(&ctl, 1, "AskUserQuestion").await;
    assert_eq!(asked["dialog"], true, "{asked}");

    // At the computer, the same terminal shows Claude Code's dialog, and answers it.
    let mut pane = computer.served.run.terminal(&host).await;
    let mut shown = Vec::new();
    while !String::from_utf8_lossy(&shown).contains("Do you want to proceed?") {
        match tokio::time::timeout(WAIT, pane.next_event()).await {
            Ok(Some(HeldEvent::Stdout(bytes))) => shown.extend_from_slice(&bytes),
            Ok(Some(_)) => {}
            other => panic!("the dialog never showed: {other:?}"),
        }
    }
    pane.control()
        .send_input(Bytes::from_static(b"1"))
        .await
        .unwrap();
    need_until(&computer, &chat, |need| need.is_none()).await;
    let done = outcomes(&ctl, 1);
    assert!(
        done.iter()
            .any(|entry| entry["tool"] == "AskUserQuestion" && entry.get("ran").is_some()),
        "{done:?}"
    );
    computer.served.stop().await;
}
