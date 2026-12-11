//! A menu of Claude Code's own that the chat cannot show (such as `/mcp`'s) holds a goal's
//! terminal: once that has gone on for a while the goal says since when, and stops once it
//! closes.

use std::time::Duration;

use cm_proto::chat::ChatCommand;
use cm_proto::{ClientKind, method};
use serde_json::{Value, json};

use crate::common::WAIT;
use crate::support::{Crew, GOAL, Setup, event, filled_with};

const MESSAGE: &str = "Reconnect the docs server";

#[tokio::test(flavor = "multi_thread")]
async fn a_menu_that_holds_the_leads_terminal_is_told_of_until_it_closes() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.answered(GOAL).await;
    // X8DD9AT2: it never opens `/model` itself, which nobody may be there to close.
    assert!(
        work.typed().iter().all(|typed| !typed.contains("/model")),
        "{:?}",
        work.typed()
    );
    let chat = goal.chat.unwrap();
    crew.leads.time_menus(Duration::from_millis(300));
    let command: ChatCommand = serde_json::from_value(json!({
        "chat": chat, "key": "m1", "action": {"kind": "send", "text": MESSAGE},
    }))
    .unwrap();
    crew.cli
        .call::<method::ChatCommandSend>(command)
        .await
        .unwrap();
    let first: Value = filled_with(&work, MESSAGE).await;
    work.line(event(json!({
        "kind": "prompt_filled", "requestId": first["requestId"],
        "isFilled": false, "refusal": "dialog",
    })));
    let held = crew
        .until(GOAL, "held by a menu", |goal| goal.menu_since.is_some())
        .await;
    assert_eq!(held.host, goal.host);
    let options = cm_client::ConnectOptions::existing(ClientKind::Gui, crew.daemon.paths.socket());
    let app = cm_client::Client::connect(&options).await.unwrap();
    let close = json!({"chat": chat, "key": "c1", "action": {"kind": "closeMenu"}});
    app.call::<method::ChatDesktopCommandSend>(serde_json::from_value(close).unwrap())
        .await
        .unwrap();
    crew.until(GOAL, "free again", |goal| goal.menu_since.is_none())
        .await;
    tokio::time::timeout(WAIT, async {
        while work.sent("fill_prompt").len() < 3 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the message goes in again");
    crew.stop().await;
}
