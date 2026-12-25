//! `/compact`, `/review` and the skills: what the server is asked for each, what becomes of one
//! that did not get through, and that nothing said meanwhile is lost.

mod codex_bed;

use cm_chat_proto::ConversationState;
use codex_bed::{Bed, MAIN, command, person, skill_path, words};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const TURN: &str = "turn-0000000000000001";
const NEXT: &str = "turn-0000000000000002";
/// The reviewer's own turn within a review.
const INNER: &str = "turn-0000000000000003";
const SETTINGS: &str = "thread/settings/update";
const COMPACT: &str = "thread/compact/start";

fn started(turn: &str) -> Value {
    json!({ "turn": { "id": turn, "status": "inProgress", "items": [] } })
}

fn compaction() -> Value {
    json!({ "type": "contextCompaction", "id": "item-0000000000000009" })
}

fn say(bed: &mut Bed, words: &str, when: &str) {
    let outcome = bed.act(json!({ "kind": "send", "text": words, "when": when }));
    assert!(outcome.is_ok(), "{outcome:?}");
}

fn is_compacting(bed: &Bed) -> bool {
    bed.conversation.chat_desktop().compacting_since.is_some()
}

/// One turn went through; what is shown of it.
fn after_a_turn() -> (Bed, Vec<&'static str>) {
    let mut bed = Bed::open();
    bed.runs("first", TURN);
    bed.whole(MAIN, TURN, &words("msg_0000000000000001", "Hi"));
    bed.turn_ended(MAIN, TURN, "completed");
    (bed, vec!["user first", "says Hi", "end done"])
}

/// `/compact` is on its way: the server has it, and its turn has yet to begin.
fn compacting() -> (Bed, Vec<&'static str>) {
    let (mut bed, seen) = after_a_turn();
    bed.send("/compact");
    bed.answer(SETTINGS, json!({}));
    bed.answer(COMPACT, json!({}));
    (bed, seen)
}

/// It is there again over another connection, and `turns` come after the first one.
fn come_back(bed: &mut Bed, status: &str, turns: &[Value]) {
    let asked = json!({ "input": [{ "type": "text", "text": "first" }] });
    let first = json!({
        "id": TURN,
        "status": "completed",
        "itemsView": "full",
        "items": [
            person(&format!("item-of-{TURN}-0000"), &asked),
            words("msg_0000000000000001", "Hi"),
        ],
        "error": null,
        "startedAt": 1_800_000_000,
        "completedAt": 1_800_000_001,
    });
    let turns: Vec<Value> = turns.iter().rev().cloned().chain([first]).collect();
    bed.come_back(status, json!(turns));
}

fn past_compaction(status: &str, items: Value) -> Value {
    let is_over = status != "inProgress";
    json!({
        "id": NEXT,
        "status": status,
        "itemsView": "full",
        "items": items,
        "error": null,
        "startedAt": 1_800_000_002,
        "completedAt": is_over.then_some(1_800_000_003),
        "durationMs": is_over.then_some(1_000),
    })
}

#[test]
fn compacting_runs_on_what_the_next_turn_would_and_leaves_its_mark() {
    let (mut bed, mut seen) = after_a_turn();
    let outcome = bed.act(json!({ "kind": "setMode", "mode": "acceptEdits" }));
    assert!(outcome.is_ok(), "{outcome:?}");
    bed.send("/compact");
    assert_eq!(bed.state(), ConversationState::Replying);
    assert!(!bed.is_asked(COMPACT), "before the server has the settings");
    let settings = bed.answer(SETTINGS, json!({}));
    assert_eq!(settings["threadId"], MAIN);
    let sandbox = json!({ "type": "workspaceWrite", "networkAccess": false });
    assert_eq!(settings["sandboxPolicy"], sandbox);
    let asked = bed.answer(COMPACT, json!({}));
    assert_eq!(asked, json!({ "threadId": MAIN }));
    bed.turn_started(MAIN, NEXT);
    bed.begins(MAIN, NEXT, compaction());
    assert!(is_compacting(&bed));
    assert_eq!(bed.kinds(), seen);
    bed.ends(MAIN, NEXT, compaction());
    bed.turn_ended(MAIN, NEXT, "completed");
    seen.push("notice codex_compacted");
    assert_eq!(bed.kinds(), seen);
    assert_eq!(bed.state(), ConversationState::Idle);
    assert!(!is_compacting(&bed) && bed.queue().is_empty());
    assert!(bed.has_nothing_to_send(), "it goes once");
}

