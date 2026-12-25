use std::collections::BTreeSet;

use cm_chat_proto::{ToolCall, ToolState};
use pretty_assertions::assert_eq;
use proptest::prelude::*;
use proptest::sample::select;
use serde_json::{Map, json};

use super::*;
use crate::codex::notices;

pub(super) const TURN: &str = "01a2a272-0000-7000-8000-0000000000aa";
/// In a turn that goes on, and in one that is over.
pub(super) const RUNS: Place<'static> = Place {
    turn: TURN,
    is_opening: false,
    is_over: false,
    is_review: false,
};
pub(super) const OVER: Place<'static> = Place {
    is_over: true,
    ..RUNS
};
const BEGAN: i64 = 1_798_021_716_060;

/// `after` milliseconds after every item here began.
pub(super) fn time(after: i64) -> Timestamp {
    Timestamp::from_millisecond(BEGAN + after).expect("a time")
}

/// `value`, some of its fields as `fields` has them.
pub(super) fn with(mut value: Value, fields: Value) -> Value {
    if let (Value::Object(known), Value::Object(fields)) = (&mut value, fields) {
        known.extend(fields);
    }
    value
}

/// An item that took eleven milliseconds.
pub(super) fn item(kind: &str, id: &str, fields: Value) -> Value {
    let common = json!({
        "type": kind,
        "id": id,
        "startedAtMs": BEGAN,
        "completedAtMs": BEGAN + 11,
    });
    with(common, fields)
}

/// The same item while it is not over.
pub(super) fn open(item: Value) -> Value {
    with(item, json!({ "completedAtMs": null }))
}

/// The one row of an item.
pub(super) fn only(item: &Value, place: Place<'_>) -> Row {
    let mut rows = rows_of(item, place);
    assert_eq!(rows.len(), 1, "{item}: {rows:?}");
    rows.remove(0)
}

pub(super) fn call(row: &Row) -> &ToolCall {
    match &row.body {
        ItemBody::Tool(call) => call,
        other => panic!("no call: {other:?}"),
    }
}

#[test]
fn an_id_of_the_servers_own_is_taken_as_it_is() {
    for id in [
        "01a2a272-045b-7531-8699-98c8ec0c4ac9",
        "call_view_0000000000001",
        "call_0123456789a",
    ] {
        assert_eq!(row_id(id, TURN), id);
    }
    let longest = "x".repeat(MAX_ID_CHARS);
    assert_eq!(row_id(&longest, TURN), longest);
}

#[test]
fn an_id_that_other_turns_have_as_well_gets_its_turns() {
    for id in ["m2", "c1", "call_0", "fifteen-letters"] {
        assert_eq!(row_id(id, TURN), format!("{id}@{TURN}"));
        assert_ne!(row_id(id, TURN), row_id(id, "another-turn"));
    }
}

#[test]
fn an_id_too_long_or_odd_is_cut_the_same_way_every_time() {
    let long = |middle: &str| format!("{}{middle}{}", "字".repeat(300), "end".repeat(100));
    let id = row_id(&long("a"), TURN);
    assert_eq!(id, row_id(&long("a"), "another-turn"));
    assert_ne!(id, row_id(&long("b"), TURN));
    assert!(id.starts_with("字字") && id.ends_with("endend"));
    assert!(id.chars().count() <= MAX_ID_CHARS);
    // What the digest makes of an id never changes: rows are known by it across versions.
    assert_eq!(digest(""), 0xcbf2_9ce4_8422_2325);
    assert_eq!(digest("a"), 0xaf63_dc4c_8601_ec8c);
    for odd in [
        "a call\nwith two lines",
        "a call with spaces",
        "\u{0}\u{1b}[31m",
    ] {
        let id = row_id(odd, TURN);
        assert!(
            id.chars().all(|c| !c.is_control() && !c.is_whitespace()),
            "{id}"
        );
        assert_ne!(id, row_id("a call with\nother lines", TURN));
    }
}

fn tool(name: &str, group: &str) -> ItemBody {
    let mut call = call(&only(&item("sleep", group, json!({})), RUNS)).clone();
    call.name = name.to_owned();
    call.group = group.to_owned();
    ItemBody::Tool(Box::new(call))
}

#[test]
fn a_call_joins_the_calls_just_before_it() {
    let bash = tool("Bash", "first");
    let quiet = tool("ToolSearch", "quiet");
    let thinking = ItemBody::Thinking {
        text: "hm".to_owned(),
        text_total: None,
        is_streaming: false,
        ended_at: None,
    };
    let words = ItemBody::Assistant {
        text: "so far".to_owned(),
        text_total: None,
        is_streaming: false,
    };
    for (before, group) in [
        (vec![], "own"),
        (vec![&bash], "first"),
        (vec![&thinking, &quiet, &bash, &words], "first"),
        (vec![&thinking, &words, &bash], "own"),
        (vec![&quiet], "own"),
    ] {
        assert_eq!(group_for(before.into_iter(), "own"), group);
    }
}

