//! What a viewer without `terminal` (a phone) is not given of the shared types: the desktop's
//! own parts of items, taken out of everything it is sent, and the pieces of thinking as they
//! stream. A permission card keeps what it asks to approve; the desktop is given everything.

mod common;

use cm_chat_proto::{
    Capability, Card, CardAsk, CardState, ChatEvent, ChatEventBody, ChatItem, ChatOpened,
    ChatSnapshot, ItemBody, Provider, StreamRedaction, SubSessionRefusal, TaskEnd, ToolCall,
    ToolCategory, ToolDetail, ToolState, notice,
};
use common::{at, chat_json};
use serde_json::json;

fn item(id: &str, body: ItemBody) -> ChatItem {
    ChatItem {
        id: id.to_owned(),
        order: 1,
        at: at(),
        fallback: Some("plain".to_owned()),
        body,
    }
}

fn tool() -> ItemBody {
    ItemBody::Tool(Box::new(ToolCall {
        call: "toolu_1".to_owned(),
        name: "Bash".to_owned(),
        category: ToolCategory::Command,
        group: "g1".to_owned(),
        target: Some("cat secrets.txt".to_owned()),
        state: ToolState::Done,
        is_blocked: false,
        is_refused: false,
        file_change: None,
        input: Some(json!({ "command": "cat secrets.txt" })),
        output: Some("the file".to_owned()),
        output_total: Some(9000),
        detail: Some(ToolDetail::Bash {
            stdout: "the file".to_owned(),
            stderr: String::new(),
            is_interrupted: false,
            note: String::new(),
            cut_chars: 0,
        }),
        ended_at: Some(at()),
        crew: None,
    }))
}

fn thinking(text: &str, is_streaming: bool) -> ItemBody {
    ItemBody::Thinking {
        text: text.to_owned(),
        text_total: Some(70_000),
        is_streaming,
        ended_at: (!is_streaming).then(at),
    }
}

fn assistant(text: &str, is_streaming: bool) -> ItemBody {
    ItemBody::Assistant {
        text: text.to_owned(),
        text_total: None,
        is_streaming,
    }
}

fn card(ask: CardAsk) -> ItemBody {
    ItemBody::Card(Box::new(Card {
        ask,
        state: CardState::Pending,
        words: Vec::new(),
    }))
}

fn permission() -> CardAsk {
    CardAsk::Permission {
        tool: "Bash".to_owned(),
        subject: "rm -rf build".to_owned(),
        description: None,
        options: Vec::new(),
        detail: Some("rm -rf build\n# and then".to_owned()),
        detail_total: None,
    }
}

fn phone() -> &'static [Capability] {
    Capability::V1
}

fn desktop() -> Vec<Capability> {
    [Capability::V1, Capability::DESKTOP].concat()
}

#[test]
fn a_phone_gets_no_tool_input_output_or_detail_and_no_thinking() {
    let mut call = item("c1", tool());
    call.redact_for(phone());
    let ItemBody::Tool(call) = &call.body else {
        panic!("still a tool call");
    };
    assert_eq!(
        (&call.input, &call.output, call.output_total, &call.detail),
        (&None, &None, None, &None)
    );
    assert_eq!(
        call.target.as_deref(),
        Some("cat secrets.txt"),
        "its summary stays"
    );
    assert_eq!(call.state, ToolState::Done);
    assert!(call.ended_at.is_some());

    let mut thought = item("t1", thinking("secret plan", false));
    thought.redact_for(phone());
    assert_eq!(
        thought.body,
        ItemBody::Thinking {
            text: String::new(),
            text_total: None,
            is_streaming: false,
            ended_at: Some(at()),
        }
    );
    assert_eq!(thought.fallback, None, "nor its plain text");
}

