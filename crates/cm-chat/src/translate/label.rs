//! The words an answer is told back with. The bridge echoes an `answer`'s `label` in its
//! `answered` line, and that line is all a conversation rebuilt from the bridge's log learns of
//! an answer it did not take itself. So the daemon labels its own answers with themselves, in
//! the contract's JSON, and reads them back whole; any other label is only words.

use cm_chat_proto::limits::cut_chars;
use cm_chat_proto::{CardAnswer, CardAsk, PermissionDecision, PlanDecision};

use crate::wire::Decision;
use crate::wire::values::utf16_len;

/// `MAX_ANSWER_LABEL` in the bridge, which keeps no more.
const MAX_LABEL_UNITS: usize = 2000;

/// The person's own words, cut to `max` characters and marked when there are more; none for 0.
fn start_of(words: &str, max: usize) -> Option<String> {
    let start = cut_chars(words, max);
    match max {
        0 => None,
        _ if start == words => Some(words.to_owned()),
        _ => Some(format!("{start}…")),
    }
}

/// The answer with at most `max` characters of each text the person wrote.
fn with_words(answer: &CardAnswer, max: usize) -> CardAnswer {
    let cut = |words: &str| start_of(words, max);
    let mut answer = answer.clone();
    match &mut answer {
        CardAnswer::Permission { note, .. } => *note = note.as_deref().and_then(cut),
        CardAnswer::Question { answers, .. } => {
            for given in answers {
                given.other = given.other.as_deref().and_then(cut);
            }
        }
        CardAnswer::Plan {
            decision: PlanDecision::KeepPlanning { note },
        } => *note = cut(note).unwrap_or_default(),
        _ => {}
    }
    answer
}

/// The label for an answer the daemon gives: the answer itself, with as much of the person's own
/// words as fits what the bridge keeps; none when it is too long without any.
pub fn answer_label(answer: &CardAnswer) -> Option<String> {
    if !matches!(
        answer,
        CardAnswer::Permission { .. } | CardAnswer::Question { .. } | CardAnswer::Plan { .. }
    ) {
        return None;
    }
    let label = |max: usize| {
        let text = serde_json::to_string(&with_words(answer, max)).ok()?;
        (utf16_len(&text) <= MAX_LABEL_UNITS).then_some(text)
    };
    // More of the words never makes a shorter label, so the most that fits is found by halving.
    let lengths: Vec<usize> = (1..=MAX_LABEL_UNITS).collect();
    label(lengths.partition_point(|max| label(*max).is_some()))
}

/// The words of a label that is not one of the daemon's: what a viewer shows of an answer it
/// knows nothing else of. One of the daemon's that does not fit its card says nothing.
pub fn label_words(label: &str) -> Option<&str> {
    serde_json::from_str::<CardAnswer>(label)
        .is_err()
        .then_some(label)
}

