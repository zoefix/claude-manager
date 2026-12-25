//! The plan a conversation comes to: the person is asked about it, and what they say goes as the
//! official app would send it.

mod codex_bed;

use cm_chat::codex::{CodexFact, CodexStart};
use cm_chat::conversation::{
    CommandOutcome, CommandRefused, HistoryBoundary, ItemText, PersonMessages,
};
use cm_chat_proto::{
    CardAnswer, CardAsk, CardState, ChatCommandResult, ConversationState, ItemBody, ItemTextQuery,
    PermissionModeId, PlanDecision, ViewerKind, notice,
};
use codex_bed::past::{over, said, turn};
use codex_bed::{Bed, MAIN, START_MS, config, opened, page, person, words};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const TURN: &str = "turn-0000000000000001";
const NEXT: &str = "turn-0000000000000002";
const PLAN: &str = "plan-000000000000001";
const STEPS: &str = "1. Write it\n2. Read it back";
/// The official app's yes.
const YES: &str = "Implement the plan.";
const ENDED: Option<i64> = Some(START_MS / 1000 - 50);

fn started(turn: &str) -> Value {
    json!({ "turn": { "id": turn, "status": "inProgress", "items": [] } })
}

fn plan(id: &str, text: &str) -> Value {
    json!({ "type": "plan", "id": id, "text": text })
}

fn choose(bed: &mut Bed, mode: &str) {
    let outcome = bed.act(json!({ "kind": "setMode", "mode": mode }));
    assert!(outcome.is_ok(), "{outcome:?}");
}

fn mode(bed: &Bed) -> Option<PermissionModeId> {
    bed.viewer().controls.expect("controls").mode
}

/// A turn that plans, and has the plan already.
fn planning_to(text: &str) -> Bed {
    let mut bed = Bed::open();
    choose(&mut bed, "plan");
    bed.runs("plan it", TURN);
    bed.whole(MAIN, TURN, &plan(PLAN, text));
    bed
}

fn planning() -> Bed {
    planning_to(STEPS)
}

/// The plan is there, and its card waits.
fn planned() -> Bed {
    let mut bed = planning();
    bed.turn_ended(MAIN, TURN, "completed");
    assert_asks(&bed);
    bed
}

fn assert_asks(bed: &Bed) {
    assert_eq!(bed.card_states(), [CardState::Pending]);
    assert_eq!(bed.state(), ConversationState::NeedsPlanReview);
    assert!(bed.queue().is_empty());
}

fn approve(then: &str) -> Value {
    json!({ "kind": "approve", "then": then })
}

fn keep_planning(note: &str) -> Value {
    json!({ "kind": "keepPlanning", "note": note })
}

fn answering(decision: &Value) -> Value {
    let answer = json!({ "kind": "plan", "decision": decision });
    json!({ "kind": "answer", "card": PLAN, "answer": answer })
}

fn answer(bed: &mut Bed, decision: &Value) -> CommandOutcome {
    bed.act(answering(decision))
}

fn say(bed: &mut Bed, decision: &Value) {
    let outcome = answer(bed, decision);
    let is_done = matches!(outcome, Ok(ChatCommandResult::Done));
    assert!(is_done, "{outcome:?}");
}

/// The turn of the plan as the history has it.
fn past_plan() -> Value {
    let message = format!("item-of-{TURN}-0000");
    let items = json!([said(&message, "key-2", "plan it"), over(plan(PLAN, STEPS)),]);
    turn(TURN, "completed", ENDED, items)
}

/// The conversation is taken up over a new connection, with `turns` of its history, the newest
/// first.
fn come_back(bed: &mut Bed, is_planning: bool, status: &str, turns: Value) {
    bed.connect();
    let mut answer = opened(MAIN, status, Some(turns));
    let way = if is_planning { "plan" } else { "default" };
    let settings = json!({ "model": "gpt-5.5", "reasoning_effort": null });
    answer["collaborationMode"] = json!({ "mode": way, "settings": settings });
    bed.answer("thread/resume", answer);
    bed.answer("thread/backgroundTerminals/list", page(json!([])));
    bed.answer("thread/list", page(json!([])));
}

