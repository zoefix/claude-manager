//! 協作 as the computer's third phone version shows it (`crew3`): a phone with `crew2` alone
//! reads every value as it read it before, byte for byte, and one without `crew2` as the first
//! version; the new request fields are read only from a session given `crew3`.
#![allow(clippy::unwrap_used)]

mod api_support;

use api_support::crew::{
    GOAL, PROJECT, TASK, goal_json, inbox_item_json, job_json, project_json, project2_json,
    task_old_json, worker_json, worker2_json,
};
use api_support::crew3::{
    FILES, goal2_of_new_json, goal3_json, inbox_item3_json, job3_json, new_goal_item2_json,
    new_goal_item3_json, project3_json, task2_of_files_json, task3_json, watch2_of_files_json,
    watch3_json, worker3_json,
};
use cm_chat_proto::Capability;
use cm_remote::api::{
    ApiError, ApiRequest, CrewAsk, CrewCondition, CrewGoal, CrewInboxItem, CrewJob, CrewMachines,
    CrewProject, CrewTask, CrewWatch, CrewWorker, ForCrew2Phone, ForOlderPhone, Granted, Method,
    PhoneFeature, limits,
};
use pretty_assertions::assert_eq;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// `value` read as `T`, as a phone with `crew2` alone is sent it, as JSON.
fn for_crew2<T: DeserializeOwned + Serialize + ForCrew2Phone>(value: Value) -> Value {
    let mut read: T = serde_json::from_value(value).unwrap();
    read.for_crew2_phone();
    serde_json::to_value(read).unwrap()
}

/// `value` as this version writes it.
fn written<T: DeserializeOwned + Serialize>(value: Value) -> Value {
    serde_json::to_value(serde_json::from_value::<T>(value).unwrap()).unwrap()
}

#[test]
fn a_crew2_phone_reads_each_value_as_before() {
    assert_eq!(
        for_crew2::<CrewTask>(task3_json()),
        written::<CrewTask>(task2_of_files_json())
    );
    assert_eq!(
        for_crew2::<CrewGoal>(goal3_json()),
        written::<CrewGoal>(goal2_of_new_json())
    );
    assert_eq!(
        for_crew2::<CrewProject>(project3_json()),
        written::<CrewProject>(project2_json())
    );
    assert_eq!(
        for_crew2::<CrewWorker>(worker3_json()),
        written::<CrewWorker>(worker2_json())
    );
    assert_eq!(
        for_crew2::<CrewInboxItem>(inbox_item3_json()),
        written::<CrewInboxItem>(inbox_item_json())
    );
    assert_eq!(
        for_crew2::<CrewInboxItem>(new_goal_item3_json()),
        written::<CrewInboxItem>(new_goal_item2_json())
    );
    assert_eq!(
        for_crew2::<CrewWatch>(watch3_json()),
        written::<CrewWatch>(watch2_of_files_json())
    );
    assert_eq!(
        for_crew2::<CrewJob>(job3_json()),
        written::<CrewJob>(job_json())
    );
    let machines =
        json!({ "project": PROJECT, "machines": [{ "name": "ci-1" }], "hasCommand": true });
    let mut machines3 = machines.clone();
    machines3["chats"] = json!({ "inUse": 18, "limit": 64, "waiting": 2 });
    machines3["disks"] = json!([api_support::crew3::disk_json()]);
    machines3["machines"][0]["disks"] = json!([{ "name": "ci-1 /", "freeBytes": 1 }]);
    assert_eq!(
        for_crew2::<CrewMachines>(machines3),
        written::<CrewMachines>(machines)
    );
}

/// Without `crew2` too, a value is what the first version made, whichever version made it.
#[test]
fn an_older_phone_reads_a_crew3_value_as_the_first_version_made_it() {
    let older = |value: Value| {
        let mut read: CrewTask = serde_json::from_value(value).unwrap();
        read.for_crew2_phone();
        read.for_older_phone();
        serde_json::to_value(read).unwrap()
    };
    let mut first: CrewTask = serde_json::from_value(api_support::crew::task2_json()).unwrap();
    first.for_older_phone();
    assert_eq!(older(task3_json()), serde_json::to_value(first).unwrap());
    assert_eq!(
        older(task3_json()),
        written::<CrewTask>(task_old_json()),
        "as the first version"
    );
    let mut goal: CrewGoal = serde_json::from_value(goal3_json()).unwrap();
    goal.for_crew2_phone();
    goal.for_older_phone();
    assert_eq!(
        serde_json::to_value(goal).unwrap(),
        written::<CrewGoal>(goal_json())
    );
    let mut project: CrewProject = serde_json::from_value(project3_json()).unwrap();
    project.for_crew2_phone();
    project.for_older_phone();
    assert_eq!(
        serde_json::to_value(project).unwrap(),
        written::<CrewProject>(project_json())
    );
    let mut worker: CrewWorker = serde_json::from_value(worker3_json()).unwrap();
    worker.for_crew2_phone();
    worker.for_older_phone();
    assert_eq!(
        serde_json::to_value(worker).unwrap(),
        written::<CrewWorker>(worker_json())
    );
}