#[test]
fn a_phone_gets_no_command_output_task_summary_or_sub_session_prompt() {
    let mut command = item(
        "x1",
        ItemBody::Command {
            name: "cost".to_owned(),
            text: "Total cost: $1.20".to_owned(),
        },
    );
    command.redact_for(phone());
    assert_eq!(
        command.body,
        ItemBody::Command {
            name: "cost".to_owned(),
            text: String::new(),
        }
    );
    let mut task = item(
        "r1",
        ItemBody::TaskResult {
            task: "b1".to_owned(),
            title: "tests".to_owned(),
            state: TaskEnd::Done,
            summary: "all 40 passed in src/".to_owned(),
        },
    );
    task.redact_for(phone());
    assert!(
        matches!(&task.body, ItemBody::TaskResult { summary, title, .. }
        if summary.is_empty() && title == "tests")
    );
    let mut sub = item(
        "s1",
        card(CardAsk::SubSession {
            title: "Fix the login".to_owned(),
            prompt: "Read auth.rs and …".to_owned(),
            folder: None,
            is_worktree: false,
            session: None,
            refusal: None,
            limit: None,
            provider: None,
            resets_at: None,
        }),
    );
    sub.redact_for(phone());
    let ItemBody::Card(sub) = &sub.body else {
        panic!("a card");
    };
    assert_eq!(
        sub.ask,
        CardAsk::SubSession {
            title: "Fix the login".to_owned(),
            prompt: String::new(),
            folder: None,
            is_worktree: false,
            session: None,
            refusal: None,
            limit: None,
            provider: None,
            resets_at: None,
        }
    );
}

#[test]
fn a_phone_keeps_what_it_is_asked_to_approve_and_the_words() {
    for body in [
        card(permission()),
        assistant("Done.", false),
        ItemBody::User {
            text: "go".to_owned(),
            text_total: None,
            images: Vec::new(),
            from_queue: false,
            is_automatic: false,
            is_report: false,
            reference: None,
        },
    ] {
        let mut kept = item("k", body.clone());
        kept.redact_for(phone());
        assert_eq!(kept.body, body);
        assert_eq!(kept.fallback.as_deref(), Some("plain"));
        assert!(kept.body.is_text_for(phone()), "{body:?}");
    }
    assert!(!tool().is_text_for(phone()));
    assert!(!thinking("t", false).is_text_for(phone()));
    assert!(tool().is_text_for(&desktop()));
    assert!(thinking("t", false).is_text_for(&desktop()));
}

#[test]
fn the_desktop_is_given_everything() {
    for body in [tool(), thinking("hmm", true), card(permission())] {
        let mut kept = item("k", body.clone());
        kept.redact_for(&desktop());
        assert_eq!(kept.body, body);
    }
    let mut stream = StreamRedaction::new(&desktop());
    let mut piece = event(
        2,
        ChatEventBody::TextAppended {
            id: "t1".to_owned(),
            text: "more".to_owned(),
        },
    );
    let before = piece.clone();
    stream.event(&mut piece);
    assert_eq!(piece, before);
}

fn event(seq: u64, body: ChatEventBody) -> ChatEvent {
    ChatEvent {
        seq,
        at: at(),
        body,
    }
}

fn piece(seq: u64, id: &str) -> ChatEvent {
    event(
        seq,
        ChatEventBody::TextAppended {
            id: id.to_owned(),
            text: "words".to_owned(),
        },
    )
}

fn text_of(event: &ChatEvent) -> &str {
    match &event.body {
        ChatEventBody::TextAppended { text, .. } => text,
        _ => panic!("a piece"),
    }
}