/// The answer a label holds, when it is one of the daemon's for this card and agrees with the
/// decision the bridge says it took.
pub fn answer_from_label(ask: &CardAsk, decision: Decision, label: &str) -> Option<CardAnswer> {
    let answer: CardAnswer = serde_json::from_str(label).ok()?;
    let is_deny = decision == Decision::Deny;
    let fits = match (ask, &answer) {
        (
            CardAsk::Permission { .. },
            CardAnswer::Permission {
                decision: given, ..
            },
        ) => {
            matches!(
                (decision, given),
                (Decision::Allow, PermissionDecision::Allow)
                    | (Decision::AllowSession, PermissionDecision::AllowSession)
                    | (Decision::Deny, PermissionDecision::Deny)
            )
        }
        (
            CardAsk::Question { .. },
            CardAnswer::Question {
                answers,
                is_skipped,
            },
        ) => {
            decision != Decision::Terminal
                && *is_skipped == is_deny
                && answers.is_empty() == is_deny
        }
        (CardAsk::SubSession { .. }, CardAnswer::SubSession { is_started }) => {
            *is_started == (decision == Decision::Allow)
        }
        (CardAsk::PlanReview { .. }, CardAnswer::Plan { decision: given }) => match given {
            PlanDecision::Approve { .. } => decision == Decision::Allow,
            PlanDecision::KeepPlanning { .. } => is_deny,
            PlanDecision::Unknown => false,
        },
        _ => false,
    };
    fits.then_some(answer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cm_chat_proto::{PermissionModeId, QuestionAnswer};

    fn question(other: &str) -> CardAnswer {
        CardAnswer::Question {
            answers: vec![QuestionAnswer {
                labels: vec!["Yes".to_owned()],
                other: Some(other.to_owned()),
            }],
            is_skipped: false,
        }
    }

    fn keep_planning(note: &str) -> CardAnswer {
        CardAnswer::Plan {
            decision: PlanDecision::KeepPlanning {
                note: note.to_owned(),
            },
        }
    }

    fn denied(note: &str) -> CardAnswer {
        CardAnswer::Permission {
            decision: PermissionDecision::Deny,
            option: None,
            note: Some(note.to_owned()),
        }
    }

    /// The answer as its label holds it, which the bridge keeps whole.
    fn held(answer: &CardAnswer) -> CardAnswer {
        let label = answer_label(answer).expect("a label");
        assert!(utf16_len(&label) <= MAX_LABEL_UNITS);
        serde_json::from_str(&label).expect("an answer")
    }

    /// The units the label of `answer` leaves free.
    fn room_beside(answer: &CardAnswer) -> usize {
        MAX_LABEL_UNITS - utf16_len(&answer_label(answer).expect("a label"))
    }

    #[test]
    fn labels_an_answer_with_itself_and_cuts_the_persons_words_when_too_long() {
        let short = question("as I said");
        let label = answer_label(&short).expect("a label");
        let ask = CardAsk::Question {
            questions: Vec::new(),
            is_in_passing: false,
        };
        assert_eq!(
            answer_from_label(&ask, Decision::Allow, &label),
            Some(short)
        );
        let long = question(&"x".repeat(2000));
        let label = answer_label(&long).expect("a shorter label");
        let kept = "x".repeat(room_beside(&question("…")));
        assert_eq!(
            answer_from_label(&ask, Decision::Allow, &label),
            Some(question(&format!("{kept}…")))
        );
        let longest = CardAnswer::Question {
            answers: vec![QuestionAnswer {
                labels: vec!["y".repeat(2000)],
                other: None,
            }],
            is_skipped: false,
        };
        assert_eq!(answer_label(&longest), None);
    }

    #[test]
    fn a_long_note_on_a_plan_keeps_its_start() {
        let plan = CardAsk::PlanReview {
            plan: String::new(),
            plan_total: None,
            then: Vec::new(),
        };
        let label = answer_label(&keep_planning(&"改".repeat(2000))).expect("a label");
        assert_eq!(utf16_len(&label), MAX_LABEL_UNITS);
        let kept = "改".repeat(room_beside(&keep_planning("…")));
        assert_eq!(
            answer_from_label(&plan, Decision::Deny, &label),
            Some(keep_planning(&format!("{kept}…")))
        );
    }

    #[test]
    fn keeps_as_much_of_the_persons_words_as_fits() {
        let kinds: [fn(&str) -> CardAnswer; 3] = [keep_planning, denied, question];
        for answer in kinds {
            // Each with the units it takes as JSON.
            for (character, units) in [
                ("改", 1),
                ("😀", 2),
                ("\"", 2),
                ("\\", 2),
                ("\n", 2),
                ("\u{1}", 6),
            ] {
                let fits = answer(&character.repeat(room_beside(&answer("")) / units));
                assert_eq!(held(&fits), fits, "{character:?}");
                let long = answer(&character.repeat(2000));
                let kept = character.repeat(room_beside(&answer("…")) / units);
                assert_eq!(held(&long), answer(&format!("{kept}…")), "{character:?}");
            }
        }
    }

    #[test]
    fn several_long_answers_share_the_room() {
        let given = |count: usize, mark: &str| {
            let long = |character: &str| QuestionAnswer {
                labels: Vec::new(),
                other: Some(character.repeat(count) + mark),
            };
            let short = QuestionAnswer {
                labels: Vec::new(),
                other: Some("as I said".to_owned()),
            };
            CardAnswer::Question {
                answers: vec![long("改"), short, long("\""), long("😀")],
                is_skipped: false,
            }
        };
        // One more character of each long one takes 1, 2 and 2 units.
        let kept = room_beside(&given(0, "…")) / 5;
        assert_eq!(held(&given(2000, "")), given(kept, "…"));
    }

    #[test]
    fn drops_the_persons_words_when_not_one_character_fits() {
        let picked = |length: usize, other: Option<&str>| CardAnswer::Question {
            answers: vec![QuestionAnswer {
                labels: vec!["y".repeat(length)],
                other: other.map(str::to_owned),
            }],
            is_skipped: false,
        };
        let most = room_beside(&picked(0, Some("a…")));
        let words = Some("as I said");
        assert_eq!(held(&picked(most, words)), picked(most, Some("a…")));
        assert_eq!(held(&picked(most + 1, words)), picked(most + 1, None));
    }

    #[test]
    fn takes_back_only_an_answer_that_fits_the_card_and_the_decision() {
        let plan = CardAsk::PlanReview {
            plan: String::new(),
            plan_total: None,
            then: Vec::new(),
        };
        let approved = CardAnswer::Plan {
            decision: PlanDecision::Approve {
                then: PermissionModeId::Auto,
            },
        };
        let label = answer_label(&approved).expect("a label");
        assert_eq!(
            answer_from_label(&plan, Decision::Allow, &label),
            Some(approved)
        );
        assert_eq!(answer_from_label(&plan, Decision::Deny, &label), None);
        let question = CardAsk::Question {
            questions: Vec::new(),
            is_in_passing: false,
        };
        assert_eq!(answer_from_label(&question, Decision::Allow, &label), None);
        assert_eq!(answer_from_label(&plan, Decision::Allow, "Approved"), None);
        let skipped = CardAnswer::Question {
            answers: Vec::new(),
            is_skipped: true,
        };
        let label = answer_label(&skipped).expect("a label");
        assert_eq!(
            answer_from_label(&question, Decision::Deny, &label),
            Some(skipped)
        );
        assert_eq!(answer_from_label(&question, Decision::Allow, &label), None);
    }
}
