//! What a phone its session gave `fullItems` is shown ([`Sight::Full`]): thinking within its
//! bound, a slash command's output, a task's summary and a sub-session card's prompt, and of a
//! tool call its line alone.

use cm_chat_proto::{ChatCommandResult, ChatEvent, ChatEventBody, ChatItemsPage};
use cm_remote::api::limits::MAX_STREAMED_THINKING_BYTES;

use super::*;
use crate::remote::testing::leaky::{self, has_what_a_phone_sees, leaks};

fn json(value: &impl serde::Serialize) -> String {
    serde_json::to_string(value).unwrap()
}

/// What a phone given `fullItems` reads that one without it does not, as words of `leaky`.
const SEEN_WHOLE: [&str; 7] = [
    "COMMAND-SECRET",
    "FALLBACK-COMMAND-SECRET",
    "FALLBACK-PROMPT-SECRET",
    "FALLBACK-THINKING-SECRET",
    "PROMPT-SECRET",
    "SUMMARY-SECRET",
    "THINKING-SECRET",
];

fn sorted(mut words: Vec<String>) -> Vec<String> {
    words.sort();
    words.dedup();
    words
}

#[test]
fn a_phone_shown_items_whole_reads_thinking_commands_summaries_and_prompts_and_a_calls_line() {
    let shown: Vec<ChatItem> = leaky::items()
        .into_iter()
        .map(|given| item(given, Sight::Full))
        .collect();
    assert_eq!(sorted(leaks(&json(&shown))), SEEN_WHOLE);
    assert!(has_what_a_phone_sees(&json(&shown)));
    let page = page(
        ChatItemsPage {
            items: leaky::items(),
            earlier: None,
            kept: None,
        },
        true,
        Sight::Full,
    );
    assert_eq!(sorted(leaks(&json(&page))), SEEN_WHOLE);
    let thought = shown.iter().find(|item| item.id == "t1").unwrap();
    assert_eq!(
        thought.body,
        ItemBody::Thinking {
            text: "THINKING-SECRET".to_owned(),
            text_total: Some(70_000),
            is_streaming: false,
            ended_at: Some(cm_chat_proto::Timestamp::UNIX_EPOCH),
        },
        "the rest by chat.itemText"
    );
    let answered = command_result(
        ChatCommandResult::AlreadyAnswered {
            item: leaky::items()
                .into_iter()
                .find(|item| item.id == "bash")
                .unwrap(),
        },
        Sight::Full,
    );
    assert_eq!(
        leaks(&json(&answered)),
        Vec::<String>::new(),
        "a call's line"
    );
}

#[test]
fn thinking_longer_than_a_stream_takes_comes_cut_with_its_length() {
    let long = "想".repeat(10_000);
    let shown = item(
        ChatItem {
            id: "t9".to_owned(),
            order: 1,
            at: cm_chat_proto::Timestamp::UNIX_EPOCH,
            fallback: Some(long.clone()),
            body: ItemBody::Thinking {
                text: long.clone(),
                text_total: None,
                is_streaming: false,
                ended_at: None,
            },
        },
        Sight::Full,
    );
    let ItemBody::Thinking {
        text, text_total, ..
    } = &shown.body
    else {
        panic!("thinking");
    };
    assert!(text.len() <= MAX_STREAMED_THINKING_BYTES && long.starts_with(text.as_str()));
    assert_eq!(*text_total, Some(u32::try_from(long.len()).unwrap()));
    assert_eq!(shown.fallback, None);
}

#[test]
fn a_phone_shown_items_whole_follows_thinking_as_it_streams_within_its_bound() {
    let mut streaming = Streaming::of(false, Sight::Full);
    let shown: Vec<ChatEvent> = leaky::events()
        .into_iter()
        .map(|event| streaming.event(event))
        .collect();
    let pieces: Vec<&str> = shown
        .iter()
        .filter_map(|event| match &event.body {
            ChatEventBody::TextAppended { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        pieces,
        ["", "", " And the tests pass."],
        "neither thinking it was shown over nor an item it was not shown"
    );
    let thinking = |seq, body| ChatEvent {
        seq,
        at: cm_chat_proto::Timestamp::UNIX_EPOCH,
        body,
    };
    let mut streaming = Streaming::of(false, Sight::Full);
    streaming.event(thinking(
        1,
        ChatEventBody::ItemAdded {
            item: ChatItem {
                id: "t2".to_owned(),
                order: 1,
                at: cm_chat_proto::Timestamp::UNIX_EPOCH,
                fallback: None,
                body: ItemBody::Thinking {
                    text: String::new(),
                    text_total: None,
                    is_streaming: true,
                    ended_at: None,
                },
            },
        },
    ));
    let piece = "p".repeat(MAX_STREAMED_THINKING_BYTES / 2);
    let pieces: Vec<usize> = (2..6)
        .map(|seq| {
            let event = streaming.event(thinking(
                seq,
                ChatEventBody::TextAppended {
                    id: "t2".to_owned(),
                    text: if seq == 4 {
                        "x".repeat(10)
                    } else {
                        piece.clone()
                    },
                },
            ));
            match event.body {
                ChatEventBody::TextAppended { text, .. } => text.len(),
                _ => panic!("a piece"),
            }
        })
        .collect();
    assert_eq!(
        pieces,
        [piece.len(), piece.len(), 0, 0],
        "past the bound none of the rest, however small"
    );
}

#[test]
fn a_phone_shown_items_whole_reads_whole_thinking_but_never_a_tools_output() {
    let held = |id: &str| leaky::items().into_iter().find(|item| item.id == id);
    for id in ["u1", "a1", "request-1", "t1"] {
        assert!(may_read_text(held(id).as_ref(), id, Sight::Full), "{id}");
    }
    for id in ["bash", "edit", "read", "c1", "task-result-1", "request-2"] {
        assert!(!may_read_text(held(id).as_ref(), id, Sight::Full), "{id}");
    }
    for id in ["t-1-0", "t@40-0", "u-1"] {
        assert!(may_read_text(None, id, Sight::Full), "{id}");
    }
    for id in ["c-toolu_1", "r-toolu_1", "s-1"] {
        assert!(!may_read_text(None, id, Sight::Full), "{id}");
    }
}