/// Whoever is told of a turn's end is told nothing of it, and of the turn before it once: that
/// is as unseen all along as it was.
#[test]
fn a_compaction_is_no_turn_to_tell_the_end_of() {
    for is_seen in [true, false] {
        let (mut bed, _) = compacting();
        if is_seen {
            bed.see();
        }
        let is_unseen = |bed: &Bed| {
            let status = bed.conversation.snapshot().status;
            assert_eq!(status.is_unseen, bed.conversation.has_unseen_end());
            status.is_unseen
        };
        assert_eq!(is_unseen(&bed), !is_seen);
        bed.turn_started(MAIN, NEXT);
        assert_eq!(is_unseen(&bed), !is_seen);
        bed.whole(MAIN, NEXT, &compaction());
        assert_eq!(is_unseen(&bed), !is_seen);
        bed.turn_ended(MAIN, NEXT, "completed");
        assert_eq!(is_unseen(&bed), !is_seen);
        // Any other is seen to begin, and its own end is news.
        bed.runs("go on", INNER);
        assert!(!is_unseen(&bed));
        bed.turn_ended(MAIN, INNER, "completed");
        assert!(is_unseen(&bed));
    }
}

#[test]
fn compacting_can_come_before_anything_was_said() {
    let mut bed = Bed::open();
    bed.send("/compact");
    bed.answer(SETTINGS, json!({}));
    bed.answer(COMPACT, json!({}));
    bed.turn_started(MAIN, NEXT);
    bed.whole(MAIN, NEXT, &compaction());
    bed.turn_ended(MAIN, NEXT, "completed");
    assert_eq!(bed.kinds(), ["notice codex_compacted"]);
}

/// The server takes nothing into a compaction, and would stop it for another turn.
#[test]
fn what_is_said_while_it_compacts_goes_once_that_is_over() {
    let (mut bed, _) = compacting();
    bed.turn_started(MAIN, NEXT);
    bed.begins(MAIN, NEXT, compaction());
    say(&mut bed, "second", "nextStep");
    say(&mut bed, "third", "queue");
    bed.press(json!({ "kind": "tellNow" }));
    assert!(bed.has_nothing_to_send());
    assert_eq!(bed.queue().len(), 2);
    bed.ends(MAIN, NEXT, compaction());
    assert!(bed.has_nothing_to_send());
    bed.turn_ended(MAIN, NEXT, "completed");
    let (_, asked) = bed.asked("turn/start");
    assert_eq!(asked["input"][0]["text"], "second\n\nthird");
}

/// It would end the turn that runs, whichever way it was sent.
#[test]
fn compacting_waits_for_the_turn_that_runs() {
    for when in ["queue", "nextStep"] {
        let mut bed = Bed::open();
        bed.runs("first", TURN);
        say(&mut bed, "/compact", when);
        bed.press(json!({ "kind": "tellNow" }));
        assert!(bed.has_nothing_to_send(), "{when}");
        assert_eq!(bed.queue(), [("/compact".to_owned(), false)]);
        bed.turn_ended(MAIN, TURN, "completed");
        bed.answer(SETTINGS, json!({}));
        assert!(bed.is_asked(COMPACT) && bed.queue().is_empty());
    }
}

/// Somebody else's turn begins as the server is told the settings.
#[test]
fn a_turn_that_began_meanwhile_is_not_ended_for_it() {
    let (mut bed, _) = after_a_turn();
    bed.send("/compact");
    bed.turn_started(MAIN, NEXT);
    bed.answer(SETTINGS, json!({}));
    assert!(!bed.is_asked(COMPACT));
    assert_eq!(bed.queue(), [("/compact".to_owned(), false)]);
    bed.turn_ended(MAIN, NEXT, "completed");
    bed.answer(SETTINGS, json!({}));
    assert!(bed.is_asked(COMPACT) && bed.queue().is_empty());
}

#[test]
fn one_the_server_refuses_waits_for_the_person_and_says_why() {
    for refused in [SETTINGS, COMPACT] {
        let (mut bed, mut seen) = after_a_turn();
        bed.send("/compact");
        if refused == COMPACT {
            bed.answer(SETTINGS, json!({}));
        }
        bed.refuse(refused, "not today");
        seen.push("notice submit_failed");
        assert_eq!(bed.kinds(), seen, "{refused}");
        assert_eq!(bed.queue(), [("/compact".to_owned(), true)]);
        bed.wait(60_000);
        assert!(bed.has_nothing_to_send(), "{refused}");
    }
}

