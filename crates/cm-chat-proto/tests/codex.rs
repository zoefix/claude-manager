//! What only a phone given `codex` is told of a conversation with OpenAI's Codex, pinned to JSON:
//! what the computer says on a card, by code, and what keeps it from starting. Every other viewer
//! is sent what it was before.

mod common;

use cm_chat_proto::{
    Capability, Card, CardAsk, CardPlace, CardState, CardWords, ChatControls, ChatEvent,
    ChatEventBody, ChatItem, ChatStatus, CodexBlock, CodexProblem, ItemBody, ModelChoice,
    ModelTier, Question, QuestionOption, StreamRedaction, ToolCall, ToolCategory, ToolState,
};
use common::{INSTANCE, at, instance, pins};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

fn said(code: &str, params: Value, text: &str, place: Option<CardPlace>) -> CardWords {
    CardWords {
        code: Some(code.to_owned()),
        params: serde_json::from_value(params).expect("an object"),
        text: text.to_owned(),
        place,
    }
}

const OUTSIDE: &str = "这条命令被 Codex 自己的限制挡住了，没有跑成。";
const DELETED: &str = "/work/a.txt\n（删除这个文件）";

fn card() -> Card {
    Card {
        ask: CardAsk::Permission {
            tool: "Edit".to_owned(),
            subject: "a.txt、b.txt".to_owned(),
            description: Some(format!("{OUTSIDE}\nIt needs the network.")),
            options: Vec::new(),
            detail: Some(format!("a.txt、b.txt\n{DELETED}")),
            detail_total: None,
        },
        state: CardState::Pending,
        words: vec![
            said("codex_card_outside_sandbox", json!({}), OUTSIDE, None),
            CardWords {
                text: "It needs the network.".to_owned(),
                ..CardWords::default()
            },
            said(
                "codex_card_files",
                json!({ "files": ["a.txt", "b.txt"], "count": 2 }),
                "a.txt、b.txt",
                Some(CardPlace::Subject),
            ),
            said(
                "codex_card_file_deleted",
                json!({ "path": "/work/a.txt" }),
                DELETED,
                Some(CardPlace::Detail),
            ),
        ],
    }
}

fn block() -> CodexBlock {
    CodexBlock {
        account: instance(),
        problem: CodexProblem::SettingsBroken,
        server: Some("docs".to_owned()),
    }
}

fn status() -> ChatStatus {
    let mut status: ChatStatus =
        serde_json::from_value(json!({ "state": "failed" })).expect("a status");
    status.codex_block = Some(Box::new(block()));
    status
}

fn item() -> ChatItem {
    ChatItem {
        id: "request-7".to_owned(),
        order: 1,
        at: at(),
        fallback: None,
        body: ItemBody::Card(Box::new(card())),
    }
}

fn words_of(item: &ChatItem) -> usize {
    match &item.body {
        ItemBody::Card(card) => card.words.len(),
        _ => 0,
    }
}

#[test]
fn pins_what_the_computer_says_on_a_card() {
    let written = serde_json::to_value(card()).expect("serializes");
    assert_eq!(
        written["words"],
        json!([
            { "code": "codex_card_outside_sandbox", "text": OUTSIDE },
            { "text": "It needs the network." },
            { "code": "codex_card_files", "params": { "files": ["a.txt", "b.txt"], "count": 2 },
              "text": "a.txt、b.txt", "place": "subject" },
            { "code": "codex_card_file_deleted", "params": { "path": "/work/a.txt" },
              "text": DELETED, "place": "detail" },
        ])
    );
    let read: Card = serde_json::from_value(written).expect("reads back");
    assert_eq!(read, card());
}

#[test]
fn a_newer_computers_words_leave_the_card_readable() {
    let mut written = serde_json::to_value(card()).expect("serializes");
    written["words"] = json!([
        { "code": "codex_card_newer", "params": { "n": 3 }, "text": "x", "place": "footer", "tone": 1 },
        {},
    ]);
    let read: Card = serde_json::from_value(written.clone()).expect("reads");
    assert_eq!(
        read.words,
        [
            said(
                "codex_card_newer",
                json!({ "n": 3 }),
                "x",
                Some(CardPlace::Unknown)
            ),
            CardWords::default(),
        ]
    );
    written["words"] = json!({ "lines": 2 });
    let read: Card = serde_json::from_value(written).expect("reads");
    assert_eq!(read.words, [], "the card stands as its own text says it");
}

