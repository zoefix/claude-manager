//! What a Codex conversation asks the person, and what the server hears of the answer.

mod codex_bed;

use cm_chat::conversation::CommandRefused;
use cm_chat_proto::{
    Capability, CardAsk, CardState, ChatCommandResult, ConversationState, ItemBody, ViewerKind,
};
use codex_bed::{Bed, MAIN, SUB, asks_to_run, command, names_the_subagent};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const TURN: &str = "turn-0000000000000001";

/// A command that waits for a yes, with a rule the person may accept for good.
fn asks_with_a_rule(request: u32) -> Value {
    let mut asked = asks_to_run(request, MAIN, TURN, "c1");
    let rule = json!(["rm", "-rf", "built"]);
    asked["params"]["proposedExecpolicyAmendment"] = rule.clone();
    asked["params"]["availableDecisions"] = json!([
        "accept",
        { "acceptWithExecpolicyAmendment": { "execpolicy_amendment": rule } },
        "cancel",
    ]);
    asked
}

fn asks_for_a_tool(request: u32) -> Value {
    json!({
        "id": request,
        "method": "mcpServer/elicitation/request",
        "params": {
            "threadId": MAIN,
            "turnId": TURN,
            "serverName": "notes",
            "environmentId": null,
            "mode": "form",
            "_meta": {
                "codex_approval_kind": "mcp_tool_call",
                "persist": ["session", "always"],
                "tool_name": "save",
                "tool_description": "Saves one note.",
                "tool_params": { "name": "list" },
            },
            "message": "Allow the notes MCP server to run tool \"save\"?",
            "requestedSchema": { "type": "object", "properties": {} },
        },
    })
}

fn asks_a_question(request: u32, is_secret: bool) -> Value {
    json!({
        "id": request,
        "method": "item/tool/requestUserInput",
        "params": {
            "threadId": MAIN,
            "turnId": TURN,
            "itemId": "q1",
            "questions": [{
                "id": "colour",
                "header": "Colour",
                "question": "Which colour?",
                "isOther": true,
                "isSecret": is_secret,
                "options": [
                    { "label": "Red", "description": "Warm" },
                    { "label": "Blue", "description": "Cool" },
                ],
            }],
            "isBlocking": true,
            "autoResolutionMs": null,
        },
    })
}

/// A turn that runs, with a command that waits.
fn working() -> Bed {
    let mut bed = Bed::open();
    bed.runs("go", TURN);
    bed.begins(MAIN, TURN, command("c1", "inProgress"));
    bed
}

fn answer(bed: &mut Bed, card: usize, answer: &Value) -> Vec<Value> {
    let (id, _) = bed.cards().remove(card);
    let outcome = bed.act(json!({ "kind": "answer", "card": id, "answer": answer }));
    assert!(
        matches!(outcome, Ok(ChatCommandResult::Done)),
        "{outcome:?}"
    );
    bed.other_lines()
}

fn permission(decision: &str) -> Value {
    json!({ "kind": "permission", "decision": decision })
}

#[test]
fn a_command_is_asked_about_and_the_server_hears_the_answer() {
    let rule = json!(["rm", "-rf", "built"]);
    let always = json!({ "acceptWithExecpolicyAmendment": { "execpolicy_amendment": rule } });
    let with_the_rule = json!({ "kind": "permission", "decision": "allow", "option": 0 });
    for (said, heard) in [
        (permission("allow"), json!("accept")),
        (with_the_rule, always),
        (permission("deny"), json!("decline")),
    ] {
        let mut bed = working();
        bed.hear(asks_with_a_rule(3));
        assert_eq!(bed.state(), ConversationState::NeedsApproval);
        let lines = answer(&mut bed, 0, &said);
        assert_eq!(lines, [json!({ "id": 3, "result": { "decision": heard } })]);
        assert!(matches!(
            bed.card_states()[..],
            [CardState::Answered { .. }]
        ));
        assert_eq!(bed.state(), ConversationState::Replying);
        // The server tells everybody, whoever answered.
        bed.note(
            "serverRequest/resolved",
            json!({ "threadId": MAIN, "requestId": 3 }),
        );
        assert!(matches!(
            bed.card_states()[..],
            [CardState::Answered { .. }]
        ));
        let (id, _) = bed.cards().remove(0);
        let again = json!({ "kind": "answer", "card": id, "answer": permission("allow") });
        let outcome = bed.act(again);
        assert!(matches!(
            outcome,
            Ok(ChatCommandResult::AlreadyAnswered { .. })
        ));
        assert!(bed.has_nothing_to_send());
    }
}