/// The same, by the next engine.
fn taken_up(is_planning: bool, turns: Value) -> Bed {
    let start = CodexStart::Resume {
        thread: MAIN.to_owned(),
    };
    let mut bed = Bed::with(config(start, PersonMessages::AfterTurn));
    come_back(&mut bed, is_planning, "idle", turns);
    bed
}

/// The turn a viewer goes back to before by the yes.
fn turn_of_the_yes(bed: &Bed) -> Option<String> {
    let items = bed.items();
    let mut yes = items.iter().filter_map(|item| match &item.body {
        ItemBody::Notice { code, params } if code == notice::PLAN_GO_AHEAD => Some(params),
        _ => None,
    });
    yes.next().expect("a yes").get(notice::REF).cloned()
}

#[test]
fn a_plan_is_asked_about_once_its_turn_is_over() {
    let mut bed = Bed::open();
    choose(&mut bed, "plan");
    bed.send("plan it");
    let asked = bed.answer("turn/start", started(TURN));
    assert_eq!(asked["collaborationMode"]["mode"], "plan");
    assert_eq!(asked["sandboxPolicy"], json!({ "type": "readOnly" }));
    bed.turn_started(MAIN, TURN);
    bed.whole(MAIN, TURN, &person("item-0000000000000001", &asked));
    bed.whole(MAIN, TURN, &plan(PLAN, STEPS));
    assert_eq!(bed.kinds(), ["user plan it", &format!("says {STEPS}")]);
    assert_eq!(bed.state(), ConversationState::Replying);

    bed.turn_ended(MAIN, TURN, "completed");
    assert_eq!(bed.kinds(), ["user plan it", "card waits", "end done"]);
    assert_eq!(bed.state(), ConversationState::NeedsPlanReview);
    let (id, card) = bed.cards().remove(0);
    assert_eq!(id, PLAN);
    let asked = CardAsk::PlanReview {
        plan: STEPS.to_owned(),
        plan_total: None,
        then: vec![PermissionModeId::AcceptEdits, PermissionModeId::Default],
    };
    assert_eq!(card.ask, asked);
}

#[test]
fn a_yes_goes_in_the_mode_it_names_and_is_shown_in_the_apps_own_words() {
    let may_write = json!({ "type": "workspaceWrite", "networkAccess": false });
    for (then, chosen, sandbox) in [
        ("acceptEdits", PermissionModeId::AcceptEdits, may_write),
        (
            "default",
            PermissionModeId::Default,
            json!({ "type": "readOnly" }),
        ),
    ] {
        let mut bed = planned();
        say(&mut bed, &approve(then));
        assert_eq!(bed.state(), ConversationState::Replying);
        let asked = bed.answer("turn/start", started(NEXT));
        assert_eq!(asked["input"], json!([{ "type": "text", "text": YES }]));
        assert_eq!(asked["collaborationMode"]["mode"], "default");
        assert_eq!(asked["sandboxPolicy"], sandbox);
        bed.turn_started(MAIN, NEXT);
        bed.whole(MAIN, NEXT, &person("item-0000000000000002", &asked));
        bed.whole(MAIN, NEXT, &words("msg_0000000000000002", "Written"));
        bed.turn_ended(MAIN, NEXT, "completed");

        let shown = [
            "user plan it",
            "card answered",
            "end done",
            "notice codex_plan_go_ahead",
            "says Written",
            "end done",
        ];
        assert_eq!(bed.kinds(), shown);
        let row = bed.items().remove(3);
        assert_eq!(row.fallback.as_deref(), Some("照这份计划做"));
        assert!(!format!("{:?}", bed.items()).contains(YES));
        let decision = PlanDecision::Approve { then: chosen };
        let is_so = |state: &CardState| match state {
            CardState::Answered { answer, by, .. } => {
                let expected = CardAnswer::Plan {
                    decision: decision.clone(),
                };
                *answer == expected && *by == ViewerKind::Desktop
            }
            _ => false,
        };
        assert!(is_so(&bed.card_states()[0]), "{:?}", bed.card_states());
        assert_eq!(mode(&bed), Some(chosen));
        assert_eq!(bed.state(), ConversationState::Idle);
        let again = answer(&mut bed, &approve(then));
        let is_told = matches!(again, Ok(ChatCommandResult::AlreadyAnswered { .. }));
        assert!(is_told, "{again:?}");
        assert!(!bed.is_asked("turn/start"));
    }
}

