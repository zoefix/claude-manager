//! A phone of the second contract version seeing a conversation of the daemon's own whole, the
//! whole way (`remote.md`, 第二期契約, P1): it declares `fullItems` in `computer.get`, follows
//! Claude's thinking as it comes, reads a tool call whole and the picture it gave back, and
//! follows the panel beside the conversation as the plugin tells it, what a command in the
//! background wrote included. A message's `ref` and the computer's own places never reach it.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cm_remote::api::limits::{PANEL_EVENT_BYTES, TOOL_DETAIL_PAGE_BYTES};
use serde_json::{Value, json};

use crate::setup::{Computer, PhoneLink};
use crate::support::{SESSION, commands_until, event};

const REF: &str = "00000000-0000-4000-8000-000000000042";
const PICTURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

fn turn() -> Vec<Value> {
    let output = "line of output\n".repeat(6_000);
    vec![
        event(json!({"kind": "turn_start", "turn": "t1", "session": SESSION})),
        event(json!({"kind": "user", "text": "fix the login page",
            "origin": "composer", "images": 0})),
        event(json!({"kind": "user_ref", "ref": REF, "text": "fix the login page"})),
        event(json!({"kind": "thinking", "turn": "t1", "block": "th1",
            "text": "Read the form first."})),
        event(
            json!({"kind": "tool_start", "id": "toolu_1", "tool": "Bash",
            "input": {"command": "npm test"}, "agent": null}),
        ),
        event(
            json!({"kind": "tool_end", "id": "toolu_1", "isError": false, "text": output,
            "agent": null, "task": null, "worktree": null,
            "detail": {"kind": "bash", "stdout": "40 passed", "stderr": "",
                "interrupted": false, "note": "", "cut": 0}}),
        ),
        event(
            json!({"kind": "tool_start", "id": "toolu_3", "tool": "Read",
            "input": {"file_path": "/work/shot.png"}, "agent": null}),
        ),
        event(
            json!({"kind": "tool_end", "id": "toolu_3", "isError": false, "text": "",
            "agent": null, "task": null, "worktree": null,
            "detail": {"kind": "image", "mediaType": "image/png",
                "data": STANDARD.encode(PICTURE), "bytes": 8}}),
        ),
        event(json!({"kind": "plan", "items": [
            {"content": "Read the form", "status": "completed"},
            {"content": "Keep the values", "status": "in_progress"}]})),
        event(json!({"kind": "text", "turn": "t1", "block": "b1",
            "text": "The form keeps its values."})),
    ]
}

/// The phone declares what the second contract version lets it see.
async fn declare_full_items(phone: &mut PhoneLink) {
    let info = phone
        .call(
            "computer.get",
            json!({"chat": {"protocol": 1, "capabilities": [
                "images", "steer", "fullAccess", "skipQuestions", "retry", "fullItems"]}}),
        )
        .await
        .unwrap();
    let given = info["chat"]["capabilities"].as_array().unwrap();
    assert!(given.contains(&json!("fullItems")), "{info}");
}

