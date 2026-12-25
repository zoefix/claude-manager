//! The wire shape of cards, their states and their answers, pinned to JSON.

mod common;

use cm_chat_proto::{
    Card, CardAnswer, CardAsk, CardState, OptionKind, OptionScope, Overruled, PermissionDecision,
    PermissionModeId, PermissionOption, PlanDecision, Provider, Question, QuestionAnswer,
    QuestionOption, SubSessionRefusal, ViewerKind, ViewerRef,
};
use common::{AT, at, pins};
use serde_json::{Value, json};

fn permission() -> CardAsk {
    CardAsk::Permission {
        tool: "Bash".to_owned(),
        subject: "pnpm test -- auth".to_owned(),
        description: Some("Run the auth tests".to_owned()),
        options: vec![PermissionOption {
            index: 0,
            kind: OptionKind::Rule,
            scope: OptionScope::Project,
            subjects: vec!["Bash(pnpm test:*)".to_owned()],
        }],
        detail: Some("pnpm test -- auth".to_owned()),
        detail_total: None,
    }
}

fn permission_json() -> Value {
    json!({
        "kind": "permission",
        "tool": "Bash",
        "subject": "pnpm test -- auth",
        "description": "Run the auth tests",
        "options": [{ "index": 0, "kind": "rule", "scope": "project", "subjects": ["Bash(pnpm test:*)"] }],
        "detail": "pnpm test -- auth",
    })
}

fn allow() -> CardAnswer {
    CardAnswer::Permission {
        decision: PermissionDecision::Allow,
        option: Some(0),
        note: None,
    }
}

#[test]
fn pins_each_ask() {
    pins(
        &Card {
            ask: permission(),
            state: CardState::Pending,
            words: Vec::new(),
        },
        json!({ "ask": permission_json(), "state": { "state": "pending" } }),
    );
    pins(
        &CardAsk::Question {
            questions: vec![Question {
                text: "Which database?".to_owned(),
                header: Some("DB".to_owned()),
                options: vec![
                    QuestionOption {
                        label: "Postgres".to_owned(),
                        description: Some("The usual".to_owned()),
                    },
                    QuestionOption {
                        label: "SQLite".to_owned(),
                        description: None,
                    },
                ],
                is_multi: true,
                is_secret: false,
            }],
            is_in_passing: false,
        },
        json!({
            "kind": "question",
            "questions": [{
                "text": "Which database?",
                "header": "DB",
                "options": [{ "label": "Postgres", "description": "The usual" }, { "label": "SQLite" }],
                "isMulti": true,
            }],
        }),
    );
    pins(
        &CardAsk::PlanReview {
            plan: "1. Read\n2. Fix".to_owned(),
            plan_total: Some(70_000),
            then: vec![
                PermissionModeId::Auto,
                PermissionModeId::AcceptEdits,
                PermissionModeId::Default,
            ],
        },
        json!({ "kind": "planReview", "plan": "1. Read\n2. Fix", "planTotal": 70000, "then": ["auto", "acceptEdits", "default"] }),
    );
    pins(
        &CardAsk::SubSession {
            title: "Fix CI".to_owned(),
            prompt: "Make CI green".to_owned(),
            folder: None,
            is_worktree: false,
            session: None,
            refusal: None,
            limit: None,
            provider: None,
            resets_at: None,
        },
        json!({ "kind": "subSession", "title": "Fix CI", "prompt": "Make CI green" }),
    );
    pins(
        &CardAsk::SubSession {
            title: "Fix CI".to_owned(),
            prompt: "Make CI green".to_owned(),
            folder: None,
            is_worktree: false,
            session: None,
            refusal: Some(SubSessionRefusal::ChatLimit),
            limit: Some(32),
            provider: None,
            resets_at: None,
        },
        json!({ "kind": "subSession", "title": "Fix CI", "prompt": "Make CI green",
            "refusal": "chatLimit", "limit": 32 }),
    );
}

fn asks(text: &str) -> Question {
    let option = |label: &str| QuestionOption {
        label: label.to_owned(),
        description: None,
    };
    Question {
        text: text.to_owned(),
        header: None,
        options: vec![option("Now"), option("Later")],
        is_multi: false,
        is_secret: false,
    }
}