/// Ways a yes that went comes to nothing.
#[derive(Debug, Clone, Copy)]
enum Lost {
    Refused,
    StoppedRightAway,
    TurnedAway,
    NeverBegan,
}

fn lose(bed: &mut Bed, how: Lost) {
    match how {
        Lost::Refused => {
            bed.refuse("turn/start", "no");
        }
        Lost::StoppedRightAway => {
            bed.answer("turn/start", started(NEXT));
            bed.stop();
            bed.answer("turn/interrupt", json!({}));
            bed.turn_started(MAIN, NEXT);
            bed.answer("turn/interrupt", json!({}));
            bed.turn_ended(MAIN, NEXT, "interrupted");
        }
        Lost::TurnedAway => {
            bed.answer("turn/start", started(NEXT));
            bed.turn_started(MAIN, NEXT);
            let run = json!({
                "id": "user-prompt-submit:0:/etc/codex/requirements.toml",
                "eventName": "userPromptSubmit",
                "status": "blocked",
                "entries": [{ "kind": "feedback", "text": "Not here, please." }],
            });
            bed.note(
                "hook/completed",
                json!({ "threadId": MAIN, "turnId": NEXT, "run": run }),
            );
            bed.turn_ended(MAIN, NEXT, "completed");
        }
        Lost::NeverBegan => {
            come_back(bed, true, "idle", json!([past_plan()]));
            assert_eq!(bed.state(), ConversationState::Replying);
            bed.wait(10_000);
        }
    }
}

#[test]
fn a_yes_that_does_not_get_through_is_asked_for_again() {
    for how in [
        Lost::Refused,
        Lost::StoppedRightAway,
        Lost::TurnedAway,
        Lost::NeverBegan,
    ] {
        let mut bed = planned();
        say(&mut bed, &approve("acceptEdits"));
        assert_eq!(mode(&bed), Some(PermissionModeId::AcceptEdits));
        lose(&mut bed, how);
        assert_asks(&bed);
        assert_eq!(mode(&bed), Some(PermissionModeId::Plan), "{how:?}");
        bed.wait(60_000);
        assert!(!bed.is_asked("turn/start"), "{how:?}");

        say(&mut bed, &approve("default"));
        let (_, asked) = bed.asked("turn/start");
        assert_eq!(asked["input"][0]["text"], YES);
        assert_eq!(asked["collaborationMode"]["mode"], "default");
    }
}

#[test]
fn a_mode_chosen_while_a_yes_is_on_its_way_stays_when_that_comes_back() {
    let mut bed = planned();
    say(&mut bed, &approve("acceptEdits"));
    choose(&mut bed, "default");
    bed.refuse("turn/start", "no");
    assert_asks(&bed);
    assert_eq!(mode(&bed), Some(PermissionModeId::Default));
}

/// The connection is lost with the yes on its way, and the server has it.
#[test]
fn a_yes_the_server_has_is_not_said_again() {
    let mut bed = planned();
    say(&mut bed, &approve("acceptEdits"));
    let (_, asked) = bed.asked("turn/start");
    let yes = over(person("item-0000000000000002", &asked));
    let work = turn(NEXT, "inProgress", None, json!([yes]));
    come_back(&mut bed, false, "active", json!([work, past_plan()]));
    let shown = [
        "user plan it",
        "card answered",
        "end done",
        "notice codex_plan_go_ahead",
    ];
    assert_eq!(bed.kinds(), shown);
    assert_eq!(bed.state(), ConversationState::Replying);
    bed.wait(60_000);
    assert!(bed.queue().is_empty() && !bed.is_asked("turn/start"));
}

