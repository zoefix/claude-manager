use cm_chat_proto::limits::queue_preview;
use cm_chat_proto::{
    ChatCommandResult, ChatControls, ChatEvent, ChatEventBody, ChatImage, ChatItemsPage,
    ChatOpened, ChatSnapshot, ImageType, PermissionModeId, QueuedMessage, StreamRedaction,
};

use super::*;
use crate::remote::testing::leaky::{self, has_what_a_phone_sees, leaks};

fn json(value: &impl serde::Serialize) -> String {
    serde_json::to_string(value).unwrap()
}

#[test]
fn each_item_keeps_only_what_a_phone_may_see() {
    for given in leaky::items() {
        let id = given.id.clone();
        let shown = item(given, Sight::Lines);
        assert_eq!(leaks(&json(&shown)), Vec::<String>::new(), "{id}");
    }
    let page = page(
        ChatItemsPage {
            items: leaky::items(),
            earlier: Some("o3".to_owned()),
            kept: None,
        },
        true,
        Sight::Lines,
    );
    assert!(has_what_a_phone_sees(&json(&page)));
    assert_eq!(page.earlier.as_deref(), Some("o3"));
}

#[test]
fn a_permission_card_goes_whole_and_a_sub_session_card_without_its_prompt() {
    let shown = item(
        leaky::items()
            .into_iter()
            .find(|item| item.id == "request-1")
            .unwrap(),
        Sight::Lines,
    );
    let ItemBody::Card(card) = shown.body else {
        panic!("a card")
    };
    assert_eq!(*card, leaky::permission_card());
    let sub = item(
        leaky::items()
            .into_iter()
            .find(|item| item.id == "request-2")
            .unwrap(),
        Sight::Lines,
    );
    assert_eq!(sub.fallback, None);
    assert!(matches!(
        sub.body,
        ItemBody::Card(card) if matches!(&card.ask, CardAsk::SubSession { title, prompt, .. }
            if title == "Review" && prompt.is_empty())
    ));
}

/// Phones leave a question without options to the computer: only one that hides a secret as it is
/// typed is offered them, and is told by code what the computer says on a card.
#[test]
fn a_question_for_a_secret_comes_without_its_options_but_to_a_phone_that_hides_it() {
    let options = serde_json::json!([{"label": "None"}, {"label": "Later"}]);
    let body = serde_json::json!({
        "kind": "card",
        "ask": {"kind": "question", "questions": [
            {"text": "Which color?", "options": options},
            {"text": "Which token?", "options": options, "isSecret": true},
        ]},
        "state": {"state": "pending"},
        "words": [{"code": "codex_card_asks", "text": "子代理问："}],
    });
    let asked = ChatItem {
        id: "c1".to_owned(),
        order: 1,
        at: cm_chat_proto::Timestamp::UNIX_EPOCH,
        fallback: None,
        body: serde_json::from_value(body).unwrap(),
    };
    let older = [Capability::V1, Capability::PHONE].concat();
    let newer = [&older[..], &[Capability::Codex]].concat();
    for (granted, options, words) in [(older, 0, 0), (newer, 2, 1)] {
        for sight in [Sight::Lines, Sight::Full] {
            let mut sent = asked.clone();
            sent.redact_for(&granted);
            let ItemBody::Card(card) = item(sent, sight).body else {
                panic!("a card")
            };
            let CardAsk::Question { questions, .. } = &card.ask else {
                panic!("{card:?}")
            };
            let offered = |at: usize| (questions[at].text.as_str(), questions[at].options.len());
            assert_eq!(offered(0), ("Which color?", 2));
            assert_eq!(offered(1), ("Which token?", options));
            assert!(questions[1].is_secret);
            assert_eq!(card.words.len(), words);
        }
    }
}

