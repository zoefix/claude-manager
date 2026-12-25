//! What no recording has: lines that went astray, a connection that broke anywhere, kinds nobody
//! knows and fields of the wrong kind. The conversation goes on all the same.

mod codex_support;

use std::collections::BTreeSet;
use std::sync::LazyLock;

use cm_chat_proto::{ChatItem, ConversationState, ItemBody};
use codex_support::{
    Harness, Part, Player, Records, Sample, Slip, THREAD, assert_history_is_what_was_seen, names,
    parts_of, why_it_fails,
};
use pretty_assertions::assert_eq;
use proptest::prelude::*;
use proptest::sample::Index;
use serde_json::{Value, json};

/// One test for each recording that is shaken.
macro_rules! shaken {
    ($($name:ident),+ $(,)?) => {
        const SHAKEN: &[&str] = &[$(stringify!($name)),+];

        mod a_connection_that_breaks_at_any_line_loses_nothing {
            $(
                #[test]
                fn $name() {
                    super::break_everywhere(stringify!($name), false);
                }
            )+
        }

        mod nor_does_the_engine_that_goes_on_in_place_of_the_one_before {
            $(
                #[test]
                fn $name() {
                    super::break_everywhere(stringify!($name), true);
                }
            )+
        }

        mod one_that_is_taken_up_only_to_be_ended_leaves_nothing_running {
            $(
                #[test]
                fn $name() {
                    super::end_everywhere(stringify!($name));
                }
            )+
        }
    };
}

shaken!(
    ask,
    ask_async,
    ask_async_reply,
    ask_secret,
    bad_config,
    bypass,
    closing,
    codemode,
    compact_review,
    daemon,
    deleting,
    ending,
    engine_foreign_turn,
    engine_fork,
    engine_forms,
    engine_more,
    engine_race,
    engine_race_lost,
    engine_resume,
    engine_stop_subagent,
    errors,
    hooks,
    image_sizes,
    images,
    item_ids,
    mcp,
    memory,
    moving,
    permissions,
    plan,
    plan_words,
    plan_yes,
    project,
    reconnect,
    refused,
    relay_asks,
    relay_close,
    relay_copied,
    relay_engine,
    relay_fork_kept,
    relay_killed,
    relay_large,
    relay_reconnect,
    relay_say,
    relay_stop,
    relay_two,
    revert,
    running,
    skills,
    slash,
    slash_more,
    stop_rule,
    stopping,
    subagents,
    subagents_past,
    system_config,
    telling,
    thread_env,
    tiers,
);

/// A conversation is broken off at this many of its own lines, or at every one with
/// `CODEX_BREAK_EVERY_LINE` set.
const BREAKS: usize = 40;
const TURN: &str = "01a00000-0000-7000-8000-0000000000f1";

/// A recording, and each conversation in it with what the server had before.
struct Stage {
    sample: Sample,
    parts: Vec<(Part, Records)>,
}

/// Read once: every case plays one of them. Some recordings have no conversation.
static STAGES: LazyLock<Vec<Stage>> = LazyLock::new(|| {
    let stages = SHAKEN.iter().map(|name| stage(name));
    stages.filter(|stage| !stage.parts.is_empty()).collect()
});

fn stage(name: &str) -> Stage {
    let sample = Sample::read(name);
    let mut records = Records::default();
    let mut played = 0;
    let mut parts = Vec::new();
    for part in parts_of(&sample) {
        for at in played..part.request {
            records.play(&sample, at);
        }
        played = part.request;
        if !part.own.is_empty() {
            parts.push((part, records.clone()));
        }
    }
    Stage { sample, parts }
}