/// The person went back to before it, say, in another app.
#[test]
fn a_plan_whose_yes_is_gone_from_the_history_is_asked_about_again() {
    let mut bed = planned();
    say(&mut bed, &approve("acceptEdits"));
    let asked = bed.answer("turn/start", started(NEXT));
    bed.turn_started(MAIN, NEXT);
    bed.whole(MAIN, NEXT, &person("item-0000000000000002", &asked));
    bed.turn_ended(MAIN, NEXT, "completed");
    assert_eq!(bed.state(), ConversationState::Idle);

    come_back(&mut bed, true, "idle", json!([past_plan()]));
    assert_eq!(bed.card_states(), [CardState::Pending]);
    assert_eq!(bed.state(), ConversationState::NeedsPlanReview);
    say(&mut bed, &approve("default"));
    assert!(bed.is_asked("turn/start"));
}

/// Only what the person writes themselves waits, or is kept for the next engine.
#[test]
fn a_yes_is_no_message_that_waits() {
    let mut bed = planned();
    say(&mut bed, &approve("acceptEdits"));
    let has_nothing = |bed: &Bed| {
        let conversation = &bed.conversation;
        conversation.waiting().is_empty() && conversation.untaken().is_empty()
    };
    assert!(bed.queue().is_empty() && has_nothing(&bed));
    bed.answer("turn/start", started(NEXT));
    assert!(bed.queue().is_empty() && has_nothing(&bed));

    bed.fact(CodexFact::RelayExited);
    assert_eq!(bed.kinds(), ["user plan it", "card answered", "end done"]);
    assert!(has_nothing(&bed));
}

#[test]
fn words_to_a_plan_go_as_a_message_and_it_goes_on_planning() {
    let mut bed = planned();
    // Chosen beside the card, it is not what these words ask for.
    choose(&mut bed, "acceptEdits");
    say(&mut bed, &keep_planning("  Make it blue "));
    let asked = bed.answer("turn/start", started(NEXT));
    let input = json!([{ "type": "text", "text": "Make it blue" }]);
    assert_eq!(asked["input"], input);
    assert_eq!(asked["collaborationMode"]["mode"], "plan");
    assert_eq!(asked["sandboxPolicy"], json!({ "type": "readOnly" }));
    bed.turn_started(MAIN, NEXT);
    bed.whole(MAIN, NEXT, &person("item-0000000000000002", &asked));
    let shown = [
        "user plan it",
        &format!("says {STEPS}"),
        "end done",
        "user Make it blue",
    ];
    assert_eq!(bed.kinds(), shown);
    assert_eq!(bed.state(), ConversationState::Replying);
}

#[test]
fn words_that_do_not_get_through_leave_the_card() {
    let mut bed = planned();
    say(&mut bed, &keep_planning("Make it blue"));
    bed.refuse("turn/start", "no");
    assert_eq!(bed.card_states(), [CardState::Pending]);
    assert_eq!(bed.queue(), [("Make it blue".to_owned(), true)]);
}

#[test]
fn a_card_put_away_without_a_word_stays_away() {
    let mut bed = planned();
    say(&mut bed, &keep_planning(""));
    let shown = ["user plan it", &format!("says {STEPS}"), "end done"];
    assert_eq!(bed.kinds(), shown);
    assert_eq!(bed.state(), ConversationState::Idle);
    assert_eq!(mode(&bed), Some(PermissionModeId::Plan));
    assert!(bed.has_nothing_to_send());
    come_back(&mut bed, true, "idle", json!([past_plan()]));
    assert_eq!(bed.kinds(), shown);
}

#[test]
fn whatever_comes_next_ends_the_card() {
    for is_ours in [true, false] {
        let mut bed = planned();
        let next = if is_ours {
            bed.send("something else");
            assert_eq!(bed.card_states(), [CardState::Pending]);
            let asked = bed.answer("turn/start", started(NEXT));
            person("item-0000000000000002", &asked)
        } else {
            said("item-0000000000000002", "theirs", "something else")
        };
        bed.turn_started(MAIN, NEXT);
        bed.whole(MAIN, NEXT, &next);
        let shown = [
            "user plan it",
            &format!("says {STEPS}"),
            "end done",
            "user something else",
        ];
        assert_eq!(bed.kinds(), shown);
        let late = answer(&mut bed, &approve("default"));
        assert!(matches!(late, Err(CommandRefused::NoCard)), "{late:?}");
    }
}

