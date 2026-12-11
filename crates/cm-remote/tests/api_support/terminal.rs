//! What the third phone version added for a conversation's terminal, reduced to the fake
//! computer's one conversation: a sound request of every such method, in the order of
//! `Method::ALL`, as a session given all of it reads them.

use cm_remote::api::{ApiRequest, Method, TerminalOpening};
use serde_json::{Value, json};

use super::chat::granted;
use super::chat_json;

/// The terminal the fake computer opens for its one conversation.
pub const TERMINAL: &str = "t1";

pub fn opening() -> TerminalOpening {
    TerminalOpening {
        terminal: TERMINAL.to_owned(),
        generation: 1,
        cols: 120,
        rows: 40,
        is_desktop_watching: true,
    }
}

/// What a phone asks with each terminal method.
pub fn body(method: Method) -> Option<Value> {
    Some(match method {
        Method::OpenChatTerminal => json!({ "chat": chat_json() }),
        Method::CloseChatTerminal | Method::ResyncChatTerminal => {
            json!({ "terminal": TERMINAL })
        }
        Method::PressTerminalKeys => json!({
            "terminal": TERMINAL, "generation": 1, "n": 1, "keys": ["down", "enter"],
        }),
        Method::SendToTerminal => json!({
            "terminal": TERMINAL, "generation": 1, "key": "k-paste",
            "text": "/rewind", "enter": true,
        }),
        Method::SizeChatTerminal => json!({ "terminal": TERMINAL, "cols": 46, "rows": 20 }),
        Method::ReleaseChatTerminal => json!({ "terminal": TERMINAL }),
        _ => return None,
    })
}

pub fn sound_requests() -> Vec<ApiRequest> {
    Method::ALL
        .iter()
        .filter_map(|method| Some((*method, body(*method)?)))
        .map(|(method, body)| {
            ApiRequest::decode_granted(method, body.to_string().as_bytes(), &granted())
                .unwrap_or_else(|error| panic!("{method:?}: {error:?}"))
        })
        .collect()
}
