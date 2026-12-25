use std::slice::from_ref;

use cm_chat_proto::limits::{MAX_EVENT_BYTES, encoded_len};
use cm_chat_proto::{Timestamp, TurnEndReason, notice};
use pretty_assertions::assert_eq;
use serde_json::json;

use super::*;
use crate::codex::rows::row_id;

/// When the turns here began, in seconds.
const START: i64 = 1_798_021_717;
const PROMPT: &str = "Review the current code changes (staged, unstaged, and untracked files) and \
                      provide prioritized findings.";
const FINDINGS: &str = "It cannot run.\n\nReview comment:\n\n- [P1] Divides by zero";

pub(super) fn time(after: i64) -> Timestamp {
    Timestamp::from_millisecond(START * 1000 + after).unwrap()
}

/// `value`, some of its fields as `fields` has them.
pub(super) fn with(mut value: Value, fields: Value) -> Value {
    if let (Value::Object(known), Value::Object(fields)) = (&mut value, fields) {
        known.extend(fields);
    }
    value
}

/// An official turn that is over, as `thread/turns/list` gives one.
pub(super) fn turn(id: &str, status: &str, items: &[Value]) -> Value {
    json!({
        "id": id,
        "clientTurnId": null,
        "rootTurnId": id,
        "itemsView": "full",
        "status": status,
        "error": null,
        "startedAt": START,
        "completedAt": START + 1,
        "durationMs": 732,
        "metadata": null,
        "items": items,
    })
}

/// One that was never given an end.
fn endless(id: &str, root: &str, status: &str, items: &[Value]) -> Value {
    let open = json!({ "rootTurnId": root, "completedAt": null, "durationMs": null });
    with(turn(id, status, items), open)
}

pub(super) fn failed(id: &str, items: &[Value]) -> Value {
    let error = json!({
        "message": "{\"error\": {\"message\": \"made up by the test bed\"}}",
        "codexErrorInfo": "other",
        "additionalDetails": null,
        "misalignment": null,
    });
    with(turn(id, "failed", items), json!({ "error": error }))
}

pub(super) fn item(kind: &str, id: &str, after: i64, fields: Value) -> Value {
    let common = json!({
        "type": kind,
        "id": id,
        "startedAtMs": START * 1000 + after,
        "completedAtMs": START * 1000 + after + 5,
    });
    with(common, fields)
}

pub(super) fn said(id: &str, text: &str, after: i64) -> Value {
    let content = json!([{ "type": "text", "text": text, "text_elements": [] }]);
    let fields = json!({ "clientId": null, "content": content });
    item("userMessage", id, after, fields)
}

pub(super) fn answered(id: &str, text: &str, after: i64) -> Value {
    let fields = json!({
        "moderation": null,
        "text": text,
        "phase": null,
        "memoryCitation": null,
        "delivery": null,
        "questions": null,
        "fileEnvironment": null,
    });
    item("agentMessage", id, after, fields)
}

fn thought(id: &str, text: &str, after: i64) -> Value {
    let fields = json!({ "summary": [text], "content": [] });
    item("reasoning", id, after, fields)
}

fn ran(id: &str, command: &str, after: i64) -> Value {
    let fields = json!({
        "pluginId": null,
        "scriptPath": null,
        "command": format!("/bin/bash -lc '{command}'"),
        "cwd": "/home/lab/work",
        "processId": "30202",
        "source": "unifiedExecStartup",
        "status": "completed",
        "commandActions": [{ "type": "unknown", "command": command }],
        "aggregatedOutput": "?? new.py\n",
        "exitCode": 0,
        "durationMs": 4,
    });
    item("commandExecution", id, after, fields)
}

fn changed(id: &str, status: &str, changes: Value, after: i64) -> Value {
    let fields = json!({ "changes": changes, "status": status });
    item("fileChange", id, after, fields)
}

fn added(path: &str, text: &str) -> Value {
    json!({ "path": path, "kind": { "type": "add" }, "diff": text })
}

fn updated(path: &str, diff: &str) -> Value {
    json!({ "path": path, "kind": { "type": "update", "move_path": null }, "diff": diff })
}

/// A review as the history holds it: the reviewer's half, then the review's own.
fn review(own: impl Fn(&str, &[Value]) -> Value) -> [Value; 2] {
    let told = said("asked", PROMPT, 63);
    let looked = ran("looked", "git status --short", 219);
    let current = json!({ "review": "current changes" });
    let entered = item("enteredReviewMode", "entered", 0, current);
    let left = item(
        "exitedReviewMode",
        "left",
        722,
        json!({ "review": FINDINGS }),
    );
    let found = answered("found", FINDINGS, 728);
    [
        endless("reviewers", "review", "interrupted", &[told, looked]),
        own("review", &[entered, left, found]),
    ]
}

