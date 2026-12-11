use serde_json::{Value, json};

use super::*;
use crate::api::{CrewBoardFilter, PhoneFeature};

const GOAL: &str = "o1a2b3";
const THREAD: &str = "h0123456789ab";
const TASK: &str = "t4k2az";

fn crew4() -> Granted {
    let all = [
        PhoneFeature::Crew2,
        PhoneFeature::Crew3,
        PhoneFeature::Crew4,
    ];
    Granted::new(&[], &[], &[PhoneFeature::Crew4], &all)
}

fn crew3() -> Granted {
    let all = [
        PhoneFeature::Crew2,
        PhoneFeature::Crew3,
        PhoneFeature::Crew4,
    ];
    Granted::new(&[], &[], &[PhoneFeature::Crew3], &all)
}

fn read<T: PhoneRequest>(body: &Value, granted: &Granted) -> Result<T, ApiError> {
    T::parse_granted(&serde_json::to_vec(body).unwrap(), granted)
        .map_err(|error| error.to_api_error())
}

fn refused<T: PhoneRequest + std::fmt::Debug>(body: Value) -> ApiError {
    read::<T>(&body, &crew4()).expect_err(&body.to_string())
}

fn post(extra: Value) -> Value {
    let mut body = json!({
        "key": "k1", "goal": GOAL, "kind": "question", "to": [TASK], "text": "誰在改 auth？",
    });
    body.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    body
}

#[test]
fn only_a_session_given_crew4_sends_any_of_the_board() {
    let unsupported = ApiError::unsupported("crew4");
    let thread = json!({ "thread": THREAD });
    let board = json!({ "goal": GOAL });
    let settle = json!({ "thread": THREAD, "to": "closed" });
    for granted in [Granted::none(), crew3()] {
        assert_eq!(
            read::<CrewBoardQuery>(&board, &granted),
            Err(unsupported.clone())
        );
        assert_eq!(
            read::<GetCrewThread>(&thread, &granted),
            Err(unsupported.clone())
        );
        assert_eq!(
            read::<WakeCrewThread>(&thread, &granted),
            Err(unsupported.clone())
        );
        assert_eq!(
            read::<PostCrewBoard>(&post(json!({})), &granted),
            Err(unsupported.clone())
        );
        assert_eq!(
            read::<SettleCrewThread>(&settle, &granted),
            Err(unsupported.clone())
        );
    }
    let granted = crew4();
    assert!(read::<CrewBoardQuery>(&board, &granted).is_ok());
    assert!(read::<GetCrewThread>(&thread, &granted).is_ok());
    assert!(read::<WakeCrewThread>(&thread, &granted).is_ok());
    assert!(read::<PostCrewBoard>(&post(json!({})), &granted).is_ok());
    assert!(read::<SettleCrewThread>(&settle, &granted).is_ok());
}

#[test]
fn a_board_page_names_a_goal_a_kind_and_a_card_it_knows() {
    let page: CrewBoardQuery = read(
        &json!({
            "goal": GOAL,
            "filter": { "kind": "warning", "member": "m1a2b3" },
            "after": "1765400000000:h0123456789ab",
        }),
        &crew4(),
    )
    .unwrap();
    assert_eq!(
        page.filter,
        Some(CrewBoardFilter {
            kind: Some(CrewPostKind::Warning),
            member: Some("m1a2b3".to_owned()),
        })
    );
    let invalid = |field: &str| ApiError::invalid(field);
    assert_eq!(
        refused::<CrewBoardQuery>(json!({ "goal": "g1a2b3" })),
        invalid("goal")
    );
    assert_eq!(
        refused::<CrewBoardQuery>(json!({ "goal": GOAL, "filter": { "kind": "rumor" } })),
        invalid("filter")
    );
    assert_eq!(
        refused::<CrewBoardQuery>(json!({ "goal": GOAL, "filter": { "member": "x" } })),
        invalid("filter")
    );
    assert_eq!(
        refused::<CrewBoardQuery>(json!({ "goal": GOAL, "after": "a\nb" })),
        invalid("after")
    );
    assert!(read::<CrewBoardQuery>(&json!({ "goal": GOAL, "mine": true }), &crew4()).is_err());
    assert_eq!(
        refused::<GetCrewThread>(json!({ "thread": "h12" })),
        invalid("thread")
    );
    assert_eq!(
        refused::<WakeCrewThread>(json!({ "thread": TASK })),
        invalid("thread")
    );
}

