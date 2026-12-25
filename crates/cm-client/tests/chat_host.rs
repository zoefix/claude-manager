//! Chat hosts against a scripted daemon: the typed calls, and held sessions started with
//! `terminal.attach` or watched again with `chatHost.attach`.
#![allow(clippy::unwrap_used)]
#![cfg(unix)]

use bytes::Bytes;
use cm_client::{
    Client, ConnectOptions, HeldEvent, SessionEvent, attach, attach_chat_host, start_held,
};
use cm_model::{InstanceId, Language, Profile, SessionId};
use cm_proto::method::{ChatHostEnd, ChatHostList};
use cm_proto::{
    ApiError, AttachChatHost, AttachParams, ChatHost, ChatHostDetachReason, ChatHostQuery,
    ChatHostReplay, ChatHostRole, ChatHostSlot, ChatHostState, ChatHostTarget, ChatRecord,
    ClientHello, ClientKind, ErrorCode, ExitStatus, Frame, FrameCodec, PROTOCOL_VERSION, Program,
    Request, Response, ServerHello, StreamCommand, StreamEvent, TerminalEnv, TtySize, Welcome,
};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::net::{UnixListener, UnixStream};
use tokio_util::codec::Framed;

type Connection = Framed<UnixStream, FrameCodec>;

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

async fn next_command(connection: &mut Connection) -> StreamCommand {
    let frame = connection.next().await.unwrap().unwrap();
    frame.decode_control::<StreamCommand>().unwrap().unwrap()
}

fn bridge_params() -> AttachParams {
    AttachParams {
        instance: "work".into(),
        program: Program::Shell {
            argv: Some(vec!["python3".into(), "-I".into()]),
        },
        cwd: "/Users/me/app".into(),
        tty: None,
        env: TerminalEnv::default(),
        origin: String::new(),
        clipboard: false,
        sub_session: false,
    }
}

