//! The board as the computer's fourth phone version shows it (`crew4`): its methods are read
//! only from a session given `crew4`, its answers read whatever a newer computer adds, and a
//! phone with `crew2` alone reads a task without any of it.
#![allow(clippy::unwrap_used)]

mod api_support;

use api_support::crew::{TASK, task_json};
use api_support::crew4::{THREAD, budget_json, thread_json, verification_json};
use cm_remote::api::{
    ApiError, ApiEvent, ApiRequest, ApiResponse, CrewChange, CrewTask, CrewVerifyState,
    ForCrew2Phone, Granted, Method, PhoneFeature,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const BOARD: [Method; 5] = [
    Method::CrewBoard,
    Method::CrewThread,
    Method::PostCrewBoard,
    Method::SettleCrewThread,
    Method::WakeCrewThread,
];

fn granted(features: &[PhoneFeature]) -> Granted {
    Granted::new(&[], &[], features, PhoneFeature::ALL)
}

fn read(method: Method, body: Value, granted: &Granted) -> Result<ApiRequest, ApiError> {
    ApiRequest::decode_granted(method, body.to_string().as_bytes(), granted)
        .map_err(|error| error.to_api_error())
}

#[test]
fn the_board_is_read_only_from_a_session_given_crew4() {
    let crew4 = granted(&[PhoneFeature::Crew4]);
    assert!(crew4.has_feature(PhoneFeature::Crew3));
    for given in [
        granted(&[]),
        granted(&[PhoneFeature::Crew2]),
        granted(&[PhoneFeature::Crew3]),
    ] {
        for method in BOARD {
            let body = api_support::crew4::body(method).unwrap();
            assert_eq!(
                read(method, body, &given),
                Err(ApiError::Unsupported {
                    what: "crew4".to_owned()
                }),
                "{method:?}"
            );
        }
    }
    for method in BOARD {
        let body = api_support::crew4::body(method).unwrap();
        assert!(read(method, body, &crew4).is_ok(), "{method:?}");
    }
    assert_eq!(
        Method::from_name("crew.boardWake"),
        Some(Method::WakeCrewThread)
    );
}

#[test]
fn a_task_says_what_waits_on_the_board_and_who_verifies_it_only_to_crew4() {
    let mut value = task_json();
    value["board"] = json!({ "owed": 1, "warnings": 2 });
    value["verification"] = verification_json();
    let mut task: CrewTask = serde_json::from_value(value).unwrap();
    assert_eq!(task.board.as_ref().map(|board| board.owed), Some(1));
    let verification = task.verification.as_ref().unwrap();
    assert_eq!(
        (
            verification.state,
            verification.round,
            verification.is_same_family
        ),
        (CrewVerifyState::SentBack, 2, true)
    );
    task.for_crew2_phone();
    let shown = serde_json::to_value(&task).unwrap();
    assert_eq!(shown.get("board"), None);
    assert_eq!(shown.get("verification"), None);
    assert_eq!(
        serde_json::to_value(serde_json::from_value::<CrewTask>(task_json()).unwrap())
            .unwrap()
            .get("board"),
        None
    );
}

/// What a newer computer adds reads with it left aside, and its new words as `unknown`.
#[test]
fn the_board_reads_whatever_a_newer_computer_adds() {
    fn newer(value: &mut Value) {
        match value {
            Value::Object(fields) => {
                for (name, field) in fields.iter_mut() {
                    match name.as_str() {
                        "kind" | "state" | "stage" | "passedUp" | "mode" | "chosen" | "skip" => {
                            *field = json!("a_newer_word");
                        }
                        _ => newer(field),
                    }
                }
                fields.insert("addedLater".to_owned(), json!({ "deep": [1] }));
            }
            Value::Array(list) => list.iter_mut().for_each(newer),
            _ => {}
        }
    }
    for method in BOARD {
        let mut value = api_support::crew::answer_json(method);
        newer(&mut value);
        ApiResponse::decode(method, value.to_string().as_bytes())
            .unwrap_or_else(|error| panic!("{method:?}: {error}"));
    }
    let mut verification = verification_json();
    newer(&mut verification);
    let read: cm_remote::api::CrewVerification = serde_json::from_value(verification).unwrap();
    assert_eq!(read.state, CrewVerifyState::Unknown);
}

#[test]
fn a_thread_that_changed_goes_on_the_crew_stream() {
    let said = json!({
        "kind": "board",
        "board": { "project": "g1a2b3", "goal": "o1a2b3", "threads": [thread_json()], "budget": budget_json() },
    });
    let change: CrewChange = serde_json::from_value(said.clone()).unwrap();
    let CrewChange::Board { board } = &change else {
        panic!("{change:?}");
    };
    assert_eq!(board.threads[0].id, THREAD);
    assert_eq!(board.threads[0].posts[0].by.task.as_deref(), Some(TASK));
    assert_eq!(
        board.threads[0].posts[0].by.title.as_deref(),
        Some("登入頁")
    );
    assert!(board.threads[0].posts[0].is_from_text);
    let event = ApiEvent::Crew(change);
    let body = event.encode().unwrap();
    assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), said);
}
