//! The card that asks the person whether two conversations with different agents go on
//! (`exchanges.rs`), in the conversation the other was started from: an ordinary question with
//! two answers, so that every viewer knows how to show it, each of its lines by a code too for
//! one that says it in another language. The daemon puts it up and takes its answer itself.

use std::collections::BTreeMap;

use cm_chat::conversation::{OWN_CARD, OwnCard};
use cm_chat_proto::{Card, CardAnswer, CardAsk, CardState, CardWords, Question, QuestionOption};
use cm_model::Provider;
use serde_json::Value;

use super::pairs::{Asking, MOST};

const KIND: &str = "exchanges-";
const GO_ON: &str = "继续";
const STOP_HERE: &str = "停在这里";

/// What the person makes of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Choice {
    /// As often again.
    GoOn,
    StopHere,
    /// Words of their own, for the conversation the card is in.
    Words(String),
}

/// The item of a new card.
pub(super) fn new_id() -> String {
    format!("{OWN_CARD}{KIND}{}", uuid::Uuid::new_v4().simple())
}

/// Whether `card` is the item of one of these.
pub(super) fn is_one(card: &str) -> bool {
    card.strip_prefix(OWN_CARD)
        .is_some_and(|rest| rest.starts_with(KIND))
}

fn said(code: &str, params: BTreeMap<String, Value>, text: &str) -> CardWords {
    CardWords {
        code: Some(code.to_owned()),
        params,
        text: text.to_owned(),
        place: None,
    }
}

/// The card `asking` stands for as `state`, in a conversation with `parent`.
pub(super) fn card_of(parent: Provider, asking: &Asking, state: CardState) -> OwnCard {
    let (from, to) = (parent.name(), asking.agent.name());
    let question = format!(
        "{from} 和 {to} 在「{}」里已经来回 {MOST} 次，中间没有人说话，所以先停下来了。要让它们继续吗？",
        asking.title
    );
    let again = format!("再让它们来回 {MOST} 次");
    let stays = "还没送出的那一句先留着；你在其中一段里说了话，它们才会接着来回";
    let count = || ("count".to_owned(), Value::from(MOST));
    let param = |key: &str, value: &str| (key.to_owned(), Value::from(value));
    let words = vec![
        said(
            "sub_session_exchanges",
            BTreeMap::from([
                count(),
                param("from", parent.as_str()),
                param("to", asking.agent.as_str()),
                param("title", &asking.title),
            ]),
            &question,
        ),
        said("sub_session_go_on", BTreeMap::new(), GO_ON),
        said("sub_session_go_on_about", BTreeMap::from([count()]), &again),
        said("sub_session_stop_here", BTreeMap::new(), STOP_HERE),
        said("sub_session_stop_here_about", BTreeMap::new(), stays),
    ];
    let option = |label: &str, about: &str| QuestionOption {
        label: label.to_owned(),
        description: Some(about.to_owned()),
    };
    let ask = CardAsk::Question {
        questions: vec![Question {
            text: question,
            header: None,
            options: vec![option(GO_ON, &again), option(STOP_HERE, stays)],
            is_multi: false,
            is_secret: false,
        }],
        is_in_passing: false,
    };
    OwnCard {
        id: asking.card.clone(),
        card: Card { ask, state, words },
    }
}

