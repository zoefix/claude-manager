//! The lines the hub inside Linux and the daemon exchange: one JSON object per line on the
//! hub's stdout and stdin. Everything the hub says is untrusted and checked here.

use std::collections::BTreeMap;

use bytes::BytesMut;
use serde::{Deserialize, Serialize};

use super::codex::ConversationToken;

/// Longest line either side sends.
pub(crate) const MAX_LINE: usize = 64 * 1024;
const MAX_SERVER_ID: usize = 4096;
const MAX_CWD: usize = 4096;
const NONCE_LENGTH: usize = 32;
const MAX_REASON: usize = 500;
/// The longest address a program in Linux may ask to open.
const MAX_BROWSE: usize = 8 * 1024;

/// What the hub asks or reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FromHub {
    Ready,
    /// A connection waits for the host: `cwd` is `None` for a forwarded port.
    Open {
        conn: u64,
        nonce: String,
        server: String,
        cwd: Option<String>,
        /// The process that asked, as its `connect` said; `None` for a forwarded port, and
        /// from a hub older than this field.
        caller: Option<HubCaller>,
    },
    Listening(BTreeMap<String, u16>),
    /// A program in Linux asks to open this link (`cm-mcp open-url`), in the account's
    /// browser there.
    Browse {
        url: String,
    },
}

/// The Claude Code process that started a stdio connection: its pid in Linux, and the
/// conversation it began with (`CLAUDE_CODE_SESSION_ID`); or Codex's server, which runs many
/// conversations, and what this one shows (`CM_CONVERSATION`). Linux's word, checked only for
/// form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HubCaller {
    pub(crate) pid: u32,
    /// In lower case.
    pub(crate) session: Option<String>,
    /// Taken out as the connection is admitted ([`super::codex::Conversations::recognize`]).
    pub(crate) conversation: Option<ConversationToken>,
}