#[test]
fn one_that_was_stopped_or_failed_says_so_and_does_not_go_again() {
    for (status, notice) in [
        ("interrupted", "notice turn_stopped"),
        ("failed", "notice turn_error"),
    ] {
        let (mut bed, mut seen) = compacting();
        bed.turn_started(MAIN, NEXT);
        bed.begins(MAIN, NEXT, compaction());
        if status == "interrupted" {
            bed.stop();
            let asked = bed.answer("turn/interrupt", json!({}));
            assert_eq!(asked["turnId"], NEXT);
        }
        bed.turn_ended(MAIN, NEXT, status);
        seen.push(notice);
        assert_eq!(bed.kinds(), seen);
        bed.wait(60_000);
        assert!(bed.queue().is_empty() && !bed.is_asked(SETTINGS));
        let state = match status {
            "failed" => ConversationState::Failed,
            _ => ConversationState::Idle,
        };
        assert_eq!(bed.state(), state);
    }
}

#[test]
fn a_stop_before_the_server_has_it_leaves_it_to_the_person() {
    let (mut bed, seen) = after_a_turn();
    bed.send("/compact");
    bed.stop();
    bed.answer(SETTINGS, json!({}));
    bed.wait(60_000);
    assert!(!bed.is_asked(COMPACT));
    assert_eq!(bed.queue(), [("/compact".to_owned(), true)]);
    assert_eq!(bed.kinds(), seen);
}

/// The connection broke as the server had just been given it: whatever became of it there, it is
/// not done twice by itself.
#[test]
fn one_that_was_on_its_way_as_the_connection_broke_is_not_done_twice() {
    let (mut bed, mut seen) = compacting();
    let running = past_compaction("inProgress", json!([compaction()]));
    come_back(&mut bed, "active", &[running]);
    assert!(bed.queue().is_empty() && is_compacting(&bed));
    bed.ends(MAIN, NEXT, compaction());
    bed.turn_ended(MAIN, NEXT, "completed");
    seen.push("notice codex_compacted");
    assert_eq!(bed.kinds(), seen);
    bed.wait(60_000);
    assert!(!bed.is_asked(SETTINGS) && bed.queue().is_empty());

    let (mut bed, _) = compacting();
    let mut whole = compaction();
    whole["startedAtMs"] = json!(1_800_000_002_000_i64);
    whole["completedAtMs"] = json!(1_800_000_003_000_i64);
    come_back(
        &mut bed,
        "idle",
        &[past_compaction("completed", json!([whole]))],
    );
    assert_eq!(bed.kinds(), seen);
    bed.wait(60_000);
    assert!(!bed.is_asked(SETTINGS) && bed.queue().is_empty());

    // The server has nothing of it: only the person knows whether they still want it.
    let (mut bed, _) = compacting();
    come_back(&mut bed, "idle", &[]);
    bed.wait(60_000);
    assert!(!bed.is_asked(SETTINGS));
    assert_eq!(bed.queue(), [("/compact".to_owned(), true)]);
}

/// The same for the engine after this one.
#[test]
fn the_next_engine_does_not_do_it_twice_either() {
    let (bed, _) = compacting();
    let mut next = bed.next_engine();
    come_back(&mut next, "idle", &[]);
    next.wait(60_000);
    assert!(!next.is_asked(SETTINGS));
    assert_eq!(next.queue(), [("/compact".to_owned(), true)]);

    let mut next = bed.next_engine();
    let running = past_compaction("inProgress", json!([compaction()]));
    come_back(&mut next, "active", &[running]);
    assert!(next.queue().is_empty());
}

fn reviewers_message(told: &str) -> Value {
    json!({
        "type": "userMessage",
        "id": "item-0000000000000011",
        "clientId": null,
        "content": [{ "type": "text", "text": told }],
    })
}

fn mode(kind: &str, id: &str, review: &str) -> Value {
    json!({ "type": kind, "id": id, "review": review })
}

#[test]
fn a_review_shows_as_the_command_that_asked_for_it() {
    let against = "Review the code changes against the base branch 'main'. The merge base commit \
                   for this comparison is 1234567. Provide prioritized, actionable findings.";
    for (typed, target, told) in [
        (
            "/review",
            json!({ "type": "uncommittedChanges" }),
            "Review the current code changes (staged, unstaged, and untracked files) and provide \
             prioritized findings.",
        ),
        (
            "/review branch main",
            json!({ "type": "baseBranch", "branch": "main" }),
            against,
        ),
        (
            "/review look for races",
            json!({ "type": "custom", "instructions": "look for races" }),
            "look for races",
        ),
    ] {
        let mut bed = Bed::open();
        bed.send(typed);
        bed.answer(SETTINGS, json!({}));
        let review = json!({ "turn": started(NEXT)["turn"], "reviewThreadId": MAIN });
        let asked = bed.answer("review/start", review);
        assert_eq!(asked, json!({ "threadId": MAIN, "target": target }));
        let entered = mode("enteredReviewMode", "item-0000000000000010", "changes");
        bed.whole(MAIN, NEXT, &entered);
        assert!(bed.queue().is_empty());
        bed.turn_started(MAIN, INNER);
        bed.whole(MAIN, INNER, &reviewers_message(told));
        bed.whole(MAIN, INNER, &command("c1", "completed"));
        // Nothing can be told a reviewer.
        say(&mut bed, "and the tests", "nextStep");
        assert!(bed.has_nothing_to_send());
        let left = mode("exitedReviewMode", "item-0000000000000012", "All is well.");
        bed.whole(MAIN, NEXT, &left);
        bed.whole(MAIN, NEXT, &words("msg_0000000000000002", "All is well."));
        bed.turn_ended(MAIN, NEXT, "completed");
        let asked = bed.answer("turn/start", started(TURN));
        assert_eq!(asked["input"][0]["text"], "and the tests");
        let shown = format!("user {typed}");
        let seen = [shown.as_str(), "bash done", "says All is well.", "end done"];
        assert_eq!(bed.kinds(), seen);
        assert!(bed.queue().is_empty());
    }
}

