//! What holds for every request, and the answers; what each card shows is tested where it is made.

use cm_chat_proto::limits::bound_tool_input;
use cm_chat_proto::{
    CardAnswer, CardAsk, PermissionDecision, PermissionOption, PlanDecision, QuestionAnswer,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::{Approval, Asked, Line, asked};

const COMMAND: &str = "item/commandExecution/requestApproval";
const FILES: &str = "item/fileChange/requestApproval";
const TOOL: &str = "mcpServer/elicitation/request";
const QUESTIONS: &str = "item/tool/requestUserInput";
const PERMISSIONS: &str = "item/permissions/requestApproval";

/// The card a request comes to.
pub(super) fn card(
    method: &str,
    params: &Value,
    item: Option<&Value>,
    agent: Option<&str>,
) -> Approval {
    match asked(method, params, item, agent) {
        Some(Asked::Card(approval)) => {
            for given in [&approval.input, &approval.words] {
                assert_eq!(&bound_tool_input(given), given, "nothing is left to cut");
            }
            assert_says_the_same_by_codes(&approval);
            *approval
        }
        other => panic!("a card, not {other:?}"),
    }
}

/// A viewer that knows the codes finds each line where the others see it.
fn assert_says_the_same_by_codes(approval: &Approval) {
    let words = approval.words.as_array().map_or(&[][..], Vec::as_slice);
    let texts_in = |place: Value| {
        let there = words.iter().filter(move |word| word["in"] == place);
        there.map(|word| word["text"].as_str().expect("its text"))
    };
    let said: Vec<&str> = texts_in(Value::Null).collect();
    if let CardAsk::Question { questions, .. } = &approval.ask {
        assert!(questions[0].text.starts_with(&said.concat()));
        return;
    }
    let told = told(approval);
    if !words.is_empty() {
        assert_eq!(said.join("\n"), told.description);
    }
    for text in texts_in(json!("subject")) {
        assert_eq!(text, told.subject);
    }
    for text in texts_in(json!("detail")) {
        assert!(told.detail.contains(text) || told.total.is_some(), "{text}");
    }
}

/// What a card says by codes, each with its values.
pub(super) fn codes(approval: &Approval) -> Vec<(String, Value)> {
    let words = approval.words.as_array().into_iter().flatten();
    let words = words.filter(|word| !word["code"].is_null());
    words
        .map(|word| {
            let code = word["code"].as_str().expect("a code");
            (code.to_owned(), word["params"].clone())
        })
        .collect()
}

/// What a permission's card says; empty where it says nothing.
pub(super) struct Told<'a> {
    pub(super) tool: &'a str,
    pub(super) subject: &'a str,
    pub(super) description: &'a str,
    pub(super) detail: &'a str,
    pub(super) total: Option<u32>,
    pub(super) options: &'a [PermissionOption],
}

pub(super) fn told(approval: &Approval) -> Told<'_> {
    let CardAsk::Permission {
        tool,
        subject,
        description,
        options,
        detail,
        detail_total,
    } = &approval.ask
    else {
        panic!("a permission's card, not {:?}", approval.ask);
    };
    Told {
        tool,
        subject,
        description: description.as_deref().unwrap_or_default(),
        detail: detail.as_deref().unwrap_or_default(),
        total: *detail_total,
        options,
    }
}

fn command() -> Value {
    let rule = json!(["touch", "in.txt"]);
    json!({
        "kind": "command",
        "threadId": "thread",
        "turnId": "turn",
        "itemId": "k2",
        "startedAtMs": 1_798_021_720_057_i64,
        "environmentId": "local",
        "reason": null,
        "command": "/bin/bash -lc 'touch in.txt'",
        "cwd": "/home/lab/work",
        "commandActions": [{ "type": "unknown", "command": "touch in.txt" }],
        "proposedExecpolicyAmendment": rule,
        "availableDecisions": [
            "accept",
            { "acceptWithExecpolicyAmendment": { "execpolicy_amendment": rule } },
            "cancel",
        ],
    })
}

fn files() -> Value {
    json!({
        "threadId": "thread",
        "turnId": "turn",
        "itemId": "f1",
        "startedAtMs": 1_798_021_720_057_i64,
        "reason": null,
        "grantRoot": null,
    })
}

