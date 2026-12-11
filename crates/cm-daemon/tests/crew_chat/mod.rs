//! Playing a scripted conversation of the crew's: what its Claude Code says, line by line, and
//! what the engine put into its box.
#![allow(dead_code, clippy::unwrap_used)]

use std::time::Duration;

use cm_daemon::testing::ScriptedConversation;
use serde_json::{Value, json};

use crate::common::WAIT;

/// Long enough for what a test sent to be handled.
pub async fn settle() {
    tokio::time::sleep(Duration::from_millis(350)).await;
}

fn enters(conversation: &ScriptedConversation) -> usize {
    conversation
        .typed()
        .iter()
        .filter(|typed| typed.as_str() == "Type(\"\\r\")")
        .count()
}

/// Waits until the engine puts a message containing `text` into the box.
pub async fn filled_with(conversation: &ScriptedConversation, text: &str) -> Value {
    tokio::time::timeout(WAIT, async {
        loop {
            let found = conversation.sent("fill_prompt").into_iter().find(|fill| {
                fill["text"]
                    .as_str()
                    .is_some_and(|filled| filled.contains(text))
            });
            if let Some(fill) = found {
                return fill;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| {
        panic!(
            "{text:?} went into the box; sent {:?}",
            conversation.sent("fill_prompt")
        )
    })
}

/// Waits until a message containing `text` is in the box, has the plugin say it filled it, and
/// waits for the Enter: the message went in. Its whole text.
pub async fn entered(conversation: &ScriptedConversation, text: &str) -> String {
    let before = enters(conversation);
    let fill = filled_with(conversation, text).await;
    conversation.line(event(json!({
        "kind": "prompt_filled", "requestId": fill["requestId"], "isFilled": true, "refusal": null,
    })));
    tokio::time::timeout(WAIT, async {
        while enters(conversation) == before {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("Enter follows");
    fill["text"].as_str().unwrap_or_default().to_owned()
}

/// Has the plugin fill the box each time it is asked to from now on, until what it returns goes.
pub fn filling(conversation: &ScriptedConversation) -> tokio_util::task::AbortOnDropHandle<()> {
    let conversation = conversation.clone();
    tokio_util::task::AbortOnDropHandle::new(tokio::spawn(async move {
        let mut done = 0;
        loop {
            let fills = conversation.sent("fill_prompt");
            for fill in &fills[done..] {
                conversation.line(event(json!({
                    "kind": "prompt_filled", "requestId": fill["requestId"], "isFilled": true,
                    "refusal": null,
                })));
            }
            done = fills.len();
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }))
}

/// The messages that went into the box so far.
pub fn filled(conversation: &ScriptedConversation) -> Vec<String> {
    conversation
        .sent("fill_prompt")
        .iter()
        .filter_map(|fill| fill["text"].as_str().map(str::to_owned))
        .collect()
}

pub async fn until_closed(conversation: &ScriptedConversation) {
    tokio::time::timeout(WAIT, async {
        while !conversation.is_closed() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("its Claude Code ends");
}

/// The bridge is ready and the plugin says `hello`. A crew's conversation never opens `/model`
/// to read the models, so nothing follows.
pub fn hello() -> Vec<Value> {
    cm_daemon::testing::ready_and_hello().into()
}

pub fn event(raw: Value) -> Value {
    json!({ "type": "event", "event": raw })
}

pub fn user(text: &str) -> Value {
    event(json!({ "kind": "user", "text": text, "origin": "composer", "images": 0 }))
}

/// Claude reads `words`, which were entered during its turn.
pub fn read(words: &str) -> Value {
    event(json!({ "kind": "user_read", "text": words }))
}

pub fn turn_end(turn: &str) -> Value {
    event(json!({ "kind": "turn_end", "turn": turn, "reason": "answer", "detail": "" }))
}

/// Claude Code takes `text` in and starts turn `turn` on it.
pub fn took(turn: &str, text: &str) -> Vec<Value> {
    vec![
        user(text),
        event(json!({ "kind": "turn_start", "turn": turn })),
    ]
}

/// Claude says `words` in turn `turn`.
pub fn said(turn: &str, words: &str) -> Value {
    event(json!({ "kind": "text", "turn": turn, "block": format!("{turn}-b"), "text": words }))
}

/// A turn of the person's `asked` that Claude answers with `words`.
pub fn answered(turn: &str, asked: &str, words: &str) -> Vec<Value> {
    let mut lines = took(turn, asked);
    lines.push(said(turn, words));
    lines.push(turn_end(turn));
    lines
}

/// A turn of the person's `asked` that Claude Code ends on `detail`, such as a usage limit.
pub fn failed(turn: &str, asked: &str, detail: &str) -> Vec<Value> {
    let mut lines = took(turn, asked);
    lines.push(failed_end(turn, detail));
    lines
}

pub fn failed_end(turn: &str, detail: &str) -> Value {
    event(json!({ "kind": "turn_end", "turn": turn, "reason": "error", "detail": detail }))
}

pub const LIMIT: &str = "You've hit your limit · resets 3pm (Asia/Taipei)";

/// Waits until Enter was pressed `count` times.
pub async fn pressed(conversation: &ScriptedConversation, count: usize) {
    tokio::time::timeout(WAIT, async {
        while enters(conversation) < count {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("Enter follows");
}

/// Waits until the engine had `count` images saved in Linux so far; their ids.
pub async fn images(conversation: &ScriptedConversation, count: usize) -> Vec<String> {
    tokio::time::timeout(WAIT, async {
        loop {
            let saved = conversation.saved_images();
            if saved.len() >= count {
                return saved;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| {
        panic!(
            "{count} images are saved; {:?}",
            conversation.saved_images()
        )
    })
}

/// Linux saves the `count` images that go in next, after `before` others, and the terminal
/// shows each attached; their ids.
pub async fn attached(
    conversation: &ScriptedConversation,
    before: usize,
    count: usize,
) -> Vec<String> {
    for at in 0..count {
        let saved = images(conversation, before + at + 1).await;
        let id = &saved[before + at];
        conversation.line(json!({
            "type": "image_saved", "id": id, "path": format!("/fake/images/{id}.png"),
        }));
        conversation.image_markers(u32::try_from(at + 1).unwrap());
    }
    conversation.saved_images()[before..before + count].to_vec()
}

/// Linux could not save the image that goes in now, after `before` others.
pub async fn not_saved(conversation: &ScriptedConversation, before: usize) {
    let id = images(conversation, before + 1).await[before].clone();
    conversation.line(json!({ "type": "image_failed", "id": id }));
}

/// A PNG picture as the app reads it.
pub fn picture(red: u8) -> String {
    use base64::Engine as _;
    let mut png = Vec::new();
    image::RgbImage::from_pixel(2, 2, image::Rgb([red, 0, 0]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    base64::engine::general_purpose::STANDARD.encode(png)
}