#[test]
fn streamed_thinking_goes_blank_and_keeps_its_seq() {
    let mut stream = StreamRedaction::new(phone());
    let mut events = vec![
        event(
            1,
            ChatEventBody::ItemAdded {
                item: item("t1", thinking("I should", true)),
            },
        ),
        piece(2, "t1"),
        event(
            3,
            ChatEventBody::ItemAdded {
                item: item("a1", assistant("Hi", true)),
            },
        ),
        piece(4, "a1"),
        piece(5, "elsewhere"),
        event(
            6,
            ChatEventBody::ItemChanged {
                item: item("a1", assistant("Hi words", false)),
            },
        ),
        piece(7, "a1"),
    ];
    stream.events(&mut events);
    let seqs: Vec<u64> = events.iter().map(|event| event.seq).collect();
    assert_eq!(seqs, [1, 2, 3, 4, 5, 6, 7], "nothing goes missing");
    assert_eq!(text_of(&events[1]), "", "thinking");
    assert_eq!(text_of(&events[3]), "words", "Claude's words");
    assert_eq!(text_of(&events[4]), "", "an item it was not shown");
    assert_eq!(text_of(&events[6]), "", "a block that is over");
    let ChatEventBody::ItemAdded { item } = &events[0].body else {
        panic!("an item");
    };
    assert!(matches!(&item.body, ItemBody::Thinking { text, .. } if text.is_empty()));
}

#[test]
fn a_snapshot_says_which_items_stream_words() {
    let snapshot: ChatSnapshot = serde_json::from_value(json!({
        "chat": chat_json(), "epoch": "e", "next": 9, "title": "", "cwd": "/w",
        "status": { "state": "replying" },
        "items": [
            serde_json::to_value(item("t1", thinking("so", true))).expect("an item"),
            serde_json::to_value(item("a1", assistant("He", true))).expect("an item"),
        ],
    }))
    .expect("a snapshot");
    let mut stream = StreamRedaction::new(phone());
    let mut opened = ChatOpened::Snapshot(Box::new(snapshot));
    stream.opened(&mut opened);
    let ChatOpened::Snapshot(snapshot) = &opened else {
        panic!("a snapshot");
    };
    assert!(matches!(&snapshot.items[0].body, ItemBody::Thinking { text, .. } if text.is_empty()));
    let mut pieces = vec![piece(9, "a1"), piece(10, "t1")];
    stream.events(&mut pieces);
    assert_eq!(text_of(&pieces[0]), "words");
    assert_eq!(text_of(&pieces[1]), "");
}

fn full_phone() -> Vec<Capability> {
    [Capability::V1, &[Capability::FullItems]].concat()
}

#[test]
fn a_phone_given_full_items_keeps_all_but_a_messages_ref() {
    for body in [
        tool(),
        thinking("secret plan", false),
        ItemBody::Command {
            name: "cost".to_owned(),
            text: "Total cost: $1.20".to_owned(),
        },
        ItemBody::TaskResult {
            task: "b1".to_owned(),
            title: "tests".to_owned(),
            state: TaskEnd::Done,
            summary: "all 40 passed in src/".to_owned(),
        },
        card(CardAsk::SubSession {
            title: "Fix the login".to_owned(),
            prompt: "Read auth.rs and …".to_owned(),
            folder: None,
            is_worktree: false,
            session: None,
            refusal: None,
            limit: None,
            provider: None,
            resets_at: None,
        }),
        card(permission()),
    ] {
        let mut kept = item("k", body.clone());
        kept.redact_for(&full_phone());
        assert_eq!(kept.body, body);
        assert_eq!(kept.fallback.as_deref(), Some("plain"), "{body:?}");
    }
    let mut said = item(
        "u",
        ItemBody::User {
            text: "go".to_owned(),
            text_total: None,
            images: Vec::new(),
            from_queue: false,
            is_automatic: false,
            is_report: false,
            reference: Some("00000000-0000-4000-8000-000000000042".to_owned()),
        },
    );
    said.redact_for(&full_phone());
    assert!(matches!(
        said.body,
        ItemBody::User {
            reference: None,
            ..
        }
    ));
    assert!(tool().is_text_for(&full_phone()));
    assert!(thinking("t", false).is_text_for(&full_phone()));
    assert!(
        !ItemBody::Command {
            name: "cost".to_owned(),
            text: String::new(),
        }
        .is_text_for(&full_phone())
    );
}