fn file_item() -> Value {
    json!({
        "type": "fileChange",
        "id": "f1",
        "changes": [{
            "path": "/home/lab/work/f.txt",
            "kind": { "type": "add" },
            "diff": "one\n",
        }],
        "status": "inProgress",
    })
}

fn tool() -> Value {
    json!({
        "threadId": "thread",
        "turnId": "turn",
        "serverName": "notes",
        "environmentId": null,
        "mode": "form",
        "_meta": {
            "codex_approval_kind": "mcp_tool_call",
            "persist": ["session", "always"],
            "tool_name": "save",
            "tool_description": "Saves one note.",
            "tool_params": { "name": "one", "text": "x" },
        },
        "message": "Allow the notes MCP server to run tool \"save\"?",
        "requestedSchema": { "type": "object", "properties": {} },
    })
}

fn questions() -> Value {
    json!({
        "threadId": "thread",
        "turnId": "turn",
        "itemId": "q1",
        "questions": [{
            "id": "colour",
            "header": "Colour",
            "question": "Which colour?",
            "isOther": true,
            "isSecret": false,
            "options": [
                { "label": "Red (Recommended)", "description": "Warm" },
                { "label": "Blue", "description": "Cool" },
            ],
        }],
        "isBlocking": true,
        "autoResolutionMs": null,
    })
}

fn permissions() -> Value {
    json!({
        "threadId": "thread",
        "turnId": "turn",
        "itemId": "r1",
        "environmentId": "local",
        "cwd": "/home/lab/work",
        "reason": "I need that folder",
        "permissions": {
            "network": { "enabled": true },
            "fileSystem": { "read": null, "write": ["/home/lab/extra"] },
        },
    })
}