/// Several files read as one path, cut as one path is.
#[test]
fn many_long_files_read_as_one_path_within_its_limit() {
    let long = "d/".repeat(200);
    let mut condition = CrewCondition::Files {
        paths: vec![long.clone(), long],
    };
    condition.for_crew2_phone();
    let CrewCondition::File { path } = condition else {
        panic!("{condition:?}");
    };
    assert_eq!(path.len(), limits::CREW_PATH_BYTES);
    let mut one = CrewCondition::Files {
        paths: FILES.iter().map(|path| (*path).to_owned()).collect(),
    };
    one.for_crew2_phone();
    assert_eq!(
        one,
        CrewCondition::File {
            path: "out/ready, logs/build.log".to_owned()
        }
    );
}

#[test]
fn new_words_read_as_unknown_where_a_phone_does_not_know_them() {
    let ask: CrewAsk = serde_json::from_value(json!({
        "id": "a_1", "goal": GOAL, "kind": "a_newer_kind", "at": api_support::AT,
        "urgency": "urgentest", "reminded": { "stage": "later", "at": api_support::AT },
    }))
    .unwrap();
    assert_eq!(ask.kind, cm_remote::api::CrewAskKind::Unknown);
    assert_eq!(ask.urgency, Some(cm_remote::api::CrewUrgency::Unknown));
    let normal: CrewAsk = serde_json::from_value(json!({
        "id": "a_1", "goal": GOAL, "kind": "question", "at": api_support::AT, "urgency": "normal",
    }))
    .unwrap();
    assert!(
        serde_json::to_value(normal)
            .unwrap()
            .get("urgency")
            .is_none()
    );
}

fn granted(features: &[PhoneFeature]) -> Granted {
    Granted::new(&[], &[], features, PhoneFeature::ALL)
}

fn read(method: Method, body: Value, granted: &Granted) -> Result<ApiRequest, ApiError> {
    ApiRequest::decode_granted(method, body.to_string().as_bytes(), granted)
        .map_err(|error| error.to_api_error())
}

#[test]
fn the_new_request_fields_are_read_only_from_a_session_given_crew3() {
    let crew2 = granted(&[PhoneFeature::Crew2]);
    let crew3 = granted(&[PhoneFeature::Crew3]);
    assert!(
        crew3.has_feature(PhoneFeature::Crew2),
        "crew3 asks for crew2"
    );
    let not_given = Err(ApiError::Unsupported {
        what: "crew3".to_owned(),
    });
    let invalid = |field: &str| {
        Err(ApiError::Invalid {
            field: field.to_owned(),
        })
    };
    let project = |extra: Value| {
        let mut body = json!({ "project": PROJECT });
        for (key, value) in extra.as_object().unwrap() {
            body[key] = value.clone();
        }
        body
    };
    let settings =
        project(json!({ "leadsOpenGoals": false, "maxOpenGoals": 20, "maxWatches": 64 }));
    assert_eq!(
        read(Method::UpdateCrewProject, settings.clone(), &crew2),
        not_given
    );
    assert!(read(Method::UpdateCrewProject, settings, &crew3).is_ok());
    assert!(
        read(
            Method::UpdateCrewProject,
            project(json!({ "name": "網站" })),
            &crew2
        )
        .is_ok()
    );
    for most in [0, 101] {
        assert_eq!(
            read(
                Method::UpdateCrewProject,
                project(json!({ "maxOpenGoals": most })),
                &crew3
            ),
            invalid("maxOpenGoals")
        );
    }
    for most in [7, 129] {
        assert_eq!(
            read(
                Method::UpdateCrewProject,
                project(json!({ "maxWatches": most })),
                &crew3
            ),
            invalid("maxWatches")
        );
    }
    for most in [8, 128] {
        let watches = project(json!({ "maxWatches": most }));
        assert_eq!(
            read(Method::UpdateCrewProject, watches.clone(), &crew2),
            not_given
        );
        assert!(read(Method::UpdateCrewProject, watches, &crew3).is_ok());
    }
    let commands = project(json!({ "dashboardCommand": "rm -rf /" }));
    assert_eq!(
        read(Method::UpdateCrewProject, commands, &crew3),
        invalid("body")
    );
    let folders = project(json!({ "readFolders": ["f9"] }));
    assert_eq!(
        read(Method::UpdateCrewProject, folders, &crew3),
        invalid("body")
    );

    let approve = |approve: bool, always: bool| json!({ "task": TASK, "question": "q_1", "approve": approve, "always": always });
    assert_eq!(
        read(Method::ApproveCrewCommand, approve(true, true), &crew2),
        not_given
    );
    assert!(read(Method::ApproveCrewCommand, approve(true, true), &crew3).is_ok());
    assert_eq!(
        read(Method::ApproveCrewCommand, approve(false, true), &crew3),
        invalid("always")
    );
    assert!(read(Method::ApproveCrewCommand, approve(false, false), &crew2).is_ok());

    let tasks = |result: &str| json!({ "goal": GOAL, "result": result });
    assert_eq!(read(Method::CrewTasks, tasks("landed"), &crew2), not_given);
    assert!(read(Method::CrewTasks, tasks("unlanded"), &crew3).is_ok());
    assert_eq!(
        read(Method::CrewTasks, tasks("lost"), &crew3),
        invalid("result")
    );
}