/// The commands on offer: the app's own, then the skills.
fn offered(bed: &Bed) -> Vec<(String, bool)> {
    let commands = bed.conversation.chat_desktop().commands.into_iter();
    commands
        .map(|command| (command.name, command.is_skill))
        .collect()
}

#[test]
fn the_menu_has_the_apps_commands_and_the_skills_there_are() {
    let own = [("compact".to_owned(), false), ("review".to_owned(), false)];
    let mut bed = Bed::open();
    assert_eq!(offered(&bed), own);
    assert_eq!(bed.times_asked_for_skills(), 1);
    let before = bed.conversation.desktop_revision();
    bed.has_skills(&["tidy", "compact"]);
    assert!(bed.conversation.desktop_revision() > before);
    let with = |skill: &str| own.iter().cloned().chain([(skill.to_owned(), true)]);
    assert_eq!(offered(&bed), with("tidy").collect::<Vec<_>>());
    // Another one was written meanwhile.
    bed.note("skills/changed", json!({}));
    assert_eq!(offered(&bed), with("tidy").collect::<Vec<_>>());
    bed.has_skills(&["deck"]);
    assert_eq!(offered(&bed), with("deck").collect::<Vec<_>>());
    // They are the folder's, and asked for again wherever the conversation opens.
    bed.come_back("idle", json!([]));
    assert_eq!(bed.times_asked_for_skills(), 1);
}

#[test]
fn a_skill_goes_along_with_the_message_that_names_it() {
    let mut bed = Bed::open();
    bed.has_skills(&["tidy"]);
    let part = json!({ "type": "skill", "name": "tidy", "path": skill_path("tidy") });
    let text = |words: &str| json!({ "type": "text", "text": words });
    bed.send("/tidy the form");
    let asked = bed.answer("turn/start", started(TURN));
    assert_eq!(asked["input"], json!([part, text("the form")]));
    bed.turn_started(MAIN, TURN);
    bed.whole(MAIN, TURN, &person("item-0000000000000001", &asked));
    // The model gets nothing of one in the middle of a turn, whoever wants it told now.
    say(&mut bed, "/tidy", "nextStep");
    bed.press(json!({ "kind": "tellNow" }));
    assert!(bed.has_nothing_to_send());
    assert_eq!(bed.queue(), [("/tidy".to_owned(), false)]);
    bed.turn_ended(MAIN, TURN, "completed");
    let asked = bed.answer("turn/start", started(NEXT));
    assert_eq!(asked["input"], json!([part]));
    bed.turn_started(MAIN, NEXT);
    bed.whole(MAIN, NEXT, &person("item-0000000000000002", &asked));
    let seen = ["user /tidy the form", "end done", "user /tidy"];
    assert_eq!(bed.kinds(), seen);
    assert!(bed.queue().is_empty());
}

/// The server would say nothing of one it does not have.
#[test]
fn whatever_else_begins_with_a_slash_is_words() {
    let mut bed = Bed::open();
    bed.has_skills(&["tidy"]);
    bed.note("skills/changed", json!({}));
    bed.has_skills(&[]);
    for said in ["/tidy the form", "/compact the notes", "/home/me/app is it"] {
        bed.send(said);
        let (_, asked) = bed.asked("turn/start");
        assert_eq!(asked["input"], json!([{ "type": "text", "text": said }]));
        bed = Bed::open();
    }
}

/// With a picture `/compact` is a question about that.
#[test]
fn with_pictures_a_command_is_words() {
    let mut bed = Bed::open();
    bed.send_with_image("/compact", "img-1");
    bed.store_images();
    let (_, asked) = bed.asked("turn/start");
    assert_eq!(asked["input"][1]["text"], "/compact");
    assert!(!bed.is_asked(SETTINGS));
}