#[test]
fn a_question_asked_in_passing_or_for_a_secret_says_so_and_no_other_does() {
    let options = json!([{ "label": "Now" }, { "label": "Later" }]);
    let plain = json!({
        "kind": "question",
        "questions": [{ "text": "When?", "options": options, "isMulti": false }],
    });
    let ask = CardAsk::Question {
        questions: vec![asks("When?")],
        is_in_passing: false,
    };
    pins(&ask, plain.clone());
    let in_passing = CardAsk::Question {
        questions: vec![asks("When?")],
        is_in_passing: true,
    };
    let mut said = plain.clone();
    said["isInPassing"] = json!(true);
    pins(&in_passing, said);
    let secret = CardAsk::Question {
        questions: vec![Question {
            is_secret: true,
            ..asks("When?")
        }],
        is_in_passing: false,
    };
    let mut said = plain;
    said["questions"][0]["isSecret"] = json!(true);
    pins(&secret, said);
}

/// What is printed may end in a log, and the words may be a secret.
#[test]
fn an_answers_own_words_are_printed_by_their_length_alone() {
    let given = CardAnswer::Question {
        answers: vec![QuestionAnswer {
            labels: vec!["Later".to_owned()],
            other: Some("open sesame".to_owned()),
        }],
        is_skipped: false,
    };
    let printed = format!("{given:?}");
    let is_told = printed.contains("Later") && printed.contains("11");
    assert!(is_told && !printed.contains("sesame"), "{printed}");
}

#[test]
fn the_agent_waits_for_every_card_but_what_it_asks_in_passing() {
    let card = |ask: &CardAsk, state: CardState| Card {
        ask: ask.clone(),
        state,
        words: Vec::new(),
    };
    let question = |is_in_passing: bool| CardAsk::Question {
        questions: vec![asks("When?")],
        is_in_passing,
    };
    let plan = CardAsk::PlanReview {
        plan: "1. Read".to_owned(),
        plan_total: None,
        then: Vec::new(),
    };
    for ask in [&permission(), &question(false), &plan] {
        assert!(card(ask, CardState::Pending).is_waited_for(), "{ask:?}");
        assert!(!card(ask, CardState::Cancelled).is_waited_for(), "{ask:?}");
    }
    assert!(!card(&question(true), CardState::Pending).is_waited_for());
}

#[test]
fn pins_each_state() {
    pins(
        &CardState::Answered {
            answer: allow(),
            by: ViewerKind::Phone,
            at: at(),
            viewer: None,
            label: None,
        },
        json!({ "state": "answered", "answer": { "kind": "permission", "decision": "allow", "option": 0 }, "by": "phone", "at": AT }),
    );
    pins(
        &CardState::Answered {
            answer: allow(),
            by: ViewerKind::Phone,
            at: at(),
            viewer: Some(ViewerRef {
                id: "phone-7c1d".to_owned(),
                name: Some("Zoe's iPhone".to_owned()),
            }),
            label: None,
        },
        json!({
            "state": "answered",
            "answer": { "kind": "permission", "decision": "allow", "option": 0 },
            "by": "phone",
            "at": AT,
            "viewer": { "id": "phone-7c1d", "name": "Zoe's iPhone" },
        }),
    );
    pins(
        &CardState::Answered {
            answer: allow(),
            by: ViewerKind::Desktop,
            at: at(),
            viewer: Some(ViewerRef {
                id: "w1:tab".to_owned(),
                name: None,
            }),
            label: None,
        },
        json!({
            "state": "answered",
            "answer": { "kind": "permission", "decision": "allow", "option": 0 },
            "by": "desktop",
            "at": AT,
            "viewer": { "id": "w1:tab" },
        }),
    );
    pins(
        &CardState::Settled {
            answer: allow(),
            outcome: Overruled::Denied,
            reason: "Refused by policy.".to_owned(),
        },
        json!({
            "state": "settled",
            "answer": { "kind": "permission", "decision": "allow", "option": 0 },
            "outcome": "denied",
            "reason": "Refused by policy.",
        }),
    );
    pins(
        &CardState::InTerminal { is_expired: false },
        json!({ "state": "inTerminal" }),
    );
    pins(
        &CardState::InTerminal { is_expired: true },
        json!({ "state": "inTerminal", "isExpired": true }),
    );
    pins(&CardState::Cancelled, json!({ "state": "cancelled" }));
}

