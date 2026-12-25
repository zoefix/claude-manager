//! A plan the model came to, as the card that asks whether to carry it out. The server knows no
//! such request: the official app asks once the turn is over, and a yes to it is a message.

use std::collections::BTreeMap;

use cm_chat_proto::{
    Card, CardAnswer, CardAsk, CardState, ItemBody, PermissionModeId, PlanDecision, Timestamp,
    ViewerKind, notice,
};
use serde_json::Value;

use super::wire::{is_cut, only_words, text};
use super::words;

/// The official app's yes, in the words the model knows it by.
pub(super) const YES: &str = "Implement the plan.";

/// The modes the work may go on in. That nobody is asked at all is chosen for itself, never along
/// with a plan.
pub(super) const THEN: [PermissionModeId; 2] =
    [PermissionModeId::AcceptEdits, PermissionModeId::Default];

/// Whether `item` is a plan the person can be asked about: nobody says yes to one that did not
/// come through whole.
pub(super) fn is_whole(item: &Value) -> bool {
    let has_words = text(item, "text").is_some_and(|words| !words.trim().is_empty());
    text(item, "type") == Some("plan") && has_words && !is_cut(item)
}

/// Whether `item` is a yes, whoever sent it.
pub(super) fn is_yes(item: &Value) -> bool {
    only_words(item).is_some_and(|words| words.trim() == YES)
}

/// What a yes shows as.
pub(super) fn yes() -> ItemBody {
    ItemBody::Notice {
        code: notice::PLAN_GO_AHEAD.to_owned(),
        params: BTreeMap::new(),
    }
}

/// Names the turn a yes opened, as a message's `ref` does; any other row stays as it is.
pub(super) fn name_turn(body: &mut ItemBody, turn: &str) {
    if let ItemBody::Notice { code, params } = body
        && code == notice::PLAN_GO_AHEAD
    {
        params.insert(notice::REF.to_owned(), turn.to_owned());
    }
}

/// The plain words of a row that is a yes, for a viewer that does not know its code.
pub(super) fn fallback_of(body: &ItemBody) -> Option<String> {
    let is_yes = matches!(body, ItemBody::Notice { code, .. } if code == notice::PLAN_GO_AHEAD);
    is_yes.then(words::go_ahead)
}

/// The row of a plan as the card that asks about it; none of a row that is no plan.
pub(super) fn card_of(row: &ItemBody, state: CardState) -> Option<ItemBody> {
    let ask = match row {
        ItemBody::Assistant {
            text, text_total, ..
        } => CardAsk::PlanReview {
            plan: text.clone(),
            plan_total: *text_total,
            then: THEN.to_vec(),
        },
        ItemBody::Card(card) if matches!(card.ask, CardAsk::PlanReview { .. }) => card.ask.clone(),
        _ => return None,
    };
    let words = Vec::new();
    Some(ItemBody::Card(Box::new(Card { ask, state, words })))
}

/// The plan of a card that waits, as it was said; none of anything else.
pub(super) fn words_of(row: &ItemBody) -> Option<ItemBody> {
    let ItemBody::Card(card) = row else {
        return None;
    };
    match &card.ask {
        CardAsk::PlanReview {
            plan, plan_total, ..
        } if card.state == CardState::Pending => Some(ItemBody::Assistant {
            text: plan.clone(),
            text_total: *plan_total,
            is_streaming: false,
        }),
        _ => None,
    }
}

/// How a plan stands that a message said yes to: nobody tells who sent it, or in which mode the
/// work went on.
pub(super) fn approved(at: Timestamp) -> CardState {
    CardState::Answered {
        answer: CardAnswer::Plan {
            decision: PlanDecision::Approve {
                then: PermissionModeId::Unknown,
            },
        },
        by: ViewerKind::Unknown,
        at,
        viewer: None,
        label: None,
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    fn message(content: Value) -> Value {
        json!({ "type": "userMessage", "id": "u1", "content": content })
    }

    fn typed(words: &str) -> Value {
        json!({ "type": "text", "text": words, "text_elements": [] })
    }

    #[test]
    fn only_the_official_words_alone_are_a_yes() {
        assert!(is_yes(&message(json!([typed("Implement the plan.")]))));
        assert!(is_yes(&message(json!([typed("Implement the plan.\n")]))));
        let picture = json!({ "type": "localImage", "path": "/tmp/a.png" });
        for content in [
            json!([typed("Implement the plan, but in Rust.")]),
            json!([typed("Implement the plan."), picture]),
            json!([{ "type": "mention", "text": "Implement the plan." }]),
            json!([]),
            json!("Implement the plan."),
        ] {
            assert!(!is_yes(&message(content.clone())), "{content}");
        }
        let said = json!({ "type": "agentMessage", "content": [typed(YES)] });
        assert!(!is_yes(&said));
    }

    #[test]
    fn a_plan_that_says_nothing_or_was_cut_is_not_asked_about() {
        let plan = |words: &str| json!({ "type": "plan", "id": "p1", "text": words });
        assert!(is_whole(&plan("# Do it")));
        assert!(!is_whole(&plan(" \n")));
        let mut cut = plan("# Do it");
        cut["_cut"] = json!([{ "at": "/text", "total": 3_000_000 }]);
        assert!(!is_whole(&cut));
        assert!(!is_whole(
            &json!({ "type": "agentMessage", "text": "# Do it" })
        ));
    }

    #[test]
    fn the_card_of_a_plan_gives_its_words_back_while_it_waits() {
        let words = ItemBody::Assistant {
            text: "# Do it".to_owned(),
            text_total: Some(90_000),
            is_streaming: false,
        };
        let card = card_of(&words, CardState::Pending).expect("a card");
        let ItemBody::Card(asked) = &card else {
            panic!("no card: {card:?}");
        };
        assert_eq!(
            asked.ask,
            CardAsk::PlanReview {
                plan: "# Do it".to_owned(),
                plan_total: Some(90_000),
                then: vec![PermissionModeId::AcceptEdits, PermissionModeId::Default],
            }
        );
        assert_eq!(words_of(&card), Some(words.clone()));

        let answered = card_of(&card, approved(Timestamp::UNIX_EPOCH)).expect("a card");
        assert_eq!(words_of(&answered), None, "it stays what it is");
        assert_eq!(words_of(&words), None);
        assert_eq!(card_of(&yes(), CardState::Pending), None);
    }

    #[test]
    fn a_yes_has_plain_words_for_whoever_does_not_know_it() {
        assert_eq!(fallback_of(&yes()), Some(words::go_ahead()));
        let other = ItemBody::Notice {
            code: "turn_stopped".to_owned(),
            params: BTreeMap::new(),
        };
        assert_eq!(fallback_of(&other), None);
    }
}