impl HubCaller {
    /// Anything malformed is no caller at all, rather than a refused connection.
    fn checked(value: Option<&serde_json::Value>) -> Option<Self> {
        let value = value?;
        let pid = u32::try_from(value.get("pid")?.as_u64()?).ok()?;
        if pid < 2 {
            return None;
        }
        let said = |field: &str| value.get(field).and_then(serde_json::Value::as_str);
        let session = said("session")
            .filter(|session| cm_conversations::is_uuid(session))
            .map(str::to_ascii_lowercase);
        let conversation = said("conversation").and_then(ConversationToken::parse);
        Some(Self {
            pid,
            session,
            conversation,
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Open {
    open: u64,
    nonce: String,
    server: String,
    cwd: Option<String>,
    #[serde(default)]
    caller: Option<serde_json::Value>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Ready {
    ready: u32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Browse {
    browse: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Listening {
    listening: BTreeMap<String, u16>,
}

impl FromHub {
    /// `None` for anything that is not a well-formed message of a known kind.
    pub(crate) fn parse(line: &[u8]) -> Option<Self> {
        if line.len() > MAX_LINE {
            return None;
        }
        if let Ok(open) = serde_json::from_slice::<Open>(line) {
            let is_valid = open.open > 0
                && open.open < (1 << 53)
                && open.nonce.len() == NONCE_LENGTH
                && open.nonce.bytes().all(|byte| byte.is_ascii_hexdigit())
                && valid_server_id(&open.server)
                && open
                    .cwd
                    .as_ref()
                    .is_none_or(|cwd| cwd.len() <= MAX_CWD && !cwd.contains('\0'));
            let caller = HubCaller::checked(open.caller.as_ref());
            return is_valid.then_some(Self::Open {
                conn: open.open,
                nonce: open.nonce,
                server: open.server,
                cwd: open.cwd,
                caller,
            });
        }
        if let Ok(ready) = serde_json::from_slice::<Ready>(line) {
            return (ready.ready == 1).then_some(Self::Ready);
        }
        if let Ok(Browse { browse }) = serde_json::from_slice::<Browse>(line) {
            let is_valid = !browse.is_empty()
                && browse.len() <= MAX_BROWSE
                && !browse.chars().any(char::is_control);
            return is_valid.then_some(Self::Browse { url: browse });
        }
        let listening = serde_json::from_slice::<Listening>(line).ok()?;
        let is_valid = listening.listening.len() <= super::MAX_FORWARDED
            && listening.listening.keys().all(|id| valid_server_id(id))
            && listening.listening.values().all(|port| *port > 0);
        is_valid.then_some(Self::Listening(listening.listening))
    }
}

fn valid_server_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= MAX_SERVER_ID && !id.chars().any(char::is_control)
}

/// What the daemon tells the hub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub(crate) enum ToHub {
    Reject { reject: u64, reason: String },
    Listen { listen: Vec<ListenFor> },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ListenFor {
    pub(crate) server: String,
    /// The port of the server's URL, tried first; 0 for any.
    pub(crate) port: u16,
}

impl ToHub {
    pub(crate) fn reject(conn: u64, reason: &str) -> Self {
        Self::Reject {
            reject: conn,
            reason: reason.chars().take(MAX_REASON).collect(),
        }
    }

    pub(crate) fn line(&self) -> Vec<u8> {
        let mut line = serde_json::to_vec(self).expect("hub messages always serialize");
        line.push(b'\n');
        line
    }
}

/// Splits a byte stream into lines, refusing any longer than [`MAX_LINE`].
#[derive(Debug, Default)]
pub(crate) struct LineSplitter {
    buffer: BytesMut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LineTooLong;

impl LineSplitter {
    pub(crate) fn push(&mut self, chunk: &[u8]) -> Result<Vec<Vec<u8>>, LineTooLong> {
        let mut lines = Vec::new();
        let mut remaining = chunk;
        while !remaining.is_empty() {
            let end = remaining.iter().position(|byte| *byte == b'\n');
            let count = end.unwrap_or(remaining.len());
            if self.buffer.len() + count > MAX_LINE {
                self.buffer.clear();
                return Err(LineTooLong);
            }
            self.buffer.extend_from_slice(&remaining[..count]);
            match end {
                Some(_) => {
                    lines.push(self.buffer.split().to_vec());
                    remaining = &remaining[count + 1..];
                }
                None => break,
            }
        }
        Ok(lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONCE: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn reads_the_hub_messages() {
        assert_eq!(FromHub::parse(br#"{"ready":1}"#), Some(FromHub::Ready));
        assert_eq!(
            FromHub::parse(
                format!(r#"{{"open":3,"nonce":"{NONCE}","server":"user:x","cwd":"/a b"}}"#)
                    .as_bytes()
            ),
            Some(FromHub::Open {
                conn: 3,
                nonce: NONCE.into(),
                server: "user:x".into(),
                cwd: Some("/a b".into()),
                caller: None,
            })
        );
        assert_eq!(
            FromHub::parse(
                format!(r#"{{"open":4,"nonce":"{NONCE}","server":"user:x","cwd":null}}"#)
                    .as_bytes()
            ),
            Some(FromHub::Open {
                conn: 4,
                nonce: NONCE.into(),
                server: "user:x".into(),
                cwd: None,
                caller: None,
            })
        );
        let session = "D8641674-88EF-48A8-93F1-7C297B30E7F4";
        assert_eq!(
            FromHub::parse(
                format!(r#"{{"open":5,"nonce":"{NONCE}","server":"builtin:ssh","cwd":"/a","caller":{{"pid":4242,"session":"{session}"}}}}"#)
                    .as_bytes()
            ),
            Some(FromHub::Open {
                conn: 5,
                nonce: NONCE.into(),
                server: "builtin:ssh".into(),
                cwd: Some("/a".into()),
                caller: Some(HubCaller {
                    pid: 4242,
                    session: Some(session.to_ascii_lowercase()),
                    conversation: None,
                }),
            })
        );
        for caller in [
            r#"{"pid":0}"#,
            r#"{"pid":-3}"#,
            r#"{"pid":"12"}"#,
            r#""12""#,
            r#"{"pid":99999999999}"#,
        ] {
            let line = format!(
                r#"{{"open":6,"nonce":"{NONCE}","server":"user:x","cwd":"/a","caller":{caller}}}"#
            );
            assert!(
                matches!(
                    FromHub::parse(line.as_bytes()),
                    Some(FromHub::Open { caller: None, .. })
                ),
                "{caller}"
            );
        }
        let odd_session = format!(
            r#"{{"open":7,"nonce":"{NONCE}","server":"user:x","cwd":"/a","caller":{{"pid":9,"session":"../x"}}}}"#
        );
        assert!(matches!(
            FromHub::parse(odd_session.as_bytes()),
            Some(FromHub::Open {
                caller: Some(HubCaller {
                    pid: 9,
                    session: None,
                    conversation: None,
                }),
                ..
            })
        ));
        for (shown, is_taken) in [(session, true), ("builtin:task/1/2", false)] {
            let line = format!(
                r#"{{"open":8,"nonce":"{NONCE}","server":"user:x","cwd":"/a","caller":{{"pid":9,"conversation":"{shown}"}}}}"#
            );
            let Some(FromHub::Open {
                caller: Some(caller),
                ..
            }) = FromHub::parse(line.as_bytes())
            else {
                panic!("{line}");
            };
            assert_eq!(caller.conversation, ConversationToken::parse(shown));
            assert_eq!(caller.conversation.is_some(), is_taken);
            assert_eq!(caller.session, None);
        }
        assert_eq!(
            FromHub::parse(br#"{"listening":{"user:web":3845}}"#),
            Some(FromHub::Listening(BTreeMap::from([(
                "user:web".to_owned(),
                3845
            )])))
        );
    }

    #[test]
    fn refuses_malformed_or_oversized_messages() {
        let long = "x".repeat(MAX_SERVER_ID + 1);
        for line in [
            String::new(),
            "not json".into(),
            r#"{"ready":2}"#.into(),
            format!(r#"{{"open":0,"nonce":"{NONCE}","server":"x","cwd":null}}"#),
            format!(r#"{{"open":-1,"nonce":"{NONCE}","server":"x","cwd":null}}"#),
            r#"{"open":1,"nonce":"short","server":"x","cwd":null}"#.into(),
            format!(
                r#"{{"open":1,"nonce":"{}","server":"x","cwd":null}}"#,
                "g".repeat(32)
            ),
            format!(r#"{{"open":1,"nonce":"{NONCE}","server":"","cwd":null}}"#),
            format!(r#"{{"open":1,"nonce":"{NONCE}","server":"{long}","cwd":null}}"#),
            format!(r#"{{"open":1,"nonce":"{NONCE}","server":"x","cwd":"/a\u0000"}}"#),
            format!(r#"{{"open":1,"nonce":"{NONCE}","server":"x","cwd":null,"extra":1}}"#),
            r#"{"listening":{"user:web":0}}"#.into(),
            r#"{"listening":{"user:web":70000}}"#.into(),
            r#"{"listening":{"":1}}"#.into(),
            r#"{"listening":{"user:\u0000":1}}"#.into(),
        ] {
            assert_eq!(FromHub::parse(line.as_bytes()), None, "{line}");
        }
    }

    #[test]
    fn reads_a_link_to_open() {
        assert_eq!(
            FromHub::parse(br#"{"browse":"https://example.com/a?b=c"}"#),
            Some(FromHub::Browse {
                url: "https://example.com/a?b=c".into()
            })
        );
        let long = format!(r#"{{"browse":"https://e.com/{}"}}"#, "a".repeat(MAX_BROWSE));
        for line in [
            r#"{"browse":""}"#,
            r#"{"browse":"https://e.com/\n"}"#,
            r#"{"browse":1}"#,
            r#"{"browse":"https://e.com/","extra":1}"#,
            long.as_str(),
        ] {
            assert_eq!(FromHub::parse(line.as_bytes()), None, "{line}");
        }
    }

    #[test]
    fn writes_the_daemon_messages() {
        assert_eq!(
            ToHub::reject(7, &"y".repeat(900)).line(),
            format!("{{\"reject\":7,\"reason\":\"{}\"}}\n", "y".repeat(500)).into_bytes()
        );
        let listen = ToHub::Listen {
            listen: vec![ListenFor {
                server: "user:web".into(),
                port: 3845,
            }],
        };
        assert_eq!(
            listen.line(),
            b"{\"listen\":[{\"server\":\"user:web\",\"port\":3845}]}\n"
        );
    }

    #[test]
    fn splits_lines_across_chunks_and_caps_their_length() {
        let mut splitter = LineSplitter::default();
        assert_eq!(splitter.push(b"ab").unwrap(), Vec::<Vec<u8>>::new());
        assert_eq!(
            splitter.push(b"c\nd\n\ne").unwrap(),
            [b"abc".to_vec(), b"d".to_vec(), Vec::new()]
        );
        assert_eq!(splitter.push(b"\n").unwrap(), [b"e".to_vec()]);
        let mut splitter = LineSplitter::default();
        assert_eq!(splitter.push(&vec![b'x'; MAX_LINE + 1]), Err(LineTooLong));
    }

    #[test]
    fn caps_complete_lines_and_lines_spanning_chunks_before_allocating_them() {
        let mut oversized = vec![b'x'; MAX_LINE + 1];
        oversized.push(b'\n');
        assert_eq!(LineSplitter::default().push(&oversized), Err(LineTooLong));
        let mut splitter = LineSplitter::default();
        assert!(splitter.push(&vec![b'x'; MAX_LINE]).unwrap().is_empty());
        assert_eq!(splitter.push(b"x\n"), Err(LineTooLong));
        let mut boundary = vec![b'x'; MAX_LINE];
        boundary.push(b'\n');
        let lines = LineSplitter::default().push(&boundary).unwrap();
        assert_eq!(lines[0].len(), MAX_LINE);
        assert_eq!(
            LineSplitter::default()
                .push(&b"a\n".repeat(MAX_LINE))
                .unwrap()
                .len(),
            MAX_LINE
        );
    }
}
