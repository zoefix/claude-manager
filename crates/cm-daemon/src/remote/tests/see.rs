//! A phone of the second contract version seeing a conversation whole (`remote.md`, 第二期契約,
//! P1), over a real session against the scripted chat service: what `fullItems` lets through in
//! the stream and nothing more, a tool call whole a page at a time and the picture it gave back,
//! and a background task's output. The panel beside the conversation is `see_panel`'s.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cm_chat_proto::{
    Capability, ChatItem, ImageType, ItemBody, Timestamp, ToolCall, ToolCategory, ToolDetail,
    ToolState,
};
use cm_remote::api::limits::{MAX_BODY_BYTES, TOOL_DETAIL_PAGE_BYTES};
use cm_remote::api::{ApiError, Missing};
use serde_json::{Value, json};

use super::api::{Api, chat_json, connected};
use crate::remote::testing::desktop::desktop;
use crate::remote::testing::leaky::{self, leaks};

/// A phone whose session `computer.get` gave `fullItems`.
pub(super) async fn seeing_whole() -> Api {
    let mut api = connected().await;
    let mut asked = Capability::V1.to_vec();
    asked.push(Capability::FullItems);
    let info = api
        .call(
            "computer.get",
            json!({"chat": {"protocol": 1, "capabilities": asked}}),
        )
        .await
        .unwrap();
    assert!(
        info["chat"]["capabilities"]
            .as_array()
            .unwrap()
            .contains(&json!("fullItems"))
    );
    for method in [
        "chat.toolDetail",
        "chat.panel",
        "chat.watchPanel",
        "chat.unwatchPanel",
        "chat.panelRefresh",
        "chat.taskOutput",
    ] {
        assert!(
            info["methods"].as_array().unwrap().contains(&json!(method)),
            "{method}"
        );
    }
    api
}

fn sorted(text: &str) -> Vec<String> {
    let mut words = leaks(text);
    words.sort();
    words.dedup();
    words
}