fn finished_review() -> [Value; 2] {
    review(|id, items| turn(id, "completed", items))
}

/// What each row is, and the words it is known by.
pub(super) fn told(rows: &[Row]) -> Vec<String> {
    rows.iter()
        .map(|row| match &row.body {
            ItemBody::User { text, .. } => format!("user: {text}"),
            ItemBody::Assistant { text, .. } => format!("assistant: {text}"),
            ItemBody::Thinking { text, .. } => format!("thinking: {text}"),
            ItemBody::Tool(call) => call.name.clone(),
            ItemBody::Notice { code, .. } => format!("notice: {code}"),
            ItemBody::TurnEnd { reason, .. } => format!("end: {reason:?}"),
            other => format!("{other:?}"),
        })
        .collect()
}

fn ids(rows: &[Row]) -> Vec<&str> {
    rows.iter().map(|row| row.id.as_str()).collect()
}

fn ends<'a>(bodies: impl IntoIterator<Item = &'a ItemBody>) -> Vec<TurnEndReason> {
    let reasons = bodies.into_iter().filter_map(|body| match body {
        ItemBody::TurnEnd { reason, .. } => Some(*reason),
        _ => None,
    });
    reasons.collect()
}

fn ends_of(turn: &PastTurn) -> Vec<TurnEndReason> {
    ends(turn.rows.iter().map(|row| &row.body))
}

fn says_stopped<'a>(bodies: impl IntoIterator<Item = &'a ItemBody>) -> bool {
    bodies.into_iter().any(|body| {
        matches!(body, ItemBody::Notice { code, .. } if code == notice::TURN_STOPPED)
            || matches!(body, ItemBody::TurnEnd { reason, .. } if *reason == TurnEndReason::Stopped)
    })
}

/// The one turn `official` is.
fn only(official: &[Value]) -> PastTurn {
    let mut turns = turns_of(official);
    assert_eq!(turns.len(), 1, "{turns:?}");
    turns.remove(0)
}

#[test]
fn shows_a_turn_as_it_went() {
    let past = only(&[turn(
        "t1",
        "completed",
        &[
            said("u1", "work", 40),
            thought("rs1", "thinking", 60),
            ran("call-1", "echo hi", 173),
            changed(
                "call-2",
                "completed",
                json!([added("/home/lab/work/a.txt", "one\n")]),
                268,
            ),
            answered("msg-1", "done", 279),
        ],
    )]);
    assert_eq!(past.ids, ["t1"]);
    assert!(!past.is_running);
    assert_eq!(
        told(&past.rows),
        [
            "user: work",
            "thinking: thinking",
            "Bash",
            "Write",
            "assistant: done",
            "end: Done"
        ]
    );
    let official = ["u1", "rs1", "call-1", "call-2", "msg-1"].map(|id| row_id(id, "t1"));
    assert_eq!(ids(&past.rows[..5]), official);
    let began: Vec<Option<Timestamp>> = past.rows.iter().take(5).map(|row| row.at).collect();
    assert_eq!(
        began,
        [40, 60, 173, 268, 279].map(|after| Some(time(after)))
    );
}

#[test]
fn adds_up_what_a_turn_changed_file_by_file() {
    let first = "@@ -1,3 +1,3 @@\n a\n-b\n+B\n c\n";
    let second = "@@ -2,2 +2,3 @@\n B\n-c\n+C\n+D\n";
    let one = "/home/lab/work/one.txt";
    let two = "/home/lab/work/two.txt";
    let past = only(&[turn(
        "t1",
        "completed",
        &[
            said("u1", "write them", 0),
            changed(
                "p1",
                "completed",
                json!([updated(one, first), added(two, "first\nsecond\n")]),
                10,
            ),
            changed("p2", "completed", json!([updated(one, second)]), 20),
            changed(
                "p3",
                "declined",
                json!([added("/home/lab/work/no.txt", "no\n")]),
                30,
            ),
        ],
    )]);
    let Some(ItemBody::TurnEnd { files, .. }) = past.rows.last().map(|row| &row.body) else {
        panic!("no end: {:?}", past.rows);
    };
    let sums: Vec<_> = files
        .iter()
        .map(|file| {
            let name = file.path.rsplit('/').next().unwrap_or_default();
            (name, file.added, file.removed, file.is_created)
        })
        .collect();
    assert_eq!(sums, [("one.txt", 3, 2, false), ("two.txt", 2, 0, true)]);
}