/// What `answer` makes of the card; none where it does not fit it. To decline to answer leaves
/// it as it stands: nothing more goes.
pub(super) fn choice_of(answer: &CardAnswer) -> Option<Choice> {
    let CardAnswer::Question {
        answers,
        is_skipped,
    } = answer
    else {
        return None;
    };
    if *is_skipped {
        return Some(Choice::StopHere);
    }
    let [given] = &answers[..] else {
        return None;
    };
    let words = given.other.as_deref().map(str::trim);
    match (&given.labels[..], words.filter(|words| !words.is_empty())) {
        ([], Some(words)) => Some(Choice::Words(words.to_owned())),
        ([label], None) if label == GO_ON => Some(Choice::GoOn),
        ([label], None) if label == STOP_HERE => Some(Choice::StopHere),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::QuestionAnswer;
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    fn asking() -> Asking {
        Asking {
            card: new_id(),
            title: "修登录页".to_owned(),
            agent: Provider::Codex,
        }
    }

    fn answered(labels: &[&str], other: Option<&str>) -> CardAnswer {
        CardAnswer::Question {
            answers: vec![QuestionAnswer {
                labels: labels.iter().map(|label| (*label).to_owned()).collect(),
                other: other.map(str::to_owned),
            }],
            is_skipped: false,
        }
    }

    /// A viewer finds each of its lines among the words by its text.
    #[test]
    fn every_line_of_the_card_has_a_code() {
        let OwnCard { id, card } = card_of(Provider::Claude, &asking(), CardState::Pending);
        assert!(is_one(&id), "{id}");
        assert!(id.len() <= 64);
        let CardAsk::Question { questions, .. } = &card.ask else {
            panic!("{:?}", card.ask);
        };
        let [question] = &questions[..] else {
            panic!("{questions:?}");
        };
        let mut lines = vec![question.text.clone()];
        for option in &question.options {
            lines.push(option.label.clone());
            lines.extend(option.description.clone());
        }
        let said: Vec<String> = card.words.iter().map(|words| words.text.clone()).collect();
        assert_eq!(lines, said);
        let codes: Vec<&str> = card
            .words
            .iter()
            .filter_map(|words| words.code.as_deref())
            .collect();
        assert_eq!(
            codes,
            [
                "sub_session_exchanges",
                "sub_session_go_on",
                "sub_session_go_on_about",
                "sub_session_stop_here",
                "sub_session_stop_here_about"
            ]
        );
        assert_eq!(
            json!(card.words[0].params),
            json!({"count": 10, "from": "claude", "to": "codex", "title": "修登录页"})
        );
        assert!(card.ask.is_answerable_away(), "on a phone too");
        assert!(card.is_waited_for());
    }

    #[test]
    fn says_first_whom_the_conversation_is_with() {
        let from_codex = Asking {
            agent: Provider::Claude,
            ..asking()
        };
        for (parent, asking, begins) in [
            (Provider::Claude, asking(), "Claude 和 Codex 在「修登录页」"),
            (
                Provider::Codex,
                from_codex,
                "Codex 和 Claude 在「修登录页」",
            ),
        ] {
            let card = card_of(parent, &asking, CardState::Pending).card;
            assert!(card.words[0].text.starts_with(begins), "{:?}", card.words);
        }
    }

    #[test]
    fn an_answer_goes_by_the_label_or_the_persons_words() {
        assert_eq!(choice_of(&answered(&[GO_ON], None)), Some(Choice::GoOn));
        assert_eq!(
            choice_of(&answered(&[STOP_HERE], None)),
            Some(Choice::StopHere)
        );
        let skipped = CardAnswer::Question {
            answers: Vec::new(),
            is_skipped: true,
        };
        assert_eq!(choice_of(&skipped), Some(Choice::StopHere));
        assert_eq!(
            choice_of(&answered(&[], Some("  Only the tests, please. "))),
            Some(Choice::Words("Only the tests, please.".to_owned()))
        );
        for unfit in [
            answered(&["Go on"], None),
            answered(&[], None),
            answered(&[], Some("  ")),
            answered(&[GO_ON, STOP_HERE], None),
            answered(&[STOP_HERE], Some("but first the tests")),
            CardAnswer::SubSession { is_started: true },
        ] {
            assert_eq!(choice_of(&unfit), None, "{unfit:?}");
        }
    }

    #[test]
    fn knows_its_own_cards_alone() {
        for other in ["request-7", "own-", "own-other-1", "exchanges-1", ""] {
            assert!(!is_one(other), "{other}");
        }
    }
}