#[test]
fn the_person_asks_answers_warns_and_decides_and_nothing_else() {
    let invalid = |field: &str| ApiError::invalid(field);
    let granted = crew4();
    for kind in ["question", "warning", "decision"] {
        assert!(read::<PostCrewBoard>(&post(json!({ "kind": kind })), &granted).is_ok());
    }
    let answer = post(json!({ "kind": "answer", "thread": THREAD }));
    assert!(read::<PostCrewBoard>(&answer, &granted).is_ok());
    for kind in ["claim", "system", "assign"] {
        assert_eq!(
            refused::<PostCrewBoard>(post(json!({ "kind": kind }))),
            invalid("kind")
        );
    }
    assert_eq!(
        refused::<PostCrewBoard>(post(json!({ "kind": "answer" }))),
        invalid("thread")
    );
    assert_eq!(
        refused::<PostCrewBoard>(post(json!({ "isToAll": true }))),
        invalid("isToAll")
    );
    let all = post(json!({ "kind": "warning", "isToAll": true, "to": [] }));
    assert!(read::<PostCrewBoard>(&all, &granted).is_ok());
    assert_eq!(
        refused::<PostCrewBoard>(post(json!({ "to": ["x1"] }))),
        invalid("to")
    );
    assert_eq!(
        refused::<PostCrewBoard>(post(json!({ "to": [TASK, TASK] }))),
        invalid("to")
    );
    let named = ["t00001", "t00002", "t00003", "t00004", "t00005"];
    assert_eq!(
        refused::<PostCrewBoard>(post(json!({ "to": named }))),
        invalid("to")
    );
    assert_eq!(
        refused::<PostCrewBoard>(post(json!({ "key": "" }))),
        invalid("key")
    );
    // No merge, approval or assignment rides along.
    assert!(read::<PostCrewBoard>(&post(json!({ "merge": true })), &granted).is_err());
}

#[test]
fn a_post_names_paths_inside_the_repository_and_plain_words() {
    let invalid = |field: &str| ApiError::invalid(field);
    let granted = crew4();
    let inside = post(json!({ "paths": ["src/auth/login.rs", "docs/a b.md"] }));
    assert!(read::<PostCrewBoard>(&inside, &granted).is_ok());
    for path in [
        "/etc/passwd",
        "~/.ssh/id_rsa",
        "../other/x",
        "src/../../x",
        "C:/x",
        "a\\b",
        " ",
    ] {
        assert_eq!(
            refused::<PostCrewBoard>(post(json!({ "paths": [path] }))),
            invalid("paths"),
            "{path}"
        );
    }
    let many: Vec<String> = (0..=MAX_CREW_POST_PATHS).map(|n| format!("f{n}")).collect();
    assert_eq!(
        refused::<PostCrewBoard>(post(json!({ "paths": many }))),
        invalid("paths")
    );
    assert_eq!(
        refused::<PostCrewBoard>(post(json!({ "text": "  \n" }))),
        invalid("text")
    );
    assert_eq!(
        refused::<PostCrewBoard>(post(json!({ "text": "a\u{7}b" }))),
        invalid("text")
    );
    let long = "字".repeat(MAX_CREW_POST_CHARS + 1);
    assert_eq!(
        refused::<PostCrewBoard>(post(json!({ "text": long }))),
        ApiError::too_large("text", MAX_CREW_POST_CHARS)
    );
    let most = "字".repeat(MAX_CREW_POST_CHARS);
    assert!(read::<PostCrewBoard>(&post(json!({ "text": most })), &granted).is_ok());
}

#[test]
fn a_decision_says_what_was_decided() {
    let invalid = |field: &str| ApiError::invalid(field);
    let granted = crew4();
    let decided = json!({ "thread": THREAD, "to": "decided", "text": "用 JWT" });
    assert!(read::<SettleCrewThread>(&decided, &granted).is_ok());
    for to in ["closed", "open", "lead"] {
        assert!(read::<SettleCrewThread>(&json!({ "thread": THREAD, "to": to }), &granted).is_ok());
    }
    assert_eq!(
        refused::<SettleCrewThread>(json!({ "thread": THREAD, "to": "decided" })),
        invalid("text")
    );
    assert_eq!(
        refused::<SettleCrewThread>(json!({ "thread": THREAD, "to": "merged" })),
        invalid("to")
    );
    assert_eq!(
        refused::<SettleCrewThread>(json!({ "thread": THREAD, "to": "closed", "text": "" })),
        invalid("text")
    );
}