fn every_request() -> [(&'static str, Value); 5] {
    [
        (COMMAND, command()),
        (FILES, files()),
        (TOOL, tool()),
        (QUESTIONS, questions()),
        (PERMISSIONS, permissions()),
    ]
}

fn permission(decision: PermissionDecision, option: Option<u8>, note: Option<&str>) -> CardAnswer {
    CardAnswer::Permission {
        decision,
        option,
        note: note.map(str::to_owned),
    }
}

fn allow() -> CardAnswer {
    permission(PermissionDecision::Allow, None, None)
}

fn allow_always() -> CardAnswer {
    permission(PermissionDecision::Allow, Some(0), None)
}

fn allow_session() -> CardAnswer {
    permission(PermissionDecision::AllowSession, None, None)
}

fn deny(note: Option<&str>) -> CardAnswer {
    permission(PermissionDecision::Deny, None, note)
}

fn blue() -> CardAnswer {
    CardAnswer::Question {
        answers: vec![QuestionAnswer {
            labels: vec!["Blue".to_owned()],
            other: None,
        }],
        is_skipped: false,
    }
}

fn decision(decision: Value) -> Option<Value> {
    Some(json!({ "decision": decision }))
}

#[test]
fn a_command_is_answered_by_a_decision() {
    let approval = card(COMMAND, &command(), None, None);
    assert_eq!(approval.answer(&allow()), decision(json!("accept")));
    assert_eq!(
        approval.answer(&allow_session()),
        decision(json!("acceptForSession"))
    );
    assert_eq!(
        approval.answer(&allow_always()),
        decision(json!({
            "acceptWithExecpolicyAmendment": { "execpolicy_amendment": ["touch", "in.txt"] },
        }))
    );
    assert_eq!(approval.answer(&deny(None)), decision(json!("decline")));
    assert_eq!(
        approval.answer(&deny(Some("Not there."))),
        decision(json!("decline"))
    );
}

#[test]
fn a_change_to_files_is_answered_by_a_decision() {
    let approval = card(FILES, &files(), Some(&file_item()), None);
    assert_eq!(approval.answer(&allow()), decision(json!("accept")));
    assert_eq!(
        approval.answer(&allow_session()),
        decision(json!("acceptForSession"))
    );
    assert_eq!(approval.answer(&deny(None)), decision(json!("decline")));
    assert_eq!(approval.answer(&allow_always()), None, "it has no rule");
}

#[test]
fn a_tool_is_answered_by_an_action() {
    let approval = card(TOOL, &tool(), None, None);
    assert_eq!(
        approval.answer(&allow()),
        Some(json!({ "action": "accept", "content": {} }))
    );
    for (answer, persist) in [(allow_session(), "session"), (allow_always(), "always")] {
        assert_eq!(
            approval.answer(&answer),
            Some(json!({ "action": "accept", "content": {}, "_meta": { "persist": persist } }))
        );
    }
    assert_eq!(
        approval.answer(&deny(Some("Not now."))),
        Some(json!({ "action": "decline" }))
    );
}

#[test]
fn questions_are_answered_by_their_ids() {
    let approval = card(QUESTIONS, &questions(), None, None);
    assert_eq!(
        approval.answer(&blue()),
        Some(json!({ "answers": { "colour": { "answers": ["Blue"] } } }))
    );
    let skip = CardAnswer::Question {
        answers: Vec::new(),
        is_skipped: true,
    };
    assert_eq!(
        approval.answer(&skip),
        Some(json!({ "answers": { "colour": { "answers": [] } } }))
    );
    assert!(approval.ask.is_answerable_away());
}

#[test]
fn what_a_card_does_not_offer_is_no_answer_to_it() {
    let mut typing = command();
    typing["kind"] = json!("writeStdin");
    typing["availableDecisions"] = json!(["accept", "cancel"]);
    let mut forgetful = tool();
    forgetful["_meta"]["persist"] = json!(null);
    for approval in [
        card(COMMAND, &typing, None, None),
        card(TOOL, &forgetful, None, None),
    ] {
        assert!(approval.answer(&allow()).is_some());
        assert_eq!(approval.answer(&allow_session()), None);
        assert_eq!(approval.answer(&allow_always()), None);
    }
}

#[test]
fn an_answer_of_another_kind_or_at_odds_with_itself_is_none() {
    let keep_planning = CardAnswer::Plan {
        decision: PlanDecision::KeepPlanning {
            note: String::new(),
        },
    };
    let foreign = [
        keep_planning,
        CardAnswer::SubSession { is_started: true },
        CardAnswer::Terminal,
        CardAnswer::Unknown,
        permission(PermissionDecision::Unknown, None, None),
        permission(PermissionDecision::Allow, Some(1), None),
        permission(PermissionDecision::AllowSession, Some(0), None),
        permission(PermissionDecision::Deny, Some(0), None),
    ];
    let item = file_item();
    for (method, params) in every_request() {
        if method == PERMISSIONS {
            continue;
        }
        let approval = card(method, &params, Some(&item), None);
        for answer in &foreign {
            assert_eq!(approval.answer(answer), None, "{method} {answer:?}");
        }
        let other = if method == QUESTIONS { allow() } else { blue() };
        assert_eq!(approval.answer(&other), None, "{method}");
    }
}

#[test]
fn a_reason_is_told_to_the_model_where_the_refusal_has_no_place_for_it() {
    let reasoned = deny(Some(" Use the other folder. "));
    for (method, params) in [(COMMAND, command()), (FILES, files()), (TOOL, tool())] {
        let approval = card(method, &params, None, None);
        assert_eq!(
            approval.reason_to_steer(&reasoned),
            Some("Use the other folder.")
        );
        for silent in [
            deny(None),
            deny(Some(" \n")),
            permission(PermissionDecision::Allow, None, Some("Go on.")),
            CardAnswer::Terminal,
        ] {
            assert_eq!(approval.reason_to_steer(&silent), None, "{silent:?}");
        }
    }
    let approval = card(QUESTIONS, &questions(), None, None);
    assert_eq!(approval.reason_to_steer(&reasoned), None);
}

#[test]
fn a_question_for_a_secret_is_a_card_that_does_not_keep_the_answer() {
    let mut params = questions();
    let plain = card(QUESTIONS, &params, None, None);
    params["questions"][0]["isSecret"] = json!(true);
    let secret = card(QUESTIONS, &params, None, None);
    let CardAsk::Question { questions, .. } = &secret.ask else {
        panic!("a card for questions");
    };
    assert!(questions[0].is_secret);
    let says = |other: Option<&str>| CardAnswer::Question {
        answers: vec![QuestionAnswer {
            labels: Vec::new(),
            other: other.map(str::to_owned),
        }],
        is_skipped: false,
    };
    let given = says(Some("open sesame"));
    let told = json!({ "answers": { "colour": { "answers": ["user_note: open sesame"] } } });
    assert_eq!(secret.answer(&given), Some(told));
    for given in [given, blue()] {
        assert_eq!(secret.kept(given), says(None));
    }
    // What is no secret stays as it was said.
    for given in [says(Some("green")), blue(), allow()] {
        assert_eq!(plain.kept(given.clone()), given);
    }
}

#[test]
fn no_questions_are_answered_at_once() {
    for params in [json!(null), json!({ "questions": [] })] {
        assert_eq!(
            asked(QUESTIONS, &params, None, None),
            Some(Asked::Settled {
                result: json!({ "answers": {} }),
                notice: None,
            })
        );
    }
}

#[test]
fn a_subagents_question_says_who_asks() {
    let approval = card(QUESTIONS, &questions(), None, Some("Ada"));
    let CardAsk::Question { questions, .. } = &approval.ask else {
        panic!("a card for questions");
    };
    assert_eq!(questions[0].text, "子代理「Ada」问：Which colour?");
    let asks = ("codex_card_asks".to_owned(), json!({ "agent": "Ada" }));
    assert_eq!(codes(&approval), [asks]);
    assert!(approval.answer(&blue()).is_some());
}

#[test]
fn more_permissions_are_refused_by_granting_none() {
    for params in [permissions(), json!(null)] {
        assert_eq!(
            asked(PERMISSIONS, &params, None, None),
            Some(Asked::Settled {
                result: json!({ "permissions": {}, "scope": "turn" }),
                notice: Some(Line::new(
                    "codex_permissions_refused",
                    "Codex 另外要更多权限。这里还不能给，已经回绝。",
                )),
            })
        );
    }
    let Some(Asked::Settled { notice, .. }) = asked(PERMISSIONS, &permissions(), None, Some("Ada"))
    else {
        panic!("nobody is asked");
    };
    let notice = notice.expect("a word on it");
    assert!(notice.text.starts_with("子代理「Ada」"));
    assert_eq!(Value::from(notice.values), json!({ "agent": "Ada" }));
}

#[test]
fn a_request_this_app_does_not_know_is_not_answered() {
    for method in ["", "item/tool/call", "execCommandApproval", "turn/started"] {
        assert_eq!(asked(method, &command(), None, None), None, "{method}");
    }
}

/// `params` with each field in turn made something it should not be.
fn spoiled(params: &Value) -> Vec<Value> {
    let odd = [
        json!(null),
        json!(-1),
        json!(1e300),
        json!(""),
        json!("字\u{0}\n字"),
        json!([]),
        json!([null, "字", {}, [3]]),
        json!({ "": { "": "" } }),
    ];
    let mut spoiled: Vec<Value> = odd.to_vec();
    for (key, _) in params.as_object().into_iter().flatten() {
        for value in &odd {
            let mut params = params.clone();
            params[key] = value.clone();
            spoiled.push(params);
        }
    }
    spoiled
}

#[test]
fn nothing_odd_from_the_server_stops_it() {
    let answers = [allow(), allow_session(), allow_always(), deny(None), blue()];
    let mut items = spoiled(&file_item());
    items.push(json!({ "changes": [null, 3, { "path": 3 }, { "path": "/", "kind": "add" }] }));
    for (method, whole) in every_request() {
        let mut requests = spoiled(&whole);
        for meta in spoiled(&whole["_meta"]) {
            let mut params = whole.clone();
            params["_meta"] = meta;
            requests.push(params);
        }
        for params in &requests {
            let made = asked(method, params, None, Some(""));
            assert!(made.is_some(), "{method} {params}");
            let Some(Asked::Card(approval)) = made else {
                continue;
            };
            for answer in &answers {
                approval.answer(answer);
                approval.reason_to_steer(answer);
            }
        }
        for item in &items {
            assert!(asked(method, &whole, Some(item), None).is_some());
        }
    }
}
