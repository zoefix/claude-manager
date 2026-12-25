//! The chat protocol against a scripted daemon: typed calls, and a watch that yields the
//! snapshot and the events, watches again after falling behind or missing events, and follows
//! the conversation on after a `/clear`.
#![allow(clippy::unwrap_used)]
#![cfg(unix)]

use cm_client::{ChatWatchItem, Client, ConnectOptions, watch_chat};
use cm_model::{Language, Profile};
use cm_proto::chat::{
    ChatCommandResult, ChatControls, ChatEvent, ChatEventBatch, ChatEventBody, ChatOpened, ChatRef,
    ChatSnapshot, ChatStatus, ConversationState,
};
use cm_proto::method::{ChatCommandSend, ChatGreet, ChatList};
use cm_proto::{
    ApiError, ChatWatchEvent, ClientHello, ClientKind, DesktopViewer, Frame, FrameCodec,
    PROTOCOL_VERSION, Request, Response, ServerHello, StreamCommand, ViewerPlace, WatchChat,
    Welcome,
};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::net::{UnixListener, UnixStream};
use tokio_util::codec::Framed;

type Connection = Framed<UnixStream, FrameCodec>;

const INSTANCE: &str = "0194e3a0-0000-7000-8000-000000000001";
const FIRST: &str = "33333333-2222-4333-8444-555555555555";
const SECOND: &str = "44444444-2222-4333-8444-555555555555";

async fn accept_and_greet(listener: &UnixListener) -> Connection {
    let (stream, _) = listener.accept().await.unwrap();
    let mut connection = Framed::new(stream, FrameCodec::new());
    let hello = connection.next().await.unwrap().unwrap();
    hello.decode_control::<ClientHello>().unwrap().unwrap();
    let welcome = ServerHello::Welcome(Welcome {
        protocol: PROTOCOL_VERSION,
        daemon_version: "0.1.0".into(),
        pid: 4242,
        profile: Profile::Dev,
        language: Language::En,
        outdated: false,
        busy: false,
        login: None,
    });
    send(&mut connection, &welcome).await;
    connection
}

async fn send(connection: &mut Connection, message: &impl serde::Serialize) {
    connection
        .send(Frame::control(message).unwrap())
        .await
        .unwrap();
}

async fn next_request(connection: &mut Connection) -> Request {
    let frame = connection.next().await.unwrap().unwrap();
    frame.decode_control::<Request>().unwrap().unwrap()
}

