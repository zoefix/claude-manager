//! A conversation refused before anything ran in its host, through the chat service: its host
//! says why at once and is over, so that the next try gets another. The conversation stays for
//! as long as a tab shows it, is let go after that as any other that is over, and is taken up
//! again once nothing keeps it from starting.

use std::path::Path;
use std::time::Duration;

use cm_client::ChatWatchItem;
use cm_daemon::auth::fake::FakeAccountServer;
use cm_proto::chat::ChatOpened;
use cm_proto::{
    ChatHostEndedBy, ChatHostRoleState, ChatHostState, ChatRecord, ErrorCode, FolderTarget,
    NewChatHost, ViewerPlace, method,
};
use serde_json::json;

use crate::common::membership::{self, EMAIL};
use crate::common::{fast_timing, share};
use crate::record_gone_served::{args_of, taking_up};
use crate::recovery_support::is_listed;
use crate::served::{Served, eventually, next};
use crate::support::{Run, SESSION, WAIT};

/// A tab's host in `folder`, which is there by then.
async fn host_in(served: &Served, folder: &Path) -> String {
    std::fs::create_dir(folder).unwrap();
    let host = NewChatHost {
        instance: "Work".into(),
        cwd: folder.to_str().unwrap().into(),
        record: ChatRecord(json!({"v": 2})),
        provider: None,
    };
    let client = &served.run.client;
    client
        .call::<method::ChatHostCreate>(host)
        .await
        .unwrap()
        .id
}

/// Why nothing ran in `host`, which is over: what a tab reads to say so and to start in another.
async fn refusal_in(served: &Served, host: &str) -> ErrorCode {
    let deadline = tokio::time::Instant::now() + WAIT;
    let ended_by = ChatHostEndedBy::Exited;
    loop {
        let hosts = served.run.hosts().await;
        let found = hosts.into_iter().find(|listed| listed.id == host).unwrap();
        if found.state == (ChatHostState::Ended { ended_by }) {
            assert_eq!(found.terminal, None);
            return match found.bridge.map(|bridge| bridge.state) {
                Some(ChatHostRoleState::Failed { error }) => error.code,
                other => panic!("its bridge says why: {other:?}"),
            };
        }
        assert!(tokio::time::Instant::now() < deadline, "{found:#?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_refused_at_once_goes_with_its_tab_and_is_taken_up_again() {
    let served = Served::start().await;
    let folder = served.run.project.path().join("app");
    let host = host_in(&served, &folder).await;
    std::fs::remove_dir(&folder).unwrap();
    let started = served.start_in(&host, taking_up(SESSION)).await.unwrap();
    let chat = started.chat;

    let mut tab = served.watch(&chat, "main", ViewerPlace::Tab).await;
    let ChatWatchItem::Opened(ChatOpened::Snapshot(snapshot)) = next(&mut tab).await else {
        panic!("a new viewer gets a snapshot");
    };
    assert!(!snapshot.status.is_live, "its folder is gone");
    // Three times as long as one nobody watches is kept.
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert!(is_listed(&served, &chat).await, "a tab still shows it");
    drop(tab);
    eventually(|| async { !is_listed(&served, &chat).await }).await;

    let again = host_in(&served, &folder).await;
    served.start_in(&again, taking_up(SESSION)).await.unwrap();
    let args = args_of(&served, 1).await;
    assert!(
        args.ends_with(&["--resume".into(), SESSION.into()]),
        "{args:?}"
    );
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_that_nobody_is_signed_in_for_says_so_and_starts_as_it_first_was_once_somebody_is() {
    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    let daemon = membership::daemon(&server, fast_timing()).await;
    membership::sign_in(&daemon.client().await, &server, EMAIL).await;
    let served = Served::serve(Run::in_daemon(daemon).await).await;
    let client = &served.run.client;
    client.call::<method::AuthLogout>(()).await.unwrap();

    let (first, started) = served.start_chat(json!({})).await;
    let session = started.chat.session.clone();
    assert_eq!(refusal_in(&served, &first).await, ErrorCode::AuthRequired);

    membership::sign_in(client, &server, EMAIL).await;
    let (_second, again) = served.start_chat(taking_up(&session)).await;
    assert_eq!(again.chat, started.chat, "the conversation its tab knows");
    let args = args_of(&served, 1).await;
    assert!(
        args.ends_with(&["--session-id".into(), session]),
        "{args:?}"
    );
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_whose_folder_it_cannot_use_says_which_way_and_is_taken_up_once_it_can() {
    let served = Served::start().await;
    let client = &served.run.client;
    let project = served.run.project.path();
    let folder = project.join("app");

    let gone = host_in(&served, &folder).await;
    std::fs::remove_dir(&folder).unwrap();
    served.start_in(&gone, taking_up(SESSION)).await.unwrap();
    assert_eq!(refusal_in(&served, &gone).await, ErrorCode::FolderMissing);

    let apart = host_in(&served, &folder).await;
    let shared = client.call::<method::FolderList>(()).await.unwrap();
    let target = FolderTarget { id: shared[0].id };
    client.call::<method::FolderRemove>(target).await.unwrap();
    served.start_in(&apart, taking_up(SESSION)).await.unwrap();
    assert_eq!(
        refusal_in(&served, &apart).await,
        ErrorCode::FolderNotShared
    );

    share(client, project, served.run.hosts().await[0].instance).await;
    served.start_chat(taking_up(SESSION)).await;
    let args = args_of(&served, 1).await;
    assert!(
        args.ends_with(&["--resume".into(), SESSION.into()]),
        "{args:?}"
    );
    served.stop().await;
}