/// The newest panel event, once one says what `enough` takes.
async fn panel_until(
    phone: &mut PhoneLink,
    subscription: u64,
    enough: impl Fn(&Value) -> bool,
) -> Value {
    loop {
        let event = phone.next_event(subscription).await;
        assert!(event.to_string().len() <= PANEL_EVENT_BYTES);
        if enough(&event) {
            return event;
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_given_full_items_sees_the_conversation_whole() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    declare_full_items(&mut phone).await;
    let resume = json!({"resume": {"session": SESSION, "isFork": false}});
    let (host, started) = computer.served.start_chat(resume).await;
    computer.served.hello(&host, 1, SESSION).await;
    let chat = serde_json::to_value(&started.chat).unwrap();

    let opened = phone
        .call("chat.open", json!({"chat": chat}))
        .await
        .unwrap();
    let stream = opened["subscription"].as_u64().unwrap();
    let watching = phone
        .call("chat.watchPanel", json!({"chat": chat}))
        .await
        .unwrap();
    let panel_stream = watching["subscription"].as_u64().unwrap();
    let panel = phone
        .call("chat.panel", json!({"chat": chat}))
        .await
        .unwrap();
    assert!(panel.get("sessionCwd").is_none() && panel.get("cli").is_none());

    computer.served.run.say(&host, &turn());
    let seen = phone
        .until(stream, |event| {
            event.to_string().contains("The form keeps its values.")
        })
        .await;
    let text = Value::Array(seen.clone()).to_string();
    assert!(text.contains("Read the form first."), "thinking: {text}");
    assert!(!text.contains(REF), "never a message's ref");
    assert!(
        !text.contains("line of output"),
        "a call's line alone: {text}"
    );
    for body in &seen {
        let call = &body["item"]["body"];
        if call["kind"] == "tool" {
            assert!(
                call.get("input").is_none() && call.get("detail").is_none(),
                "{call}"
            );
        }
    }

    // The panel as the plugin told it.
    let told = panel_until(&mut phone, panel_stream, |event| {
        event["parts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|part| part["part"] == "plan")
    })
    .await;
    let plan = told["parts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|part| part["part"] == "plan")
        .unwrap();
    assert_eq!(plan["plan"][1]["content"], "Keep the values");
    assert_eq!(plan["plan"][1]["status"], "inProgress");

    // A tool call whole, a page at a time, and the picture another gave back.
    let page = phone
        .call(
            "chat.items",
            json!({"chat": chat, "cursor": format!("o{}", u64::MAX)}),
        )
        .await
        .unwrap();
    let tools: Vec<Value> = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["body"]["kind"] == "tool")
        .cloned()
        .collect();
    let id_of = |name: &str| {
        tools
            .iter()
            .find(|item| item["body"]["name"] == name)
            .map(|item| item["id"].as_str().unwrap().to_owned())
            .unwrap()
    };
    let bash = id_of("Bash");
    let mut output = String::new();
    let mut offset = 0;
    loop {
        let detail = phone
            .call(
                "chat.toolDetail",
                json!({"chat": chat, "item": bash, "offset": offset}),
            )
            .await
            .unwrap();
        if offset == 0 {
            assert_eq!(detail["input"]["command"], "npm test");
            assert_eq!(detail["detail"]["stdout"], "40 passed");
        }
        let piece = detail["output"].as_str().unwrap();
        assert!(piece.len() <= TOOL_DETAIL_PAGE_BYTES);
        output.push_str(piece);
        match detail["next"].as_u64() {
            Some(next) => offset = next,
            None => break,
        }
    }
    assert_eq!(output, "line of output\n".repeat(6_000));
    let read = id_of("Read");
    let detail = phone
        .call("chat.toolDetail", json!({"chat": chat, "item": read}))
        .await
        .unwrap();
    let image = detail["images"][0].as_str().unwrap().to_owned();
    let picture = phone
        .call("chat.image", json!({"chat": chat, "image": image}))
        .await
        .unwrap();
    assert_eq!(
        STANDARD.decode(picture["data"].as_str().unwrap()).unwrap(),
        PICTURE
    );
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_keeps_what_a_command_wrote_once_that_cannot_be_read_any_more() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    declare_full_items(&mut phone).await;
    let resume = json!({"resume": {"session": SESSION, "isFork": false}});
    let (host, started) = computer.served.start_chat(resume).await;
    computer.served.hello(&host, 1, SESSION).await;
    let chat = serde_json::to_value(&started.chat).unwrap();
    let watching = phone
        .call("chat.watchPanel", json!({"chat": chat}))
        .await
        .unwrap();
    let panel_stream = watching["subscription"].as_u64().unwrap();
    // The phone hears of changes once it has read the panel they are to.
    phone
        .call("chat.panel", json!({"chat": chat}))
        .await
        .unwrap();

    let run = &computer.served.run;
    run.say(
        &host,
        &[
            event(
                json!({"kind": "tool_start", "id": "toolu_1", "tool": "Bash",
                "input": {"command": "npm run build", "run_in_background": true}, "agent": null}),
            ),
            event(
                json!({"kind": "tool_end", "id": "toolu_1", "isError": false, "text": "",
                "agent": null, "task": {"id": "bash_7", "name": "build"}, "worktree": null}),
            ),
            event(json!({"kind": "task_output", "task": "bash_7", "text": "step 1"})),
        ],
    );
    panel_until(&mut phone, panel_stream, |event| {
        event.to_string().contains("step 1")
    })
    .await;
    let panel = phone
        .call("chat.panel", json!({"chat": chat}))
        .await
        .unwrap();
    let task = &panel["tasks"][0]["id"];

    let asked = phone.call("chat.taskOutput", json!({"chat": chat, "task": task}));
    let gone = async {
        commands_until(&run.bridge(&host), |command| {
            command["type"] == "read_task_output"
        })
        .await;
        run.say(
            &host,
            &[event(
                json!({"kind": "task_output", "task": "bash_7", "text": "", "isUnreadable": true}),
            )],
        );
    };
    let (page, ()) = tokio::join!(asked, gone);
    let page = page.unwrap();
    assert_eq!(page["output"], "step 1");
    assert_eq!(page["isRunning"], true);
    computer.served.stop().await;
}