fn socket() -> (TempDir, std::path::PathBuf, UnixListener) {
    let dir = TempDir::new().unwrap();
    let socket = dir.path().join("cm.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    (dir, socket, listener)
}

#[tokio::test]
async fn a_held_session_starts_with_its_host_and_detaches_instead_of_closing() {
    let (_dir, socket, listener) = socket();
    let session = SessionId::generate();
    let daemon = tokio::spawn(async move {
        let mut connection = accept_and_greet(&listener).await;
        let request = next_request(&mut connection).await;
        assert_eq!(request.method, "terminal.attach");
        assert_eq!(
            request.params["host"],
            json!({"id": "h1", "role": "bridge"})
        );
        assert_eq!(request.params["instance"], "work");
        let answer = Response::new(request.id, Ok(json!({"sessionId": session})));
        send(&mut connection, &answer).await;
        send(&mut connection, &StreamEvent::Ready {}).await;
        connection
            .send(Frame::Data(Bytes::from_static(b"{\"ready\":{}}\n")))
            .await
            .unwrap();
        assert!(matches!(
            next_command(&mut connection).await,
            StreamCommand::Detach {}
        ));
    });

    let options = ConnectOptions::existing(ClientKind::Gui, socket);
    let host = ChatHostSlot {
        id: "h1".into(),
        role: ChatHostRole::Bridge,
    };
    let mut held = start_held(&options, bridge_params(), host).await.unwrap();
    assert_eq!(held.id(), Some(session));
    assert_eq!(held.next_event().await, Some(HeldEvent::Ready));
    assert_eq!(
        held.next_event().await,
        Some(HeldEvent::Stdout(Bytes::from_static(b"{\"ready\":{}}\n")))
    );
    held.control().detach().await.unwrap();
    daemon.await.unwrap();
}

#[tokio::test]
async fn attaching_again_replays_then_goes_live_until_taken_over() {
    let (_dir, socket, listener) = socket();
    let daemon = tokio::spawn(async move {
        let mut connection = accept_and_greet(&listener).await;
        let request = next_request(&mut connection).await;
        assert_eq!(request.method, "chatHost.attach");
        assert_eq!(
            request.params,
            json!({"host": "h1", "role": "terminal", "after": 4})
        );
        send(&mut connection, &Response::new(request.id, Ok(json!({})))).await;
        let replay = ChatHostReplay {
            from: 4,
            next: 9,
            snapshot: 0,
        };
        send(&mut connection, &StreamEvent::Replay(replay)).await;
        send(
            &mut connection,
            &StreamEvent::Resize(TtySize { cols: 80, rows: 24 }),
        )
        .await;
        for chunk in [&b"hello"[..], b"$ "] {
            connection
                .send(Frame::Data(Bytes::copy_from_slice(chunk)))
                .await
                .unwrap();
        }
        send(&mut connection, &StreamEvent::Live { next: 9 }).await;
        let detached = StreamEvent::Detached {
            reason: ChatHostDetachReason::TakenOver,
        };
        send(&mut connection, &detached).await;
        // Nothing reaches the client after the last event.
        send(&mut connection, &StreamEvent::Exit(ExitStatus::Code(0))).await;
    });

    let options = ConnectOptions::existing(ClientKind::Gui, socket);
    let params = AttachChatHost {
        host: "h1".into(),
        role: ChatHostRole::Terminal,
        after: Some(4),
    };
    let mut held = attach_chat_host(&options, params).await.unwrap();
    assert_eq!(held.id(), None);
    let expected = [
        HeldEvent::Replay(ChatHostReplay {
            from: 4,
            next: 9,
            snapshot: 0,
        }),
        HeldEvent::Resize(TtySize { cols: 80, rows: 24 }),
        HeldEvent::Stdout(Bytes::from_static(b"hello")),
        HeldEvent::Stdout(Bytes::from_static(b"$ ")),
        HeldEvent::Live { next: 9 },
        HeldEvent::Detached(ChatHostDetachReason::TakenOver),
    ];
    for event in expected {
        assert_eq!(held.next_event().await, Some(event));
    }
    assert_eq!(held.next_event().await, None);
    daemon.await.unwrap();
}

#[tokio::test]
async fn dropping_a_held_session_hangs_up_without_a_word() {
    let (_dir, socket, listener) = socket();
    let daemon = tokio::spawn(async move {
        let mut connection = accept_and_greet(&listener).await;
        let request = next_request(&mut connection).await;
        send(&mut connection, &Response::new(request.id, Ok(json!({})))).await;
        let replay = ChatHostReplay {
            from: 1,
            next: 1,
            snapshot: 0,
        };
        send(&mut connection, &StreamEvent::Replay(replay)).await;
        // Nothing more comes from the program, yet the client's leaving still shows.
        assert!(connection.next().await.is_none());
    });
    let options = ConnectOptions::existing(ClientKind::Gui, socket);
    let params = AttachChatHost {
        host: "h1".into(),
        role: ChatHostRole::Bridge,
        after: None,
    };
    let mut held = attach_chat_host(&options, params).await.unwrap();
    assert!(matches!(
        held.next_event().await,
        Some(HeldEvent::Replay(_))
    ));
    drop(held);
    daemon.await.unwrap();
}

#[tokio::test]
async fn a_refused_attach_comes_back_from_the_call() {
    let (_dir, socket, listener) = socket();
    let daemon = tokio::spawn(async move {
        let mut connection = accept_and_greet(&listener).await;
        let request = next_request(&mut connection).await;
        let refusal = ApiError::not_found("chat host", "h9");
        send(&mut connection, &Response::new(request.id, Err(refusal))).await;
        connection
    });
    let options = ConnectOptions::existing(ClientKind::Gui, socket);
    let params = AttachChatHost {
        host: "h9".into(),
        role: ChatHostRole::Bridge,
        after: None,
    };
    let error = attach_chat_host(&options, params).await.err().unwrap();
    assert_eq!(error.code, ErrorCode::NotFound);
    drop(daemon.await.unwrap());
}

#[tokio::test]
async fn a_plain_terminal_names_no_host_and_skips_held_messages() {
    let (_dir, socket, listener) = socket();
    let daemon = tokio::spawn(async move {
        let mut connection = accept_and_greet(&listener).await;
        let request = next_request(&mut connection).await;
        assert_eq!(request.method, "terminal.attach");
        assert!(request.params.get("host").is_none(), "{}", request.params);
        let answer = Response::new(request.id, Ok(json!({"sessionId": SessionId::generate()})));
        send(&mut connection, &answer).await;
        send(&mut connection, &StreamEvent::Live { next: 0 }).await;
        send(&mut connection, &StreamEvent::Ready {}).await;
        let detached = StreamEvent::Detached {
            reason: ChatHostDetachReason::Lagged,
        };
        send(&mut connection, &detached).await;
    });
    let options = ConnectOptions::existing(ClientKind::Gui, socket);
    let mut session = attach(&options, bridge_params()).await.unwrap();
    assert_eq!(session.next_event().await, Some(SessionEvent::Ready));
    let Some(SessionEvent::Failed(error)) = session.next_event().await else {
        panic!("a detached plain session ends");
    };
    assert_eq!(error.code, ErrorCode::Disconnected);
    assert_eq!(session.next_event().await, None);
    daemon.await.unwrap();
}

#[tokio::test]
async fn chat_host_calls_travel_as_typed_requests() {
    let (_dir, socket, listener) = socket();
    let instance = InstanceId::generate();
    let host = ChatHost {
        id: "h1".into(),
        instance,
        provider: cm_model::Provider::Claude,
        cwd: "/Users/me/app".into(),
        record: ChatRecord(json!({"v": 1, "tab": "t1"})),
        revision: 2,
        app_version: "0.1.0".into(),
        state: ChatHostState::Live,
        terminal: None,
        bridge: None,
        engine: cm_model::ChatEngine::App,
        chat: None,
        is_blank: false,
        recovery: None,
        phone_terminals: Vec::new(),
        terminal_fit: None,
        next: None,
    };
    let listed = serde_json::to_value(vec![host.clone()]).unwrap();
    let daemon = tokio::spawn(async move {
        let mut connection = accept_and_greet(&listener).await;
        let request = next_request(&mut connection).await;
        assert_eq!(request.method, "chatHost.list");
        assert_eq!(request.params, json!({"instance": "work"}));
        send(&mut connection, &Response::new(request.id, Ok(listed))).await;
        let request = next_request(&mut connection).await;
        assert_eq!(request.method, "chatHost.end");
        assert_eq!(request.params, json!({"host": "h1"}));
        send(&mut connection, &Response::new(request.id, Ok(Value::Null))).await;
        connection
    });
    let options = ConnectOptions::existing(ClientKind::Gui, socket);
    let client = Client::connect(&options).await.unwrap();
    let query = ChatHostQuery {
        instance: Some("work".into()),
        ..ChatHostQuery::default()
    };
    assert_eq!(
        client.call::<ChatHostList>(query).await.unwrap(),
        vec![host]
    );
    let target = ChatHostTarget { host: "h1".into() };
    client.call::<ChatHostEnd>(target).await.unwrap();
    drop(daemon.await.unwrap());
}