#[test]
fn shows_a_review_as_one_turn_with_its_own_end() {
    let [reviewers, own] = finished_review();
    let next = turn("next", "completed", &[said("u2", "fix it", 800)]);
    let turns = turns_of(&[reviewers.clone(), own.clone(), next.clone()]);
    assert_eq!(turns.len(), 2);
    assert_eq!(turns[0].ids, ["review", "reviewers"]);
    assert_eq!(turns[1].ids, ["next"]);
    // As it was heard: every item, one by one, under the review's own turn.
    let place = |is_opening| Place {
        turn: "review",
        is_opening,
        is_over: true,
        is_review: true,
    };
    let heard = [
        rows_of(&own["items"][0], place(false)),
        rows_of(&reviewers["items"][0], place(true)),
        rows_of(&reviewers["items"][1], place(false)),
        rows_of(&own["items"][1], place(false)),
        rows_of(&own["items"][2], place(false)),
    ]
    .concat();
    assert!(heard.len() >= 3, "{heard:?}");
    let shown = &turns[0].rows;
    assert_eq!(ids(&shown[..heard.len()]), ids(&heard));
    assert_eq!(told(&shown[..heard.len()]), told(&heard));
    assert_eq!(told(&heard)[0], "user: /review");
    assert_eq!(told(&shown[heard.len()..]), ["end: Done"]);
    // A fork that stops before a later turn has the halves the other way round.
    assert_eq!(turns_of(&[own, reviewers, next]), turns);
}

#[test]
fn going_back_to_before_a_review_names_the_half_the_server_forks_before() {
    let past = only(&finished_review());
    let named: Vec<&str> = past
        .rows
        .iter()
        .filter_map(|row| row.reference.as_deref())
        .collect();
    assert_eq!(named, ["reviewers"]);
}

#[test]
fn ends_a_review_that_was_stopped_or_failed_once() {
    let stopped = only(&review(|id, items| turn(id, "interrupted", items)));
    assert_eq!(ends_of(&stopped), [TurnEndReason::Stopped]);
    let broken = only(&review(failed));
    assert_eq!(ends_of(&broken), [TurnEndReason::Error]);
    assert!(!says_stopped(broken.rows.iter().map(|row| &row.body)));
}

#[test]
fn a_page_that_ends_within_a_review_does_not_call_it_stopped() {
    let [reviewers, own] = finished_review();
    let before = turn("t0", "completed", &[said("u0", "hi", -900)]);
    let next = turn("next", "completed", &[said("u2", "fix it", 800)]);
    let pages = [
        vec![reviewers.clone()],
        vec![before, reviewers.clone()],
        vec![reviewers, next.clone()],
    ];
    for page in pages {
        let shown = items(&page);
        let looked = row_id("looked", "review");
        assert!(shown.iter().any(|item| item.id == looked), "{shown:?}");
        assert!(
            !says_stopped(shown.iter().map(|item| &item.body)),
            "{shown:?}"
        );
    }
    let rest = items(&[own, next]);
    let bodies = rest.iter().map(|item| &item.body);
    assert_eq!(ends(bodies), [TurnEndReason::Done, TurnEndReason::Done]);
}

#[test]
fn a_review_the_server_died_on_was_stopped() {
    let [reviewers, _] = finished_review();
    let before = turn("t0", "completed", &[said("u0", "hi", -900)]);
    let next = turn("next", "completed", &[said("u2", "go on", 800)]);
    // The newest turn of the conversation, and one with others on both sides.
    for turns in [
        turns_of(from_ref(&reviewers)),
        turns_of(&[before.clone(), reviewers.clone()]),
        turns_of(&[before.clone(), reviewers.clone(), next.clone()]),
    ] {
        let review = turns.iter().find(|turn| turn.ids.len() == 2).unwrap();
        assert_eq!(review.ids, ["review", "reviewers"]);
        assert_eq!(ends_of(review), [TurnEndReason::Stopped]);
    }
    let shown = items(&[before, reviewers, next]);
    assert!(says_stopped(shown.iter().map(|item| &item.body)));
}