/// The history does not say who it was, or in which mode the work went on.
#[test]
fn a_yes_said_elsewhere_is_one_here_too() {
    let mut bed = planned();
    bed.turn_started(MAIN, NEXT);
    let theirs = said("item-0000000000000002", "theirs", YES);
    bed.whole(MAIN, NEXT, &theirs);
    let shown = [
        "user plan it",
        "card answered",
        "end done",
        "notice codex_plan_go_ahead",
    ];
    assert_eq!(bed.kinds(), shown);
    let CardState::Answered {
        answer, by, viewer, ..
    } = bed.card_states().remove(0)
    else {
        panic!("not answered: {:?}", bed.card_states());
    };
    let then = PermissionModeId::Unknown;
    let decision = PlanDecision::Approve { then };
    assert_eq!(answer, CardAnswer::Plan { decision });
    assert_eq!((by, viewer), (ViewerKind::Unknown, None));

    let work = turn(NEXT, "completed", ENDED, json!([theirs]));
    let past = taken_up(false, json!([work, past_plan()]));
    let mut kinds = past.kinds();
    assert_eq!(kinds.pop().as_deref(), Some("end done"));
    assert_eq!(kinds, shown);
}

/// Whether its card was put away, or the conversation did not plan any more when it was opened.
#[test]
fn a_yes_to_a_plan_nobody_was_asked_about_is_shown_too() {
    let mut put_away = planned();
    say(&mut put_away, &keep_planning(""));
    for mut bed in [put_away, taken_up(false, json!([past_plan()]))] {
        assert!(bed.cards().is_empty());
        bed.turn_started(MAIN, NEXT);
        let theirs = said("item-0000000000000002", "theirs", YES);
        bed.whole(MAIN, NEXT, &theirs);
        let shown = [
            "user plan it",
            "card answered",
            "end done",
            "notice codex_plan_go_ahead",
        ];
        assert_eq!(bed.kinds(), shown);
    }
}

/// Going back to the plan is going back to before that turn, whoever read the yes.
#[test]
fn a_yes_names_the_turn_it_opened() {
    let mut bed = planned();
    say(&mut bed, &approve("acceptEdits"));
    let asked = bed.answer("turn/start", started(NEXT));
    bed.turn_started(MAIN, NEXT);
    let yes = person("item-0000000000000002", &asked);
    bed.begins(MAIN, NEXT, yes.clone());
    assert_eq!(turn_of_the_yes(&bed).as_deref(), Some(NEXT));
    bed.ends(MAIN, NEXT, yes.clone());
    bed.turn_ended(MAIN, NEXT, "completed");

    let work = turn(NEXT, "completed", ENDED, json!([over(yes)]));
    let turns = json!([work, past_plan()]);
    come_back(&mut bed, false, "idle", turns.clone());
    for bed in [bed, taken_up(false, turns)] {
        assert_eq!(turn_of_the_yes(&bed).as_deref(), Some(NEXT));
        let kept = bed.conversation.reference_of("item-0000000000000002");
        assert_eq!(kept, Some(NEXT));
    }
}

#[test]
fn a_yes_put_into_a_turn_that_ran_opened_none() {
    let mut bed = planned();
    bed.turn_started(MAIN, NEXT);
    let first = said("item-0000000000000002", "theirs", "go on");
    bed.whole(MAIN, NEXT, &first);
    let yes = said("item-0000000000000003", "theirs too", YES);
    bed.whole(MAIN, NEXT, &yes);
    assert_eq!(turn_of_the_yes(&bed), None);
}