#[tokio::test(start_paused = true)]
async fn thinking_and_what_else_full_items_gives_reach_the_phone_and_a_calls_line_alone() {
    let mut api = seeing_whole().await;
    api.chats.hold(leaky::items());
    let opened = api
        .call("chat.open", json!({"chat": chat_json()}))
        .await
        .unwrap();
    let page = api
        .call("chat.items", json!({"chat": chat_json(), "cursor": "o99"}))
        .await
        .unwrap();
    for received in [&opened, &page] {
        assert_eq!(
            sorted(&received.to_string()),
            [
                "COMMAND-SECRET",
                "FALLBACK-COMMAND-SECRET",
                "FALLBACK-PROMPT-SECRET",
                "FALLBACK-THINKING-SECRET",
                "PROMPT-SECRET",
                "SUMMARY-SECRET",
                "THINKING-SECRET",
            ]
        );
    }
    let thought = api
        .call("chat.itemText", json!({"chat": chat_json(), "item": "t1"}))
        .await
        .unwrap();
    assert!(!thought["text"].as_str().unwrap().is_empty());
    for item in ["bash", "c-toolu_01", "c1"] {
        assert_eq!(
            api.call("chat.itemText", json!({"chat": chat_json(), "item": item}))
                .await,
            Err(ApiError::NotFound {
                what: Missing::Item
            }),
            "{item}: a tool's output only by chat.toolDetail"
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_phone_not_given_full_items_reads_no_tool_whole_nor_its_picture() {
    let mut api = connected().await;
    api.chats.hold(vec![shot()]);
    for (method, body) in [
        (
            "chat.toolDetail",
            json!({"chat": chat_json(), "item": "shot"}),
        ),
        ("chat.taskOutput", json!({"chat": chat_json(), "task": "a"})),
    ] {
        assert_eq!(
            api.call(method, body).await,
            Err(ApiError::Unsupported {
                what: "fullItems".to_owned()
            }),
            "{method}"
        );
    }
    assert_eq!(
        api.call(
            "chat.image",
            json!({"chat": chat_json(), "image": "tool:0:shot"})
        )
        .await,
        Err(ApiError::NotFound {
            what: Missing::Image
        })
    );
    assert!(!api.chats.calls().contains(&"image"));
}

/// Every page of a tool call's detail, as a phone follows `next`.
async fn detail_pages(api: &mut Api, item: &str) -> Vec<Value> {
    let mut pages = Vec::new();
    let mut offset = 0;
    loop {
        let query = json!({"chat": chat_json(), "item": item, "offset": offset});
        let page = api.call("chat.toolDetail", query).await.unwrap();
        assert!(page.to_string().len() <= MAX_BODY_BYTES);
        assert!(page["output"].as_str().unwrap().len() <= TOOL_DETAIL_PAGE_BYTES);
        let next = page["next"].as_u64();
        pages.push(page);
        match next {
            Some(next) => offset = next,
            None => return pages,
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_tool_call_whole_comes_a_page_at_a_time() {
    let mut api = seeing_whole().await;
    api.chats.hold(leaky::items());
    let output = "結果 ".repeat(12_000);
    api.chats.hold_text("bash", output.clone());
    let pages = detail_pages(&mut api, "bash").await;
    assert!(pages.len() > 1, "{}", pages.len());
    let first = &pages[0];
    assert_eq!(first["input"]["command"], "echo INPUT-SECRET");
    assert_eq!(first["detail"]["kind"], "bash");
    assert_eq!(first["detail"]["stdout"], "STDOUT-SECRET");
    assert_eq!(first["outputTotal"], 90_000);
    assert!(pages[1..].iter().all(|page| page.get("input").is_none()));
    let whole: String = pages
        .iter()
        .map(|page| page["output"].as_str().unwrap())
        .collect();
    assert_eq!(whole, output);
    let edit = &detail_pages(&mut api, "edit").await[0];
    assert_eq!(edit["detail"]["hunks"][0]["lines"][0], "-DIFF-SECRET");
    // 駕駛員's calls say what they came to in their line; the rest is not for a phone.
    for item in ["merge", "land", "u1", "nothing"] {
        assert_eq!(
            api.call(
                "chat.toolDetail",
                json!({"chat": chat_json(), "item": item})
            )
            .await,
            Err(ApiError::NotFound {
                what: Missing::Item
            }),
            "{item}"
        );
    }
}

const PNG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

/// A `Read` of a picture, its bytes in the call's detail.
fn shot() -> ChatItem {
    ChatItem {
        id: "shot".to_owned(),
        order: 1,
        at: Timestamp::UNIX_EPOCH,
        fallback: None,
        body: ItemBody::Tool(Box::new(ToolCall {
            call: "toolu_9".to_owned(),
            name: "Read".to_owned(),
            category: ToolCategory::Read,
            group: "g9".to_owned(),
            target: Some("shot.png".to_owned()),
            state: ToolState::Done,
            is_blocked: false,
            is_refused: false,
            file_change: None,
            input: Some(json!({"file_path": "/work/shot.png"})),
            output: Some(String::new()),
            output_total: None,
            detail: Some(ToolDetail::Image {
                media_type: ImageType::Png,
                data: Some(STANDARD.encode(PNG)),
                bytes: Some(8),
            }),
            ended_at: None,
            crew: None,
        })),
    }
}

#[tokio::test(start_paused = true)]
async fn the_picture_a_tool_gave_back_is_read_by_its_id() {
    let mut api = seeing_whole().await;
    api.chats.hold(vec![shot()]);
    let detail = &detail_pages(&mut api, "shot").await[0];
    assert_eq!(detail["images"], json!(["tool:0:shot"]));
    assert!(detail["detail"].get("data").is_none(), "{detail}");
    let picture = api
        .call(
            "chat.image",
            json!({"chat": chat_json(), "image": "tool:0:shot"}),
        )
        .await
        .unwrap();
    assert_eq!(picture["mediaType"], "image/png");
    assert_eq!(
        STANDARD.decode(picture["data"].as_str().unwrap()).unwrap(),
        PNG
    );
    for image in ["tool:1:shot", "tool:0:nothing", "tool:0:u1"] {
        assert_eq!(
            api.call("chat.image", json!({"chat": chat_json(), "image": image}))
                .await,
            Err(ApiError::NotFound {
                what: Missing::Image
            }),
            "{image}"
        );
    }
    assert!(!api.chats.calls().contains(&"image"), "never the service's");
}

#[tokio::test(start_paused = true)]
async fn a_background_tasks_output_is_what_the_panel_holds_or_what_it_wrote_lately() {
    let mut api = seeing_whole().await;
    let missing = Err(ApiError::NotFound {
        what: Missing::Task,
    });
    let asked = |task: &str| json!({"chat": chat_json(), "task": task});
    assert_eq!(api.call("chat.taskOutput", asked("a")).await, missing);
    api.chats.show_desktop(Some(desktop()));
    let done = api.call("chat.taskOutput", asked("a")).await.unwrap();
    assert!(done["output"].as_str().unwrap().starts_with("RESULT-FULL"));
    assert_eq!(
        (done["total"].as_u64(), done["isRunning"].as_bool()),
        (Some(40_000), Some(false))
    );
    api.chats.tail("cli-b", "compiling 3 of 9");
    let running = api.call("chat.taskOutput", asked("b")).await.unwrap();
    assert_eq!(running["output"], "compiling 3 of 9");
    assert_eq!(running["isRunning"], true);
    assert_eq!(api.call("chat.taskOutput", asked("c")).await, missing);
}
