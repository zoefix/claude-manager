//! The images of a conversation's messages on their way into Linux, where Codex reads each by its
//! path: in pieces, so that no line is long, which the relay puts together again
//! (`guest/codex/images.py`).

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::json;

use crate::chat_host::ImageKind;

/// What one line holds of an image, before base64.
const PIECE: usize = 256 * 1024;

/// The relay's `store_image` lines for an image, in order, each with its newline.
pub(super) fn store_lines(id: &str, kind: ImageKind, bytes: &[u8]) -> Vec<String> {
    // An empty one takes a line too: the relay then says that it could not be stored.
    let last = bytes.len().saturating_sub(1) / PIECE;
    (0..=last)
        .map(|index| {
            let offset = index * PIECE;
            let piece = &bytes[offset..bytes.len().min(offset + PIECE)];
            let command = json!({
                "type": "store_image",
                "id": id,
                "media": kind.media_type(),
                "data": STANDARD.encode(piece),
                "offset": offset,
                "isLast": index == last,
            });
            format!("{command}\n")
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    fn read(bytes: &[u8]) -> Vec<Value> {
        let read = |line: &String| {
            let line = line.strip_suffix('\n').unwrap();
            assert!(line.len() < 1024 * 1024, "the relay reads no longer line");
            serde_json::from_str(line).unwrap()
        };
        let lines = store_lines("img-1", ImageKind::Png, bytes);
        lines.iter().map(read).collect()
    }

    #[test]
    fn a_small_image_takes_one_line() {
        let expected = json!({
            "type": "store_image",
            "id": "img-1",
            "media": "image/png",
            "data": "AQID",
            "offset": 0,
            "isLast": true,
        });
        assert_eq!(read(&[1, 2, 3]), [expected]);
    }

    #[test]
    fn the_pieces_of_a_large_one_join_to_it() {
        for size in [PIECE, PIECE + 1, 3 * PIECE - 1] {
            let bytes: Vec<u8> = (0..size).map(|at| (at % 251) as u8).collect();
            let lines = read(&bytes);
            assert_eq!(lines.len(), size.div_ceil(PIECE));
            let mut joined = Vec::new();
            for (index, line) in lines.iter().enumerate() {
                assert_eq!(line["offset"], joined.len());
                assert_eq!(line["isLast"], index + 1 == lines.len());
                joined.extend(STANDARD.decode(line["data"].as_str().unwrap()).unwrap());
            }
            assert!(joined == bytes, "{size}");
        }
    }

    #[test]
    fn an_empty_one_goes_too_for_the_relay_to_refuse() {
        let lines = read(&[]);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0]["data"], "");
        assert_eq!(lines[0]["isLast"], true);
    }
}