#[test]
fn a_review_that_runs_is_known_by_both_its_turns() {
    let told_so_far = [said("asked", PROMPT, 63), ran("looked", "git diff", 219)];
    let past = only(&[endless("reviewers", "review", "inProgress", &told_so_far)]);
    assert_eq!(past.ids, ["review", "reviewers"]);
    assert!(past.is_running);
    let looked = row_id("looked", "review");
    assert!(ids(&past.rows).contains(&looked.as_str()));
    assert!(ends_of(&past).is_empty(), "{past:?}");
}

#[test]
fn a_turn_that_did_not_go_through_says_whether_somebody_stopped_it() {
    let asked = [said("u1", "count", 10)];
    let stopped = turn("t1", "interrupted", &asked);
    // The server died on it, or the conversation was forked while it ran.
    let died = endless("t1", "t1", "interrupted", &asked);
    for (official, notice) in [
        (stopped, "notice: turn_stopped"),
        (died, "notice: turn_interrupted"),
    ] {
        let past = only(&[official]);
        assert_eq!(past.ids, ["t1"]);
        assert!(!past.is_running);
        assert_eq!(told(&past.rows), ["user: count", notice, "end: Stopped"]);
    }
}

/// While a later turn runs, the server says of one it died on that it runs too.
#[test]
fn a_turn_the_server_died_on_does_not_run_beside_a_later_one() {
    let died = endless("t1", "t1", "inProgress", &[said("u1", "count", 10)]);
    let [reviewers, _] = finished_review();
    let died_on_a_review = with(reviewers, json!({ "status": "inProgress" }));
    let runs = endless("t2", "t2", "inProgress", &[said("u2", "go on", 900)]);
    let turns = [died, died_on_a_review, runs];
    let stand = settled(&turns);
    let past = turns_of(&stand);
    let running: Vec<bool> = past.iter().map(|turn| turn.is_running).collect();
    assert_eq!(running, [false, false, true]);
    assert_eq!(
        told(&past[0].rows),
        ["user: count", "notice: turn_interrupted", "end: Stopped"]
    );
    assert_eq!(ends_of(&past[1]), [TurnEndReason::Stopped]);
    let shown = items(&turns);
    let ended = ends(shown.iter().map(|item| &item.body));
    assert_eq!(ended, [TurnEndReason::Stopped, TurnEndReason::Stopped]);
}

#[test]
fn a_review_runs_as_both_its_halves() {
    let [reviewers, own] = review(|id, items| endless(id, id, "inProgress", items));
    let reviewers = with(reviewers, json!({ "status": "inProgress" }));
    for halves in [[reviewers.clone(), own.clone()], [own, reviewers]] {
        let past = only(&settled(&halves));
        assert!(past.is_running && ends_of(&past).is_empty(), "{past:?}");
    }
}

#[test]
fn a_turn_that_follows_from_another_is_no_half_of_it() {
    // A sub-agent's names a turn of its parent's conversation.
    let child = endless("child", "parents", "interrupted", &[ran("c1", "ls", 10)]);
    let past = only(&[child]);
    assert_eq!(past.ids, ["child"]);
    assert_eq!(ends_of(&past), [TurnEndReason::Stopped]);
    // Work another client started on behalf of an earlier turn names that one.
    let turns = turns_of(&[
        turn("t1", "completed", &[said("u1", "begin", 0)]),
        endless("t2", "t1", "interrupted", &[said("u2", "follow up", 900)]),
    ]);
    assert_eq!(turns.len(), 2);
    assert_eq!(turns[1].ids, ["t2"]);
    assert_eq!(ends_of(&turns[1]), [TurnEndReason::Stopped]);
}

#[test]
fn a_failed_turn_says_that_it_failed() {
    let past = only(&[failed("t1", &[said("u1", "this one fails", 10)])]);
    assert_eq!(
        told(&past.rows),
        ["user: this one fails", "notice: turn_error", "end: Error"]
    );
}

#[test]
fn a_turn_that_runs_has_its_rows_and_no_end() {
    let half_said = with(
        answered("m1", "w0 w1 w2", 30),
        json!({ "completedAtMs": null }),
    );
    let asked = said("u1", "a long answer", 10);
    let past = only(&[endless("t1", "t1", "inProgress", &[asked, half_said])]);
    assert!(past.is_running);
    assert_eq!(
        told(&past.rows),
        ["user: a long answer", "assistant: w0 w1 w2"]
    );
}

