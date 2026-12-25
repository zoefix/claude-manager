//! The images of a message that do not get into Linux: which one it was is told, and why, and the
//! message waits for the person with all of them.

use std::fs;

use cm_chat_proto::notice;
use cm_proto::chat::{ChatImage, ImageType, ItemBody};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::replay::{Recording, TALK, play_out};
use super::rig::{Rig, Talk, new};
use crate::chat::handle::DeliveredImage;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nas it was given";

fn pictures() -> Vec<DeliveredImage> {
    let picture = |id: &str| DeliveredImage {
        image: ChatImage {
            id: id.to_owned(),
            media_type: ImageType::Png,
            bytes: u32::try_from(PNG.len()).unwrap(),
            thumbnail: None,
        },
        bytes: PNG.to_vec(),
    };
    ["picture-1", "picture-2"].map(picture).into()
}

fn until_open() -> Recording {
    Recording::of(TALK).up_to(|asked| asked["method"] == "thread/start")
}

/// What is said of the image, once something is.
async fn told(talk: &Talk) -> Value {
    let (params, queue) = talk
        .shows(|chat| {
            let params = chat.items.iter().find_map(|item| match &item.body {
                ItemBody::Notice { code, params } if code == notice::IMAGE_FAILED => {
                    Some(json!(params))
                }
                _ => None,
            })?;
            Some((params, chat.queue.clone()))
        })
        .await;
    let [waiting] = queue.as_slice() else {
        panic!("not one message waits: {queue:?}");
    };
    assert_eq!(waiting.text, "what are they");
    assert_eq!((waiting.images.len(), waiting.is_failed), (2, true));
    params
}

#[tokio::test(start_paused = true)]
async fn one_that_linux_has_no_room_for_is_named() {
    let mut rig = Rig::new();
    let talk = rig.start(new());
    let mut relay = play_out(rig.relay().await, until_open()).await;
    talk.say_with("k1", "what are they", pictures()).await;
    for (id, answer) in [
        (
            "picture-1",
            json!({ "type": "image_stored", "path": "/images/1.png" }),
        ),
        (
            "picture-2",
            json!({ "type": "image_failed", "reason": "disk" }),
        ),
    ] {
        let asked = loop {
            let line = relay.next().await.unwrap();
            if line["type"] == "store_image" {
                break line;
            }
        };
        assert_eq!(asked["id"], id);
        let mut answer = answer;
        answer["id"] = json!(id);
        relay.say(&[answer]);
    }
    let expected = json!({ "image": "2", "images": "2", "reason": "storage" });
    assert_eq!(told(&talk).await, expected);
}

/// Somebody cleared this app's files while the message waited for the conversation to open.
#[tokio::test(start_paused = true)]
async fn one_this_computer_has_no_longer_is_named() {
    let mut rig = Rig::new();
    let talk = rig.start(new());
    let relay = rig.relay().await;
    talk.say_with("k1", "what are they", pictures()).await;
    fs::remove_dir_all(rig.host().folder.join("images")).unwrap();
    let _relay = play_out(relay, until_open()).await;
    let expected = json!({ "image": "1", "images": "2", "reason": "gone" });
    assert_eq!(told(&talk).await, expected);
}