#[test]
fn why_not_is_told_to_the_model_too() {
    let mut bed = working();
    bed.hear(asks_with_a_rule(3));
    let no = json!({ "kind": "permission", "decision": "deny", "note": "Keep that folder." });
    let lines = answer(&mut bed, 0, &no);
    assert_eq!(
        lines,
        [json!({ "id": 3, "result": { "decision": "decline" } })]
    );
    let (_, steer) = bed.asked("turn/steer");
    assert_eq!(steer["expectedTurnId"], TURN);
    let words = json!([{ "type": "text", "text": "Keep that folder." }]);
    assert_eq!(steer["input"], words);
}

/// A command the sandbox stopped is asked about once more, under the same item.
#[test]
fn a_second_question_about_one_command_is_a_card_of_its_own() {
    let mut bed = working();
    bed.hear(asks_with_a_rule(3));
    let mut second = asks_with_a_rule(4);
    second["params"]["approvalId"] = json!("sandbox-retry:0001");
    second["params"]["reason"] = json!("command failed; retry without sandbox?");
    bed.hear(second);
    assert_eq!(bed.card_states(), [CardState::Pending, CardState::Pending]);
    let lines = answer(&mut bed, 1, &permission("allow"));
    assert_eq!(lines[0]["id"], 4);
    assert_eq!(bed.state(), ConversationState::NeedsApproval);
    let lines = answer(&mut bed, 0, &permission("deny"));
    assert_eq!(lines[0]["id"], 3);
    assert_eq!(bed.state(), ConversationState::Replying);
}

#[test]
fn a_card_that_was_answered_elsewhere_or_whose_turn_is_over_is_withdrawn() {
    let mut bed = working();
    bed.hear(asks_with_a_rule(3));
    bed.note(
        "serverRequest/resolved",
        json!({ "threadId": MAIN, "requestId": 3 }),
    );
    assert_eq!(bed.card_states(), [CardState::Cancelled]);
    bed.hear(asks_with_a_rule(4));
    bed.stop();
    bed.answer("turn/interrupt", json!({}));
    bed.turn_ended(MAIN, TURN, "interrupted");
    assert_eq!(
        bed.card_states(),
        [CardState::Cancelled, CardState::Cancelled]
    );
    let (id, _) = bed.cards().remove(1);
    let late = json!({ "kind": "answer", "card": id, "answer": permission("allow") });
    let outcome = bed.act(late);
    assert!(matches!(
        outcome,
        Ok(ChatCommandResult::AlreadyAnswered { .. })
    ));
    assert!(bed.has_nothing_to_send() || !bed.is_asked("turn/steer"));
}

#[test]
fn a_change_to_files_is_shown_with_what_it_changes() {
    let mut bed = Bed::open();
    bed.runs("go", TURN);
    let change = json!({
        "type": "fileChange",
        "id": "f1",
        "status": "inProgress",
        "changes": [{
            "path": "/work/hello.txt",
            "kind": { "type": "update", "move_path": null },
            "diff": "@@ -1 +1 @@\n-hello\n+hello there\n",
        }],
    });
    bed.begins(MAIN, TURN, change);
    bed.hear(json!({
        "id": 5,
        "method": "item/fileChange/requestApproval",
        "params": {
            "threadId": MAIN, "turnId": TURN, "itemId": "f1", "reason": null, "grantRoot": null,
        },
    }));
    let desktop = bed.conversation.chat_desktop();
    let input = serde_json::to_string(&desktop.cards[0].input).expect("an input");
    assert!(input.contains("hello there"), "{input}");
    let lines = answer(&mut bed, 0, &permission("allow"));
    assert_eq!(
        lines,
        [json!({ "id": 5, "result": { "decision": "accept" } })]
    );
}