/// Also where only the reviewer's half says so.
#[test]
fn a_review_in_the_persons_own_words_is_the_command_it_came_of() {
    let [mut reviewers, own] = finished_review();
    reviewers["items"][0] = said("asked", "look for races", 63);
    for turns in [vec![reviewers.clone(), own], vec![reviewers]] {
        let shown = items(&turns);
        let is_command = |item: &ChatItem| match &item.body {
            ItemBody::User { text, .. } => text == "/review look for races",
            _ => false,
        };
        assert!(shown.iter().any(is_command), "{shown:?}");
    }
}

/// No viewer says of it that a turn is done.
#[test]
fn compacting_leaves_its_mark_or_what_went_wrong_with_it() {
    let compacted = item("contextCompaction", "c1", 10, json!({}));
    let done = turn("t1", "completed", from_ref(&compacted));
    let marks = items(from_ref(&done));
    let words = marks.iter().map(|mark| mark.fallback.is_some());
    assert_eq!(words.collect::<Vec<bool>>(), [true]);
    let past = only(&[done]);
    assert_eq!(past.ids, ["t1"]);
    assert!(!past.is_running, "{past:?}");
    assert_eq!(told(&past.rows), ["notice: codex_compacted"]);
    // The history has no item of one that did not get through.
    let stopped = only(&[turn("t1", "interrupted", &[])]);
    assert_eq!(told(&stopped.rows), ["notice: turn_stopped"]);
    let broken = only(&[failed("t1", &[])]);
    assert_eq!(told(&broken.rows), ["notice: turn_error"]);
    let begun = with(compacted, json!({ "completedAtMs": null }));
    let running = only(&[endless("t1", "t1", "inProgress", &[begun])]);
    assert!(running.is_running && running.rows.is_empty(), "{running:?}");
}

#[test]
fn puts_items_in_the_order_they_began() {
    let past = only(&[turn(
        "t1",
        "completed",
        &[
            said("u1", "run it", 0),
            answered("m2", "it failed", 1119),
            ran("c2", "false", 551),
        ],
    )]);
    assert_eq!(
        told(&past.rows),
        ["user: run it", "Bash", "assistant: it failed", "end: Done"]
    );
}

#[test]
fn an_item_without_a_time_stays_behind_the_one_before_it() {
    let untimed = |item| with(item, json!({ "startedAtMs": null, "completedAtMs": null }));
    let past = only(&[turn(
        "t1",
        "completed",
        &[
            said("u1", "go", 100),
            untimed(ran("c1", "ls", 0)),
            answered("m1", "later", 300),
            untimed(ran("c2", "pwd", 0)),
            answered("m0", "earlier", 200),
        ],
    )]);
    let order = ["u1", "c1", "m0", "m1", "c2"].map(|id| row_id(id, "t1"));
    assert_eq!(ids(&past.rows[..5]), order);
    let began: Vec<Option<Timestamp>> = past.rows.iter().take(5).map(|row| row.at).collect();
    assert_eq!(
        began,
        [100, 100, 200, 300, 300].map(|after| Some(time(after)))
    );
}

#[test]
fn a_row_without_a_time_has_that_of_its_turn_or_of_the_row_before_it() {
    let timeless = |id: &str, started: Value| {
        let fields = json!({ "startedAt": started, "completedAt": null, "durationMs": null });
        let no_time = json!({ "startedAtMs": null, "completedAtMs": null });
        let said = with(said(id, "old", 0), no_time);
        with(turn(id, "completed", &[said]), fields)
    };
    let first = |official: &[Value]| -> Vec<Timestamp> {
        let shown = items(official);
        let said = shown
            .iter()
            .filter(|item| matches!(item.body, ItemBody::User { .. }));
        said.map(|item| item.at).collect()
    };
    assert_eq!(first(&[timeless("t1", json!(START))]), [time(0)]);
    assert_eq!(
        first(&[timeless("t1", Value::Null)]),
        [Timestamp::UNIX_EPOCH]
    );
    assert_eq!(
        first(&[timeless("t1", json!(START)), timeless("t2", Value::Null)]),
        [time(0), time(0)]
    );
}

#[test]
fn an_id_said_again_stays_where_it_was_as_last_told() {
    let past = only(&[turn(
        "t1",
        "completed",
        &[
            said("u1", "go", 0),
            answered("m1", "I was about to say", 20),
            ran("c1", "ls", 30),
            answered("m1", "I was about to say it all", 40),
        ],
    )]);
    assert_eq!(
        told(&past.rows),
        [
            "user: go",
            "assistant: I was about to say it all",
            "Bash",
            "end: Done"
        ]
    );
    assert_eq!(past.rows[1].at, Some(time(20)));
}