#[test]
fn only_the_desktop_is_told_which_message_a_notice_stands_for() {
    let yes: ItemBody = serde_json::from_value(json!({
        "kind": "notice",
        "code": notice::PLAN_GO_AHEAD,
        "params": { "ref": "00000000-0000-4000-8000-000000000042", "detail": "kept" },
    }))
    .expect("a notice");
    let told = |granted: &[Capability]| {
        let mut given = item("n", yes.clone());
        given.redact_for(granted);
        assert_eq!(given.fallback.as_deref(), Some("plain"));
        let ItemBody::Notice { params, .. } = given.body else {
            panic!("still a notice");
        };
        params.into_keys().collect::<Vec<_>>()
    };
    assert_eq!(told(&desktop()), ["detail", "ref"]);
    for phone in [phone().to_vec(), full_phone()] {
        assert_eq!(told(&phone), ["detail"]);
    }
}

#[test]
fn a_call_of_the_crews_tools_says_what_it_came_to_whatever_the_phone_was_given() {
    let call = ItemBody::Tool(Box::new(ToolCall {
        call: "toolu_9".to_owned(),
        name: "mcp__crew__merge".to_owned(),
        category: ToolCategory::Other,
        group: "g9".to_owned(),
        target: None,
        state: ToolState::Done,
        is_blocked: false,
        is_refused: false,
        file_change: None,
        input: Some(json!({ "tasks": ["t1"] })),
        output: Some("{}".to_owned()),
        output_total: None,
        detail: None,
        ended_at: Some(at()),
        crew: None,
    }));
    for granted in [phone().to_vec(), full_phone()] {
        let mut shown = item("m", call.clone());
        shown.redact_for(&granted);
        let ItemBody::Tool(shown) = &shown.body else {
            panic!("a tool call");
        };
        assert!(shown.crew.is_some(), "{granted:?}");
    }
    let mut desktop_sees = item("m", call.clone());
    desktop_sees.redact_for(&desktop());
    assert_eq!(desktop_sees.body, call);
}

/// What the phone's third contract version added to a call is given only with `crew3`, which the
/// computer adds for a phone whose remote session was given it; any other phone reads the call
/// as before.
#[test]
fn only_a_viewer_given_crew3_reads_what_a_call_of_the_pilot_decided_as_the_third_version_says() {
    let call = ItemBody::Tool(Box::new(ToolCall {
        call: "toolu_9".to_owned(),
        name: "mcp__crew__answer".to_owned(),
        category: ToolCategory::Other,
        group: "g9".to_owned(),
        target: None,
        state: ToolState::Done,
        is_blocked: false,
        is_refused: false,
        file_change: None,
        input: Some(json!({"task": "t00001", "approve": true, "always": true})),
        output: Some("{}".to_owned()),
        output_total: None,
        detail: None,
        ended_at: Some(at()),
        crew: None,
    }));
    let crew_of = |granted: &[Capability]| {
        let mut shown = item("m", call.clone());
        shown.redact_for(granted);
        let ItemBody::Tool(shown) = shown.body else {
            panic!("a tool call");
        };
        shown.crew.expect("what it came to")
    };
    for granted in [phone().to_vec(), full_phone()] {
        assert!(!crew_of(&granted).is_always, "{granted:?}");
        let with = [granted.as_slice(), &[Capability::Crew3]].concat();
        assert!(crew_of(&with).is_always, "{with:?}");
    }
    assert!(
        !Capability::PHONE.contains(&Capability::Crew3),
        "never asked for in a hello"
    );
}

#[test]
fn a_phone_given_full_items_keeps_the_thinking_it_was_shown_streaming() {
    let mut stream = StreamRedaction::new(&full_phone());
    let mut events = vec![
        event(
            1,
            ChatEventBody::ItemAdded {
                item: item("t1", thinking("I should", true)),
            },
        ),
        piece(2, "t1"),
        piece(3, "elsewhere"),
        event(
            4,
            ChatEventBody::ItemChanged {
                item: item("t1", thinking("I should words", false)),
            },
        ),
        piece(5, "t1"),
    ];
    stream.events(&mut events);
    assert_eq!(text_of(&events[1]), "words", "thinking it was shown");
    assert_eq!(text_of(&events[2]), "", "an item it was not shown");
    assert_eq!(text_of(&events[4]), "", "a block that is over");
    let ChatEventBody::ItemChanged { item } = &events[3].body else {
        panic!("an item");
    };
    assert!(matches!(&item.body, ItemBody::Thinking { text, .. } if text == "I should words"));
}

