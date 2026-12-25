//! The server's questions, and the buttons that say what the recording's client answered.

use std::collections::BTreeSet;

use cm_chat_proto::{CardAsk, ChatItem, ItemBody};
use serde_json::{Value, json};

use super::player::Player;
use super::sample::Line;

/// How the client wrote words of its own among a question's answers.
const OWN_WORDS: &str = "user_note: ";

enum Press {
    Answer(Value),
    /// The person would rather stop the whole turn.
    Stop,
}

impl Player<'_> {
    /// The server asks; the card it becomes, where the engine does not answer by itself.
    pub(super) fn ask(&mut self, message: Value) {
        let question = message["id"].to_string();
        let before = self.waiting();
        self.harness.feed(message);
        let new = self.waiting();
        if let Some(card) = new.difference(&before).next() {
            self.cards.insert(question, card.clone());
        }
    }

    fn waiting(&self) -> BTreeSet<String> {
        let cards = self.harness.waiting_cards().into_iter();
        cards.map(|card| card.id).collect()
    }

    /// The card of a question. One asked before the conversation was open became one later.
    fn card_of(&self, question: &str) -> Option<ChatItem> {
        let is_claimed = |card: &ChatItem| self.cards.values().any(|other| *other == card.id);
        let cards = self.harness.waiting_cards();
        match self.cards.get(question) {
            Some(own) => cards.into_iter().find(|card| card.id == *own),
            None => cards.into_iter().find(|card| !is_claimed(card)),
        }
    }

    /// The client's answer at `at`, as the button that says so.
    pub(super) fn press(&mut self, at: usize) {
        let sample = self.sample;
        let answer = &sample.lines[at];
        let Some(question) = sample.asked_by(at).filter(|asked| self.part.feeds(asked)) else {
            return;
        };
        let id = question.id().to_string();
        let is_answered = self.replies.contains_key(&id);
        let Some(card) = self.card_of(&id).filter(|_| !is_answered) else {
            let is_known = self.is_shaken || is_answered || self.cards.contains_key(&id);
            assert!(is_known, "line {}: nobody was asked", question.number);
            return;
        };
        match pressed(question, answer, &card) {
            Press::Answer(press) => {
                let outcome = self.harness.answer_card(&card.id, press);
                self.expect_done(answer, &outcome);
            }
            Press::Stop => {
                // The turn's end takes the question back: nobody answers it.
                let outcome = self.harness.stop();
                self.expect_done(answer, &outcome);
                return;
            }
        }
        self.serve();
        match self.replies.get(&id) {
            Some(said) => assert_means_the_same(question, answer, said),
            None => assert!(self.is_shaken, "line {}: no answer", answer.number),
        }
    }
}

fn permission(decision: &str) -> Press {
    Press::Answer(json!({ "kind": "permission", "decision": decision }))
}

/// Yes, and never ask about the like of it again.
fn always(card: &ChatItem) -> Press {
    let index = match &card.body {
        ItemBody::Card(card) => match &card.ask {
            CardAsk::Permission { options, .. } => options.first().map(|option| option.index),
            _ => None,
        },
        _ => None,
    };
    let index = index.expect("a way to remember it");
    Press::Answer(json!({ "kind": "permission", "decision": "allow", "option": index }))
}

fn pressed(question: &Line, answer: &Line, card: &ChatItem) -> Press {
    let result = &answer.message["result"];
    match question.method() {
        Some("item/tool/requestUserInput") => reply_to(question, result),
        // The client could not ask: the server let nothing happen.
        _ if result.is_null() => permission("deny"),
        Some("mcpServer/elicitation/request") => {
            match (
                result["action"].as_str(),
                result["_meta"]["persist"].as_str(),
            ) {
                (Some("accept"), None) => permission("allow"),
                (Some("accept"), Some("session")) => permission("allowSession"),
                (Some("accept"), Some(_)) => always(card),
                _ => permission("deny"),
            }
        }
        _ => match result["decision"].as_str() {
            Some("accept") => permission("allow"),
            Some("acceptForSession") => permission("allowSession"),
            Some("cancel") => Press::Stop,
            Some(_) => permission("deny"),
            None => always(card),
        },
    }
}

/// What was said to one question of a card.
fn words_to<'a>(question: &Value, result: &'a Value) -> Vec<&'a str> {
    let id = question["id"].as_str().unwrap_or_default();
    let words = result["answers"][id]["answers"].as_array();
    let words = words.into_iter().flatten();
    words.filter_map(Value::as_str).collect()
}

fn reply_to(question: &Line, result: &Value) -> Press {
    let questions = question.params()["questions"].as_array();
    let questions: Vec<&Value> = questions.into_iter().flatten().collect();
    if questions.iter().all(|one| words_to(one, result).is_empty()) {
        return Press::Answer(json!({ "kind": "question", "answers": [], "isSkipped": true }));
    }
    let answers = questions.iter().map(|one| {
        let words = words_to(one, result);
        let own = words.iter().find_map(|word| word.strip_prefix(OWN_WORDS));
        if let Some(own) = own {
            return json!({ "labels": [], "other": own });
        }
        // The card wants an answer to each of its questions.
        let first = one["options"][0]["label"].as_str().unwrap_or_default();
        let labels = if words.is_empty() { vec![first] } else { words };
        json!({ "labels": labels })
    });
    let answers: Vec<Value> = answers.collect();
    Press::Answer(json!({ "kind": "question", "answers": answers }))
}

/// The engine told the server what the recording's client had told it.
fn assert_means_the_same(question: &Line, answer: &Line, said: &Value) {
    let (meant, said) = (&answer.message["result"], &said["result"]);
    if meant.is_null() {
        return;
    }
    let number = answer.number;
    match question.method() {
        Some("item/tool/requestUserInput") => {
            let questions = question.params()["questions"].as_array();
            for one in questions.into_iter().flatten() {
                let words = words_to(one, meant);
                if !words.is_empty() {
                    assert_eq!(words_to(one, said), words, "line {number}");
                }
            }
        }
        Some("mcpServer/elicitation/request") => {
            // There is no button for `cancel`: not allowed is refused.
            let is_accepted = |result: &Value| result["action"] == "accept";
            assert_eq!(
                is_accepted(said),
                is_accepted(meant),
                "line {number}: {said}"
            );
            let persist = |result: &Value| result["_meta"]["persist"].clone();
            assert_eq!(persist(said), persist(meant), "line {number}: {said}");
        }
        _ => {
            // Which rule is kept is the server's own proposal; what counts is that one is.
            let kind = |result: &Value| match &result["decision"] {
                Value::Object(rule) => rule.keys().next().cloned(),
                decision => decision.as_str().map(str::to_owned),
            };
            assert_eq!(kind(said), kind(meant), "line {number}: {said}");
        }
    }
}