#[test]
fn what_shows_nothing_has_no_row() {
    for given in [
        item(
            "enteredReviewMode",
            "r1",
            json!({ "review": "current changes" }),
        ),
        // The reviewer's words follow as a reply of their own.
        item(
            "exitedReviewMode",
            "r2",
            json!({ "review": "Nothing to say." }),
        ),
        json!({ "type": "agentMessage", "text": "of no id" }),
        json!({ "type": "agentMessage", "id": "", "text": "of no id" }),
        json!({ "id": "m1", "text": "of no kind" }),
        json!({ "type": 5, "id": "m1" }),
        json!(null),
        json!("text"),
        json!([]),
    ] {
        for place in [RUNS, OVER] {
            assert_eq!(rows_of(&given, place), [], "{given}");
        }
    }
}

#[test]
fn a_compaction_shows_once_it_got_through() {
    let id = "01a2a272-0000-7000-8000-0000000000cc";
    let given = item("contextCompaction", id, json!({}));
    for place in [RUNS, OVER] {
        let row = only(&given, place);
        assert_eq!((row.id.as_str(), row.at), (id, Some(time(0))));
        assert_eq!(row.body, notices::compacted());
    }
    let begun = open(given);
    assert_eq!(rows_of(&begun, RUNS), []);
    // The history keeps none that did not get through.
    assert_eq!(only(&begun, OVER).body, notices::compacted());
}

const KINDS: &[&str] = &[
    "userMessage",
    "agentMessage",
    "plan",
    "reasoning",
    "commandExecution",
    "fileChange",
    "mcpToolCall",
    "webSearch",
    "imageView",
    "collabAgentToolCall",
    "subAgentActivity",
    "aKindOfLaterOn",
];

const FIELDS: &[&str] = &[
    "type",
    "id",
    "startedAtMs",
    "completedAtMs",
    "status",
    "text",
    "content",
    "summary",
    "questions",
    "title",
    "options",
    "path",
    "name",
    "command",
    "aggregatedOutput",
    "exitCode",
    "processId",
    "changes",
    "kind",
    "diff",
    "move_path",
    "server",
    "tool",
    "arguments",
    "result",
    "error",
    "message",
    "data",
    "mimeType",
    "action",
    "results",
    "agentsStates",
    "_cut",
    "at",
];

const WORDS: &[&str] = &[
    "",
    " ",
    "\n",
    "text",
    "image",
    "localImage",
    "/home/lab/codex-images/t1/a.png",
    "inProgress",
    "completed",
    "failed",
    "declined",
    "add",
    "delete",
    "update",
    "spawnAgent",
    "started",
    "image/png",
    "@@ -1 +99999999999 @@\n-字\n\n\\ No newline",
    "/bin/bash -lc \"字\\",
    "\u{0}\u{1b}[31m",
    "/aggregatedOutput",
    "/changes/0/diff",
];

/// Anything the server might say, mostly out of what it does say.
fn anything() -> impl Strategy<Value = Value> {
    let number = select(vec![i64::MIN, -1, 0, 1, 137, BEGAN, i64::MAX]);
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        number.prop_map(Value::from),
        Just(json!(1.5e300)),
        select(WORDS).prop_map(Value::from),
        select(WORDS).prop_map(|word| Value::from(word.repeat(2000))),
    ];
    leaf.prop_recursive(4, 48, 6, |inner| {
        prop_oneof![
            prop::collection::vec(inner.clone(), 0..6).prop_map(Value::from),
            fields(inner).prop_map(Value::Object),
        ]
    })
}

fn fields(value: impl Strategy<Value = Value>) -> impl Strategy<Value = Map<String, Value>> {
    let field = select(FIELDS).prop_map(str::to_owned);
    prop::collection::vec((field, value), 0..12)
        .prop_map(|fields| fields.into_iter().collect::<Map<_, _>>())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 256, ..ProptestConfig::default() })]

    #[test]
    fn makes_what_it_can_of_whatever_the_server_says(
        kind in select(KINDS),
        id in select(vec!["c1", "01a2a272-045b-7531-8699-98c8ec0c4ac9"]),
        said in fields(anything()),
        is_opening in any::<bool>(),
        is_over in any::<bool>(),
        is_review in any::<bool>(),
    ) {
        let given = with(Value::Object(said), json!({ "type": kind, "id": id }));
        let place = Place { turn: TURN, is_opening, is_over, is_review };
        let rows = rows_of(&given, place);
        let again = rows_of(&given, place);
        prop_assert_eq!(&rows, &again);
        let ids: BTreeSet<&str> = rows.iter().map(|row| row.id.as_str()).collect();
        prop_assert_eq!(ids.len(), rows.len());
        for row in &rows {
            prop_assert!(row.id.chars().count() <= 200);
            if let ItemBody::Tool(call) = &row.body {
                prop_assert_eq!(&call.call, &row.id);
                prop_assert!(!is_over || call.state != ToolState::Running);
            }
        }
    }
}