#[test]
fn the_persons_words_and_images_stay_without_the_ref() {
    let image = ChatImage {
        id: "img-1".to_owned(),
        media_type: ImageType::Png,
        bytes: 3,
        thumbnail: Some("AAAA".to_owned()),
    };
    let shown = item(
        ChatItem {
            id: "u1".to_owned(),
            order: 1,
            at: cm_chat_proto::Timestamp::UNIX_EPOCH,
            fallback: Some("look".to_owned()),
            body: ItemBody::User {
                text: "look".to_owned(),
                text_total: Some(90_000),
                images: vec![image.clone()],
                from_queue: true,
                is_automatic: false,
                is_report: false,
                reference: Some("ref".to_owned()),
            },
        },
        Sight::Lines,
    );
    assert_eq!(shown.fallback.as_deref(), Some("look"));
    assert_eq!(
        shown.body,
        ItemBody::User {
            text: "look".to_owned(),
            text_total: Some(90_000),
            images: vec![image],
            from_queue: true,
            is_automatic: false,
            is_report: false,
            reference: None,
        }
    );
}

#[test]
fn a_command_asked_for_stays_at_the_computer() {
    let notice = "[Claude Manager refusal] The person refused the command you asked about. Do \
                  not run it:\ngit push";
    let said = item(
        ChatItem {
            id: "u2".to_owned(),
            order: 2,
            at: cm_chat_proto::Timestamp::UNIX_EPOCH,
            fallback: Some(notice.to_owned()),
            body: ItemBody::User {
                text: notice.to_owned(),
                text_total: Some(90_000),
                images: Vec::new(),
                from_queue: false,
                is_automatic: true,
                is_report: false,
                reference: None,
            },
        },
        Sight::Lines,
    );
    let asked = leaky::items()
        .into_iter()
        .find_map(|mut given| match &mut given.body {
            ItemBody::Tool(call) => {
                call.name = "mcp__task__ask".to_owned();
                call.target = Some("git push".to_owned());
                Some(item(given, Sight::Lines))
            }
            _ => None,
        })
        .unwrap();
    let waiting = queue(vec![QueuedMessage {
        id: "q1".to_owned(),
        key: "k1".to_owned(),
        text: notice.to_owned(),
        images: Vec::new(),
        is_failed: false,
        stage: None,
    }]);
    let all = json(&(said, asked, waiting));
    assert!(!all.contains("git push"), "{all}");
    let told = "[Claude Manager refusal] The person refused the command you asked about.";
    assert_eq!(all.matches(told).count(), 2, "{all}");
}

#[test]
fn waiting_messages_come_without_the_attachment_note() {
    let words = format!("{}\n- /a", "w".repeat(1900));
    let sent = format!("{words}{}", attachment_note::NOTE);
    // As long as a preview gets, so it stops inside the note.
    let cut = QueuedMessage {
        id: "q1".to_owned(),
        key: "k1".to_owned(),
        text: queue_preview(&sent).to_owned(),
        images: Vec::new(),
        is_failed: false,
        stage: None,
    };
    // Shorter, so it is whole, and what looks like the note's start was typed.
    let typed = QueuedMessage {
        id: "q2".to_owned(),
        text: "a line\n<".to_owned(),
        ..cut.clone()
    };
    let opened = Streaming::default().opened(ChatOpened::Snapshot(Box::new(ChatSnapshot {
        chat: crate::remote::testing::chats::chat(),
        provider: cm_chat_proto::Provider::Claude,
        epoch: "e1".to_owned(),
        next: 1,
        title: String::new(),
        cwd: String::new(),
        status: crate::remote::testing::chats::live(cm_chat_proto::PermissionModeId::Default)
            .status,
        controls: cm_chat_proto::ChatControls::default(),
        queue: vec![cut, typed.clone()],
        items: Vec::new(),
        earlier: None,
        kept: None,
    })));
    let ChatOpened::Snapshot(snapshot) = opened else {
        panic!("a snapshot")
    };
    assert_eq!(snapshot.queue[0].text, words);
    assert_eq!(snapshot.queue[1], typed);
}

