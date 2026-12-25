//! What the app's own notice window says of a live conversation (`crate::desk_notices`): what
//! waits in it and how its last turn ended, in one look. In process only, and not redacted.

use std::collections::HashMap;

use cm_proto::ApiError;
use cm_proto::chat::{
    CardAsk, CardState, ChatControls, ChatItem, ChatOpened, ChatRef, ChatStatus, ItemBody,
    OpenChat, SubSessionRefusal, notice,
};

use super::current::{WaitingCard, waiting_cards};
use super::last_line::last_lines;
use super::service::{ChatService, gone};

/// Lines of the end of a reply.
const LINES: usize = cm_proto::MAX_DESK_NOTICE_REPLY_LINES;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Glance {
    /// The conversation it is now: after a `/clear` or a fork's naming, the one that goes on.
    pub(crate) chat: ChatRef,
    pub(crate) status: ChatStatus,
    pub(crate) controls: ChatControls,
    /// The cards it waits for an answer to, in the order they came.
    pub(crate) cards: Vec<WaitingCard>,
    /// The cards among its newest items that were answered, wherever that was: each with why the
    /// sub-session it asked for did not start, when it was refused.
    pub(crate) answered: HashMap<String, Option<SubSessionRefusal>>,
    /// The end of the agent's newest words, plain.
    pub(crate) last_lines: Option<String>,
    /// What Claude Code said of the last turn, when that failed.
    pub(crate) failure: Option<String>,
}

impl ChatService {
    pub(crate) async fn glance(&self, chat: &ChatRef) -> Result<Glance, ApiError> {
        let chat = self.resolve(chat);
        let live = self.live(&chat)?;
        let request = OpenChat {
            chat,
            epoch: None,
            after: None,
        };
        let opened = live.runner.open(request).await.map_err(gone)?;
        let ChatOpened::Snapshot(snapshot) = opened.opened else {
            return Err(ApiError::internal("the conversation gave no snapshot"));
        };
        Ok(Glance {
            cards: waited_for(&snapshot.items),
            answered: answered_cards(&snapshot.items),
            last_lines: last_lines(&snapshot.items, LINES),
            failure: failure(&snapshot.items),
            chat: snapshot.chat,
            status: snapshot.status,
            controls: snapshot.controls,
        })
    }
}

/// Without what is asked in passing: nothing waits for that, and [`last_lines`] tell of it.
fn waited_for(items: &[ChatItem]) -> Vec<WaitingCard> {
    let mut cards = waiting_cards(items);
    cards.retain(|card| !card.ask.is_in_passing());
    cards
}

fn answered_cards(items: &[ChatItem]) -> HashMap<String, Option<SubSessionRefusal>> {
    items
        .iter()
        .filter_map(|item| match &item.body {
            ItemBody::Card(card) => matches!(
                card.state,
                CardState::Answered { .. } | CardState::Settled { .. }
            )
            .then(|| (item.id.clone(), refusal_of(&card.ask))),
            _ => None,
        })
        .collect()
}

fn refusal_of(ask: &CardAsk) -> Option<SubSessionRefusal> {
    match ask {
        CardAsk::SubSession { refusal, .. } => *refusal,
        _ => None,
    }
}

/// The CLI's words for the error that ended the newest turn.
fn failure(items: &[ChatItem]) -> Option<String> {
    items
        .iter()
        .rev()
        .take_while(|item| !matches!(item.body, ItemBody::User { .. }))
        .find_map(|item| match &item.body {
            ItemBody::Notice { code, params } if code == notice::TURN_ERROR => {
                params.get(notice::DETAIL).cloned()
            }
            _ => None,
        })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn item(id: &str, body: serde_json::Value) -> ChatItem {
        serde_json::from_value(json!({
            "id": id, "order": 1, "at": "2026-12-22T08:00:00Z", "body": body,
        }))
        .unwrap()
    }

    fn said(id: &str, text: &str) -> ChatItem {
        item(id, json!({"kind": "assistant", "text": text}))
    }

    fn failed(id: &str, detail: &str) -> ChatItem {
        item(
            id,
            json!({"kind": "notice", "code": "turn_error", "params": {"detail": detail}}),
        )
    }

    #[test]
    fn a_reply_ends_in_its_last_three_lines() {
        let items = [
            said("a", "Before."),
            said(
                "b",
                "# Done\n\n- **One** thing\n\n---\n- Two\n\n```\n```\nThree.",
            ),
            failed("n", "x"),
        ];
        assert_eq!(
            last_lines(&items, LINES).as_deref(),
            Some("One thing\nTwo\nThree.")
        );
        assert_eq!(last_lines(&items[..1], LINES).as_deref(), Some("Before."));
        assert_eq!(last_lines(&[], LINES), None);
    }

    #[test]
    fn only_the_newest_turn_s_error_counts() {
        let asked = item("u", json!({"kind": "user", "text": "Again"}));
        let old = failed("n", "API Error: 500");
        assert_eq!(
            failure(&[said("a", "Hm."), old.clone()]).as_deref(),
            Some("API Error: 500")
        );
        assert_eq!(failure(&[old, asked, said("b", "Done.")]), None);
    }

    #[test]
    fn answered_cards_are_told_from_those_that_went() {
        let card = |id: &str, state: serde_json::Value| {
            item(
                id,
                json!({"kind": "card", "ask": {"kind": "question", "questions": []}, "state": state}),
            )
        };
        let items = [
            card("waiting", json!({"state": "pending"})),
            card("gone", json!({"state": "cancelled"})),
            card(
                "answered",
                json!({
                    "state": "answered",
                    "answer": {"kind": "question", "answers": []},
                    "by": "desktop",
                    "at": "2026-12-22T08:00:00Z",
                }),
            ),
        ];
        assert_eq!(
            answered_cards(&items),
            HashMap::from([("answered".to_owned(), None)])
        );
        assert_eq!(waited_for(&items).len(), 1);
    }

    #[test]
    fn what_is_asked_in_passing_does_not_need_the_person() {
        let card = |id: &str, is_in_passing: bool| {
            let ask = json!({"kind": "question", "questions": [], "isInPassing": is_in_passing});
            item(
                id,
                json!({"kind": "card", "ask": ask, "state": {"state": "pending"}}),
            )
        };
        let items = [card("passing", true), card("held", false)];
        let waited: Vec<String> = waited_for(&items)
            .into_iter()
            .map(|card| card.card)
            .collect();
        assert_eq!(waited, ["held"]);
        assert_eq!(waiting_cards(&items).len(), 2, "both take an answer");
    }

    #[test]
    fn a_sub_session_that_did_not_start_says_why() {
        let card = |id: &str, came: serde_json::Value| {
            let mut ask = json!({"kind": "subSession", "title": "Docs", "prompt": "Write them"});
            ask.as_object_mut()
                .unwrap()
                .extend(came.as_object().unwrap().clone());
            item(
                id,
                json!({
                    "kind": "card",
                    "ask": ask,
                    "state": {
                        "state": "answered",
                        "answer": {"kind": "subSession", "isStarted": true},
                        "by": "desktop",
                        "at": "2026-12-22T08:00:00Z",
                    },
                }),
            )
        };
        let items = [
            card("started", json!({"session": "s2"})),
            card("refused", json!({"refusal": "limit"})),
        ];
        assert_eq!(
            answered_cards(&items),
            HashMap::from([
                ("started".to_owned(), None),
                ("refused".to_owned(), Some(SubSessionRefusal::Limit)),
            ])
        );
    }
}