fn slip() -> impl Strategy<Value = Slip> {
    let cut = (0..12_usize, any::<bool>(), any::<bool>());
    prop_oneof![
        3 => Just(Slip::Lost),
        2 => Just(Slip::Twice),
        2 => Just(Slip::Late),
        1 => cut.prop_map(|(lines, is_told, is_replaced)| Slip::Cut {
            lines,
            is_told,
            is_replaced,
        }),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 96,
        max_shrink_iters: 400,
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn whatever_goes_astray_the_conversation_comes_to_rest_and_shows_nothing_twice(
        stage in any::<Index>(),
        part in any::<Index>(),
        slips in prop::collection::vec((any::<Index>(), slip()), 1..8),
    ) {
        let stage = stage.get(STAGES.as_slice());
        let (part, records) = part.get(&stage.parts);
        let slips = slips.into_iter().map(|(at, slip)| (*at.get(&part.own), slip));
        let slips: Vec<(usize, Slip)> = slips.collect();
        let mut player = Player::with(&stage.sample, part, records.clone());
        player.play_shaken(&slips);
        let name = format!("{}.{} with {slips:?}", stage.sample.name, part.number);
        prop_assert!(!player.is_busy(), "{}: {:?}", name, player.harness.state());
        prop_assert!(player.harness.waiting_cards().is_empty(), "{}: a card", name);
        player.assert_nothing_is_there_twice();
        player.harness.check();
    }
}

/// Whatever the engine did not hear it reads once it is back, and in the end it shows what the
/// server has. So does the next one, where that takes its place.
fn break_everywhere(name: &str, is_replaced: bool) {
    at_every_line(name, |mut player, at, name| {
        let slip = Slip::Cut {
            lines: at % 4,
            is_told: at % 2 == 0,
            is_replaced,
        };
        player.play_shaken(&[(at, slip)]);
        assert!(!player.is_busy(), "{:?}", player.harness.state());
        assert_history_is_what_was_seen(&player, name);
        player.assert_nothing_is_there_twice();
    });
}

/// What runs at the server is stopped, and the relay may go in time.
fn end_everywhere(name: &str) {
    at_every_line(name, |mut player, at, _| player.play_to_an_end(at));
}

/// Plays each conversation of a recording once for each of its lines, and only then says what
/// went wrong.
fn at_every_line(name: &str, play: impl Fn(Player<'_>, usize, &str)) {
    let stage = stage(name);
    let at_every_line = std::env::var_os("CODEX_BREAK_EVERY_LINE").is_some();
    let mut wrong = Vec::new();
    for (part, records) in &stage.parts {
        let step = if at_every_line {
            1
        } else {
            part.own.len().div_ceil(BREAKS)
        };
        for at in part.own.iter().copied().step_by(step) {
            let line = stage.sample.lines[at].number;
            let name = format!("{name}.{} broken at {line}", part.number);
            let player = || Player::with(&stage.sample, part, records.clone());
            let played = why_it_fails(|| play(player(), at, &name));
            wrong.extend(played.err().map(|why| format!("{name}: {why}")));
        }
    }
    let count = wrong.len();
    assert!(wrong.is_empty(), "{count} wrong\n\n{}", wrong.join("\n\n"));
}

#[test]
fn every_recording_is_shaken() {
    assert_eq!(names(), SHAKEN);
}

/// A conversation in the middle of a turn.
fn in_a_turn() -> Harness {
    let mut harness = Harness::started();
    assert!(harness.send("hello").is_ok());
    let asked = harness.last("turn/start").expect("the turn asked for");
    let turn = json!({ "id": TURN, "status": "inProgress", "items": [], "itemsView": "notLoaded" });
    harness.answer(&asked["id"], json!({ "turn": turn }));
    harness.note("turn/started", json!({ "threadId": THREAD, "turn": turn }));
    let key = &asked["params"]["clientUserMessageId"];
    let input = &asked["params"]["input"];
    item(
        &mut harness,
        json!({ "type": "userMessage", "id": "u1", "clientId": key, "content": input }),
    );
    harness.take_sent();
    harness
}

/// `item` from its beginning to its end.
fn item(harness: &mut Harness, mut item: Value) {
    let now = harness.now;
    item["startedAtMs"] = json!(now);
    item["completedAtMs"] = Value::Null;
    let started =
        json!({ "threadId": THREAD, "turnId": TURN, "startedAtMs": now, "item": item.clone() });
    harness.note("item/started", started);
    item["completedAtMs"] = json!(now);
    let ended = json!({ "threadId": THREAD, "turnId": TURN, "completedAtMs": now, "item": item });
    harness.note("item/completed", ended);
}

/// The turn says its last word and is over.
fn assert_goes_on(harness: &mut Harness) {
    item(
        harness,
        json!({ "type": "agentMessage", "id": "m9", "text": "all is well" }),
    );
    let turn = json!({ "id": TURN, "status": "completed", "error": null, "items": [] });
    harness.note(
        "turn/completed",
        json!({ "threadId": THREAD, "turn": turn }),
    );
    let is_said = |item: &ChatItem| match &item.body {
        ItemBody::Assistant {
            text, is_streaming, ..
        } => text == "all is well" && !is_streaming,
        _ => false,
    };
    assert!(
        harness.items().iter().any(is_said),
        "{:#?}",
        harness.items()
    );
    assert_eq!(harness.state(), ConversationState::Idle);
    harness.check();
}

#[test]
fn an_item_of_a_kind_nobody_knows_is_shown_by_its_own_name() {
    let mut harness = in_a_turn();
    item(
        &mut harness,
        json!({ "type": "hologramShown", "id": "h1", "subject": "a cat", "depth": 3 }),
    );
    let is_shown = |item: &ChatItem| matches!(&item.body, ItemBody::Tool(call) if call.name == "hologramShown");
    assert!(
        harness.items().iter().any(is_shown),
        "{:#?}",
        harness.items()
    );
    assert_goes_on(&mut harness);
}

#[test]
fn what_the_server_tells_and_nobody_knows_changes_nothing() {
    let mut harness = in_a_turn();
    let before = harness.events.len();
    harness.note(
        "thread/hologram/moved",
        json!({ "threadId": THREAD, "turnId": TURN, "x": 1 }),
    );
    harness.note("weather/changed", json!({ "sky": "blue" }));
    harness.feed(json!({ "method": "clock/ticked" }));
    assert_eq!(harness.events.len(), before);
    assert_eq!(harness.take_sent(), Vec::<Value>::new());
    assert_goes_on(&mut harness);
}

#[test]
fn a_request_nobody_knows_is_refused_and_the_conversation_goes_on() {
    let mut harness = in_a_turn();
    let params = json!({ "threadId": THREAD, "turnId": TURN, "itemId": "h1" });
    harness.feed(json!({ "id": 7, "method": "item/hologram/requestApproval", "params": params }));
    let answers = harness.take_sent();
    assert_eq!(answers.len(), 1, "{answers:?}");
    assert_eq!(answers[0]["id"], 7);
    assert_eq!(answers[0]["error"]["code"], -32601);
    assert!(harness.waiting_cards().is_empty());
    assert_goes_on(&mut harness);
}

#[test]
fn lines_that_are_no_messages_change_nothing() {
    let mut harness = in_a_turn();
    let before = harness.events.len();
    for line in [
        json!(null),
        json!(17),
        json!("ready"),
        json!([]),
        json!([{ "method": "turn/completed" }]),
        json!({}),
        json!({ "method": 5, "params": "x" }),
        json!({ "method": "turn/completed" }),
        json!({ "method": "turn/completed", "params": [] }),
        json!({ "id": "nobody-asked", "result": {} }),
        json!({ "id": null, "error": null }),
        json!({ "type": "hologram" }),
    ] {
        harness.feed(line);
    }
    assert_eq!(harness.events.len(), before);
    assert_eq!(harness.take_sent(), Vec::<Value>::new());
    assert_goes_on(&mut harness);
}

/// Every value in `value`, by its JSON pointer.
fn places(value: &Value, at: &str, found: &mut Vec<String>) {
    let mut go_into = |name: &str, inner: &Value| {
        let name = name.replace('~', "~0").replace('/', "~1");
        let place = format!("{at}/{name}");
        places(inner, &place, found);
        found.push(place);
    };
    match value {
        Value::Array(entries) => {
            for (index, entry) in entries.iter().enumerate() {
                go_into(&index.to_string(), entry);
            }
        }
        Value::Object(fields) => {
            for (name, entry) in fields {
                go_into(name, entry);
            }
        }
        _ => {}
    }
}

/// One message of each kind the server was recorded to send, as told to the conversation here.
fn one_of_each_kind() -> Vec<Value> {
    let mut kinds = BTreeSet::new();
    let mut messages = Vec::new();
    for name in names() {
        let sample = Sample::read(&name);
        for line in sample
            .lines
            .iter()
            .filter(|line| line.is_servers && !line.is_answer())
        {
            let params = line.params();
            let item = &params["item"];
            let is_asking = item["questions"].is_array();
            let decided = (&item["type"], &item["status"], &item["kind"], is_asking);
            let kind = format!(
                "{:?} {decided:?} {}",
                line.method(),
                params["_meta"].is_null()
            );
            if kinds.insert(kind) {
                let mut message = line.message.clone();
                for (name, own) in [("threadId", THREAD), ("turnId", TURN)] {
                    if !params[name].is_null() {
                        message["params"][name] = json!(own);
                    }
                }
                messages.push(message);
            }
        }
    }
    messages
}

#[test]
fn no_field_of_any_message_can_bring_it_down() {
    let odd = [
        json!(null),
        json!(true),
        json!(-1),
        json!(9.9e300),
        json!(""),
        json!("…\u{0}é"),
        json!([[], {}, "x", 5]),
        json!({ "type": 5, "id": [], "text": {} }),
    ];
    for message in one_of_each_kind() {
        println!("{}", message["method"]);
        let mut found = Vec::new();
        places(&message, "", &mut found);
        let mut harness = in_a_turn();
        for (n, place) in found.iter().enumerate() {
            // Two of them for each field, so that all of them come to every kind of field.
            for value in [&odd[n % odd.len()], &odd[(n + 3) % odd.len()]] {
                let mut wrong = message.clone();
                if let Some(field) = wrong.pointer_mut(place) {
                    field.clone_from(value);
                }
                harness.feed(wrong);
            }
        }
        harness.advance(60_000);
        harness.check();
    }
}
