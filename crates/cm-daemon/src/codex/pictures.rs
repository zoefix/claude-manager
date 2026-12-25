//! The pictures of old messages, which a relay reads out of Codex's own record of a conversation
//! (`guest/codex/pictures.py`): in base64 and in pieces, among whatever else it has to say. The
//! account's relay reads those of any of its conversations, and leaves each as it is.

use std::collections::HashMap;

use serde_json::{Value, json};
use tokio::sync::oneshot;

/// The longest one a relay reads, in base64 (its `MAX_PICTURE_CHARS`).
const MAX_CHARS: usize = 16 * 1024 * 1024;
/// How many a relay reads at once (its `MAX_PICTURES_READ`): of any more it only says that it
/// has none.
pub(super) const AT_ONCE: usize = 4;

/// Which picture: that at `index` of message `reference`, or the one that went by that name when
/// it was sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PictureOf {
    pub(crate) thread: String,
    pub(crate) reference: String,
    pub(crate) index: u32,
}

/// What came of one so far.
#[derive(Default)]
pub(crate) struct Pieces {
    data: String,
    count: u32,
}

impl Pieces {
    /// Whether it may still be one that a relay reads.
    pub(crate) fn add(&mut self, piece: &str) -> bool {
        self.data.push_str(piece);
        self.count += 1;
        self.data.len() <= MAX_CHARS
    }

    /// The picture, where that many pieces are all there are.
    pub(crate) fn whole(self, count: f64) -> Option<String> {
        (count == f64::from(self.count) && self.count > 0).then_some(self.data)
    }
}

/// Whoever waits for one gets it in base64, or nothing where there is none.
pub(super) type Answer = oneshot::Sender<Option<String>>;

/// Those a relay was asked for, by its requests.
#[derive(Default)]
pub(super) struct Awaited(HashMap<String, (Pieces, Answer)>);

impl Awaited {
    /// The line that asks the relay for `picture` as its request `id`.
    pub(super) fn ask(&mut self, id: u64, picture: &PictureOf, answer: Answer) -> Value {
        // Whoever gave up on an answer needs its place no more.
        self.0.retain(|_, (_, answer)| !answer.is_closed());
        let id = id.to_string();
        let line = json!({
            "type": "read_image",
            "requestId": id,
            "id": picture.thread,
            "ref": picture.reference,
            "index": picture.index,
        });
        self.0.insert(id, (Pieces::default(), answer));
        line
    }

    /// Takes a line of the relay's own, whatever it is about.
    pub(super) fn take(&mut self, line: &Value) {
        let Some(id) = line["requestId"].as_str() else {
            return;
        };
        let is_going_on = match line["type"].as_str() {
            Some("history_image_chunk") => {
                let piece = line["data"].as_str().unwrap_or_default();
                let coming = self.0.get_mut(id);
                coming.is_some_and(|(pieces, _)| pieces.add(piece))
            }
            Some("history_image_end" | "history_failed") => false,
            _ => return,
        };
        if is_going_on {
            return;
        }
        if let Some((pieces, answer)) = self.0.remove(id) {
            // Only its end says how many there were.
            let count = line["chunks"].as_f64();
            let _ = answer.send(count.and_then(|count| pieces.whole(count)));
        }
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use tokio::sync::oneshot::error::TryRecvError;

    use super::*;

    const THREAD: &str = "01a2a590-35bb-7961-95bc-5492b5156ca3";

    fn picture(reference: &str, index: u32) -> PictureOf {
        PictureOf {
            thread: THREAD.to_owned(),
            reference: reference.to_owned(),
            index,
        }
    }

    fn piece(id: &str, data: &str) -> Value {
        json!({ "type": "history_image_chunk", "requestId": id, "data": data })
    }

    fn end(id: &str, count: usize) -> Value {
        let media = "image/png";
        json!({ "type": "history_image_end", "requestId": id, "chunks": count, "mediaType": media })
    }

    /// What whoever asked for one has once the relay said `lines`: `None` while it still waits.
    fn after(lines: &[Value]) -> Option<Option<String>> {
        let mut awaited = Awaited::default();
        let (answer, mut answered) = oneshot::channel();
        awaited.ask(7, &picture("img-0a", 0), answer);
        for line in lines {
            awaited.take(line);
        }
        match answered.try_recv() {
            Ok(answer) => Some(answer),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Closed) => panic!("it was let go of without an answer"),
        }
    }

    #[test]
    fn two_that_come_at_once_are_kept_apart() {
        let mut awaited = Awaited::default();
        let (first, mut of_first) = oneshot::channel();
        let (second, mut of_second) = oneshot::channel();
        let asked = awaited.ask(7, &picture("img-0a", 0), first);
        let expected = json!({
            "type": "read_image", "requestId": "7", "id": THREAD, "ref": "img-0a", "index": 0,
        });
        assert_eq!(asked, expected);
        awaited.ask(8, &picture(THREAD, 2), second);
        for line in [
            piece("7", "AA"),
            piece("8", "BB"),
            piece("7", "CC"),
            end("8", 1),
        ] {
            awaited.take(&line);
        }
        assert_eq!(of_second.try_recv(), Ok(Some("BB".to_owned())));
        assert_eq!(of_first.try_recv(), Err(TryRecvError::Empty));
        awaited.take(&end("7", 2));
        assert_eq!(of_first.try_recv(), Ok(Some("AACC".to_owned())));
        assert!(awaited.0.is_empty());
    }

    #[test]
    fn only_a_whole_one_counts() {
        let failed = json!({ "type": "history_failed", "requestId": "7" });
        assert_eq!(
            after(&[piece("7", "AA"), end("7", 1)]),
            Some(Some("AA".to_owned()))
        );
        assert_eq!(after(std::slice::from_ref(&failed)), Some(None));
        assert_eq!(after(&[piece("7", "AA"), failed]), Some(None));
        assert_eq!(after(&[piece("7", "AA"), end("7", 2)]), Some(None));
        assert_eq!(after(&[end("7", 0)]), Some(None));
        // More than any relay reads: the rest of it is not waited for.
        let long = "A".repeat(MAX_CHARS / 2 + 1);
        assert_eq!(after(&[piece("7", &long), piece("7", &long)]), Some(None));
    }

    #[test]
    fn what_the_relay_says_of_anything_else_ends_no_wait() {
        let others = [
            json!({ "type": "dropped", "bytes": 9 }),
            json!({ "type": "image_stored", "id": "img-0a", "path": "/home/user/a.png" }),
            json!({ "type": "history_list", "requestId": "7", "sessions": [] }),
            json!({ "type": "history_failed" }),
            end("8", 1),
        ];
        assert_eq!(after(&others), None);
    }

    #[test]
    fn whoever_gave_up_leaves_nothing_behind() {
        let mut awaited = Awaited::default();
        let (answer, answered) = oneshot::channel();
        awaited.ask(7, &picture("img-0a", 0), answer);
        drop(answered);
        let (answer, _answered) = oneshot::channel();
        awaited.ask(8, &picture("img-0b", 0), answer);
        assert_eq!(awaited.0.keys().collect::<Vec<_>>(), ["8"]);
    }
}