/// The yes is the oldest thing the person said that memory holds.
#[test]
fn what_is_older_than_a_yes_comes_before_the_turn_it_opened() {
    let yes = said("item-0000000000000002", "theirs", YES);
    let long = "word ".repeat(20_000);
    let done = over(words("msg_0000000000000002", &long));
    let work = turn(NEXT, "completed", ENDED, json!([yes, done]));
    let start = CodexStart::Resume {
        thread: MAIN.to_owned(),
    };
    let mut bed = Bed::with(config(start, PersonMessages::AfterTurn));
    bed.connect();
    let mut answer = opened(MAIN, "idle", Some(json!([work])));
    answer["initialTurnsPage"]["nextCursor"] = json!("older");
    bed.answer("thread/resume", answer);
    let before = HistoryBoundary::Before {
        item: "item-0000000000000002".to_owned(),
        reference: NEXT.to_owned(),
    };
    assert_eq!(bed.conversation.history_boundary(), before);

    // Its whole answer is looked for in that turn, once memory let go of it.
    assert!(bed.conversation.drop_full_texts() > 0);
    let query = ItemTextQuery {
        chat: bed.conversation.chat().clone(),
        item: "msg_0000000000000002".to_owned(),
        offset: 0,
    };
    let Some(ItemText::InRecord(let_go)) = bed.conversation.find_item_text(&query) else {
        panic!("memory still has it");
    };
    assert_eq!(let_go.after.as_deref(), Some(NEXT));
}

#[test]
fn nobody_is_asked_about_a_plan_a_message_goes_on_from() {
    let mut bed = planning();
    bed.send("and test it");
    bed.turn_ended(MAIN, TURN, "completed");
    let (_, asked) = bed.asked("turn/start");
    assert_eq!(asked["input"][0]["text"], "and test it");
    assert_eq!(asked["collaborationMode"]["mode"], "plan");
    assert!(bed.cards().is_empty());
}

#[test]
fn a_plan_that_did_not_go_through_or_come_whole_is_only_said() {
    for status in ["interrupted", "failed"] {
        let mut bed = planning();
        bed.turn_ended(MAIN, TURN, status);
        assert!(bed.cards().is_empty(), "{status}");
    }
    let mut bed = Bed::open();
    choose(&mut bed, "plan");
    bed.runs("plan it", TURN);
    let mut item = over(plan(PLAN, STEPS));
    item["startedAtMs"] = json!(bed.now);
    bed.hear(json!({
        "method": "item/completed",
        "params": { "threadId": MAIN, "turnId": TURN, "item": item },
        "_cut": [{ "at": "/params/item/text", "total": 3_000_000 }],
    }));
    bed.turn_ended(MAIN, TURN, "completed");
    assert!(bed.cards().is_empty());
    assert_eq!(bed.state(), ConversationState::Idle);
}

#[test]
fn only_the_last_plan_of_a_turn_is_asked_about() {
    let mut bed = planning();
    let better = plan("plan-000000000000002", "1. Write it in blue");
    bed.whole(MAIN, TURN, &better);
    bed.turn_ended(MAIN, TURN, "completed");
    let shown = [
        "user plan it",
        &format!("says {STEPS}"),
        "card waits",
        "end done",
    ];
    assert_eq!(bed.kinds(), shown);
}

/// A report of a sub-session, say: it would have the model go on before anybody said how.
#[test]
fn the_daemons_own_messages_wait_for_the_persons_answer() {
    for is_early in [true, false] {
        let mut bed = planning();
        if is_early {
            bed.next_step("a report");
            bed.refuse("turn/steer", "no active turn to steer");
        }
        bed.turn_ended(MAIN, TURN, "completed");
        if !is_early {
            bed.next_step("a report");
        }
        assert_eq!(bed.card_states(), [CardState::Pending]);
        bed.wait(60_000);
        assert!(bed.has_nothing_to_send());

        say(&mut bed, &approve("acceptEdits"));
        let asked = bed.answer("turn/start", started(NEXT));
        assert_eq!(asked["input"][0]["text"], YES);
        bed.turn_started(MAIN, NEXT);
        bed.whole(MAIN, NEXT, &person("item-0000000000000002", &asked));
        bed.whole(MAIN, NEXT, &words("msg_0000000000000002", "On it"));
        let (_, asked) = bed.asked("turn/steer");
        assert_eq!(asked["input"][0]["text"], "a report");
    }
}