#[test]
fn the_new_methods_are_read_only_from_a_session_given_crew3() {
    let crew2 = granted(&[PhoneFeature::Crew2]);
    let crew3 = granted(&[PhoneFeature::Crew3]);
    for method in [
        Method::CrewHandover,
        Method::CrewFlow,
        Method::CrewDashboard,
        Method::CrewDecisions,
    ] {
        let body = api_support::crew3::body(method).unwrap();
        assert_eq!(
            read(method, body.clone(), &crew2),
            Err(ApiError::Unsupported {
                what: "crew3".to_owned()
            }),
            "{method:?}"
        );
        assert!(read(method, body, &crew3).is_ok(), "{method:?}");
    }
    let decisions = |extra: Value| {
        let mut body = json!({ "project": PROJECT });
        for (key, value) in extra.as_object().unwrap() {
            body[key] = value.clone();
        }
        read(Method::CrewDecisions, body, &crew3)
    };
    assert!(decisions(json!({ "after": "d-50" })).is_ok());
    assert!(decisions(json!({ "text": "x".repeat(201) })).is_err());
    assert!(decisions(json!({ "text": "a\nb" })).is_err());
    assert!(decisions(json!({ "goal": "../o1" })).is_err());
    let flow = read(
        Method::CrewFlow,
        json!({ "goal": GOAL, "task": TASK }),
        &crew3,
    );
    assert_eq!(
        flow,
        Err(ApiError::Invalid {
            field: "body".to_owned()
        })
    );
    // Nothing of a chat capability stands in for it.
    let chat_only = Granted::new(Capability::PHONE, Capability::PHONE, &[], &[]);
    assert!(read(Method::CrewFlow, json!({ "goal": GOAL }), &chat_only).is_err());
}

/// What a newer computer adds to the new answers reads with it left aside, and its new words
/// as `unknown`.
#[test]
fn the_new_answers_read_whatever_a_newer_computer_adds() {
    fn newer(value: &mut Value) {
        match value {
            Value::Object(fields) => {
                for (name, field) in fields.iter_mut() {
                    match name.as_str() {
                        "kind" | "step" | "state" | "status" | "better" | "fault" | "cause"
                        | "stage" | "urgency" | "by" => *field = json!("a_newer_word"),
                        _ => newer(field),
                    }
                }
                fields.insert("addedLater".to_owned(), json!({ "deep": [1] }));
            }
            Value::Array(list) => list.iter_mut().for_each(newer),
            _ => {}
        }
    }
    for method in [
        Method::CrewHandover,
        Method::CrewFlow,
        Method::CrewDashboard,
        Method::CrewDecisions,
    ] {
        let mut value = api_support::crew::answer_json(method);
        newer(&mut value);
        cm_remote::api::ApiResponse::decode(method, value.to_string().as_bytes())
            .unwrap_or_else(|error| panic!("{method:?}: {error}"));
    }
}