#[test]
fn groups_calls_in_a_row_within_their_turn() {
    let turns = turns_of(&[
        turn(
            "t1",
            "completed",
            &[
                said("u1", "go", 0),
                ran("c1", "ls", 10),
                thought("rs1", "hm", 20),
                ran("c2", "pwd", 30),
                answered("m1", "so far", 40),
                ran("c3", "date", 50),
            ],
        ),
        turn("t2", "completed", &[ran("c4", "true", 900)]),
    ]);
    let groups: Vec<&str> = turns
        .iter()
        .flat_map(|turn| &turn.rows)
        .filter_map(|row| match &row.body {
            ItemBody::Tool(call) => Some(call.group.as_str()),
            _ => None,
        })
        .collect();
    let [first, second, third, fourth] = groups[..] else {
        panic!("not four calls: {groups:?}");
    };
    assert_eq!(first, second);
    assert_ne!(second, third);
    assert_ne!(third, fourth);
}

#[test]
fn only_the_message_that_opened_a_turn_names_it() {
    let past = only(&[turn(
        "t1",
        "completed",
        &[
            said("u1", "first", 0),
            ran("c1", "sleep 1", 200),
            said("u2", "into the turn", 1000),
        ],
    )]);
    let named: Vec<Option<&str>> = past
        .rows
        .iter()
        .filter(|row| matches!(row.body, ItemBody::User { .. }))
        .map(|row| row.reference.as_deref())
        .collect();
    assert_eq!(named, [Some("t1"), None]);
}

#[test]
fn counts_items_from_zero_with_what_going_back_names() {
    let official = [
        turn(
            "t1",
            "completed",
            &[said("u1", "hi", 0), answered("m1", "hello", 20)],
        ),
        turn("t2", "completed", &[said("u2", "bye", 900)]),
    ];
    let shown = items(&official);
    let orders = shown.iter().map(|item| item.order);
    assert!(orders.eq(0..5), "{shown:?}");
    let named: Vec<Option<&str>> = shown
        .iter()
        .filter_map(|item| match &item.body {
            ItemBody::User { reference, .. } => Some(reference.as_deref()),
            _ => None,
        })
        .collect();
    assert_eq!(named, [Some("t1"), Some("t2")]);
    assert!(shown.iter().all(|item| item.fallback.is_none()));
}

#[test]
fn an_end_with_very_many_files_still_fits_one_event() {
    let folder = "a-long-folder-name/".repeat(10);
    let changes: Vec<Value> = (0..2000)
        .map(|file| added(&format!("/home/lab/work/{folder}{file}.txt"), "one\n"))
        .collect();
    let written = changed("p1", "completed", json!(changes), 10);
    let shown = items(&[turn("t1", "completed", &[written])]);
    let end = shown.last().unwrap();
    let ItemBody::TurnEnd { files, .. } = &end.body else {
        panic!("no end: {end:?}");
    };
    assert!(!files.is_empty());
    assert!(encoded_len(end).unwrap() <= MAX_EVENT_BYTES);
}

#[test]
fn makes_nothing_of_what_is_no_turn() {
    let nameless = json!({ "id": null, "status": "completed", "items": [said("u1", "hi", 0)] });
    for odd in [
        json!(null),
        json!(7),
        json!("turn"),
        json!([]),
        json!({}),
        json!({ "id": 7 }),
        nameless,
    ] {
        assert!(turns_of(from_ref(&odd)).is_empty(), "{odd}");
        assert!(items(from_ref(&odd)).is_empty(), "{odd}");
    }
}

#[test]
fn reads_what_it_can_of_a_turn_that_is_not_as_it_should_be() {
    let odd = json!({
        "id": "t1",
        "rootTurnId": [],
        "status": 3,
        "error": 5,
        "startedAt": "today",
        "completedAt": i64::MIN,
        "durationMs": {},
        "items": [
            null, 1, "x", [], {},
            { "id": "a" },
            { "type": "agentMessage" },
            { "type": "agentMessage", "id": "b", "text": 5, "startedAtMs": "now" },
            { "type": "userMessage", "id": "c", "content": "hi" },
            { "type": "commandExecution", "id": "d", "command": null, "startedAtMs": i64::MAX },
            { "type": "fileChange", "id": "e", "changes": [null, { "path": 5 }] },
            said("u1", "still here", 10),
        ],
    });
    let past = only(&[odd]);
    assert!(told(&past.rows).contains(&"user: still here".to_owned()));
}
