//! Two accounts that share one project folder both see each of its conversations in the
//! library. A phone lists each once, under the account that runs it (the daemon's runner, or a
//! tab on the app's own engine), else the one its origin log says started it; asked for under
//! the other account it is still that one conversation; and one that is not live says why
//! nothing can be sent to it before anyone types.

use std::path::Path;

use cm_client::{Client, ConnectOptions, HeldEvent, HeldSession, start_held};
use cm_proto::{
    AttachParams, ChatHostRole, ChatHostSlot, ChatRecord, ClientKind, InstancePatch,
    InstanceTarget, NewChatHost, Program, TerminalEnv, UpdateInstance, method,
};
use cm_remote::api::{ApiError, BusyReason, Missing};
use serde_json::{Value, json};

use crate::common::{WAIT, canonical, ready_instance, share};
use crate::setup::{Computer, PhoneLink};
use crate::support::{commands_until, file_until, hello};

const BY_APP: &str = "2a4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const IDLE: &str = "3a4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const SCRIPTED: &str = "4a4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

pub async fn account(client: &Client, name: &str) -> cm_model::InstanceId {
    client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: name.into(),
        })
        .await
        .unwrap()
        .instance
        .id
}

/// The account's conversations are read on this computer.
pub async fn synced(client: &Client, id: cm_model::InstanceId) {
    client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id,
            patch: InstancePatch {
                sync_host_sessions: Some(true),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();
}

/// Claude Code's record of a conversation in the library's folder of `folder`.
pub fn record(library: &Path, folder: &str, session: &str, entrypoint: &str) {
    let project = library.join(cm_conversations::project_key(folder));
    std::fs::create_dir_all(&project).unwrap();
    let line = json!({
        "type": "user", "uuid": "00000000-0000-4000-8000-000000000001", "parentUuid": null,
        "cwd": folder, "timestamp": "2026-11-22T08:00:00.000Z", "entrypoint": entrypoint,
        "message": {"role": "user", "content": format!("about {session}")}
    });
    std::fs::write(
        project.join(format!("{session}.jsonl")),
        format!("{line}\n"),
    )
    .unwrap();
}

/// Every entry of the phone's list for `session`, live ones first.
async fn listed(phone: &mut PhoneLink, session: &str) -> Vec<(&'static str, Value)> {
    let list = phone.call("chat.list", json!({})).await.unwrap();
    let mut found = Vec::new();
    for part in ["live", "recent"] {
        for entry in list[part].as_array().cloned().unwrap_or_default() {
            if entry["chat"]["session"] == session {
                found.push((part, entry));
            }
        }
    }
    found
}

/// `chat.open` until the snapshot says the conversation is open on the computer, within
/// [`WAIT`].
async fn in_use(phone: &mut PhoneLink, open: Value) -> Value {
    let until = tokio::time::Instant::now() + WAIT;
    loop {
        let opened = phone.call("chat.open", open.clone()).await.unwrap();
        if opened["opened"]["status"]["cannotSend"] == "inUse"
            || tokio::time::Instant::now() >= until
        {
            return opened;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

/// The phone's list until `session` is in it once, as `part`, under `instance`.
async fn listed_once(phone: &mut PhoneLink, session: &str, part: &str, instance: &str) -> Value {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let found = listed(phone, session).await;
        assert!(found.len() <= 1, "listed once: {found:?}");
        if let Some((at, entry)) = found.first()
            && *at == part
            && entry["chat"]["instance"] == instance
        {
            return entry.clone();
        }
        assert!(tokio::time::Instant::now() < deadline, "{found:?}");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

fn send(instance: &str, session: &str, key: &str) -> Value {
    json!({"chat": {"instance": instance, "session": session}, "key": key,
        "action": {"kind": "send", "text": "from the phone"}})
}

/// A tab of `instance` on the app's own engine whose bridge says its plugin's `hello` in
/// `session`.
pub async fn app_tab(
    app: &Client,
    socket: &Path,
    project: &Path,
    session: &str,
    instance: &str,
) -> HeldSession {
    let host = app
        .call::<method::ChatHostCreate>(NewChatHost {
            instance: instance.into(),
            cwd: project.to_str().unwrap().into(),
            record: ChatRecord(json!({"v": 1, "tab": "t-app"})),
            provider: None,
        })
        .await
        .unwrap();
    let said = hello(session).to_string();
    let params = AttachParams {
        instance: instance.into(),
        program: Program::Shell {
            argv: Some(vec![
                "sh".into(),
                "-c".into(),
                "printf '%s\\n' \"$1\"; exec sleep 600".into(),
                "sh".into(),
                said,
            ]),
        },
        cwd: project.to_str().unwrap().into(),
        tty: None,
        env: TerminalEnv::default(),
        origin: "test".into(),
        clipboard: false,
        sub_session: false,
    };
    let slot = ChatHostSlot {
        id: host.id,
        role: ChatHostRole::Bridge,
    };
    let options = ConnectOptions::existing(ClientKind::Gui, socket.to_owned());
    let mut session = start_held(&options, params, slot).await.unwrap();
    loop {
        let event = tokio::time::timeout(WAIT, session.next_event())
            .await
            .expect("the bridge starts in time")
            .expect("its stream stays open");
        match event {
            HeldEvent::Ready => return session,
            HeldEvent::Progress(_) => {}
            other => panic!("the bridge did not start: {other:?}"),
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_conversation_two_accounts_share_is_one_under_the_account_that_runs_it() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let run = &computer.served.run;
    let work = account(&run.client, "Work").await;
    let other = ready_instance(&run.client, "Work2").await.instance.id;
    share(&run.client, run.project.path(), other).await;
    for id in [work, other] {
        synced(&run.client, id).await;
    }
    let (work, other) = (work.to_string(), other.to_string());
    let folder = canonical(run.project.path()).to_str().unwrap().to_owned();
    let name = Path::new(&folder).file_name().unwrap().to_str().unwrap();
    let library = run.daemon.home().join(".claude").join("projects");

    // The daemon runs one in the newer account's tab: live, there only, named before it is.
    let tab = computer
        .served
        .app
        .call::<method::ChatHostCreate>(NewChatHost {
            instance: "Work2".into(),
            cwd: run.project.path().to_str().unwrap().into(),
            record: ChatRecord(json!({"v": 2})),
            provider: None,
        })
        .await
        .unwrap();
    let started = computer.served.start_in(&tab.id, json!({})).await.unwrap();
    let session = started.chat.session.clone();
    let fresh = listed_once(&mut phone, &session, "live", &other).await;
    assert_eq!(fresh["title"], name, "no title yet: the folder's name");
    computer.served.hello(&tab.id, 1, &session).await;
    record(&library, &folder, &session, "cli");
    let entry = listed_once(&mut phone, &session, "live", &other).await;
    assert!(!entry["title"].as_str().unwrap().is_empty());
    // The overview counts it under the same account the list puts it under, and only there.
    let overview = phone.call("accounts.overview", json!({})).await.unwrap();
    let running = |id: &str| {
        overview["accounts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|account| account["id"] == id)
            .map(|account| account["work"]["conversations"].clone())
    };
    assert_eq!(running(other.as_str()), Some(json!(1)), "{overview}");
    assert_eq!(running(work.as_str()), Some(json!(0)), "{overview}");
    // Asked for under the account that only sees it, it is the conversation that runs.
    let opened = phone
        .call(
            "chat.open",
            json!({"chat": {"instance": work, "session": session}}),
        )
        .await
        .unwrap();
    let snapshot = &opened["opened"];
    assert_eq!(snapshot["kind"], "snapshot");
    assert_eq!(snapshot["chat"]["instance"], other.as_str());
    assert_eq!(snapshot["status"]["isLive"], true);
    assert!(snapshot["status"].get("cannotSend").is_none(), "{snapshot}");
    let sent = phone
        .call("chat.command", send(&work, &session, "p-live"))
        .await
        .unwrap();
    assert!(
        sent["outcome"] == "done" || sent["outcome"] == "queued",
        "{sent}"
    );
    let bridge = computer.served.run.bridge(&tab.id);
    let commands = commands_until(&bridge, |command| command["type"] == "fill_prompt").await;
    assert_eq!(commands.last().unwrap()["text"], "from the phone ");

    // A tab on the app's engine runs another: listed under its account, open there only.
    let run = &computer.served.run;
    let _bridge = app_tab(
        &computer.served.app,
        &run.daemon.paths.socket(),
        run.project.path(),
        BY_APP,
        "Work2",
    )
    .await;
    record(&library, &folder, BY_APP, "cli");
    listed_once(&mut phone, BY_APP, "recent", &other).await;
    // The daemon reads the tab's `hello` from its bridge a moment after the bridge started.
    let opened = in_use(
        &mut phone,
        json!({"chat": {"instance": work, "session": BY_APP}}),
    )
    .await;
    let snapshot = &opened["opened"];
    assert_eq!(snapshot["status"]["isLive"], false);
    assert_eq!(snapshot["status"]["cannotSend"], "inUse");
    assert_eq!(
        snapshot["chat"]["instance"],
        other.as_str(),
        "where it runs"
    );
    assert_eq!(
        phone
            .call("chat.command", send(&work, BY_APP, "p-app"))
            .await,
        Err(ApiError::Busy {
            reason: BusyReason::InUse
        })
    );
    // Nor does a phone given the terminal follow its terminal: the daemon holds none of it.
    let by_app = json!({"instance": work, "session": BY_APP});
    crate::terminal::not_hosted(&computer, &mut phone, by_app).await;

    // One nothing runs goes to the account that started it, and offers nothing to send to.
    let origins = computer.data().join("instances").join(&other);
    std::fs::create_dir_all(&origins).unwrap();
    let origin = cm_conversations::Origin {
        session: IDLE.into(),
        project: cm_conversations::project_key(&folder),
        account: other.clone(),
        at: 1,
    };
    std::fs::write(origins.join("conversation-origins.jsonl"), origin.line()).unwrap();
    record(&library, &folder, IDLE, "cli");
    listed_once(&mut phone, IDLE, "recent", &other).await;
    let opened = phone
        .call(
            "chat.open",
            json!({"chat": {"instance": other, "session": IDLE}}),
        )
        .await
        .unwrap();
    assert_eq!(opened["opened"]["status"]["cannotSend"], "notRunning");
    assert_eq!(
        phone
            .call("chat.command", send(&other, IDLE, "p-idle"))
            .await,
        Err(ApiError::NotFound {
            what: Missing::Conversation
        }),
        "not a switch it lacks"
    );

    // Nobody had a script's conversation open: a phone does not list it.
    record(&library, &folder, SCRIPTED, "sdk-cli");
    assert!(listed(&mut phone, SCRIPTED).await.is_empty());
    let all = computer
        .served
        .app
        .call::<method::ChatList>(cm_proto::chat::ChatListQuery::default())
        .await
        .unwrap();
    let scripted: Vec<_> = all
        .recent
        .iter()
        .filter(|entry| entry.chat.session == SCRIPTED)
        .collect();
    assert_eq!(scripted.len(), 1, "the app's list has it, marked");
    assert!(scripted[0].is_headless);
    computer.served.stop().await;
}

const TAKEN_UP: &str = "5a4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

/// The app's own engine starting `claude` for `instance` with `args`, as `terminalRegistry.ts`
/// does.
fn apps_claude(project: &Path, instance: &str, args: &[&str]) -> AttachParams {
    AttachParams {
        instance: instance.into(),
        program: Program::Claude {
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        },
        cwd: project.to_str().unwrap().into(),
        tty: Some(cm_proto::TtyRequest {
            cols: 100,
            rows: 30,
            term: "xterm-256color".into(),
        }),
        env: TerminalEnv::default(),
        origin: "Claude Manager".into(),
        clipboard: false,
        sub_session: false,
    }
}

fn assert_runs_on(error: &cm_proto::ApiError, place: &str) {
    assert_eq!(
        error.code,
        cm_proto::ErrorCode::ConversationInUse,
        "{error:?}"
    );
    assert_eq!(
        error.params.get("place").map(String::as_str),
        Some(place),
        "{error:?}"
    );
}

/// One `claude` for one conversation holds across accounts: a folder two accounts share has one
/// record of the conversation, so neither engine takes up under one account what the other
/// runs under the other.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn neither_engine_takes_up_a_conversation_another_account_runs() {
    let computer = Computer::start().await;
    let run = &computer.served.run;
    let other = ready_instance(&run.client, "Work2").await.instance.id;
    share(&run.client, run.project.path(), other).await;
    let app = &computer.served.app;
    let socket = run.daemon.paths.socket();
    let options = ConnectOptions::existing(ClientKind::Gui, socket.clone());
    let tab_of = |instance: &'static str| async move {
        app.call::<method::ChatHostCreate>(NewChatHost {
            instance: instance.into(),
            cwd: run.project.path().to_str().unwrap().into(),
            record: ChatRecord(json!({"v": 2})),
            provider: None,
        })
        .await
        .unwrap()
    };

    // The daemon runs one under the newer account.
    let theirs = tab_of("Work2").await;
    let started = computer
        .served
        .start_in(&theirs.id, json!({}))
        .await
        .unwrap();
    let session = started.chat.session.clone();
    computer.served.hello(&theirs.id, 1, &session).await;
    let resume = json!({"resume": {"session": session, "isFork": false}});
    let ours = tab_of("Work").await;
    let refused = computer
        .served
        .start_in(&ours.id, resume.clone())
        .await
        .unwrap_err();
    assert_runs_on(&refused, "daemon");
    let terminal = ChatHostSlot {
        id: ours.id.clone(),
        role: ChatHostRole::Terminal,
    };
    let refused = start_held(
        &options,
        apps_claude(run.project.path(), "Work", &["--resume", &session]),
        terminal.clone(),
    )
    .await
    .map(|_| ())
    .unwrap_err();
    assert_runs_on(&refused, "daemon");
    assert!(
        !run.ctl_file("claude-2.args").exists(),
        "no second `claude` under the other account"
    );

    // The app's own `claude` runs another under the newer account: the daemon starts none of it.
    let app_tab = tab_of("Work2").await;
    let _claude = start_held(
        &options,
        apps_claude(run.project.path(), "Work2", &["--resume", TAKEN_UP]),
        ChatHostSlot {
            id: app_tab.id.clone(),
            role: ChatHostRole::Terminal,
        },
    )
    .await
    .unwrap();
    file_until(&run.ctl_file("claude-2.args"), |bytes| !bytes.is_empty()).await;
    let fresh = tab_of("Work").await;
    let refused = computer
        .served
        .start_in(
            &fresh.id,
            json!({"resume": {"session": TAKEN_UP, "isFork": false}}),
        )
        .await
        .unwrap_err();
    assert_runs_on(&refused, "app");
    assert!(!run.ctl_file("claude-3.args").exists());
    computer.served.stop().await;
}