/// The server tells a change piece by piece while the model writes it.
#[test]
fn a_change_the_relay_cut_is_for_the_desktop_only() {
    for is_cut in [true, false] {
        let mut bed = Bed::open();
        bed.runs("go", TURN);
        let begun =
            json!({ "type": "fileChange", "id": "f1", "status": "inProgress", "changes": [] });
        bed.begins(MAIN, TURN, begun);
        let kind = json!({ "type": "add" });
        let changes = json!([{ "path": "/work/a.txt", "kind": kind, "diff": "one\n" }]);
        let mut patch = json!({
            "method": "item/fileChange/patchUpdated",
            "params": { "threadId": MAIN, "turnId": TURN, "itemId": "f1", "changes": changes },
        });
        if is_cut {
            patch["_cut"] = json!([{ "at": "/params/changes/0/diff", "total": 3_000_000 }]);
        }
        bed.hear(patch);
        bed.hear(json!({
            "id": 5,
            "method": "item/fileChange/requestApproval",
            "params": {
                "threadId": MAIN, "turnId": TURN, "itemId": "f1", "reason": null, "grantRoot": null,
            },
        }));
        let (_, card) = bed.cards().remove(0);
        assert_eq!(card.ask.is_answerable_away(), !is_cut, "{:?}", card.ask);
    }
}

#[test]
fn a_tool_of_a_server_is_allowed_once_for_the_conversation_or_for_good() {
    for (decision, heard) in [
        ("allow", json!({ "action": "accept", "content": {} })),
        (
            "allowSession",
            json!({ "action": "accept", "content": {}, "_meta": { "persist": "session" } }),
        ),
        ("deny", json!({ "action": "decline" })),
    ] {
        let mut bed = working();
        bed.hear(asks_for_a_tool(6));
        let lines = answer(&mut bed, 0, &permission(decision));
        assert_eq!(lines, [json!({ "id": 6, "result": heard })]);
    }
}

#[test]
fn a_subagents_question_says_whose_it_is() {
    let mut bed = Bed::open();
    bed.runs("go", TURN);
    bed.whole(MAIN, TURN, &names_the_subagent());
    bed.turn_started(SUB, "turn-of-the-subagent");
    bed.begins(SUB, "turn-of-the-subagent", command("c1", "inProgress"));
    let before = bed.kinds().len();
    bed.hear(asks_to_run(7, SUB, "turn-of-the-subagent", "c1"));
    assert_eq!(bed.kinds().len(), before + 1);
    let (_, card) = bed.cards().remove(0);
    assert!(matches!(card.ask, CardAsk::Permission { .. }));
    assert!(
        format!("{:?}", card.ask).contains("counter"),
        "{:?}",
        card.ask
    );
    let lines = answer(&mut bed, 0, &permission("allow"));
    assert_eq!(
        lines,
        [json!({ "id": 7, "result": { "decision": "accept" } })]
    );
}

/// By code too, for whoever shows it in another language, and still once it is answered.
#[test]
fn a_card_says_by_code_what_it_says_in_words() {
    let mut bed = Bed::open();
    bed.runs("go", TURN);
    bed.whole(MAIN, TURN, &names_the_subagent());
    bed.turn_started(SUB, "turn-of-the-subagent");
    bed.begins(SUB, "turn-of-the-subagent", command("c1", "inProgress"));
    bed.hear(asks_to_run(7, SUB, "turn-of-the-subagent", "c1"));
    let (_, card) = bed.cards().remove(0);
    let CardAsk::Permission { description, .. } = &card.ask else {
        panic!("{card:?}");
    };
    let texts: Vec<&str> = card.words.iter().map(|line| line.text.as_str()).collect();
    assert_eq!(Some(texts.join("\n")), *description);
    let first = &card.words[0];
    assert_eq!(first.code.as_deref(), Some("codex_card_runs"));
    assert_eq!(json!(first.params), json!({ "agent": "counter" }));
    answer(&mut bed, 0, &permission("allow"));
    assert_eq!(bed.cards().remove(0).1.words, card.words);
}

#[test]
fn a_question_gets_the_persons_answer_by_its_own_names() {
    let mut bed = working();
    bed.hear(asks_a_question(8, false));
    assert_eq!(bed.state(), ConversationState::NeedsAnswer);
    let blue = json!({ "kind": "question", "answers": [{ "labels": ["Blue"] }] });
    let lines = answer(&mut bed, 0, &blue);
    let answers = json!({ "answers": { "colour": { "answers": ["Blue"] } } });
    assert_eq!(lines, [json!({ "id": 8, "result": answers })]);
}