#[test]
fn only_an_answer_the_card_offers_is_taken() {
    let mut bed = planned();
    let allow = json!({ "kind": "permission", "decision": "allow" });
    for action in [
        answering(&approve("plan")),
        answering(&approve("auto")),
        json!({ "kind": "answer", "card": PLAN, "answer": allow }),
    ] {
        let outcome = bed.act(action);
        let is_refused = matches!(outcome, Err(CommandRefused::AnswerMismatch));
        assert!(is_refused, "{outcome:?}");
    }
    bed.hear(json!({ "type": "closed" }));
    let outcome = answer(&mut bed, &approve("default"));
    let is_refused = matches!(outcome, Err(CommandRefused::NotReady));
    assert!(is_refused, "{outcome:?}");
    assert_asks(&bed);
    assert_eq!(mode(&bed), Some(PermissionModeId::Plan));
    assert!(!bed.is_asked("turn/start"));
}

#[test]
fn a_phone_says_yes_to_a_plan_it_can_show_whole() {
    let mut bed = planned();
    let outcome = bed.act_on_the_phone(answering(&approve("default")));
    let is_done = matches!(outcome, Ok(ChatCommandResult::Done));
    assert!(is_done, "{outcome:?}");
    assert!(bed.is_asked("turn/start"));

    let mut bed = planning_to(&"Write it, line by line.\n".repeat(4_000));
    bed.turn_ended(MAIN, TURN, "completed");
    let outcome = bed.act_on_the_phone(answering(&approve("default")));
    let is_refused = matches!(outcome, Err(CommandRefused::DesktopOnly));
    assert!(is_refused, "{outcome:?}");
    assert_asks(&bed);
}

#[test]
fn the_next_engine_asks_again_while_the_conversation_plans() {
    let bed = taken_up(true, json!([past_plan()]));
    assert_asks(&bed);
    assert_eq!(bed.kinds(), ["user plan it", "card waits", "end done"]);
    let bed = taken_up(false, json!([past_plan()]));
    assert!(bed.cards().is_empty());

    // Something was said since; a turn stopped right away said nothing.
    let more = json!([said("item-0000000000000002", "key-3", "and then?")]);
    let more = turn(NEXT, "completed", ENDED, more);
    let bed = taken_up(true, json!([more, past_plan()]));
    assert!(bed.cards().is_empty());
    let nothing = turn(NEXT, "interrupted", ENDED, json!([]));
    let bed = taken_up(true, json!([nothing, past_plan()]));
    assert_eq!(bed.card_states(), [CardState::Pending]);
}

/// A copy of what came before the yes does not plan by itself: whoever takes it up has it do so.
#[test]
fn a_copy_that_is_to_plan_asks_about_the_plan_it_ends_with() {
    let copy_in = |mode: PermissionModeId| {
        let start = CodexStart::Resume {
            thread: MAIN.to_owned(),
        };
        let mut config = config(start, PersonMessages::AfterTurn);
        config.mode = Some(mode);
        let mut bed = Bed::with(config);
        come_back(&mut bed, false, "idle", json!([past_plan()]));
        bed
    };
    assert!(copy_in(PermissionModeId::AcceptEdits).cards().is_empty());
    let mut bed = copy_in(PermissionModeId::Plan);
    assert_asks(&bed);
    say(&mut bed, &approve("acceptEdits"));
    let yes = bed.answer("turn/start", started(NEXT));
    assert_eq!(yes["input"][0]["text"], YES);
    assert_eq!(yes["sandboxPolicy"]["type"], "workspaceWrite");
}

/// A connection that breaks tells nothing of the plan: the card is still there after it.
#[test]
fn the_card_outlives_the_connection() {
    let mut bed = planned();
    come_back(&mut bed, true, "idle", json!([past_plan()]));
    assert_asks(&bed);

    // The turn's end was not heard.
    let mut bed = planning();
    come_back(&mut bed, true, "idle", json!([past_plan()]));
    assert_asks(&bed);
    assert_eq!(bed.kinds(), ["user plan it", "card waits", "end done"]);
    say(&mut bed, &approve("acceptEdits"));
    assert!(bed.is_asked("turn/start"));
}

#[test]
fn the_end_of_the_conversation_leaves_the_plan_as_it_was_said() {
    let mut bed = planned();
    bed.fact(CodexFact::Closing);
    assert!(bed.is_closed);
    bed.fact(CodexFact::RelayExited);
    let shown = ["user plan it", &format!("says {STEPS}"), "end done"];
    assert_eq!(bed.kinds(), shown);
    assert_eq!(bed.state(), ConversationState::Finished);
}
