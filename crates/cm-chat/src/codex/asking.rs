//! `item/tool/requestUserInput`: the model's questions as the card for questions.

use std::collections::BTreeSet;

use cm_chat_proto::limits::{self, MAX_OTHER_CHARS, MAX_QUESTIONS, MAX_TOOL_STRING_BYTES};
use cm_chat_proto::{Question, QuestionAnswer, QuestionOption};
use serde_json::{Map, Value, json};

use super::wire;

/// What the official app writes before an answer in the person's own words.
const OWN_WORDS: &str = "user_note: ";

/// How the server knows a question and its options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Key {
    id: String,
    /// The labels as the server wrote them, in the order of the card's options.
    labels: Vec<String>,
}

#[derive(Debug, Default)]
pub(super) struct Asking {
    /// As many as a card's answer may have.
    pub(super) questions: Vec<Question>,
    /// Every question's: those on the card, then the rest.
    pub(super) keys: Vec<Key>,
}

pub(super) fn read(params: &Value) -> Asking {
    let mut asking = Asking::default();
    for entry in wire::list(params, "questions") {
        let Some(id) = wire::text(entry, "id") else {
            continue;
        };
        let (options, labels) = options_of(entry);
        if asking.questions.len() < MAX_QUESTIONS {
            let text = told_apart(&text_of(entry, id), &asking.questions);
            asking.questions.push(Question {
                text,
                header: wire::text(entry, "header")
                    .map(limits::one_line)
                    .filter(|header| !header.is_empty()),
                options,
                is_multi: false,
                is_secret: entry.get("isSecret").and_then(Value::as_bool) == Some(true),
            });
        }
        asking.keys.push(Key {
            id: id.to_owned(),
            labels,
        });
    }
    asking
}

/// What it asks; its header or its id where it says nothing.
fn text_of(entry: &Value, id: &str) -> String {
    let text = [wire::text(entry, "question"), wire::text(entry, "header")]
        .into_iter()
        .flatten()
        .map(str::trim)
        .find(|text| !text.is_empty())
        .unwrap_or(id);
    limits::cut_bytes(text, MAX_TOOL_STRING_BYTES).to_owned()
}

/// `text`, numbered when a question before it says the same: the desktop knows each by its text.
fn told_apart(text: &str, before: &[Question]) -> String {
    let mut told = text.to_owned();
    let mut count = 2;
    while before.iter().any(|question| question.text == told) {
        told = format!("{text} ({count})");
        count += 1;
    }
    told
}

/// The options as the card has them, and their labels as the server wrote them. One that reads
/// like another before it is left out: the desktop would pick both.
fn options_of(entry: &Value) -> (Vec<QuestionOption>, Vec<String>) {
    let mut seen = BTreeSet::new();
    wire::list(entry, "options")
        .iter()
        .filter_map(|option| {
            let label = wire::text(option, "label")?;
            let shown = limits::cut_chars(&unbroken(label), MAX_OTHER_CHARS).to_owned();
            if shown.is_empty() || !seen.insert(shown.clone()) {
                return None;
            }
            let description = wire::text(option, "description")
                .filter(|text| !text.is_empty())
                .map(|text| limits::cut_bytes(text, MAX_TOOL_STRING_BYTES).to_owned());
            let option = QuestionOption {
                label: shown,
                description,
            };
            Some((option, label.to_owned()))
        })
        .unzip()
}

/// `text` on one line, none of it left out.
pub(super) fn unbroken(text: &str) -> String {
    let line: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    line.trim().to_owned()
}

/// The `result` that answers none of the questions.
pub(super) fn unanswered(keys: &[Key]) -> Value {
    json!({ "answers": nothing_said(keys) })
}

fn nothing_said(keys: &[Key]) -> Map<String, Value> {
    keys.iter()
        .map(|key| (key.id.clone(), json!({ "answers": [] })))
        .collect()
}

/// The `result` that gives `answers`, one for each question on the card; none when they do not
/// fit it.
pub(super) fn result(
    questions: &[Question],
    keys: &[Key],
    answers: &[QuestionAnswer],
    is_skipped: bool,
) -> Option<Value> {
    if is_skipped {
        return answers.is_empty().then(|| unanswered(keys));
    }
    if answers.len() != questions.len() {
        return None;
    }
    let mut said = nothing_said(keys);
    for ((question, key), given) in questions.iter().zip(keys).zip(answers) {
        let words = words_of(question, key, given)?;
        said.insert(key.id.clone(), json!({ "answers": words }));
    }
    Some(json!({ "answers": said }))
}

/// What of `answers` may stand on the card: nothing of one that is a secret.
pub(super) fn kept(
    questions: &[Question],
    mut answers: Vec<QuestionAnswer>,
) -> Vec<QuestionAnswer> {
    for (question, given) in questions.iter().zip(&mut answers) {
        if question.is_secret {
            *given = QuestionAnswer {
                labels: Vec::new(),
                other: None,
            };
        }
    }
    answers
}