#[test]
fn pins_each_answer() {
    pins(
        &CardAnswer::Permission {
            decision: PermissionDecision::Deny,
            option: None,
            note: Some("not on main".to_owned()),
        },
        json!({ "kind": "permission", "decision": "deny", "note": "not on main" }),
    );
    pins(
        &CardAnswer::Question {
            answers: vec![QuestionAnswer {
                labels: vec!["Postgres".to_owned()],
                other: Some("and Redis".to_owned()),
            }],
            is_skipped: false,
        },
        json!({ "kind": "question", "answers": [{ "labels": ["Postgres"], "other": "and Redis" }] }),
    );
    pins(
        &CardAnswer::Plan {
            decision: PlanDecision::Approve {
                then: PermissionModeId::AcceptEdits,
            },
        },
        json!({ "kind": "plan", "decision": { "kind": "approve", "then": "acceptEdits" } }),
    );
    pins(
        &CardAnswer::Plan {
            decision: PlanDecision::KeepPlanning {
                note: "split step 2".to_owned(),
            },
        },
        json!({ "kind": "plan", "decision": { "kind": "keepPlanning", "note": "split step 2" } }),
    );
    pins(
        &CardAnswer::SubSession { is_started: true },
        json!({ "kind": "subSession", "isStarted": true }),
    );
    pins(&CardAnswer::Terminal, json!({ "kind": "terminal" }));
}

#[test]
fn pins_every_word_of_the_card_enums() {
    for (decision, text) in [
        (PermissionDecision::Allow, "allow"),
        (PermissionDecision::AllowSession, "allowSession"),
        (PermissionDecision::Deny, "deny"),
    ] {
        pins(&decision, json!(text));
    }
    for (kind, text) in [
        (OptionKind::Rule, "rule"),
        (OptionKind::Mode, "mode"),
        (OptionKind::Directory, "directory"),
    ] {
        pins(&kind, json!(text));
    }
    for (scope, text) in [
        (OptionScope::Session, "session"),
        (OptionScope::Local, "local"),
        (OptionScope::Project, "project"),
        (OptionScope::User, "user"),
    ] {
        pins(&scope, json!(text));
    }
    for (viewer, text) in [
        (ViewerKind::Desktop, "desktop"),
        (ViewerKind::Phone, "phone"),
    ] {
        pins(&viewer, json!(text));
    }
    for (outcome, text) in [(Overruled::Denied, "denied"), (Overruled::Ask, "ask")] {
        pins(&outcome, json!(text));
    }
}

#[test]
fn leaves_to_the_desktop_a_card_beyond_the_phone_limits() {
    assert!(permission().is_answerable_away());
    let question = |options: usize, count: usize| CardAsk::Question {
        questions: (0..count)
            .map(|index| Question {
                text: format!("Q{index}"),
                header: None,
                options: (0..options)
                    .map(|option| QuestionOption {
                        label: format!("O{option}"),
                        description: None,
                    })
                    .collect(),
                is_multi: false,
                is_secret: false,
            })
            .collect(),
        is_in_passing: false,
    };
    assert!(question(2, 1).is_answerable_away());
    assert!(question(4, 4).is_answerable_away());
    assert!(!question(1, 1).is_answerable_away());
    assert!(!question(5, 1).is_answerable_away());
    assert!(!question(2, 5).is_answerable_away());
    assert!(!question(2, 0).is_answerable_away());
    let one_secret = CardAsk::Question {
        questions: vec![
            asks("When?"),
            Question {
                is_secret: true,
                ..asks("Which key?")
            },
        ],
        is_in_passing: false,
    };
    assert!(
        !one_secret.is_answerable_away(),
        "a phone that does not know of secrets shows them as they are typed"
    );
    let in_passing = CardAsk::Question {
        questions: vec![asks("When?")],
        is_in_passing: true,
    };
    assert!(in_passing.is_answerable_away());
    let CardAsk::Permission { tool, subject, .. } = permission() else {
        unreachable!("a permission card")
    };
    let cut = CardAsk::Permission {
        tool,
        subject,
        description: None,
        options: Vec::new(),
        detail: Some("x".repeat(10)),
        detail_total: Some(40_000),
    };
    assert!(!cut.is_answerable_away());
    let long_plan = CardAsk::PlanReview {
        plan: "x".to_owned(),
        plan_total: Some(70_000),
        then: Vec::new(),
    };
    assert!(!long_plan.is_answerable_away());
    let sub = CardAsk::SubSession {
        title: "t".to_owned(),
        prompt: "p".to_owned(),
        folder: None,
        is_worktree: false,
        session: None,
        refusal: None,
        limit: None,
        provider: None,
        resets_at: None,
    };
    assert!(
        sub.is_answerable_away(),
        "a phone given subSessions answers it"
    );
}