#[test]
fn only_a_viewer_given_sub_sessions_hears_what_a_start_came_to_and_which_messages_are_reports() {
    let started = || {
        card(CardAsk::SubSession {
            title: "Fix CI".to_owned(),
            prompt: "Make it green".to_owned(),
            folder: Some("/work/app".to_owned()),
            is_worktree: true,
            session: Some("0b0e4d7c-5c55-4e07-9a43-8d2c0f1e2b3a".to_owned()),
            refusal: None,
            limit: None,
            provider: None,
            resets_at: None,
        })
    };
    let report = || ItemBody::User {
        text: "[Sub-session update]\n\n\"Fix CI\" (id x) finished a turn.".to_owned(),
        text_total: None,
        images: Vec::new(),
        from_queue: true,
        is_automatic: false,
        is_report: true,
        reference: None,
    };
    let given = [Capability::V1, &[Capability::SubSessions]].concat();
    for body in [started(), report()] {
        let mut old = item("o", body.clone());
        old.redact_for(phone());
        match &old.body {
            ItemBody::Card(card) => assert_eq!(
                card.ask,
                CardAsk::SubSession {
                    title: "Fix CI".to_owned(),
                    prompt: String::new(),
                    folder: None,
                    is_worktree: false,
                    session: None,
                    refusal: None,
                    limit: None,
                    provider: None,
                    resets_at: None,
                }
            ),
            ItemBody::User { is_report, .. } => assert!(!is_report),
            other => panic!("{other:?}"),
        }
        let mut new = item("n", body.clone());
        new.redact_for(&given);
        match &new.body {
            ItemBody::Card(card) => {
                assert!(
                    matches!(&card.ask, CardAsk::SubSession { session: Some(_), is_worktree: true, folder: None, prompt, .. } if prompt.is_empty())
                );
            }
            ItemBody::User { is_report, .. } => assert!(is_report),
            other => panic!("{other:?}"),
        }
        let mut whole = item("d", body.clone());
        whole.redact_for(&desktop());
        assert_eq!(whole.body, body, "the desktop gets everything");
    }
}

#[test]
fn only_the_desktop_and_a_phone_given_codex_hear_whose_agent_a_start_is_with() {
    let asked = card(CardAsk::SubSession {
        title: "Fix CI".to_owned(),
        prompt: "Make it green".to_owned(),
        folder: None,
        is_worktree: false,
        session: None,
        refusal: Some(SubSessionRefusal::NearLimit),
        limit: None,
        provider: Some(Provider::Codex),
        resets_at: Some("2026-12-26T00:00:00Z".parse().expect("a time")),
    });
    let told = |granted: &[Capability]| {
        let mut item = item("c", asked.clone());
        item.redact_for(granted);
        let ItemBody::Card(card) = item.body else {
            panic!("a card stays one");
        };
        let CardAsk::SubSession {
            provider,
            refusal,
            resets_at,
            ..
        } = card.ask
        else {
            panic!("a start stays one");
        };
        (provider, refusal, resets_at.is_some())
    };
    let refusal = Some(SubSessionRefusal::NearLimit);
    let with = |more: &[Capability]| [Capability::V1, more].concat();
    let subs = Capability::SubSessions;
    assert_eq!(told(&desktop()), (Some(Provider::Codex), refusal, true));
    assert_eq!(
        told(&with(&[subs, Capability::Codex])),
        (Some(Provider::Codex), refusal, true)
    );
    // It still reads as refused: only whose agent, and until when, goes unsaid.
    assert_eq!(told(&with(&[subs])), (None, refusal, false));
    assert_eq!(told(&with(&[Capability::Codex])), (None, None, false));
}
