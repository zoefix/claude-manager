//! What a phone reads of an account's list is as current as what it shows: a conversation or a
//! project that came since the list was last read has its path, its rows and its new
//! conversations; and one the computer runs shows as the computer's sidebar shows it.

use std::time::Duration;

use cm_chat_proto::ConversationState;
use cm_remote::api::list_rules::project_key;
use serde_json::json;

use super::api::connected;
use super::list::{chat, fill, row, rows, session};
use crate::remote::list::build::project_id;
use crate::remote::testing::chats::{account, entry};
use crate::remote::testing::lists::conversation;

const LATER: &str = "/Users/someone/Later";

#[tokio::test(start_paused = true)]
async fn what_came_since_the_list_was_read_is_found() {
    let mut api = connected().await;
    fill(&api);
    api.call(
        "list.path",
        json!({"account": account(), "session": session(1)}),
    )
    .await
    .unwrap();
    let page = api
        .call("list.get", json!({"account": account()}))
        .await
        .unwrap();
    let later = project_id(&project_key(LATER));
    let work = page["projects"][2]["id"].as_str().unwrap().to_owned();

    // The computer says its list changed: a conversation in a new folder, another in Work/app.
    api.lists.change(account(), |parts| {
        parts
            .index
            .conversations
            .push(conversation(&session(8), LATER, 60));
        parts
            .index
            .conversations
            .push(conversation(&session(9), super::list::WORK_APP, 70));
    });
    api.idle(Duration::from_millis(50)).await;
    let path = api
        .call(
            "list.path",
            json!({"account": account(), "session": session(8)}),
        )
        .await
        .unwrap();
    assert_eq!(path["path"], "~/Later");
    let more = api
        .call(
            "list.rows",
            json!({"account": account(), "project": work, "offset": 0}),
        )
        .await
        .unwrap();
    assert_eq!(rows(&more)[0]["chat"]["session"], session(9));
    let start = json!({"account": account(), "project": later, "key": "k-1", "text": "hi"});
    api.call("list.start", start).await.unwrap();
    assert_eq!(api.chats.starts()[0].folder, LATER);
}

/// Linux's own conversations are only found when the list is read again: one the phone already
/// shows is not refused for being newer than the computer's last read.
#[tokio::test(start_paused = true)]
async fn what_only_a_new_read_finds_is_found_too() {
    let mut api = connected().await;
    fill(&api);
    api.call(
        "list.path",
        json!({"account": account(), "session": session(1)}),
    )
    .await
    .unwrap();
    api.lists.change_quietly(account(), |parts| {
        parts
            .index
            .conversations
            .push(conversation(&session(8), LATER, 60));
    });
    let path = api
        .call(
            "list.path",
            json!({"account": account(), "session": session(8)}),
        )
        .await
        .unwrap();
    assert_eq!(path["path"], "~/Later");
    let later = project_id(&project_key(LATER));
    let start = json!({"account": account(), "project": later, "key": "k-1", "text": "hi"});
    api.call("list.start", start).await.unwrap();
    assert_eq!(api.chats.starts()[0].folder, LATER);
}

#[tokio::test(start_paused = true)]
async fn one_with_codex_says_so() {
    let mut api = connected().await;
    fill(&api);
    api.lists.change(account(), |parts| {
        let mut listed = parts.index.conversations.iter_mut();
        let one = listed.find(|one| one.session == session(4)).unwrap();
        one.provider = cm_model::Provider::Codex;
    });
    let page = api
        .call("list.get", json!({"account": account()}))
        .await
        .unwrap();
    assert_eq!(row(&page, 4)["provider"], "codex");
    assert_eq!(row(&page, 6).get("provider"), None);
}

/// As the computer's sidebar lists one that only ran in the background while a tab holds it,
/// the phone's list does while the computer runs it.
#[tokio::test(start_paused = true)]
async fn a_background_conversation_the_computer_runs_is_listed() {
    let mut api = connected().await;
    fill(&api);
    api.lists.change(account(), |parts| {
        let mut held = entry(ConversationState::Replying, false);
        held.chat = serde_json::from_value(chat(5)).unwrap();
        parts.live.push(held);
    });
    let page = api
        .call("list.get", json!({"account": account()}))
        .await
        .unwrap();
    assert_eq!(row(&page, 5)["state"], "replying");
    assert_eq!(page["summary"]["hiddenBackground"], 0);
}
