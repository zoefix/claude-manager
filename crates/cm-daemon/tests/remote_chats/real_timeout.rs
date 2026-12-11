//! A card nobody answers while Claude Code lets the plugin's hook wait, through the real plugin and
//! the real bridge (`real_linux.rs`), with the hooks' time made short: the plugin takes the card
//! back before the hook's limit, the bridge tells the app it expired, Claude Code shows its own
//! dialog in the terminal, the phone and the computer say it moved there and refuse an answer
//! given after, and the terminal's answer lets the conversation go on. A plugin that stops asking
//! has its card withdrawn by the bridge itself; one whose `claude` is killed loses it with the
//! conversation the daemon starts again, and no answer reaches anything.

use std::time::Duration;

use bytes::Bytes;
use cm_client::HeldEvent;
use cm_daemon::testing::chat_now;
use cm_proto::chat::{AttentionReason, ChatNeed, ChatRef, ConversationState};
use cm_proto::{ErrorCode, ViewerPlace};
use cm_remote::api::{ApiError, BusyReason, Missing};
use serde_json::{Value, json};

use crate::common::WAIT;
use crate::real_linux::{RealLinux, bridge_lines, outcome_of, outcomes, trouble};
use crate::real_plugin::{
    allow_full_access, answer, need_until, phone_opened, phone_starts, waiting_card,
};
use crate::setup::{Computer, PhoneLink};

/// How long each hook may run here: the card goes back with a quarter of it left.
const BUDGET_MS: u64 = 6_000;

fn moved(reason: AttentionReason) -> Option<ChatNeed> {
    Some(ChatNeed::Terminal {
        reason,
        is_expired: true,
        prompt: None,
    })
}

/// The conversation's need once it says a card moved to the terminal.
async fn moved_need(computer: &Computer, chat: &ChatRef) -> Option<ChatNeed> {
    need_until(computer, chat, |need| {
        matches!(
            need,
            Some(ChatNeed::Terminal {
                is_expired: true,
                ..
            })
        )
    })
    .await
}

/// The bridge's lines of the kind given, as JSON.
fn said(computer: &Computer, kind: &str) -> Vec<Value> {
    bridge_lines(computer.data())
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["type"] == kind)
        .collect()
}

/// Whether the bridge withdrew request `id` as expired.
fn expired(computer: &Computer, id: &str) -> bool {
    said(computer, "permission_cancel")
        .iter()
        .any(|line| line["id"] == id && line["reason"] == "expired")
}

/// Claude Code's dialog in the terminal of `host`, answered with its first option.
async fn answer_in_the_terminal(computer: &Computer, host: &str) {
    let mut pane = computer.served.run.terminal(host).await;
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
}

/// What the phone is told when it picks Postgres for the question `card` now.
async fn phone_answers(
    phone: &mut PhoneLink,
    chat: &ChatRef,
    key: &str,
    card: &str,
) -> Result<Value, ApiError> {
    let picked = json!({"kind": "question", "answers": [{"labels": ["Postgres"]}]});
    phone
        .call("chat.command", answer(chat, key, card, picked))
        .await
}

const EXPIRED: ApiError = ApiError::Busy {
    reason: BusyReason::Expired,
};

