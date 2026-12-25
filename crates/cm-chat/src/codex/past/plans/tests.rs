use std::slice::from_ref;

use cm_chat_proto::{Card, CardAsk, ItemBody, Timestamp, notice};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use crate::codex::past::tests::{answered, failed, item, said, time, told, turn, with};
use crate::codex::past::{PastTurn, items, turns_of};
use crate::codex::plan::{THEN, YES, approved};
use crate::codex::rows::row_id;

const NOTICE: &str = "notice: codex_plan_go_ahead";

fn plan(id: &str, text: &str, after: i64) -> Value {
    item("plan", id, after, json!({ "text": text }))
}

/// What a turn holds that was asked for a plan and came to `plan`.
fn planned(plan: Value) -> [Value; 3] {
    let told = answered("m1", "Here it is.", 10);
    [said("u1", "plan it", 0), told, plan]
}

/// A turn that came to a plan.
fn planning() -> Value {
    turn("t1", "completed", &planned(plan("p1", "# Do it", 20)))
}

/// The turn after it, which `message` opened.
fn goes_on(message: &str) -> Value {
    let done = answered("m2", "Done.", 1_010);
    turn("t2", "completed", &[said("u2", message, 1_000), done])
}

/// One that was stopped before anything was said in it.
fn empty(id: &str) -> Value {
    turn(id, "interrupted", &[])
}

fn answered_card(plan: &str, at: Timestamp) -> ItemBody {
    ItemBody::Card(Box::new(Card {
        ask: CardAsk::PlanReview {
            plan: plan.to_owned(),
            plan_total: None,
            then: THEN.to_vec(),
        },
        state: approved(at),
        words: Vec::new(),
    }))
}

fn body_of<'a>(turns: &'a [PastTurn], id: &str) -> &'a ItemBody {
    let mut rows = turns.iter().flat_map(|turn| &turn.rows);
    let row = rows.find(|row| row.id == row_id(id, "t1"));
    &row.expect("the row of the plan").body
}

fn open_plan(turns: &[PastTurn]) -> Option<&str> {
    turns.iter().find_map(|turn| turn.open_plan.as_deref())
}

#[track_caller]
fn assert_only_said(turns: &[PastTurn], words: &str) {
    let body = body_of(turns, "p1");
    let is_said = matches!(body, ItemBody::Assistant { text, .. } if text == words);
    assert!(is_said, "{body:?}");
}

/// What a turn that was asked for a plan shows. The server lists what ended first, so a plan
/// comes before the rest of its message among `items`.
fn shown(items: &[Value]) -> Vec<String> {
    let mut all = vec![said("u1", "plan it", 0)];
    all.extend_from_slice(items);
    told(&turns_of(&[turn("t1", "completed", &all)])[0].rows)
}

#[test]
fn words_that_lead_to_a_plan_come_before_it() {
    // What is said on both sides of a plan is one message.
    for words in ["Here it is.", "Here it is.\nShall I?"] {
        // The two often begin in the same millisecond.
        for began in [10, 20] {
            let items = [plan("p1", "# Do it", 20), answered("m1", words, began)];
            let lead = format!("assistant: {words}");
            let seen = ["user: plan it", &lead, "assistant: # Do it", "end: Done"];
            assert_eq!(shown(&items), seen, "{began}");
        }
    }
}

#[test]
fn words_that_only_follow_a_plan_stay_behind_it() {
    let items = [plan("p1", "# Do it", 20), answered("m1", "Shall I?", 21)];
    let seen = [
        "user: plan it",
        "assistant: # Do it",
        "assistant: Shall I?",
        "end: Done",
    ];
    assert_eq!(shown(&items), seen);
}

#[test]
fn a_plan_that_came_without_words_stands_alone() {
    let seen = ["user: plan it", "assistant: # Do it", "end: Done"];
    assert_eq!(shown(&[plan("p1", "# Do it", 20)]), seen);
}

#[test]
fn each_plan_of_a_turn_comes_behind_its_own_words() {
    let ran = json!({ "command": "ls", "status": "completed" });
    let items = [
        plan("p1", "# Do it", 20),
        answered("m1", "Here it is.", 20),
        item("commandExecution", "c1", 30, ran),
        plan("p2", "# Do it well", 40),
        answered("m2", "Better.", 40),
    ];
    let seen = [
        "user: plan it",
        "assistant: Here it is.",
        "assistant: # Do it",
        "Bash",
        "assistant: Better.",
        "assistant: # Do it well",
        "end: Done",
    ];
    assert_eq!(shown(&items), seen);

    // An old record has no times: only what is listed right behind a plan was said with it.
    let more = answered("m3", "One more thing.", 40);
    let timeless = json!({ "startedAtMs": null, "completedAtMs": null });
    let old = items.into_iter().chain([more]);
    let old: Vec<Value> = old.map(|item| with(item, timeless.clone())).collect();
    let mut old = shown(&old);
    assert_eq!(old.remove(6), "assistant: One more thing.");
    assert_eq!(old, seen);
}

