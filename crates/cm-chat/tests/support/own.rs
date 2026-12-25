//! A card of the daemon's own, as the daemon puts one up and settles it.

use cm_chat::conversation::OwnCard;
use cm_chat_proto::{
    Card, CardAnswer, CardAsk, CardState, CardWords, Question, QuestionAnswer, QuestionOption,
    ViewerKind,
};
use serde_json::{Value, json};

use super::{START_MS, at};

pub const OWN: &str = "own-exchanges-1";

fn words(code: &str, params: Value, text: &str) -> CardWords {
    CardWords {
        code: Some(code.to_owned()),
        params: serde_json::from_value(params).expect("an object"),
        text: text.to_owned(),
        place: None,
    }
}

/// One question with two answers, each line by a code too.
pub fn asking() -> OwnCard {
    let option = |label: &str| QuestionOption {
        label: label.to_owned(),
        description: None,
    };
    let text = "要让它们继续吗？";
    let ask = CardAsk::Question {
        questions: vec![Question {
            text: text.to_owned(),
            header: None,
            options: vec![option("继续"), option("停在这里")],
            is_multi: false,
            is_secret: false,
        }],
        is_in_passing: false,
    };
    OwnCard {
        id: OWN.to_owned(),
        card: Card {
            ask,
            state: CardState::Pending,
            words: vec![
                words("sub_session_exchanges", json!({ "count": 10 }), text),
                words("sub_session_go_on", json!({}), "继续"),
                words("sub_session_stop_here", json!({}), "停在这里"),
            ],
        },
    }
}

pub fn answered() -> OwnCard {
    let mut own = asking();
    own.card.state = CardState::Answered {
        answer: CardAnswer::Question {
            answers: vec![QuestionAnswer {
                labels: vec!["继续".to_owned()],
                other: None,
            }],
            is_skipped: false,
        },
        by: ViewerKind::Phone,
        at: at(START_MS),
        viewer: None,
        label: None,
    };
    own
}

/// What the desktop reads beside the card.
pub fn told() -> Value {
    json!([
        {
            "code": "sub_session_exchanges",
            "params": { "count": 10 },
            "text": "要让它们继续吗？",
        },
        { "code": "sub_session_go_on", "params": {}, "text": "继续" },
        { "code": "sub_session_stop_here", "params": {}, "text": "停在这里" },
    ])
}
