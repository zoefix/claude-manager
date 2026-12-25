//! A conversation taken up again shows its past (docs/daemon-chat/stage2.md, 列表與歷史): read
//! while nothing runs it, then taken up in a tab at the computer on the daemon's engine, whose
//! memory starts empty: the snapshot says the record's latest page comes next, and that page
//! is the same for the tab and for a phone. What Claude Code writes itself on taking a session
//! up (its synthetic model's placeholder) is no answer of Claude's, anywhere.

use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_client::ChatWatchItem;
use cm_proto::chat::{ChatItemsQuery, ChatOpened, ChatSnapshot, ItemBody};
use cm_proto::{ChatHostTarget, ChatRecord, NewChatHost, ViewerPlace, method};
use serde_json::{Value, json};

use crate::accounts::{account, synced};
use crate::common::WAIT;
use crate::links::tab;
use crate::resumed::turn;
use crate::served::{has, next, until};
use crate::setup::Computer;

/// What Claude Code writes on taking up a session whose last word was the person's.
const PLACEHOLDER: &str = "No response requested.";

/// The record Claude Code keeps of `session` in the library, once it is there.
async fn record_of(library: &Path, session: &str) -> PathBuf {
    let name = format!("{session}.jsonl");
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let found = std::fs::read_dir(library)
            .into_iter()
            .flatten()
            .flatten()
            .map(|project| project.path().join(&name))
            .find(|path| path.is_file());
        if let Some(found) = found {
            return found;
        }
        assert!(tokio::time::Instant::now() < deadline, "no record");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Adds Claude Code's placeholder to the record after its last message, as taking the session
/// up does.
fn take_up_in_record(record: &Path, session: &str) {
    use std::io::Write;
    let held = std::fs::read_to_string(record).unwrap();
    let last: Value = serde_json::from_str(held.lines().last().unwrap()).unwrap();
    let line = json!({
        "type": "assistant", "uuid": "c0000000-0000-4000-8000-000000000001",
        "parentUuid": last["uuid"], "sessionId": session,
        "timestamp": "2026-11-23T08:00:00.000Z", "isApiErrorMessage": false,
        "message": {"id": "msg-placeholder", "role": "assistant", "model": "<synthetic>",
            "content": [{"type": "text", "text": PLACEHOLDER}]},
    });
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(record)
        .unwrap();
    writeln!(file, "{line}").unwrap();
}

fn texts(items: &[Value]) -> Vec<String> {
    items
        .iter()
        .filter_map(|item| item["body"]["text"].as_str().map(str::to_owned))
        .collect()
}

fn snapshot(item: &ChatWatchItem) -> &ChatSnapshot {
    match item {
        ChatWatchItem::Opened(ChatOpened::Snapshot(snapshot)) => snapshot,
        other => panic!("a snapshot: {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_conversation_taken_up_again_at_the_computer_shows_its_past_there_and_on_the_phone() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let run = &computer.served.run;
    synced(&run.client, account(&run.client, "Work").await).await;
    let library = computer.keep_records();
    let (first, session) = tab(&computer, "Work").await;
    turn(
        &computer,
        &first,
        &session,
        "t1",
        "fix the login page",
        "Done.",
    );
    let record = record_of(&library, &session).await;
    let app = &computer.served.app;
    app.call::<method::ChatHostEnd>(ChatHostTarget {
        host: first.clone(),
    })
    .await
    .unwrap();
    take_up_in_record(&record, &session);
    let chat = json!({"instance": account(&run.client, "Work").await.to_string(),
        "session": session});

    // Nothing runs it: a phone reads it as it is, without the placeholder.
    let read = phone
        .call("chat.open", json!({"chat": chat}))
        .await
        .unwrap();
    assert_eq!(read["opened"]["status"]["isLive"], false, "{read}");
    let read_items = read["opened"]["items"].as_array().cloned().unwrap();
    assert_eq!(texts(&read_items), ["fix the login page"], "{read}");

    // A tab at the computer takes it up on the daemon's engine.
    let host = app
        .call::<method::ChatHostCreate>(NewChatHost {
            instance: chat["instance"].as_str().unwrap().into(),
            cwd: run.project.path().to_str().unwrap().into(),
            record: ChatRecord(json!({"v": 2})),
            provider: None,
        })
        .await
        .unwrap();
    let started = computer
        .served
        .start_in(
            &host.id,
            json!({"resume": {"session": session, "isFork": false}}),
        )
        .await
        .unwrap();
    computer.served.hello(&host.id, 2, &session).await;
    let mut watch = computer
        .served
        .watch(&started.chat, "main", ViewerPlace::Tab)
        .await;
    let opened = next(&mut watch).await;
    let shown = snapshot(&opened);
    assert!(
        shown
            .items
            .iter()
            .all(|item| !matches!(item.body, ItemBody::User { .. })),
        "memory starts at the taking up: {:?}",
        shown.items
    );
    let cursor = shown.earlier.clone().expect("its past is a page away");
    let page = app
        .call::<method::ChatItems>(ChatItemsQuery {
            chat: started.chat.clone(),
            cursor: cursor.clone(),
            limit: None,
        })
        .await
        .unwrap();
    let tab_items: Vec<Value> = page
        .items
        .iter()
        .map(|item| serde_json::to_value(item).unwrap())
        .collect();
    assert_eq!(texts(&tab_items), ["fix the login page"], "no placeholder");

    // A phone opening it now is given the same past, the same way.
    let opened = phone
        .call("chat.open", json!({"chat": chat}))
        .await
        .unwrap();
    assert_eq!(opened["opened"]["status"]["isLive"], true, "{opened}");
    let earlier = opened["opened"]["earlier"].as_str().unwrap().to_owned();
    assert_eq!(earlier, cursor);
    let phone_page = phone
        .call(
            "chat.items",
            json!({"chat": opened["opened"]["chat"], "cursor": earlier}),
        )
        .await
        .unwrap();
    let ids = |items: &[Value]| -> Vec<String> {
        items
            .iter()
            .map(|item| item["id"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(
        ids(phone_page["items"].as_array().unwrap()),
        ids(&tab_items),
        "the phone reads the past the tab reads"
    );

    // What is said now follows, live.
    turn(
        &computer,
        &host.id,
        &session,
        "t2",
        "carry on",
        "Carried on.",
    );
    until(&mut watch, |item| {
        has(item, |event| {
            event["kind"] == "itemAdded" && event["item"]["body"]["text"] == "Carried on."
        })
    })
    .await;
    let again = phone
        .call("chat.open", json!({"chat": chat}))
        .await
        .unwrap();
    let held = texts(again["opened"]["items"].as_array().unwrap());
    assert_eq!(held, ["carry on", "Carried on."], "{again}");
    let before = phone
        .call(
            "chat.items",
            json!({"chat": again["opened"]["chat"], "cursor": again["opened"]["earlier"]}),
        )
        .await
        .unwrap();
    assert_eq!(
        texts(before["items"].as_array().unwrap()),
        ["fix the login page"],
        "the past before what memory holds, once"
    );
    computer.served.stop().await;
}