#[test]
fn a_streamed_piece_is_kept_only_for_claudes_words_it_was_shown_streaming() {
    let mut streaming = Streaming::default();
    let shown: Vec<ChatEvent> = leaky::events()
        .into_iter()
        .map(|event| streaming.event(event))
        .collect();
    assert_eq!(leaks(&json(&shown)), Vec::<String>::new());
    let pieces: Vec<&str> = shown
        .iter()
        .filter_map(|event| match &event.body {
            ChatEventBody::TextAppended { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(pieces, ["", "", " And the tests pass."]);
    // A snapshot starts it over: what was streaming before is only what it shows now.
    let reopened = streaming.opened(ChatOpened::Snapshot(Box::new(ChatSnapshot {
        chat: crate::remote::testing::chats::chat(),
        provider: cm_chat_proto::Provider::Claude,
        epoch: "e2".to_owned(),
        next: 1,
        title: String::new(),
        cwd: String::new(),
        status: crate::remote::testing::chats::live(cm_chat_proto::PermissionModeId::Default)
            .status,
        controls: cm_chat_proto::ChatControls::default(),
        queue: Vec::new(),
        items: Vec::new(),
        earlier: None,
        kept: None,
    })));
    assert!(matches!(reopened, ChatOpened::Snapshot(_)));
    let later = streaming.event(ChatEvent {
        seq: 2,
        at: cm_chat_proto::Timestamp::UNIX_EPOCH,
        body: ChatEventBody::TextAppended {
            id: "a1".to_owned(),
            text: "more".to_owned(),
        },
    });
    assert!(matches!(later.body, ChatEventBody::TextAppended { text, .. } if text.is_empty()));
}

/// As both open the conversation and as both follow it.
#[test]
fn the_desktop_sees_that_claude_does_not_ask_and_a_phone_the_default() {
    let controls = ChatControls {
        mode: Some(PermissionModeId::DontAsk),
        ..ChatControls::default()
    };
    let changed = ChatEvent {
        seq: 1,
        at: cm_chat_proto::Timestamp::UNIX_EPOCH,
        body: ChatEventBody::ControlsChanged {
            controls: controls.clone(),
        },
    };
    let opened = ChatOpened::Snapshot(Box::new(ChatSnapshot {
        chat: crate::remote::testing::chats::chat(),
        provider: cm_chat_proto::Provider::Claude,
        epoch: "e1".to_owned(),
        next: 1,
        title: String::new(),
        cwd: String::new(),
        status: crate::remote::testing::chats::live(PermissionModeId::DontAsk).status,
        controls,
        queue: Vec::new(),
        items: Vec::new(),
        earlier: None,
        kept: None,
    }));

    let mut desktop = StreamRedaction::new(&[Capability::V1, Capability::DESKTOP].concat());
    let (mut to_desktop, mut told) = (opened.clone(), changed.clone());
    desktop.opened(&mut to_desktop);
    desktop.event(&mut told);
    assert_eq!((&to_desktop, &told), (&opened, &changed));

    let mut phone = Streaming::default();
    let ChatOpened::Snapshot(snapshot) = phone.opened(opened) else {
        panic!("a snapshot")
    };
    let ChatEventBody::ControlsChanged { controls } = phone.event(changed).body else {
        panic!("the controls")
    };
    for shown in [snapshot.controls, controls] {
        assert_eq!(shown.mode, Some(PermissionModeId::Default));
    }
}

#[test]
fn an_answer_holds_no_more_than_the_card_it_names() {
    let tool = leaky::items()
        .into_iter()
        .find(|item| item.id == "bash")
        .unwrap();
    let answered = command_result(
        ChatCommandResult::AlreadyAnswered { item: tool },
        Sight::Lines,
    );
    assert_eq!(leaks(&json(&answered)), Vec::<String>::new());
    let withdrawn = ChatCommandResult::Withdrawn {
        text: "the whole message".to_owned(),
        images: Vec::new(),
    };
    assert_eq!(command_result(withdrawn.clone(), Sight::Lines), withdrawn);
}

#[test]
fn whole_texts_and_images_are_only_the_persons_claudes_and_what_a_card_asks() {
    let held = |id: &str| leaky::items().into_iter().find(|item| item.id == id);
    for id in ["u1", "a1", "request-1"] {
        assert!(may_read_text(held(id).as_ref(), id, Sight::Lines), "{id}");
    }
    for id in [
        "t1",
        "bash",
        "edit",
        "read",
        "fetch",
        "search",
        "c1",
        "task-result-1",
        "request-2",
    ] {
        assert!(!may_read_text(held(id).as_ref(), id, Sight::Lines), "{id}");
    }
    for id in ["u-1", "u@40", "a-1-0", "a@40-1"] {
        assert!(may_read_text(None, id, Sight::Lines), "{id}");
    }
    for id in ["c-toolu_1", "t-1-0", "r-toolu_1", "s-1", "user-3", ""] {
        assert!(!may_read_text(None, id, Sight::Lines), "{id}");
    }
    for id in ["img-1", "i-1-0", "i@40-0"] {
        assert!(may_read_image(id), "{id}");
    }
    for id in ["read", "toolu_1", "c-1", ""] {
        assert!(!may_read_image(id), "{id}");
    }
}

#[test]
fn a_crews_conversation_is_named_after_its_repository_not_where_it_works() {
    let opened = |streaming: &mut Streaming, cwd: &str| {
        let opened = streaming.opened(ChatOpened::Snapshot(Box::new(ChatSnapshot {
            chat: crate::remote::testing::chats::chat(),
            provider: cm_chat_proto::Provider::Claude,
            epoch: "e1".to_owned(),
            next: 1,
            title: String::new(),
            cwd: cwd.to_owned(),
            status: crate::remote::testing::chats::live(cm_chat_proto::PermissionModeId::Bypass)
                .status,
            controls: cm_chat_proto::ChatControls::default(),
            queue: Vec::new(),
            items: Vec::new(),
            earlier: None,
            kept: None,
        })));
        match opened {
            ChatOpened::Snapshot(snapshot) => snapshot.cwd,
            other => panic!("{other:?}"),
        }
    };
    for (cwd, shown) in [
        ("/Users/me/Dev/app/.claude/worktrees/cm-login-t1a2b3", "app"),
        ("/Users/me/Dev/app", "app"),
        ("", ""),
    ] {
        assert_eq!(opened(&mut Streaming::of(true, Sight::Lines), cwd), shown);
    }
    let others = "/Users/me/Dev/app";
    assert_eq!(
        opened(&mut Streaming::of(false, Sight::Lines), others),
        others
    );
}

#[test]
fn a_call_of_a_server_called_as_the_crews_says_nothing_in_another_conversation() {
    let said = |is_crews: bool| {
        let items: Vec<ChatItem> = leaky::items()
            .into_iter()
            .filter(|item| matches!(&item.body, ItemBody::Tool(call) if call.crew.is_some()))
            .collect();
        assert!(!items.is_empty(), "a call of the crew's tools");
        let events = items.clone().into_iter().map(|item| ChatEvent {
            seq: 1,
            at: leaky::items()[0].at,
            body: ChatEventBody::ItemChanged { item },
        });
        let mut streaming = Streaming::of(is_crews, Sight::Lines);
        let mut shown: Vec<ChatItem> = events
            .filter_map(|event| match streaming.event(event).body {
                ChatEventBody::ItemChanged { item } => Some(item),
                _ => None,
            })
            .collect();
        let before = ChatItemsPage {
            items,
            earlier: None,
            kept: None,
        };
        shown.extend(page(before, is_crews, Sight::Lines).items);
        shown
            .iter()
            .filter(|item| matches!(&item.body, ItemBody::Tool(call) if call.crew.is_some()))
            .count()
    };
    assert!(said(true) >= 2);
    assert_eq!(said(false), 0);
}