#[test]
fn pins_what_keeps_codex_from_a_conversation() {
    pins(
        &block(),
        json!({ "account": INSTANCE, "problem": "settingsBroken", "server": "docs" }),
    );
    for (problem, written) in [
        (CodexProblem::NotInstalled, "notInstalled"),
        (CodexProblem::SignedOut, "signedOut"),
        (CodexProblem::SignInEnded, "signInEnded"),
        (CodexProblem::ServerFailed, "serverFailed"),
    ] {
        let server = None;
        pins(
            &CodexBlock {
                problem,
                server,
                ..block()
            },
            json!({ "account": INSTANCE, "problem": written }),
        );
    }
    let newer: CodexBlock =
        serde_json::from_value(json!({ "account": INSTANCE, "problem": { "kind": "banned" } }))
            .expect("reads");
    assert_eq!(newer.problem, CodexProblem::Unknown);
    let written = serde_json::to_value(status()).expect("serializes");
    assert_eq!(written["codexBlock"]["problem"], "settingsBroken");
    assert_eq!(
        serde_json::from_value::<ChatStatus>(written).expect("reads back"),
        status()
    );
}

#[test]
fn only_a_phone_given_codex_is_told_either() {
    let phone = [Capability::V1, Capability::PHONE].concat();
    let with_codex = [&phone[..], &[Capability::Codex]].concat();
    let desktop = [Capability::V1, Capability::DESKTOP, &[Capability::Codex]].concat();
    let sent = |granted: &[Capability]| {
        let mut card = item();
        card.redact_for(granted);
        let mut told = ChatEvent {
            seq: 1,
            at: at(),
            body: ChatEventBody::StatusChanged { status: status() },
        };
        told.redact_for(granted);
        let ChatEventBody::StatusChanged { status } = told.body else {
            panic!("still a status")
        };
        (words_of(&card), status.codex_block.is_some())
    };
    assert_eq!(sent(&with_codex), (4, true));
    for granted in [&phone, &desktop, &Capability::V1.to_vec()] {
        assert_eq!(sent(granted), (0, false), "{granted:?}");
    }
    assert!(
        !Capability::PHONE.contains(&Capability::Codex),
        "a hello does not bring it"
    );
}

/// What `body` is to a viewer given `granted`, sent by itself and in its stream.
fn sent(body: &ChatEventBody, granted: &[Capability]) -> Value {
    let mut alone = ChatEvent {
        seq: 1,
        at: at(),
        body: body.clone(),
    };
    let mut streamed = alone.clone();
    alone.redact_for(granted);
    StreamRedaction::new(granted).event(&mut streamed);
    assert_eq!(alone, streamed);
    serde_json::to_value(alone).expect("serializes")
}

/// To any other it is what it always was: a call that stopped, and a model by its name.
#[test]
fn only_who_knows_codex_hears_of_a_call_turned_down_and_of_speeds() {
    let call = |is_refused: bool| ChatEventBody::ItemChanged {
        item: ChatItem {
            id: "c1".to_owned(),
            order: 1,
            at: at(),
            fallback: None,
            body: ItemBody::Tool(Box::new(ToolCall {
                call: "c1".to_owned(),
                name: "Bash".to_owned(),
                category: ToolCategory::Command,
                group: "c1".to_owned(),
                target: Some("npm publish".to_owned()),
                state: ToolState::Stopped,
                is_blocked: false,
                is_refused,
                file_change: None,
                input: None,
                output: None,
                output_total: None,
                detail: None,
                ended_at: Some(at()),
                crew: None,
            })),
        },
    };
    let controls = |model: ModelChoice| ChatEventBody::ControlsChanged {
        controls: ChatControls {
            models: vec![model],
            ..ChatControls::default()
        },
    };
    let plain = ModelChoice {
        id: "gpt-6".to_owned(),
        label: "GPT-6".to_owned(),
        efforts: Some(vec!["low".to_owned(), "high".to_owned()]),
        ..ModelChoice::default()
    };
    let told = ModelChoice {
        default_effort: Some("high".to_owned()),
        tiers: vec![ModelTier {
            id: "priority".to_owned(),
            label: "Fast".to_owned(),
            description: None,
        }],
        ..plain.clone()
    };
    let phone = [Capability::V1, Capability::PHONE].concat();
    let with_codex = [&phone[..], &[Capability::Codex]].concat();
    let desktop = [Capability::V1, Capability::DESKTOP].concat();
    for (codexs, before) in [(call(true), call(false)), (controls(told), controls(plain))] {
        let whole = serde_json::to_value(&codexs).expect("serializes");
        for granted in [&with_codex, &desktop] {
            assert_eq!(sent(&codexs, granted)["body"], whole, "{granted:?}");
        }
        for granted in [&phone[..], Capability::V1] {
            assert_eq!(sent(&codexs, granted), sent(&before, granted));
        }
    }
}