fn no_skip(computer: &Computer) {
    let ctl = computer.served.run.ctl.path();
    let done = outcomes(ctl, 1);
    assert!(
        done.iter().all(|entry| entry.get("skipped").is_none()),
        "the card went back before Claude Code skipped the hook: {done:?}; {}",
        trouble(ctl, 1)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_question_nobody_answers_in_time_moves_to_the_terminal_and_is_answered_there() {
    let linux = RealLinux::new().with_hook_budget(BUDGET_MS);
    let mut computer = Computer::start_with(linux.players()).await;
    let ctl = computer.served.run.ctl.path().to_owned();
    let mut phone = computer.pair().await;
    allow_full_access(&computer, &phone).await;
    let (host, chat) = phone_starts(&mut phone, "auto", "ask me a question").await;
    let card = waiting_card(&computer, &chat).await;

    // Before the hook's limit, the card goes back and Claude Code asks in the terminal.
    assert_eq!(
        moved_need(&computer, &chat).await,
        moved(AttentionReason::Question)
    );
    let id = card.trim_start_matches("request-");
    assert!(expired(&computer, id), "{}", bridge_lines(computer.data()));
    let asked = outcome_of(&ctl, 1, "AskUserQuestion").await;
    assert_eq!(asked["dialog"], true, "{asked}");
    no_skip(&computer);
    let now = chat_now(computer.data(), &chat).await.unwrap().unwrap();
    assert!(now.cards.is_empty(), "{:?}", now.cards);
    assert_eq!(now.status.state, ConversationState::NeedsAnswer);
    let away = phone_opened(&mut phone, &chat).await.to_string();
    assert!(
        away.contains(r#""isExpired":true"#) && away.contains(r#""state":"inTerminal""#),
        "{away}"
    );

    // An answer that comes after is refused, on the phone and at the computer, and never taken.
    let refused = phone_answers(&mut phone, &chat, "p-late", &card).await;
    assert_eq!(refused, Err(EXPIRED));
    let picked = json!({"kind": "question", "answers": [{"labels": ["SQLite"]}]});
    let action = json!({"kind": "answer", "card": card, "answer": picked});
    let at_desk = computer
        .served
        .command(&chat, "t-late", action, None)
        .await
        .unwrap_err();
    assert_eq!(
        (at_desk.code, at_desk.param("reason")),
        (ErrorCode::Busy, Some("expired"))
    );
    assert!(said(&computer, "answered").is_empty());

    // Answered in the terminal, the conversation goes on, and says so everywhere.
    answer_in_the_terminal(&computer, &host).await;
    need_until(&computer, &chat, |need| need.is_none()).await;
    let ran = outcome_of(&ctl, 1, "AskUserQuestion").await;
    let done = outcomes(&ctl, 1);
    assert!(
        done.iter()
            .any(|entry| entry["tool"] == "AskUserQuestion" && entry.get("ran").is_some()),
        "{ran} {done:?}"
    );
    let now = chat_now(computer.data(), &chat).await.unwrap().unwrap();
    assert_ne!(now.status.state, ConversationState::NeedsAnswer);
    assert_eq!(now.status.cannot_send, None);
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_permission_nobody_answers_in_time_moves_to_the_terminal_and_the_tab_says_so() {
    let linux = RealLinux::new().with_hook_budget(BUDGET_MS);
    let mut computer = Computer::start_with(linux.players()).await;
    let ctl = computer.served.run.ctl.path().to_owned();
    let mut phone = computer.pair().await;
    let (host, chat) = phone_starts(&mut phone, "default", "touch notes.txt").await;
    let card = waiting_card(&computer, &chat).await;
    let mut tab = computer.served.watch(&chat, "main", ViewerPlace::Tab).await;

    assert_eq!(
        moved_need(&computer, &chat).await,
        moved(AttentionReason::Permission)
    );
    no_skip(&computer);
    let now = chat_now(computer.data(), &chat).await.unwrap().unwrap();
    assert_eq!(now.status.state, ConversationState::NeedsApproval);
    // The tab hears the card move, as its own watch: no answer buttons are left for it.
    let seen = crate::served::until(&mut tab, |item| {
        format!("{item:?}").contains("InTerminal { is_expired: true }")
    })
    .await;
    assert!(!seen.is_empty());
    let allow = json!({"kind": "permission", "decision": "allow"});
    let late = phone
        .call("chat.command", answer(&chat, "p-late", &card, allow))
        .await;
    assert_eq!(late, Err(EXPIRED));

    answer_in_the_terminal(&computer, &host).await;
    need_until(&computer, &chat, |need| need.is_none()).await;
    let done = outcomes(&ctl, 1);
    assert!(
        done.iter()
            .any(|entry| entry["tool"] == "Bash" && entry.get("ran").is_some()),
        "{done:?}"
    );
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_card_the_plugin_stopped_asking_about_is_withdrawn_by_the_bridge() {
    // Long enough that the bridge, not the hook's limit, takes the card away.
    let linux = RealLinux::new().with_hook_budget(40_000).with_unwatched(2);
    let mut computer = Computer::start_with(linux.players()).await;
    let mut phone = computer.pair().await;
    allow_full_access(&computer, &phone).await;
    let (host, chat) = phone_starts(&mut phone, "auto", "ask me a question").await;
    let card = waiting_card(&computer, &chat).await;

    // The plugin asks the bridge nothing more, as a hook that hangs or was skipped.
    let pane = computer.served.run.terminal(&host).await;
    pane.control()
        .send_input(Bytes::from_static(b"\x13"))
        .await
        .unwrap();
    // The poll it had under way still counts until the bridge lets it go, 20 s at most.
    let id = card.trim_start_matches("request-");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(40);
    while !expired(&computer, id) {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the bridge never withdrew it: {}",
            bridge_lines(computer.data())
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(
        moved_need(&computer, &chat).await,
        moved(AttentionReason::Question)
    );
    let refused = phone_answers(&mut phone, &chat, "p-late", &card).await;
    assert_eq!(refused, Err(EXPIRED));
    assert!(said(&computer, "answered").is_empty());
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_card_whose_claude_was_killed_is_withdrawn_and_never_answered() {
    let linux = RealLinux::new().with_unwatched(2);
    let mut computer = Computer::start_with(linux.players()).await;
    let ctl = computer.served.run.ctl.path().to_owned();
    let mut phone = computer.pair().await;
    allow_full_access(&computer, &phone).await;
    let (_, chat) = phone_starts(&mut phone, "auto", "ask me a question").await;
    let card = waiting_card(&computer, &chat).await;

    let pid: u32 = std::fs::read_to_string(ctl.join("claude-1.pid"))
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    // The test's own `claude`, by the pid it wrote.
    let mut kill = std::process::Command::new("/bin/kill");
    kill.args(["-KILL", &pid.to_string()]);
    let killed = cm_platform::spawn_std_child(&mut kill)
        .unwrap()
        .wait()
        .unwrap();
    assert!(killed.success());

    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let now = chat_now(computer.data(), &chat).await.unwrap().unwrap();
        if now.cards.iter().all(|waiting| waiting.card != card) {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the card still waits: {:?}; the bridge said:\n{}",
            now.status,
            bridge_lines(computer.data())
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    // The daemon starts the conversation again without the card: an answer to it finds none.
    let late = phone_answers(&mut phone, &chat, "p-late", &card).await;
    assert_eq!(
        late,
        Err(ApiError::NotFound {
            what: Missing::Card
        })
    );
    assert!(said(&computer, "answered").is_empty());
    computer.served.stop().await;
}