#[test]
fn a_plan_the_next_message_says_yes_to_was_approved() {
    let turns = turns_of(&[planning(), goes_on(YES)]);
    assert_eq!(
        body_of(&turns, "p1"),
        &answered_card("# Do it", time(1_000))
    );
    assert_eq!(
        told(&turns[1].rows),
        [NOTICE, "assistant: Done.", "end: Done"]
    );
    assert_eq!(open_plan(&turns), None);

    // Nothing was said in a turn that was stopped at once, and the yes may still run.
    let running = turn("t2", "inProgress", &[said("u2", YES, 1_000)]);
    let turns = turns_of(&[planning(), empty("t9"), running]);
    assert_eq!(
        body_of(&turns, "p1"),
        &answered_card("# Do it", time(1_000))
    );
}

#[test]
fn a_yes_nobody_knows_the_time_of_was_said_when_its_turn_began() {
    let message = with(said("u2", YES, 0), json!({ "startedAtMs": null }));
    let turns = turns_of(&[planning(), turn("t2", "completed", &[message])]);
    assert_eq!(body_of(&turns, "p1"), &answered_card("# Do it", time(0)));
}

#[test]
fn whatever_else_is_said_next_leaves_a_plan_as_it_was_said() {
    for message in ["make it shorter", "Implement the plan, but in Rust."] {
        let yes = with(goes_on(YES), json!({ "id": "t3", "rootTurnId": "t3" }));
        let turns = turns_of(&[planning(), goes_on(message), yes]);
        assert_only_said(&turns, "# Do it");
        assert_eq!(open_plan(&turns), None, "{message}");
    }
}

#[test]
fn a_plan_nothing_was_said_after_is_open() {
    let row = row_id("p1", "t1");
    for after in [vec![], vec![empty("t2")]] {
        let turns = turns_of(&[vec![planning()], after].concat());
        assert_only_said(&turns, "# Do it");
        assert_eq!(open_plan(&turns), Some(row.as_str()));
    }
}

#[test]
fn a_plan_that_did_not_come_through_is_only_words() {
    let whole = planned(plan("p1", "# Do it", 20));
    let long = json!({ "_cut": [{ "at": "/text", "total": 3_000_000 }] });
    let cut = planned(with(plan("p1", "# Do it", 20), long));
    for (before, words) in [
        (turn("t1", "interrupted", &whole), "# Do it"),
        (failed("t1", &whole), "# Do it"),
        // A text with a hole in it says so.
        (turn("t1", "completed", &cut), "# Do\n…\n it"),
    ] {
        let turns = turns_of(&[before.clone(), goes_on(YES)]);
        assert_only_said(&turns, words);
        assert_eq!(told(&turns[1].rows)[0], NOTICE);
        assert_eq!(open_plan(&turns_of(&[before])), None);
    }
    let running = turns_of(&[turn("t1", "inProgress", &whole)]);
    assert_eq!(open_plan(&running), None);
}

#[test]
fn a_turn_comes_to_the_last_of_its_plans() {
    let [asked, told, first] = planned(plan("p1", "# Do it", 20));
    let better = plan("p2", "# Do it well", 30);
    let before = turn("t1", "completed", &[asked, told, first, better]);
    assert_eq!(
        open_plan(&turns_of(from_ref(&before))),
        Some(row_id("p2", "t1").as_str())
    );
    let turns = turns_of(&[before, goes_on(YES)]);
    assert_only_said(&turns, "# Do it");
    assert_eq!(
        body_of(&turns, "p2"),
        &answered_card("# Do it well", time(1_000))
    );
}

/// As a message does, to go back to before it. One put into a turn that ran opened none.
#[test]
fn a_yes_names_the_turn_it_opened() {
    let turn_of = |turns: &[Value]| {
        let items = items(turns);
        let mut yes = items.iter().filter_map(|item| match &item.body {
            ItemBody::Notice { code, params } if code == notice::PLAN_GO_AHEAD => Some(params),
            _ => None,
        });
        yes.next().expect("a yes").get(notice::REF).cloned()
    };
    assert_eq!(turn_of(&[planning(), goes_on(YES)]).as_deref(), Some("t2"));
    let put_in = [said("u2", "go on", 1_000), said("u3", YES, 1_010)];
    let ran = turn("t2", "completed", &put_in);
    assert_eq!(turn_of(&[planning(), ran]), None);
}

#[test]
fn a_yes_comes_with_plain_words_for_whoever_does_not_know_it() {
    let items = items(&[planning(), goes_on(YES)]);
    let with_words = items.iter().filter_map(|item| {
        let words = item.fallback.as_deref()?;
        Some((item.id.clone(), words))
    });
    let with_words: Vec<(String, &str)> = with_words.collect();
    assert_eq!(with_words, [(row_id("u2", "t2"), "照这份计划做")]);
}