/// One question's answer: the label as the server wrote it, then the person's own words.
fn words_of(question: &Question, key: &Key, given: &QuestionAnswer) -> Option<Vec<String>> {
    let (picked, own) = said_in(question, given)?;
    let picked = match picked {
        Some(index) => Some(key.labels.get(index)?.clone()),
        None => None,
    };
    let own = own.map(|own| format!("{OWN_WORDS}{own}"));
    Some(picked.into_iter().chain(own).collect())
}

/// What `given` says to `question`: the option it picks, by its place, and the person's own
/// words. None when it does not fit the question or says nothing.
pub(super) fn said_in<'a>(
    question: &Question,
    given: &'a QuestionAnswer,
) -> Option<(Option<usize>, Option<&'a str>)> {
    let picked = match given.labels.as_slice() {
        [] => None,
        [label] => {
            let is_picked = |option: &QuestionOption| option.label == *label;
            Some(question.options.iter().position(is_picked)?)
        }
        _ => return None,
    };
    let own = given.other.as_deref().map(str::trim);
    let own = own.filter(|own| !own.is_empty());
    (picked.is_some() || own.is_some()).then_some((picked, own))
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn question(id: &str, text: &str, options: Value) -> Value {
        json!({
            "id": id,
            "header": "Colour",
            "question": text,
            "isOther": true,
            "isSecret": false,
            "options": options,
        })
    }

    fn colours() -> Value {
        json!([
            { "label": "Red (Recommended)", "description": "Warm" },
            { "label": "Blue", "description": "Cool" },
        ])
    }

    fn asks(questions: &[Value]) -> Value {
        json!({
            "threadId": "thread",
            "turnId": "turn",
            "itemId": "q1",
            "questions": questions,
            "isBlocking": true,
            "autoResolutionMs": null,
        })
    }

    fn picks(label: &str) -> QuestionAnswer {
        QuestionAnswer {
            labels: vec![label.to_owned()],
            other: None,
        }
    }

    fn writes(words: &str) -> QuestionAnswer {
        QuestionAnswer {
            labels: Vec::new(),
            other: Some(words.to_owned()),
        }
    }

    fn answer(asking: &Asking, answers: &[QuestionAnswer]) -> Option<Value> {
        result(&asking.questions, &asking.keys, answers, false)
    }

    #[test]
    fn a_question_is_shown_with_its_options() {
        let asking = read(&asks(&[question("colour", "Which colour?", colours())]));
        let option = |label: &str, description: &str| QuestionOption {
            label: label.to_owned(),
            description: Some(description.to_owned()),
        };
        assert_eq!(
            asking.questions,
            [Question {
                text: "Which colour?".to_owned(),
                header: Some("Colour".to_owned()),
                options: vec![option("Red (Recommended)", "Warm"), option("Blue", "Cool")],
                is_multi: false,
                is_secret: false,
            }]
        );
    }

    #[test]
    fn an_option_and_own_words_are_answered_as_the_official_app_does() {
        let asking = read(&asks(&[
            question("colour", "Which colour?", colours()),
            question("size", "Which size?", colours()),
        ]));
        assert_eq!(
            answer(
                &asking,
                &[picks("Red (Recommended)"), writes(" something greenish ")]
            ),
            Some(json!({ "answers": {
                "colour": { "answers": ["Red (Recommended)"] },
                "size": { "answers": ["user_note: something greenish"] },
            } }))
        );
        let both = QuestionAnswer {
            other: Some("but darker".to_owned()),
            ..picks("Blue")
        };
        assert_eq!(
            answer(&asking, &[both, picks("Blue")]),
            Some(json!({ "answers": {
                "colour": { "answers": ["Blue", "user_note: but darker"] },
                "size": { "answers": ["Blue"] },
            } }))
        );
    }

    #[test]
    fn skipping_leaves_every_question_unanswered() {
        let asking = read(&asks(&[
            question("colour", "Which colour?", colours()),
            question("size", "Which size?", colours()),
        ]));
        let skip =
            |answers: &[QuestionAnswer]| result(&asking.questions, &asking.keys, answers, true);
        assert_eq!(
            skip(&[]),
            Some(json!({ "answers": {
                "colour": { "answers": [] },
                "size": { "answers": [] },
            } }))
        );
        assert_eq!(skip(&[picks("Blue"), picks("Blue")]), None);
    }

    #[test]
    fn an_answer_that_does_not_fit_the_questions_is_none() {
        let asking = read(&asks(&[question("colour", "Which colour?", colours())]));
        let two = QuestionAnswer {
            labels: vec!["Blue".to_owned(), "Red (Recommended)".to_owned()],
            other: None,
        };
        let nothing = QuestionAnswer {
            labels: Vec::new(),
            other: None,
        };
        let misfits: [&[QuestionAnswer]; 6] = [
            &[],
            &[picks("Blue"), picks("Blue")],
            &[picks("Green")],
            &[two],
            &[nothing],
            &[writes("  ")],
        ];
        for answers in misfits {
            assert_eq!(answer(&asking, answers), None, "{answers:?}");
        }
    }

    #[test]
    fn a_question_without_options_is_answered_in_own_words() {
        for options in [json!(null), json!([])] {
            let asking = read(&asks(&[question("name", "Which name?", options)]));
            assert_eq!(asking.questions[0].options, []);
            assert_eq!(
                answer(&asking, &[writes("Ada")]),
                Some(json!({ "answers": { "name": { "answers": ["user_note: Ada"] } } }))
            );
        }
    }

    #[test]
    fn an_answer_that_is_a_secret_goes_to_the_server_and_does_not_stay_on_the_card() {
        let mut token = question("token", "Which token?", colours());
        token["isSecret"] = json!(true);
        let asking = read(&asks(&[
            question("colour", "Which colour?", colours()),
            token,
        ]));
        let secrets: Vec<bool> = asking.questions.iter().map(|q| q.is_secret).collect();
        assert_eq!(secrets, [false, true]);
        let nothing = QuestionAnswer {
            labels: Vec::new(),
            other: None,
        };
        // Which option was picked says as much as words do.
        for (given, told) in [
            (writes("open sesame"), "user_note: open sesame"),
            (picks("Blue"), "Blue"),
        ] {
            let answers = [picks("Blue"), given];
            assert_eq!(
                answer(&asking, &answers),
                Some(json!({ "answers": {
                    "colour": { "answers": ["Blue"] },
                    "token": { "answers": [told] },
                } }))
            );
            let kept = kept(&asking.questions, answers.to_vec());
            assert_eq!(kept, [picks("Blue"), nothing.clone()]);
        }
    }

    #[test]
    fn questions_past_what_a_card_takes_stay_unanswered() {
        let many: Vec<Value> = (1..=6)
            .map(|n| question(&format!("q{n}"), &format!("Question {n}?"), colours()))
            .collect();
        let asking = read(&asks(&many));
        assert_eq!(asking.questions.len(), MAX_QUESTIONS);
        let blue = vec![picks("Blue"); MAX_QUESTIONS];
        let result = answer(&asking, &blue).expect("the answers fit");
        assert_eq!(result["answers"]["q4"], json!({ "answers": ["Blue"] }));
        assert_eq!(result["answers"]["q5"], json!({ "answers": [] }));
        assert_eq!(result["answers"]["q6"], json!({ "answers": [] }));
    }

    #[test]
    fn questions_that_say_the_same_are_told_apart() {
        let asking = read(&asks(&[
            question("a", "Sure?", colours()),
            question("b", "Sure?", colours()),
            question("c", "Sure?", colours()),
        ]));
        let texts: Vec<&str> = asking.questions.iter().map(|q| q.text.as_str()).collect();
        assert_eq!(texts, ["Sure?", "Sure? (2)", "Sure? (3)"]);
    }

    #[test]
    fn a_label_goes_back_as_the_server_wrote_it() {
        let asking = read(&asks(&[question(
            "colour",
            "Which colour?",
            json!([
                { "label": "Red\nor so ", "description": "" },
                { "label": "Red or so", "description": "The same words" },
                { "label": " " },
                { "description": "No label" },
                "odd",
            ]),
        )]));
        let shown = QuestionOption {
            label: "Red or so".to_owned(),
            description: None,
        };
        assert_eq!(asking.questions[0].options, [shown]);
        assert_eq!(
            answer(&asking, &[picks("Red or so")]),
            Some(json!({ "answers": { "colour": { "answers": ["Red\nor so "] } } }))
        );
    }

    #[test]
    fn a_question_that_says_nothing_shows_its_header_or_its_id() {
        let mut bare = question("colour", " ", colours());
        assert_eq!(
            read(&asks(std::slice::from_ref(&bare))).questions[0].text,
            "Colour"
        );
        bare["header"] = json!(null);
        let asking = read(&asks(&[bare]));
        assert_eq!(asking.questions[0].text, "colour");
        assert_eq!(asking.questions[0].header, None);
    }

    #[test]
    fn what_is_no_question_is_left_out() {
        for params in [
            json!(null),
            json!({}),
            json!({ "questions": "colour" }),
            asks(&[json!("colour"), json!({ "question": "No id?" }), json!(3)]),
        ] {
            let asking = read(&params);
            assert_eq!(asking.questions, [], "{params}");
            assert_eq!(unanswered(&asking.keys), json!({ "answers": {} }));
        }
    }
}
