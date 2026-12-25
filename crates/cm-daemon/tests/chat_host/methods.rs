//! `chatHost.*`: records with revisions, images, limits, lists too large for one answer, and
//! what removes a host.

use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_model::InstanceId;
use cm_proto::method;
use cm_proto::{
    ChatHost, ChatHostImageTarget, ChatHostQuery, ChatHostRole, ChatHostState, ChatHostTarget,
    ChatRecord, DeleteInstance, ErrorCode, Event, MAX_CHAT_HOST_IMAGES, MAX_CHAT_HOSTS,
    MAX_CHAT_RECORD_BYTES, MAX_FRAME_LEN, PutChatHostImage, UpdateChatHost,
};
use jiff::{SignedDuration, Timestamp};
use serde_json::json;

use crate::common::{TestDaemon, fast_timing, next_event};
use crate::support::Held;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0";

fn update(host: &str, record: serde_json::Value, revision: u32) -> UpdateChatHost {
    UpdateChatHost {
        host: host.into(),
        record: ChatRecord(record),
        revision,
    }
}

#[tokio::test]
async fn records_change_only_from_the_revision_they_were_read_at() {
    let held = Held::start().await;
    let host = held.create().await;
    let updated = held
        .client
        .call::<method::ChatHostUpdate>(update(
            &host.id,
            json!({"v": 1, "draft": "hi"}),
            host.revision,
        ))
        .await
        .unwrap();
    assert_ne!(updated.revision, host.revision);
    assert_eq!(updated.record.0["draft"], "hi");

    let stale = held
        .client
        .call::<method::ChatHostUpdate>(update(
            &host.id,
            json!({"v": 1, "draft": "lost"}),
            host.revision,
        ))
        .await
        .unwrap_err();
    assert_eq!(stale.code, ErrorCode::Conflict);
    let kept = held.host(&host.id).await.unwrap();
    assert_eq!(
        (kept.revision, kept.record),
        (updated.revision, updated.record)
    );

    let too_big = json!({"draft": "x".repeat(MAX_CHAT_RECORD_BYTES)});
    let mut too_deep = json!({});
    for _ in 0..40 {
        too_deep = json!({ "a": too_deep });
    }
    for refused in [too_big, too_deep, json!(["not", "an", "object"])] {
        let error = held
            .client
            .call::<method::ChatHostUpdate>(update(&host.id, refused.clone(), kept.revision))
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
        assert_eq!(
            held.create_with(refused).await.unwrap_err().code,
            ErrorCode::InvalidRequest
        );
    }
    held.stop().await;
}

#[tokio::test]
async fn images_are_kept_by_the_host_within_their_limits() {
    let held = Held::start().await;
    let host = held.create().await;
    let put = |data: String| PutChatHostImage {
        host: host.id.clone(),
        data,
    };
    let added = held
        .client
        .call::<method::ChatHostPutImage>(put(STANDARD.encode(PNG)))
        .await
        .unwrap();
    assert_eq!(added.media_type, "image/png");
    let target = ChatHostImageTarget {
        host: host.id.clone(),
        image: added.id.clone(),
    };
    let image = held
        .client
        .call::<method::ChatHostImageGet>(target.clone())
        .await
        .unwrap();
    assert_eq!(STANDARD.decode(image.data).unwrap(), PNG);

    let svg = STANDARD.encode(b"<svg xmlns='http://www.w3.org/2000/svg'/>");
    let refused = held
        .client
        .call::<method::ChatHostPutImage>(put(svg))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidRequest);

    for _ in 1..MAX_CHAT_HOST_IMAGES {
        held.client
            .call::<method::ChatHostPutImage>(put(STANDARD.encode(PNG)))
            .await
            .unwrap();
    }
    let full = held
        .client
        .call::<method::ChatHostPutImage>(put(STANDARD.encode(PNG)))
        .await
        .unwrap_err();
    assert_eq!(full.code, ErrorCode::InvalidRequest);

    held.client
        .call::<method::ChatHostDropImage>(target.clone())
        .await
        .unwrap();
    let gone = held
        .client
        .call::<method::ChatHostImageGet>(target)
        .await
        .unwrap_err();
    assert_eq!(gone.code, ErrorCode::NotFound);
    let folder = held
        .daemon
        .paths
        .data_dir()
        .join("chats")
        .join(&host.id)
        .join("images");
    assert_eq!(
        std::fs::read_dir(folder).unwrap().count(),
        MAX_CHAT_HOST_IMAGES - 1
    );
    held.stop().await;
}

