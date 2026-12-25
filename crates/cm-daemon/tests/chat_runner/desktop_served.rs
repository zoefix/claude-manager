//! The desktop's own side through the chat service, on the daemon's runner: `chat.desktop`
//! from the engine, each kind of `chat.desktopCommand` reaching the bridge (a switch the engine
//! keeps, a refresh, an MCP reconnect; Claude's requests of the app are the daemon's own to
//! answer), and `chat.ask` answered both by request id and by an event that names none.

use cm_client::ChatWatchItem;
use cm_proto::chat::desktop::ChatDesktop;
use cm_proto::{ViewerPlace, method};
use serde_json::{Value, json};

use crate::served::{Served, next};
use crate::support::{WAIT, commands_until, event};

/// The bridge's last command of `kind`, once there is one.
async fn sent(served: &Served, host: &str, kind: &str) -> Value {
    commands_until(&served.run.bridge(host), |command| command["type"] == kind)
        .await
        .into_iter()
        .rfind(|command| command["type"] == kind)
        .unwrap()
}

async fn desktop_until(
    served: &Served,
    chat: &Value,
    enough: impl Fn(&ChatDesktop) -> bool,
) -> ChatDesktop {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        let desktop = served
            .app
            .call::<method::ChatDesktopGet>(serde_json::from_value(chat.clone()).unwrap())
            .await
            .unwrap();
        if enough(&desktop) {
            return desktop;
        }
        assert!(tokio::time::Instant::now() < deadline, "{desktop:#?}");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

async fn desktop_command(served: &Served, chat: &Value, key: &str, action: Value) {
    let command = json!({"chat": chat["chat"], "key": key, "action": action});
    served
        .app
        .call::<method::ChatDesktopCommandSend>(serde_json::from_value(command).unwrap())
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_desktops_commands_reach_the_bridge_and_its_state_comes_from_the_engine() {
    let served = Served::start().await;
    let (host, started) = served.start_chat(json!({})).await;
    let session = started.chat.session.clone();
    let mut tab = served.watch(&started.chat, "main", ViewerPlace::Tab).await;
    next(&mut tab).await;
    served.hello(&host, 1, &session).await;
    let chat = json!({"chat": started.chat});
    let shown = desktop_until(&served, &chat, |desktop| desktop.cli.is_some()).await;
    assert_eq!(
        shown.cli.as_deref(),
        Some("2.1.330"),
        "the CLI that said hello"
    );
    assert!(!shown.is_clearing);

    // A switch the engine keeps, once per key, and what the CLI made of it.
    desktop_command(
        &served,
        &chat,
        "f1",
        json!({"kind": "setFast", "isOn": true}),
    )
    .await;
    desktop_command(
        &served,
        &chat,
        "f1",
        json!({"kind": "setFast", "isOn": true}),
    )
    .await;
    let fast = sent(&served, &host, "set_fast").await;
    assert_eq!(fast["isOn"], true);
    served.run.say(
        &host,
        &[event(
            json!({"kind": "fast", "requestId": fast["requestId"], "isOn": null,
            "text": "Fast mode ON", "setting": null}),
        )],
    );
    let shown = desktop_until(&served, &chat, |desktop| {
        desktop.modes.is_fast == Some(true) && !desktop.outcomes.is_empty()
    })
    .await;
    assert_eq!(shown.outcomes[0].key, "f1");
    let commands = commands_until(&served.run.bridge(&host), |_| true).await;
    assert_eq!(
        commands
            .iter()
            .filter(|command| command["type"] == "set_fast")
            .count(),
        1,
        "the same key again is not a second switch"
    );

    // A refresh and a reconnect go to the bridge as they are.
    desktop_command(
        &served,
        &chat,
        "r1",
        json!({"kind": "refresh", "what": "context"}),
    )
    .await;
    sent(&served, &host, "context").await;
    desktop_command(
        &served,
        &chat,
        "m1",
        json!({"kind": "reconnectMcp", "server": "github"}),
    )
    .await;
    assert_eq!(
        sent(&served, &host, "reconnect_mcp").await["server"],
        "github"
    );

    // Claude asks the app: the daemon's sub-session rules answer it, and the desktop's state
    // still comes on the stream.
    served.run.say(
        &host,
        &[json!({"type": "permission", "id": "app-1", "kind": "sessions", "tool": "mcp__cm__sessions",
            "input": {}})],
    );
    let answered = sent(&served, &host, "answer").await;
    assert_eq!(
        (answered["id"].as_str(), answered["decision"].as_str()),
        (Some("app-1"), Some("allow"))
    );
    assert_eq!(answered["answers"]["sessions"], json!([]));
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(300);
    while let Ok(Some(item)) = tokio::time::timeout_at(deadline, tab.next_item()).await {
        assert!(
            !matches!(item, ChatWatchItem::AppRequest(_)),
            "no request of the app goes to the desktop"
        );
    }
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_question_is_answered_by_its_request_or_by_the_event_that_answers_its_kind() {
    let served = Served::start().await;
    let (host, started) = served.start_chat(json!({})).await;
    let session = started.chat.session.clone();
    served.hello(&host, 1, &session).await;
    let ask = |question: Value| {
        let app = std::sync::Arc::clone(&served.app);
        let params = json!({"chat": started.chat, "question": question});
        tokio::spawn(async move {
            app.call::<method::ChatAsk>(serde_json::from_value(params).unwrap())
                .await
        })
    };

    let files = ask(json!({"type": "list_files", "query": "main", "limit": 5}));
    let asked = sent(&served, &host, "list_files").await;
    served.run.say(
        &host,
        &[json!({"type": "files", "requestId": asked["requestId"],
            "entries": [{"path": "src/main.rs", "isDir": false}], "isPartial": false})],
    );
    let replies = files.await.unwrap().unwrap().replies;
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0]["type"], "files");

    // `read_mcp` names no request: the `mcp` event that follows answers it.
    let mcp = ask(json!({"type": "read_mcp"}));
    sent(&served, &host, "read_mcp").await;
    served.run.say(
        &host,
        &[event(
            json!({"kind": "mcp", "servers": [{"name": "github", "status": "connected"}]}),
        )],
    );
    let replies = mcp.await.unwrap().unwrap().replies;
    assert_eq!(replies.len(), 1);
    assert!(replies[0].to_string().contains("github"), "{replies:?}");

    // Nor does a task's output: the one for that task answers it.
    let output = ask(json!({"type": "read_task_output", "task": "bash_7"}));
    sent(&served, &host, "read_task_output").await;
    served.run.say(
        &host,
        &[
            event(json!({"kind": "task_output", "task": "bash_8", "text": "not this"})),
            event(json!({"kind": "task_output", "task": "bash_7", "text": "built"})),
        ],
    );
    let replies = output.await.unwrap().unwrap().replies;
    assert_eq!(replies.len(), 1);
    assert!(replies[0].to_string().contains("built"), "{replies:?}");

    // Nothing left to read is an answer too, told as that, and ends the wait.
    let output = ask(json!({"type": "read_task_output", "task": "bash_9"}));
    commands_until(&served.run.bridge(&host), |command| {
        command["task"] == "bash_9"
    })
    .await;
    let gone = json!({"kind": "task_output", "task": "bash_9", "text": "", "isUnreadable": true});
    served.run.say(&host, &[event(gone.clone())]);
    let replies = output.await.unwrap().unwrap().replies;
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0]["event"], gone);
    served.stop().await;
}