/// A viewer from before `isExpired` reads a card that moved to the terminal by itself as one
/// handed to the terminal, and a newer one reads an older daemon's card as not expired.
#[test]
fn an_expired_card_reads_as_handed_to_the_terminal_on_either_side() {
    #[derive(Debug, PartialEq, serde::Deserialize)]
    #[serde(tag = "state", rename_all = "camelCase")]
    enum Before {
        Pending,
        InTerminal,
        #[serde(other)]
        Unknown,
    }
    let expired = serde_json::to_value(CardState::InTerminal { is_expired: true }).unwrap();
    assert_eq!(
        serde_json::from_value::<Before>(expired).unwrap(),
        Before::InTerminal
    );
    assert_eq!(
        serde_json::from_value::<CardState>(json!({ "state": "inTerminal" })).unwrap(),
        CardState::InTerminal { is_expired: false }
    );
}

/// Claude's name is written too: left out, the card is about the conversation's own agent.
#[test]
fn a_start_says_whose_agent_it_is_with_where_that_is_another_one() {
    let start = |provider, refusal, resets_at| CardAsk::SubSession {
        title: "Fix CI".to_owned(),
        prompt: "Make CI green".to_owned(),
        folder: None,
        is_worktree: false,
        session: None,
        refusal,
        limit: None,
        provider,
        resets_at,
    };
    for (provider, word) in [(Provider::Claude, "claude"), (Provider::Codex, "codex")] {
        pins(
            &start(Some(provider), None, None),
            json!({ "kind": "subSession", "title": "Fix CI", "prompt": "Make CI green",
                "provider": word }),
        );
    }
    pins(
        &start(
            Some(Provider::Codex),
            Some(SubSessionRefusal::NearLimit),
            Some(at()),
        ),
        json!({ "kind": "subSession", "title": "Fix CI", "prompt": "Make CI green",
            "refusal": "nearLimit", "provider": "codex", "resetsAt": AT }),
    );
    for (refusal, word) in [
        (SubSessionRefusal::ProviderMissing, "providerMissing"),
        (SubSessionRefusal::NotInstalled, "notInstalled"),
        (SubSessionRefusal::SignedOut, "signedOut"),
        (SubSessionRefusal::ServerFailed, "serverFailed"),
        (SubSessionRefusal::NoWorktree, "noWorktree"),
    ] {
        pins(&refusal, json!(word));
    }
}

/// A side from before `chatLimit` reads it as a refusal it has no words for, and passes over
/// `limit`: the card still reads, as refused.
#[test]
fn a_refusal_for_the_kept_conversations_reads_as_unknown_on_an_older_side() {
    #[derive(Debug, PartialEq, serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    enum Before {
        Invalid,
        Folder,
        Limit,
        Account,
        Busy,
        Rate,
        Depth,
        Repo,
        Closed,
        #[serde(other)]
        Unknown,
    }
    #[derive(Debug, PartialEq, serde::Deserialize)]
    #[serde(
        tag = "kind",
        rename_all = "camelCase",
        rename_all_fields = "camelCase"
    )]
    enum BeforeAsk {
        SubSession {
            title: String,
            #[serde(default)]
            refusal: Option<Before>,
        },
        #[serde(other)]
        Unknown,
    }
    let refused = serde_json::to_value(CardAsk::SubSession {
        title: "Fix CI".to_owned(),
        prompt: String::new(),
        folder: None,
        is_worktree: false,
        session: None,
        refusal: Some(SubSessionRefusal::ChatLimit),
        limit: Some(32),
        provider: None,
        resets_at: None,
    })
    .unwrap();
    assert_eq!(
        serde_json::from_value::<BeforeAsk>(refused).unwrap(),
        BeforeAsk::SubSession {
            title: "Fix CI".to_owned(),
            refusal: Some(Before::Unknown),
        }
    );
    assert_eq!(
        serde_json::from_value::<SubSessionRefusal>(json!("aNewerOne")).unwrap(),
        SubSessionRefusal::Unknown
    );
}