/// The server alone hears it: nothing a viewer is told, then or later, has it.
#[test]
fn a_secret_goes_to_the_server_and_stays_nowhere() {
    const SECRET: &str = "open sesame";
    let mut bed = working();
    bed.hear(asks_a_question(8, true));
    assert_eq!(bed.state(), ConversationState::NeedsAnswer);
    let (id, card) = bed.cards().remove(0);
    let CardAsk::Question { questions, .. } = &card.ask else {
        panic!("{card:?}");
    };
    assert!(questions[0].is_secret);
    let given = json!({ "kind": "question", "answers": [{ "labels": [], "other": SECRET }] });
    let action = json!({ "kind": "answer", "card": id, "answer": given });
    // A phone that knows nothing of secrets would show it as it is typed.
    let outcome = bed.act_on_the_phone(action.clone());
    let is_refused = matches!(outcome, Err(CommandRefused::DesktopOnly));
    assert!(is_refused, "{outcome:?}");

    let lines = answer(&mut bed, 0, &given);
    let answers = json!({ "answers": { "colour": { "answers": ["user_note: open sesame"] } } });
    assert_eq!(lines, [json!({ "id": 8, "result": answers })]);
    let CardState::Answered { answer: kept, .. } = bed.card_states().remove(0) else {
        panic!("{:?}", bed.card_states());
    };
    let nothing = json!({ "kind": "question", "answers": [{ "labels": [] }] });
    assert_eq!(json!(kept), nothing);

    let Ok(late @ ChatCommandResult::AlreadyAnswered { .. }) = bed.act(action) else {
        panic!("somebody had answered it");
    };
    let log = bed.conversation.log().after(0).expect("all of the log");
    assert!(!log.has_later);
    let seen = json!([log.events, bed.conversation.snapshot(), late]);
    assert!(!seen.to_string().contains(SECRET), "{seen}");
}

/// One that hides it as it is typed answers it as the desktop does.
#[test]
fn a_phone_that_knows_of_secrets_answers_one() {
    let mut bed = working();
    bed.hear(asks_a_question(8, true));
    let (id, _) = bed.cards().remove(0);
    let given = json!({ "kind": "question", "answers": [{ "labels": ["Blue"] }] });
    let action = json!({ "kind": "answer", "card": id, "answer": given });
    let outcome = bed.act_on_a_phone_given(&[Capability::Codex], action);
    assert!(
        matches!(outcome, Ok(ChatCommandResult::Done)),
        "{outcome:?}"
    );
    let answers = json!({ "answers": { "colour": { "answers": ["Blue"] } } });
    assert_eq!(bed.other_lines(), [json!({ "id": 8, "result": answers })]);
    let CardState::Answered { answer, by, .. } = bed.card_states().remove(0) else {
        panic!("{:?}", bed.card_states());
    };
    let nothing = json!({ "kind": "question", "answers": [{ "labels": [] }] });
    assert_eq!((json!(answer), by), (nothing, ViewerKind::Phone));
}

#[test]
fn more_permissions_are_refused_and_the_person_reads_so() {
    let path = json!("/root/counter");
    for (thread, path, agent) in [
        (MAIN, &path, None),
        (SUB, &path, Some("counter")),
        // That it was a subagent is said even of one without a name.
        (SUB, &Value::Null, Some("")),
    ] {
        let mut bed = working();
        let mut subagent = names_the_subagent();
        subagent["agentPath"] = path.clone();
        bed.whole(MAIN, TURN, &subagent);
        let asked =
            json!({ "threadId": thread, "turnId": TURN, "itemId": "c1", "permissions": {} });
        bed.hear(json!({ "id": 9, "method": "item/permissions/requestApproval", "params": asked }));
        let refused = json!({ "permissions": {}, "scope": "turn" });
        assert_eq!(bed.other_lines(), [json!({ "id": 9, "result": refused })]);
        assert!(bed.cards().is_empty());
        let last = bed.items().pop().expect("a row").body;
        let ItemBody::Notice { code, params } = &last else {
            panic!("{last:?}");
        };
        assert_eq!(code, "codex_permissions_refused");
        assert_eq!(params.get("agent").map(String::as_str), agent);
    }
}

#[test]
fn a_card_cannot_be_answered_while_nobody_hears_it() {
    let mut bed = working();
    bed.hear(asks_with_a_rule(3));
    bed.hear(json!({ "type": "closed" }));
    let (id, _) = bed.cards().remove(0);
    let outcome = bed.act(json!({ "kind": "answer", "card": id, "answer": permission("allow") }));
    assert!(
        matches!(outcome, Err(CommandRefused::NotReady)),
        "{outcome:?}"
    );
    assert_eq!(bed.card_states(), [CardState::Pending]);
}