#[tokio::test]
async fn ending_a_host_or_deleting_its_account_removes_it() {
    let held = Held::start().await;
    let mut events = held.client.subscribe(None).await.unwrap();
    let ended = held.create().await;
    let program = held.program(&["sh", "-c", "exec sleep 60"], Some((80, 24)));
    drop(
        held.start_role(&ended.id, ChatHostRole::Terminal, program)
            .await,
    );
    held.client
        .call::<method::ChatHostEnd>(ChatHostTarget {
            host: ended.id.clone(),
        })
        .await
        .unwrap();
    next_event(
        &mut events,
        |event| matches!(event, Event::ChatHostRemoved(removed) if removed.id == ended.id),
    )
    .await;
    let chats = held.daemon.paths.data_dir().join("chats");
    assert!(!chats.join(&ended.id).exists());
    assert!(held.host(&ended.id).await.is_none());
    let again = held
        .client
        .call::<method::ChatHostEnd>(ChatHostTarget {
            host: ended.id.clone(),
        })
        .await
        .unwrap_err();
    assert_eq!(again.code, ErrorCode::NotFound);
    crate::common::eventually(|| async { held.status().await.sessions == 0 }).await;
    let run = held.daemon.paths.run_dir().join("chats").join(&ended.id);
    crate::common::eventually(|| {
        let run = run.clone();
        async move { !run.exists() }
    })
    .await;

    let kept = held.create().await;
    held.client
        .call::<method::InstanceDelete>(DeleteInstance {
            id: held.instance,
            confirm: "claude1".into(),
            delete_proxy: false,
        })
        .await
        .unwrap();
    next_event(
        &mut events,
        |event| matches!(event, Event::ChatHostRemoved(removed) if removed.id == kept.id),
    )
    .await;
    assert!(held.hosts().await.is_empty());
    assert!(!chats.join(&kept.id).exists());
    held.stop().await;
}

#[tokio::test]
async fn hosts_are_counted_and_belong_to_their_account() {
    let held = Held::start().await;
    let mut hosts = Vec::new();
    for _ in 0..MAX_CHAT_HOSTS {
        hosts.push(held.create().await);
    }
    let refused = held.create_with(json!({"v": 1})).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ChatLimitReached);
    assert_eq!(
        refused.param("limit"),
        Some(MAX_CHAT_HOSTS.to_string().as_str())
    );
    assert_eq!(held.hosts().await.len(), MAX_CHAT_HOSTS);
    // Closing a tab ends its host, which makes room for a new one.
    let closed = hosts.pop().unwrap();
    held.client
        .call::<method::ChatHostEnd>(ChatHostTarget { host: closed.id })
        .await
        .unwrap();
    hosts.push(held.create().await);
    assert_eq!(held.hosts().await.len(), MAX_CHAT_HOSTS);
    // So does one whose programs ended, which stays for its tab to go on from.
    let ended = hosts.pop().unwrap();
    let program = held.program(&["sh", "-c", "read x"], Some((80, 24)));
    let session = held
        .start_role(&ended.id, ChatHostRole::Terminal, program)
        .await;
    session
        .control()
        .send_input(bytes::Bytes::from_static(b"\n"))
        .await
        .unwrap();
    held.until(&ended.id, |host| {
        matches!(host.state, ChatHostState::Ended { .. })
    })
    .await;
    hosts.push(held.create().await);
    let refused = held.create_with(json!({"v": 1})).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ChatLimitReached);
    let listed = held.hosts().await;
    assert_eq!(listed.len(), MAX_CHAT_HOSTS + 1);
    let kept = listed.iter().find(|host| host.id == ended.id).unwrap();
    assert_eq!(kept.record, ended.record);

    let other = crate::common::ready_instance(&held.client, "Home")
        .await
        .instance;
    crate::common::share(&held.client, held.project.path(), other.id).await;
    let mut params = held.program(&["sh", "-c", "exec sleep 60"], Some((80, 24)));
    params.instance = other.command();
    let slot = cm_proto::ChatHostSlot {
        id: hosts[0].id.clone(),
        role: ChatHostRole::Terminal,
    };
    let refused = cm_client::start_held(&held.app(), params, slot)
        .await
        .err()
        .unwrap();
    assert_eq!(refused.code, ErrorCode::InvalidRequest, "{refused:?}");
    held.stop().await;
}

