//! Volcengine's binary protocol inside WebSocket binary messages (「大模型流式语音识别API」,
//! 〈WebSocket 二进制协议〉). A 4-byte header — version and header size, message type and its
//! flags, serialization and compression, a reserved byte — then, by message type, a sequence,
//! a payload size and the payload. Integers are big-endian.

use std::io::{Read, Write};

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use serde_json::Value;

const VERSION: u8 = 0b0001;
/// The header is one 4-byte word.
const HEADER_WORDS: u8 = 0b0001;

const FULL_CLIENT_REQUEST: u8 = 0b0001;
const AUDIO_ONLY_REQUEST: u8 = 0b0010;
const FULL_SERVER_RESPONSE: u8 = 0b1001;
const SERVER_ERROR: u8 = 0b1111;

/// The 4 bytes after the header are a sequence number.
const FLAG_SEQUENCE: u8 = 0b0001;
/// The last packet ("negative packet").
const FLAG_LAST: u8 = 0b0010;

const NO_SERIALIZATION: u8 = 0b0000;
const JSON: u8 = 0b0001;
const NO_COMPRESSION: u8 = 0b0000;
const GZIP: u8 = 0b0001;

/// The most a server payload may take once inflated. A transcript of ten minutes is a few
/// tens of KiB.
pub(crate) const MAX_PAYLOAD: usize = 4 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub(crate) enum FrameError {
    #[error("the message ends early")]
    Truncated,
    #[error("unsupported protocol version {0}")]
    Version(u8),
    #[error("unknown message type {0:#06b}")]
    Kind(u8),
    #[error("unknown compression {0:#06b}")]
    Compression(u8),
    #[error("the payload is larger than allowed")]
    TooLarge,
    #[error("the payload could not be inflated")]
    Gzip(#[source] std::io::Error),
    #[error("the payload is not JSON")]
    Json(#[source] serde_json::Error),
}

/// What the server sent.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ServerMessage {
    Response {
        sequence: Option<i32>,
        is_last: bool,
        payload: Value,
    },
    Error {
        code: u32,
        message: String,
    },
}

/// The first message: the request's parameters as gzip JSON.
pub(crate) fn full_request(json: &[u8]) -> std::io::Result<Vec<u8>> {
    Ok(message(FULL_CLIENT_REQUEST, 0, JSON, &gzip(json)?))
}

/// Audio as it was recorded, gzip compressed; `is_last` marks the final packet.
pub(crate) fn audio(pcm: &[u8], is_last: bool) -> std::io::Result<Vec<u8>> {
    let flags = if is_last { FLAG_LAST } else { 0 };
    Ok(message(
        AUDIO_ONLY_REQUEST,
        flags,
        NO_SERIALIZATION,
        &gzip(pcm)?,
    ))
}

fn message(kind: u8, flags: u8, serialization: u8, payload: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(8 + payload.len());
    bytes.push((VERSION << 4) | HEADER_WORDS);
    bytes.push((kind << 4) | flags);
    bytes.push((serialization << 4) | GZIP);
    bytes.push(0);
    let size = u32::try_from(payload.len()).unwrap_or(u32::MAX);
    bytes.extend_from_slice(&size.to_be_bytes());
    bytes.extend_from_slice(payload);
    bytes
}

fn gzip(bytes: &[u8]) -> std::io::Result<Vec<u8>> {
    let mut encoder = GzEncoder::new(
        Vec::with_capacity(bytes.len() / 2 + 32),
        Compression::fast(),
    );
    encoder.write_all(bytes)?;
    encoder.finish()
}

pub(crate) fn parse(bytes: &[u8]) -> Result<ServerMessage, FrameError> {
    let header = bytes.get(..4).ok_or(FrameError::Truncated)?;
    let version = header[0] >> 4;
    if version != VERSION {
        return Err(FrameError::Version(version));
    }
    let header_len = usize::from(header[0] & 0x0f) * 4;
    let kind = header[1] >> 4;
    let flags = header[1] & 0x0f;
    let serialization = header[2] >> 4;
    let compression = header[2] & 0x0f;
    let mut rest = Reader(bytes.get(header_len..).ok_or(FrameError::Truncated)?);
    match kind {
        FULL_SERVER_RESPONSE => {
            let sequence = if flags & FLAG_SEQUENCE == 0 {
                None
            } else {
                Some(rest.i32()?)
            };
            let payload = rest.sized()?;
            // An empty payload is empty whatever its compression says.
            let payload = if payload.is_empty() {
                Vec::new()
            } else {
                inflate(payload, compression)?
            };
            let payload = if payload.is_empty() || serialization != JSON {
                Value::Null
            } else {
                serde_json::from_slice(&payload).map_err(FrameError::Json)?
            };
            Ok(ServerMessage::Response {
                sequence,
                is_last: flags & FLAG_LAST != 0,
                payload,
            })
        }
        SERVER_ERROR => {
            let code = rest.u32()?;
            let message = rest.sized()?;
            let message = if message.is_empty() {
                Vec::new()
            } else {
                inflate(message, compression)?
            };
            Ok(ServerMessage::Error {
                code,
                message: String::from_utf8_lossy(&message).into_owned(),
            })
        }
        other => Err(FrameError::Kind(other)),
    }
}

fn inflate(payload: &[u8], compression: u8) -> Result<Vec<u8>, FrameError> {
    match compression {
        NO_COMPRESSION if payload.len() > MAX_PAYLOAD => Err(FrameError::TooLarge),
        NO_COMPRESSION => Ok(payload.to_vec()),
        GZIP => {
            let mut inflated = Vec::new();
            GzDecoder::new(payload)
                .take(MAX_PAYLOAD as u64 + 1)
                .read_to_end(&mut inflated)
                .map_err(FrameError::Gzip)?;
            if inflated.len() > MAX_PAYLOAD {
                return Err(FrameError::TooLarge);
            }
            Ok(inflated)
        }
        other => Err(FrameError::Compression(other)),
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8], FrameError> {
        if self.0.len() < count {
            return Err(FrameError::Truncated);
        }
        let (taken, rest) = self.0.split_at(count);
        self.0 = rest;
        Ok(taken)
    }

    fn word(&mut self) -> Result<[u8; 4], FrameError> {
        self.take(4)?.try_into().map_err(|_| FrameError::Truncated)
    }

    fn u32(&mut self) -> Result<u32, FrameError> {
        self.word().map(u32::from_be_bytes)
    }

    fn i32(&mut self) -> Result<i32, FrameError> {
        self.word().map(i32::from_be_bytes)
    }

    /// A payload after its 4-byte size.
    fn sized(&mut self) -> Result<&'a [u8], FrameError> {
        let size = usize::try_from(self.u32()?).map_err(|_| FrameError::TooLarge)?;
        if size > MAX_PAYLOAD {
            return Err(FrameError::TooLarge);
        }
        self.take(size)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use serde_json::json;

    use super::*;

    fn ungzip(bytes: &[u8]) -> Vec<u8> {
        let mut inflated = Vec::new();
        GzDecoder::new(bytes).read_to_end(&mut inflated).unwrap();
        inflated
    }

    /// A full server response as the document's example lays it out: `0x11`, type `1001`
    /// with `flags`, JSON and gzip, a reserved byte, the sequence, the size, the payload.
    pub(crate) fn server_response(sequence: i32, flags: u8, payload: &Value) -> Vec<u8> {
        let body = gzip(payload.to_string().as_bytes()).unwrap();
        let mut bytes = vec![0x11, (FULL_SERVER_RESPONSE << 4) | flags, 0x11, 0x00];
        bytes.extend_from_slice(&sequence.to_be_bytes());
        bytes.extend_from_slice(&u32::try_from(body.len()).unwrap().to_be_bytes());
        bytes.extend_from_slice(&body);
        bytes
    }

    /// An error message: `0x11`, type `1111`, JSON without compression, the code, the size,
    /// the text.
    pub(crate) fn server_error(code: u32, text: &str) -> Vec<u8> {
        let mut bytes = vec![0x11, SERVER_ERROR << 4, 0x10, 0x00];
        bytes.extend_from_slice(&code.to_be_bytes());
        bytes.extend_from_slice(&u32::try_from(text.len()).unwrap().to_be_bytes());
        bytes.extend_from_slice(text.as_bytes());
        bytes
    }

    #[test]
    fn the_full_client_request_has_the_documented_header() {
        let request = full_request(br#"{"audio":{"format":"pcm"}}"#).unwrap();
        // Version 1, header size 1; full client request without flags; JSON, gzip; reserved.
        assert_eq!(&request[..4], &[0x11, 0x10, 0x11, 0x00]);
        let size = u32::from_be_bytes(request[4..8].try_into().unwrap()) as usize;
        assert_eq!(size, request.len() - 8);
        assert_eq!(ungzip(&request[8..]), br#"{"audio":{"format":"pcm"}}"#);
    }

    #[test]
    fn audio_packets_mark_the_last_one() {
        let pcm = [1u8, 0, 2, 0, 3, 0];
        let packet = audio(&pcm, false).unwrap();
        // Audio only, no sequence; raw bytes, gzip.
        assert_eq!(&packet[..4], &[0x11, 0x20, 0x01, 0x00]);
        assert_eq!(ungzip(&packet[8..]), pcm);
        let last = audio(&[], true).unwrap();
        assert_eq!(&last[..4], &[0x11, 0x22, 0x01, 0x00]);
        assert!(ungzip(&last[8..]).is_empty());
    }

    #[test]
    fn reads_responses_with_their_sequence_and_last_flag() {
        let payload =
            json!({"result": {"text": "这是字节跳动，"}, "audio_info": {"duration": 1705}});
        let first = parse(&server_response(1, 0b0001, &payload)).unwrap();
        assert_eq!(
            first,
            ServerMessage::Response {
                sequence: Some(1),
                is_last: false,
                payload: payload.clone()
            }
        );
        let ServerMessage::Response {
            sequence, is_last, ..
        } = parse(&server_response(-3, 0b0011, &payload)).unwrap()
        else {
            panic!("expected a response");
        };
        assert_eq!((sequence, is_last), (Some(-3), true));
    }

    #[test]
    fn reads_a_response_without_a_sequence_or_payload() {
        let bytes = [0x11, 0x90, 0x11, 0x00, 0, 0, 0, 0];
        assert_eq!(
            parse(&bytes).unwrap(),
            ServerMessage::Response {
                sequence: None,
                is_last: false,
                payload: Value::Null
            }
        );
    }

    #[test]
    fn reads_server_errors() {
        let error = parse(&server_error(45_000_001, r#"{"error":"invalid param"}"#)).unwrap();
        assert_eq!(
            error,
            ServerMessage::Error {
                code: 45_000_001,
                message: r#"{"error":"invalid param"}"#.into()
            }
        );
    }

    #[test]
    fn refuses_what_is_not_the_protocol() {
        assert!(matches!(parse(&[0x11, 0x90]), Err(FrameError::Truncated)));
        assert!(matches!(
            parse(&[0x21, 0x90, 0x11, 0, 0, 0, 0, 0]),
            Err(FrameError::Version(2))
        ));
        assert!(matches!(
            parse(&[0x11, 0x30, 0x11, 0, 0, 0, 0, 0]),
            Err(FrameError::Kind(0b0011))
        ));
        let mut short = server_response(1, 0b0001, &json!({"result": {"text": "x"}}));
        short.truncate(short.len() - 2);
        assert!(matches!(parse(&short), Err(FrameError::Truncated)));
        let mut huge = vec![0x11, 0x90, 0x10, 0x00];
        huge.extend_from_slice(&u32::MAX.to_be_bytes());
        assert!(matches!(parse(&huge), Err(FrameError::TooLarge)));
        let mut bomb = vec![0x11, 0x90, 0x11, 0x00];
        let body = gzip(&vec![b' '; MAX_PAYLOAD + 10]).unwrap();
        bomb.extend_from_slice(&u32::try_from(body.len()).unwrap().to_be_bytes());
        bomb.extend_from_slice(&body);
        assert!(matches!(parse(&bomb), Err(FrameError::TooLarge)));
    }
}
