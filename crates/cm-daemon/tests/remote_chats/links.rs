//! What keeps a phone and the computer in step without the phone asking again: a conversation
//! opened under the other account of a shared folder goes on streaming; a conversation nothing
//! runs says, while the phone shows it, when it can be taken up and when not; and one whose tab
//! closed stays in the list, as long as Claude Code kept its record.

use std::time::Duration;

use cm_proto::{ChatHostTarget, ChatRecord, NewChatHost, method};
use serde_json::{Value, json};

use crate::accounts::{account, synced};
use crate::common::{WAIT, ready_instance, share};
use crate::resumed::{ends, is_added, phone_starts, turn};
use crate::setup::{Computer, PhoneLink};

/// A tab at the computer under `instance`, in the project folder, on the daemon's engine; its
/// host and session.
pub async fn tab(computer: &Computer, instance: &str) -> (String, String) {
    let run = &computer.served.run;
    let host = computer
        .served
        .app
        .call::<method::ChatHostCreate>(NewChatHost {
            instance: instance.into(),
            cwd: run.project.path().to_str().unwrap().into(),
            record: ChatRecord(json!({"v": 2})),
            provider: None,
        })
        .await
        .unwrap();
    let started = computer.served.start_in(&host.id, json!({})).await.unwrap();
    let session = started.chat.session.clone();
    computer.served.hello(&host.id, 1, &session).await;
    (host.id, session)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_conversation_opened_under_the_account_that_only_shares_it_goes_on_streaming() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let run = &computer.served.run;
    let work = account(&run.client, "Work").await.to_string();
    let other = ready_instance(&run.client, "Work2").await.instance.id;
    share(&run.client, run.project.path(), other).await;
    let other = other.to_string();
    let (host, session) = tab(&computer, "Work2").await;

    // An older phone keeps the account its list named, and opens it under that one.
    let asked = json!({"instance": work, "session": session});
    let opened = phone
        .call("chat.open", json!({"chat": asked}))
        .await
        .unwrap();
    assert_eq!(
        opened["opened"]["chat"]["instance"],
        other.as_str(),
        "the snapshot names where it runs"
    );
    let stream = opened["subscription"].as_u64().unwrap();
    turn(
        &computer,
        &host,
        &session,
        "t1",
        "from the tab",
        "Heard on the phone.",
    );
    let mut seen = Vec::new();
    while !seen.iter().any(is_added("turnEnd")) {
        let batch = phone.next_event(stream).await;
        assert_eq!(
            batch["chat"], asked,
            "each batch goes by the name it was opened under"
        );
        seen.extend(
            batch["events"]
                .as_array()
                .unwrap()
                .iter()
                .map(|event| event["body"].clone()),
        );
    }
    assert!(
        Value::Array(seen)
            .to_string()
            .contains("Heard on the phone.")
    );
    computer.served.stop().await;
}

/// The status `stream` says next with `cannotResume` as `wanted` (`None`: left out), within
/// [`WAIT`].
async fn said_again(phone: &mut PhoneLink, stream: u64, wanted: Option<&str>) -> Value {
    let seen = phone
        .until(stream, |event| {
            event["kind"] == "statusChanged"
                && event["status"].get("cannotResume").and_then(Value::as_str) == wanted
        })
        .await;
    seen.last().unwrap()["status"].clone()
}

fn says_status(batch: &Value) -> bool {
    batch["events"].as_array().is_some_and(|events| {
        events
            .iter()
            .any(|event| event["body"]["kind"] == "statusChanged")
    })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_showing_a_conversation_nothing_runs_hears_when_it_can_go_on() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let (_, chat) = phone_starts(&computer, &mut phone, None).await;
    let opened = phone
        .call("chat.open", json!({"chat": chat}))
        .await
        .unwrap();
    let stream = opened["subscription"].as_u64().unwrap();
    let status = ends(&computer, &mut phone, stream, 1).await;
    assert!(status.get("cannotResume").is_none(), "{status}");

    // The folder it ran in goes, on disk, then comes back.
    let project = computer.served.run.project.path().to_owned();
    let moved = project.with_extension("moved");
    std::fs::rename(&project, &moved).unwrap();
    let status = said_again(&mut phone, stream, Some("folderGone")).await;
    assert_eq!(status["cannotSend"], "notRunning");
    assert_eq!(status["isLive"], false);
    std::fs::rename(&moved, &project).unwrap();
    said_again(&mut phone, stream, None).await;

    // Nothing changed: nothing more is said.
    phone.events.clear();
    phone.idle(Duration::from_millis(600)).await;
    assert!(
        !phone
            .events
            .iter()
            .any(|(of, batch)| *of == stream && says_status(batch)),
        "{:?}",
        phone.events
    );

    // Opened again after a gap, it is a snapshot that says how it stands now.
    std::fs::rename(&project, &moved).unwrap();
    let again = phone
        .call(
            "chat.open",
            json!({"chat": chat, "epoch": opened["opened"]["epoch"], "after": 1}),
        )
        .await
        .unwrap();
    assert_eq!(again["opened"]["kind"], "snapshot", "{again}");
    assert_eq!(again["opened"]["status"]["cannotResume"], "folderGone");
    std::fs::rename(&moved, &project).unwrap();
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_conversation_whose_tab_closed_stays_listed_with_its_record() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let run = &computer.served.run;
    synced(&run.client, account(&run.client, "Work").await).await;
    let library = computer.keep_records();
    let (host, session) = tab(&computer, "Work").await;
    turn(
        &computer,
        &host,
        &session,
        "t1",
        "fix the login page",
        "Done.",
    );
    let deadline = tokio::time::Instant::now() + WAIT;
    while !std::fs::read_dir(&library)
        .into_iter()
        .flatten()
        .flatten()
        .any(|project| project.path().join(format!("{session}.jsonl")).exists())
    {
        assert!(tokio::time::Instant::now() < deadline, "no record");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(listed(&mut phone, &session).await, Some("live"));

    // The app closes the tab: the conversation ends, and its record lists it.
    computer
        .served
        .app
        .call::<method::ChatHostEnd>(ChatHostTarget { host: host.clone() })
        .await
        .unwrap();
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let part = listed(&mut phone, &session).await;
        if part == Some("recent") {
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "{part:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let list = phone.call("chat.list", json!({})).await.unwrap();
    let entry = list["recent"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["chat"]["session"] == session.as_str())
        .unwrap()
        .clone();
    assert_eq!(entry["title"], "fix the login page", "{entry}");
    let opened = phone
        .call("chat.open", json!({"chat": entry["chat"]}))
        .await
        .unwrap();
    assert_eq!(opened["opened"]["status"]["cannotSend"], "notRunning");
    assert!(
        opened["opened"]["status"].get("cannotResume").is_none(),
        "it can go on: {opened}"
    );
    computer.served.stop().await;
}

/// Where the phone's list has `session`: `live`, `recent` or nowhere.
async fn listed(phone: &mut PhoneLink, session: &str) -> Option<&'static str> {
    let list = phone.call("chat.list", json!({})).await.unwrap();
    ["live", "recent"].into_iter().find(|part| {
        list[*part].as_array().is_some_and(|entries| {
            entries
                .iter()
                .any(|entry| entry["chat"]["session"] == session)
        })
    })
}