/// `count` ended chats as an earlier daemon kept them, their records close to the largest there
/// may be: their ids, oldest first.
fn keep_ended(chats: &Path, instance: InstanceId, count: u32) -> Vec<String> {
    let now = Timestamp::now();
    let draft = "x".repeat(MAX_CHAT_RECORD_BYTES - 1024);
    (0..count)
        .map(|number| {
            let id = format!("{number:032x}");
            let age = SignedDuration::from_mins(i64::from(count - number));
            let kept = json!({
                "format": 1,
                "id": id,
                "instance": instance,
                "cwd": "/Users/me/app",
                "appVersion": "0.1.41",
                "record": {"v": 1, "draft": draft},
                "revision": 1,
                "createdAt": now.checked_sub(age).unwrap(),
                "touchedAt": now,
                "endedAt": now,
                "endedBy": "exited",
            });
            std::fs::create_dir_all(chats.join(&id)).unwrap();
            std::fs::write(chats.join(&id).join("record.json"), kept.to_string()).unwrap();
            id
        })
        .collect()
}

fn next_of(answer: &[ChatHost]) -> Option<String> {
    answer.iter().find_map(|host| host.next.clone())
}

/// More ended chats than one frame holds: the answer used to close the connection, every time the
/// app came back to ask.
#[tokio::test]
async fn chats_too_large_for_one_answer_are_all_listed_over_the_same_connection() {
    const MOST: usize = 8 * 1024 * 1024;
    let Held {
        daemon,
        client,
        instance,
        project,
    } = Held::start().await;
    drop(client);
    let chats = daemon.paths.data_dir().join("chats");
    let dir = daemon.stop().await;
    let mut kept = keep_ended(&chats, instance, 66);
    let daemon = TestDaemon::start_in(dir, fast_timing()).await;
    let client = daemon.client().await;
    let held = Held {
        daemon,
        client,
        instance,
        project,
    };
    let live = held.create().await;
    let ask = async |after: Option<String>| {
        let query = ChatHostQuery {
            after,
            ..ChatHostQuery::default()
        };
        held.client.call::<method::ChatHostList>(query).await
    };

    let first = ask(None).await.unwrap();
    let has = |id: &str| first.iter().any(|host| host.id == id);
    assert!(has(&live.id) && has(kept.last().unwrap()));
    let mut answers = vec![first];
    while let Some(next) = next_of(answers.last().unwrap()) {
        assert!(answers.len() < 10, "it comes to an end");
        answers.push(ask(Some(next)).await.unwrap());
    }
    let sizes: Vec<usize> = answers
        .iter()
        .map(|answer| serde_json::to_vec(answer).unwrap().len())
        .collect();
    assert!(sizes.iter().all(|bytes| *bytes <= MOST), "{sizes:?}");
    assert!(sizes.iter().sum::<usize>() > MAX_FRAME_LEN, "{sizes:?}");
    let mut listed: Vec<String> = answers.into_iter().flatten().map(|host| host.id).collect();
    listed.sort();
    kept.push(live.id);
    kept.sort();
    assert_eq!(listed, kept, "each once");

    let wrong = ask(Some("not a place".into())).await.unwrap_err();
    assert_eq!(wrong.code, ErrorCode::InvalidRequest);
    held.stop().await;
}

#[tokio::test]
async fn removing_all_data_removes_every_host() {
    let held = Held::start().await;
    let host = held.create().await;
    let program = held.program(&["sh", "-c", "exec sleep 60"], None);
    drop(
        held.start_role(&host.id, ChatHostRole::Bridge, program)
            .await,
    );
    held.client
        .call::<method::SystemReset>(cm_proto::ResetParams {
            confirm: cm_proto::RESET_CONFIRMATION.into(),
        })
        .await
        .unwrap();
    assert!(held.hosts().await.is_empty());
    assert!(!held.daemon.paths.data_dir().join("chats").exists());
    held.stop().await;
}