fn socket() -> (TempDir, std::path::PathBuf, UnixListener) {
    let dir = TempDir::new().unwrap();
    let socket = dir.path().join("cm.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    (dir, socket, listener)
}

fn chat(session: &str) -> ChatRef {
    ChatRef {
        instance: INSTANCE.parse().unwrap(),
        session: session.to_owned(),
    }
}

fn snapshot(session: &str, epoch: &str, next: u64) -> ChatOpened {
    ChatOpened::Snapshot(Box::new(ChatSnapshot {
        chat: chat(session),
        provider: cm_proto::chat::Provider::Claude,
        epoch: epoch.into(),
        next,
        title: "Fix auth".into(),
        cwd: "/Users/me/app".into(),
        status: ChatStatus {
            state: ConversationState::Idle,
            need: None,
            is_live: true,
            turn_started_at: None,
            turn_tokens: 0,
            cannot_send: None,
            cannot_resume: None,
            is_unseen: false, // chat:
            engine_block: None,
            cannot_start: None,
            codex_block: None,
        },
        controls: ChatControls::default(),
        queue: Vec::new(),
        items: Vec::new(),
        earlier: None,
        kept: None,
    }))
}

fn events(seqs: &[u64]) -> Vec<ChatEvent> {
    seqs.iter()
        .map(|seq| ChatEvent {
            seq: *seq,
            at: "2026-11-21T08:00:00Z".parse().unwrap(),
            body: ChatEventBody::TextAppended {
                id: "a-1".into(),
                text: format!("piece {seq}"),
            },
        })
        .collect()
}

fn batch(session: &str, epoch: &str, seqs: &[u64], next: u64) -> ChatEventBatch {
    ChatEventBatch {
        chat: chat(session),
        epoch: epoch.into(),
        events: events(seqs),
        next,
    }
}

fn watch_params() -> WatchChat {
    WatchChat {
        chat: chat(FIRST),
        epoch: None,
        after: None,
        viewer: DesktopViewer {
            window: "main".into(),
            place: ViewerPlace::Tab,
        },
    }
}

/// Takes one `chat.watch` and answers it; the caller scripts the stream.
async fn watched(listener: &UnixListener) -> (Connection, Value) {
    let mut connection = accept_and_greet(listener).await;
    let request = next_request(&mut connection).await;
    assert_eq!(request.method, "chat.watch");
    let answer = Response::new(request.id, Ok(json!({"viewer": "main:tab"})));
    send(&mut connection, &answer).await;
    (connection, request.params)
}

#[tokio::test]
async fn chat_calls_travel_as_typed_requests() {
    let (_dir, socket, listener) = socket();
    let daemon = tokio::spawn(async move {
        let mut connection = accept_and_greet(&listener).await;
        let request = next_request(&mut connection).await;
        assert_eq!(request.method, "chat.hello");
        assert_eq!(
            request.params["capabilities"],
            json!(["images", "terminal"])
        );
        let answer = json!({
            "protocol": 1, "minProtocol": 1, "capabilities": ["images", "terminal"],
        });
        send(&mut connection, &Response::new(request.id, Ok(answer))).await;
        let request = next_request(&mut connection).await;
        assert_eq!(request.method, "chat.list");
        assert_eq!(request.params, json!({"limit": 20}));
        let page = json!({"live": [], "recent": [], "cursor": "c-2"});
        send(&mut connection, &Response::new(request.id, Ok(page))).await;
        let request = next_request(&mut connection).await;
        assert_eq!(request.method, "chat.command");
        assert_eq!(request.params["viewer"], "main:tab");
        assert_eq!(
            request.params["action"],
            json!({"kind": "unqueue", "entry": "q1", "isBackToBox": true})
        );
        let withdrawn = json!({"outcome": "withdrawn", "text": "the whole message", "images": []});
        send(&mut connection, &Response::new(request.id, Ok(withdrawn))).await;
        connection
    });

    let options = ConnectOptions::existing(ClientKind::Gui, socket);
    let client = Client::connect(&options).await.unwrap();
    let hello = client
        .call::<ChatGreet>(
            serde_json::from_value(json!({"protocol": 1, "capabilities": ["images", "terminal"]}))
                .unwrap(),
        )
        .await
        .unwrap();
    assert!(
        hello
            .capabilities
            .contains(&cm_proto::chat::Capability::Terminal)
    );
    let page = client
        .call::<ChatList>(cm_proto::chat::ChatListQuery {
            limit: Some(20),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(page.cursor.as_deref(), Some("c-2"));
    let command = serde_json::from_value(json!({
        "chat": chat(FIRST),
        "key": "k-1",
        "action": {"kind": "unqueue", "entry": "q1", "isBackToBox": true},
        "viewer": "main:tab",
    }))
    .unwrap();
    let result = client.call::<ChatCommandSend>(command).await.unwrap();
    assert_eq!(
        result,
        ChatCommandResult::Withdrawn {
            text: "the whole message".into(),
            images: Vec::new(),
        }
    );
    daemon.await.unwrap();
}

#[tokio::test]
async fn a_watch_catches_up_by_itself_and_follows_the_conversation_on() {
    let (_dir, socket, listener) = socket();
    let daemon = tokio::spawn(async move {
        // The first stream: the snapshot, a batch, then the viewer falls behind.
        let (mut first, params) = watched(&listener).await;
        assert_eq!(
            params,
            json!({"chat": chat(FIRST), "viewer": {"window": "main", "place": "tab"}})
        );
        send(
            &mut first,
            &ChatWatchEvent::Opened(snapshot(FIRST, "e1", 5)),
        )
        .await;
        send(
            &mut first,
            &ChatWatchEvent::Events(batch(FIRST, "e1", &[5], 6)),
        )
        .await;
        send(&mut first, &ChatWatchEvent::Lagged { next: 9 }).await;

        // Watched again right after the last event it had; then a batch skips some.
        let (mut second, params) = watched(&listener).await;
        assert_eq!(params["epoch"], "e1");
        assert_eq!(params["after"], 5);
        let caught_up = ChatOpened::Events {
            events: events(&[6, 7, 8]),
            next: 9,
            has_later: false,
        };
        send(&mut second, &ChatWatchEvent::Opened(caught_up)).await;
        send(
            &mut second,
            &ChatWatchEvent::Events(batch(FIRST, "e1", &[12], 13)),
        )
        .await;
        // It leaves before it watches again.
        let leaving = second.next().await.unwrap().unwrap();
        assert!(matches!(
            leaving.decode_control::<StreamCommand>(),
            Some(Ok(StreamCommand::Close {}))
        ));

        let (mut third, params) = watched(&listener).await;
        assert_eq!(params["after"], 8);
        send(&mut third, &ChatWatchEvent::Followed { chat: chat(SECOND) }).await;
        send(
            &mut third,
            &ChatWatchEvent::Events(batch(FIRST, "e1", &[9], 10)),
        )
        .await;
        send(
            &mut third,
            &ChatWatchEvent::Opened(snapshot(SECOND, "e2", 1)),
        )
        .await;
        send(
            &mut third,
            &ChatWatchEvent::Events(batch(SECOND, "e2", &[1], 2)),
        )
        .await;
        send(
            &mut third,
            &ChatWatchEvent::Error(ApiError::internal("broke")),
        )
        .await;
        (first, second, third)
    });

    let options = ConnectOptions::existing(ClientKind::Gui, socket);
    let mut watch = watch_chat(&options, watch_params()).await.unwrap();
    assert_eq!(watch.viewer(), "main:tab");
    let mut items = Vec::new();
    while let Some(item) = watch.next_item().await {
        items.push(item);
    }
    let expected = vec![
        ChatWatchItem::Opened(snapshot(FIRST, "e1", 5)),
        ChatWatchItem::Events(batch(FIRST, "e1", &[5], 6)),
        ChatWatchItem::Opened(ChatOpened::Events {
            events: events(&[6, 7, 8]),
            next: 9,
            has_later: false,
        }),
        ChatWatchItem::Followed {
            previous: chat(FIRST),
            chat: chat(SECOND),
        },
        ChatWatchItem::Opened(snapshot(SECOND, "e2", 1)),
        ChatWatchItem::Events(batch(SECOND, "e2", &[1], 2)),
        ChatWatchItem::Failed(ApiError::internal("broke")),
    ];
    assert_eq!(items, expected);
    daemon.await.unwrap();
}

#[tokio::test]
async fn a_new_log_is_watched_again_from_its_snapshot() {
    let (_dir, socket, listener) = socket();
    let daemon = tokio::spawn(async move {
        let (mut first, _) = watched(&listener).await;
        send(
            &mut first,
            &ChatWatchEvent::Opened(snapshot(FIRST, "e1", 3)),
        )
        .await;
        send(
            &mut first,
            &ChatWatchEvent::Events(batch(FIRST, "e9", &[1], 2)),
        )
        .await;
        let (mut second, params) = watched(&listener).await;
        assert!(
            params.get("epoch").is_none() && params.get("after").is_none(),
            "{params}"
        );
        send(
            &mut second,
            &ChatWatchEvent::Opened(snapshot(FIRST, "e9", 2)),
        )
        .await;
        (first, second)
    });

    let options = ConnectOptions::existing(ClientKind::Gui, socket);
    let mut watch = watch_chat(&options, watch_params()).await.unwrap();
    assert_eq!(
        watch.next_item().await,
        Some(ChatWatchItem::Opened(snapshot(FIRST, "e1", 3)))
    );
    assert_eq!(
        watch.next_item().await,
        Some(ChatWatchItem::Opened(snapshot(FIRST, "e9", 2)))
    );
    let _connections = daemon.await.unwrap();
}

#[tokio::test]
async fn dropping_a_watch_leaves_and_refusals_come_back_at_once() {
    let (_dir, socket, listener) = socket();
    let daemon = tokio::spawn(async move {
        let (mut first, _) = watched(&listener).await;
        send(
            &mut first,
            &ChatWatchEvent::Opened(snapshot(FIRST, "e1", 1)),
        )
        .await;
        let leaving = first.next().await;
        let is_closed = match leaving {
            Some(Ok(frame)) => matches!(
                frame.decode_control::<StreamCommand>(),
                Some(Ok(StreamCommand::Close {}))
            ),
            Some(Err(_)) | None => true,
        };
        assert!(is_closed);
        let mut refused = accept_and_greet(&listener).await;
        let request = next_request(&mut refused).await;
        let error = ApiError::not_found("conversation", FIRST);
        send(&mut refused, &Response::new(request.id, Err(error))).await;
    });

    let options = ConnectOptions::existing(ClientKind::Gui, socket);
    let mut watch = watch_chat(&options, watch_params()).await.unwrap();
    assert!(matches!(
        watch.next_item().await,
        Some(ChatWatchItem::Opened(_))
    ));
    drop(watch);
    let refused = watch_chat(&options, watch_params()).await.err().unwrap();
    assert_eq!(refused.code, cm_proto::ErrorCode::NotFound);
    daemon.await.unwrap();
}