fn question(is_secret: bool) -> Question {
    Question {
        text: "Which token?".to_owned(),
        header: None,
        options: ["a", "b"]
            .map(|label| QuestionOption {
                label: label.to_owned(),
                description: None,
            })
            .to_vec(),
        is_multi: false,
        is_secret,
    }
}

/// A phone leaves a question without options to the computer; one older than `isSecret` would
/// show the answer as it is typed.
#[test]
fn only_a_phone_given_codex_is_offered_the_answers_to_a_secret() {
    let phone = [Capability::V1, Capability::PHONE].concat();
    let with_codex = [&phone[..], &[Capability::Codex]].concat();
    let desktop = [Capability::V1, Capability::DESKTOP].concat();
    let offered = |granted: &[Capability]| {
        let mut asked = item();
        asked.body = ItemBody::Card(Box::new(Card {
            ask: CardAsk::Question {
                questions: vec![question(false), question(true)],
                is_in_passing: false,
            },
            state: CardState::Pending,
            words: Vec::new(),
        }));
        asked.redact_for(granted);
        let ItemBody::Card(card) = asked.body else {
            panic!("still a card")
        };
        let CardAsk::Question { questions, .. } = card.ask else {
            panic!("still a question")
        };
        questions
            .iter()
            .map(|asked| asked.options.len())
            .collect::<Vec<_>>()
    };
    assert_eq!(offered(&with_codex), [2, 2]);
    assert_eq!(offered(&desktop), [2, 2]);
    assert_eq!(offered(&phone), [2, 0]);
    assert_eq!(offered(Capability::V1), [2, 0]);
}

#[test]
fn a_phone_given_codex_may_answer_what_is_secret() {
    let asks = |is_secret: bool| CardAsk::Question {
        questions: vec![question(false), question(is_secret)],
        is_in_passing: false,
    };
    let phone = Capability::PHONE;
    let with_codex = [Capability::PHONE, &[Capability::Codex]].concat();
    assert!(asks(false).is_answerable_by(phone) && asks(false).is_answerable_away());
    assert!(!asks(true).is_answerable_by(phone) && !asks(true).is_answerable_away());
    assert!(asks(true).is_answerable_by(&with_codex));
}

/// Codex asks questions without options, and with more than Claude Code's four. The other limits
/// hold for its phone as for any other.
#[test]
fn a_phone_given_codex_answers_a_question_with_any_number_of_options() {
    let phone = Capability::PHONE;
    let with_codex = [Capability::PHONE, &[Capability::Codex]].concat();
    let asks = |count: usize, label: &str, times: usize| CardAsk::Question {
        questions: vec![
            Question {
                options: (0..count)
                    .map(|at| QuestionOption {
                        label: format!("{at}{label}"),
                        description: None,
                    })
                    .collect(),
                ..question(false)
            };
            times
        ],
        is_in_passing: true,
    };
    for (count, is_for_any) in [(0, false), (1, false), (2, true), (4, true), (7, false)] {
        let asked = asks(count, "", 1);
        assert!(asked.is_answerable_by(&with_codex), "{count}");
        assert_eq!(asked.is_answerable_by(phone), is_for_any, "{count}");
        assert_eq!(asked.is_answerable_away(), is_for_any, "{count}");
    }
    assert!(!asks(2, "", 5).is_answerable_by(&with_codex), "too many");
    let long = "x".repeat(200);
    assert!(!asks(2, &long, 1).is_answerable_by(&with_codex), "cut");
}
