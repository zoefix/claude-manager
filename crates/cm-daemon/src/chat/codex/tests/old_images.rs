//! The images of a conversation's past, read out of Codex's own record by a relay a test plays.

use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_proto::chat::ImageType;
use cm_proto::{ApiError, ErrorCode};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use tokio::task::JoinHandle;

use super::super::old_images::{KEPT_FOR, OldImage, OldImages};
use super::replay::{Recording, TALK, play_out};
use super::rig::{FakeRelay, Rig, new};
use crate::chat::service::Live;

const MESSAGE: &str = "01a2a590-35bb-7961-95bc-5492b5156ca3";
const PNG: &[u8] = b"\x89PNG\r\n\x1a\nwhat the model was shown";

/// An open conversation, and who reads its old images.
struct Reader {
    live: Arc<Live>,
    images: Arc<OldImages>,
    relay: FakeRelay,
}

impl Reader {
    async fn of(rig: &mut Rig) -> Self {
        let recording = Recording::of(TALK).up_to(|asked| asked["method"] == "thread/start");
        let thread = recording.thread();
        let talk = rig.start(new());
        let relay = play_out(rig.relay().await, recording).await;
        assert_eq!(talk.is_open().await.chat.session, thread);
        let live = Live::new(Arc::clone(&talk.runner), Arc::clone(rig.host()), false);
        Self {
            live: Arc::new(live),
            images: Arc::default(),
            relay,
        }
    }

    fn read(&self, id: &str) -> JoinHandle<Result<OldImage, ApiError>> {
        let (live, images) = (Arc::clone(&self.live), Arc::clone(&self.images));
        let id = id.to_owned();
        tokio::spawn(async move { images.read(&live, &id).await })
    }

    /// Reads `id`, the relay's answer being `lines` but for the request they name: what it was
    /// asked, and what came of it.
    async fn answered(
        &mut self,
        id: &str,
        lines: &[Value],
    ) -> (Value, Result<OldImage, ErrorCode>) {
        let reading = self.read(id);
        let asked = loop {
            let line = self.relay.next().await.unwrap();
            if line["type"] == "read_image" {
                break line;
            }
        };
        let mut lines = lines.to_vec();
        for line in &mut lines {
            line["requestId"] = asked["requestId"].clone();
        }
        self.relay.say(&lines);
        let read = reading.await.unwrap();
        (asked, read.map_err(|error| error.code))
    }
}

fn piece(bytes: &[u8]) -> Value {
    json!({ "type": "history_image_chunk", "data": STANDARD.encode(bytes) })
}

fn end(pieces: usize) -> Value {
    json!({ "type": "history_image_end", "chunks": pieces, "mediaType": "image/png" })
}

#[tokio::test(start_paused = true)]
async fn one_is_asked_for_by_its_own_name_or_by_its_message_and_put_together() {
    let mut rig = Rig::new();
    let mut reader = Reader::of(&mut rig).await;
    let by_message = format!("i-{MESSAGE}-2");
    for (id, reference, index) in [("img-0a", "img-0a", 0), (by_message.as_str(), MESSAGE, 2)] {
        let answer = [piece(&PNG[..12]), piece(&PNG[12..]), end(2)];
        let (asked, read) = reader.answered(id, &answer).await;
        let expected = json!({
            "type": "read_image",
            "requestId": asked["requestId"],
            "id": reader.live.chat().session,
            "ref": reference,
            "index": index,
        });
        assert_eq!(asked, expected);
        let (media_type, bytes) = read.unwrap();
        assert_eq!((media_type, bytes.as_slice()), (ImageType::Png, PNG));
    }
}

/// As when a viewer asks for its second piece.
#[tokio::test(start_paused = true)]
async fn one_just_read_is_not_read_again_until_it_is_let_go() {
    let mut rig = Rig::new();
    let mut reader = Reader::of(&mut rig).await;
    let answer = [piece(PNG), end(1)];
    reader.answered("img-0a", &answer).await.1.unwrap();
    // No relay answers this.
    let (_, bytes) = reader.read("img-0a").await.unwrap().unwrap();
    assert_eq!(bytes.as_slice(), PNG);
    let kept = Arc::downgrade(&bytes);
    drop(bytes);
    assert!(kept.upgrade().is_some());
    tokio::time::sleep(2 * KEPT_FOR).await;
    assert!(kept.upgrade().is_none(), "though nobody asked again");
    reader.answered("img-0a", &answer).await.1.unwrap();
}

#[tokio::test(start_paused = true)]
async fn one_that_cannot_be_had_whole_is_not_there() {
    let mut rig = Rig::new();
    let mut reader = Reader::of(&mut rig).await;
    let failed = json!({ "type": "history_failed" });
    let odd = json!({ "type": "history_image_chunk", "data": "%%%%" });
    for answer in [
        vec![failed.clone()],
        vec![piece(PNG), failed],
        vec![piece(PNG), end(2)],
        vec![end(0)],
        vec![piece(b"#!/bin/sh"), end(1)],
        vec![odd, end(1)],
    ] {
        let (_, read) = reader.answered("img-0a", &answer).await;
        assert_eq!(read.unwrap_err(), ErrorCode::NotFound, "{answer:?}");
    }
    // Nor is the relay asked for one by a name none can have.
    let refused = reader.read("i-/etc/passwd-0").await.unwrap().unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotFound);
}
