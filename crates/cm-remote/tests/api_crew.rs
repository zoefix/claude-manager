//! 協作 between a phone and its computer: what each side writes is read back whole, a newer
//! computer's answers still read, a phone's requests are read strictly, the streams start over
//! after a gap, and the largest answers fit.
#![allow(clippy::unwrap_used)]

mod api_support;

use std::time::{Duration, Instant};

use api_support::crew::{
    self, GOAL, MEMBER, PROJECT, TASK, answer, answer_json, goal, project, task,
};
use api_support::{AT, FakeComputer, INSTANCE, from_json, png};
use cm_remote::api::{
    ApiError, ApiEvent, ApiRequest, ApiResponse, BeginCrewImage, BusyReason, Call, CallError,
    CrewAvatar, CrewChange, CrewFollowing, CrewGoalState, CrewGoalWaitWhy, CrewGoalWaiting,
    CrewImageFor, CrewLineup, CrewMemberDraft, CrewMerges, CrewNext, CrewProject, CrewRefusal,
    CrewRunsWith, CrewTask, CrewTaskEvents, CrewTaskState, CrewTranscriptItem, CrewWorker,
    CrewWorkerRef, Delivery, Dispatcher, FollowCrewTask, GetComputer, Method, NewCrewMember,
    OutgoingCrewImage, PhoneCapabilities, PhoneClient, RateClass, RateLimits, Reply, SendCrewGoal,
    SetCrewMemberImage, StopCrewTask, UnfollowCrewTask, UnwatchCrew, WatchCrew, limits,
};
use cm_remote::{Message, Request, Response};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

/// 協作's methods of the first two versions; `api_crew3.rs` has the third's.
fn crew_methods() -> impl Iterator<Item = Method> {
    Method::ALL
        .iter()
        .copied()
        .filter(|method| method.name().starts_with("crew."))
        .filter(|method| api_support::crew3::body(*method).is_none())
        .filter(|method| api_support::crew4::body(*method).is_none())
}

#[test]
fn every_method_has_a_sound_request_and_an_answer_that_go_through_the_codec_and_back() {
    let requests = crew::sound_requests();
    assert_eq!(requests.len(), crew_methods().count());
    for (method, request) in crew_methods().zip(requests) {
        assert_eq!(request.method(), method);
        let written = request.encode().unwrap();
        let value: Value = serde_json::from_slice(&written).unwrap();
        assert_eq!(
            Some(value),
            crew::body(method),
            "{method:?} as a phone writes it"
        );
        let response = answer(method);
        let body = response.encode().unwrap();
        assert_eq!(ApiResponse::decode(method, &body).unwrap(), response);
    }
}

#[test]
fn what_the_computer_says_is_read_whole() {
    for (method, what) in [
        (Method::CrewOverview, "crew.overview"),
        (Method::CrewTaskDetail, "crew.taskDetail"),
        (Method::CrewTranscript, "crew.transcript"),
        (Method::MergeCrewTasks, "crew.mergeTasks"),
        (Method::SendCrewTask, "crew.send"),
        (Method::CrewChoices, "crew.memberChoices"),
        (Method::CrewHostUsage, "crew.hostUsage"),
        (Method::CrewHandbook, "crew.handbook"),
    ] {
        let body = answer(method).encode().unwrap();
        let written: Value = serde_json::from_slice(&body).unwrap();
        // What was said is all still there; only what is left out by default is added.
        holds(&written, &answer_json(method), what);
    }
}

#[track_caller]
fn holds(written: &Value, said: &Value, at: &str) {
    match (written, said) {
        (Value::Object(written), Value::Object(said)) => {
            for (name, value) in said {
                let place = format!("{at}.{name}");
                // Left out when it says nothing.
                if let Some(found) = written.get(name) {
                    holds(found, value, &place);
                } else {
                    assert!(
                        matches!(value, Value::Bool(false)),
                        "{place} was lost: {value}"
                    );
                }
            }
        }
        (Value::Array(written), Value::Array(said)) => {
            assert_eq!(written.len(), said.len(), "{at}");
            for (index, (written, said)) in written.iter().zip(said).enumerate() {
                holds(written, said, &format!("{at}[{index}]"));
            }
        }
        _ => assert_eq!(written, said, "{at}"),
    }
}

/// Every word and field a newer computer may add.
#[test]
fn a_newer_computers_words_read_as_unknown_and_its_fields_are_left_aside() {
    fn newer(value: &mut Value) {
        match value {
            Value::Object(fields) => {
                for (name, value) in fields.iter_mut() {
                    let is_word = matches!(
                        name.as_str(),
                        "state"
                            | "next"
                            | "reason"
                            | "why"
                            | "kind"
                            | "how"
                            | "to"
                            | "what"
                            | "when"
                            | "result"
                            | "window"
                            | "source"
                            | "problem"
                            | "workspace"
                            | "need"
                            | "icon"
                            | "color"
                            | "cause"
                            | "by"
                            | "engine"
                    );
                    // A time is not a word, whatever its field is called.
                    let is_time = value
                        .as_str()
                        .is_some_and(|text| text.parse::<cm_chat_proto::Timestamp>().is_ok());
                    if is_word && value.is_string() && !is_time {
                        *value = json!("addedLater");
                    } else {
                        newer(value);
                    }
                }
                fields.insert("addedLater".to_owned(), json!({ "deep": [1] }));
            }
            Value::Array(list) => list.iter_mut().for_each(newer),
            _ => {}
        }
    }
    for method in crew_methods() {
        // A page's `next` is a cursor, not a word.
        let mut value = answer_json(method);
        newer(&mut value);
        ApiResponse::decode(method, value.to_string().as_bytes())
            .unwrap_or_else(|error| panic!("{method:?}: {error}"));
    }
    let mut value = crew::task_json();
    newer(&mut value);
    let read: CrewTask = from_json(value);
    assert_eq!(read.state, CrewTaskState::Unknown);
    assert_eq!(read.next, CrewNext::Unknown);
    let mut value = crew::project_json();
    newer(&mut value);
    let read: CrewProject = from_json(value);
    assert_eq!(read.members[0].avatar, CrewAvatar::Unknown);
    let worker: CrewWorker = from_json(json!({ "worker": { "cloud": 7 }, "name": "x" }));
    assert_eq!(worker.worker, CrewWorkerRef::Unknown);
    let waiting: CrewGoalWaiting = from_json(json!({ "reason": "paused", "why": "addedLater" }));
    assert_eq!(waiting.why, Some(CrewGoalWaitWhy::Unknown));
    let item: CrewTranscriptItem = from_json(json!({ "kind": "hologram", "x": 1 }));
    assert_eq!(item, CrewTranscriptItem::Unknown);
    let change: CrewChange = from_json(json!({ "kind": "orchestra", "x": 1 }));
    assert_eq!(change, CrewChange::Unknown);
}

/// An older computer, or one that knows little, leaves most out.
#[test]
fn a_sparse_answer_reads_with_what_is_left_out() {
    let task: CrewTask = from_json(json!({
        "id": TASK, "goal": GOAL, "project": PROJECT, "createdAt": AT, "since": AT,
    }));
    assert_eq!(task.state, CrewTaskState::Unknown);
    assert_eq!(task.chat, None);
    assert_eq!(task.runs, CrewRunsWith::default());
    assert!(task.runs.takes_effort, "only a known model takes none");
    let project: CrewProject = from_json(json!({
        "id": PROJECT, "createdAt": AT, "updatedAt": AT,
    }));
    assert!(project.members.is_empty());
    let waiting: CrewGoalWaiting = from_json(json!({
        "reason": "claude_not_ready", "detail": "in English",
    }));
    assert_eq!(
        waiting.why, None,
        "an older computer's words are all there is"
    );
    let overview = ApiResponse::decode(Method::CrewOverview, b"{}").unwrap();
    assert!(matches!(overview, ApiResponse::CrewOverview(overview) if overview.next.is_none()));
}

#[test]
fn what_a_task_works_with_reads_loosely_is_cut_and_is_not_in_a_log() {
    let of = |runs: Value| -> CrewRunsWith {
        let mut value = crew::task_json();
        for (name, value_of) in runs.as_object().unwrap() {
            value[name] = value_of.clone();
        }
        let task: CrewTask = from_json(value);
        task.runs
    };
    let whole = of(json!({}));
    assert_eq!(
        serde_json::to_value(&whole).unwrap(),
        json!({
            "model": "gpt-5.5-codex", "modelName": "GPT-5.5-Codex", "effort": "xhigh",
            "takesEffort": false, "tier": "priority", "tierName": "Fast",
        })
    );
    let printed = format!("{whole:?}");
    for said in ["gpt", "GPT", "xhigh", "priority", "Fast"] {
        assert!(!printed.contains(said), "{printed} shows {said}");
    }
    let odd = of(json!({
        "model": 7, "modelName": " ", "effort": null, "takesEffort": "no", "tier": ["x"],
        "tierName": {},
    }));
    assert_eq!(odd, CrewRunsWith::default());
    let long = of(json!({ "modelName": "漢".repeat(limits::CREW_RUNS_BYTES) }));
    let name = long.model_name.unwrap();
    assert!(name.len() <= limits::CREW_RUNS_BYTES && name.chars().all(|each| each == '漢'));
}

/// Nothing a phone sends is taken with a field, a kind or a word this version does not know, at
/// any depth; `api_tolerance.rs` adds one field at the top of every request.
#[test]
fn requests_are_read_strictly_at_every_depth() {
    let card = |extra: Value| {
        let mut body = crew::body(Method::AddCrewMember).unwrap();
        for (name, value) in extra.as_object().unwrap() {
            body["member"][name] = value.clone();
        }
        body
    };
    let cases = [
        (Method::AddCrewMember, card(json!({ "isHeld": true }))),
        (Method::AddCrewMember, card(json!({ "engine": "cloud" }))),
        (Method::AddCrewMember, card(json!({ "engine": "unknown" }))),
        (
            Method::AddCrewMember,
            card(json!({ "worker": { "cloud": "x" } })),
        ),
        (Method::AddCrewMember, card(json!({ "worker": "unknown" }))),
        (
            Method::AddCrewMember,
            card(json!({ "worker": { "agent": "../x" } })),
        ),
        (
            Method::AddCrewMember,
            card(json!({ "avatar": { "kind": "icon", "icon": "robot", "color": "blue" } })),
        ),
        (
            Method::AddCrewMember,
            card(json!({ "avatar": { "kind": "icon", "icon": "code", "color": "blue", "x": 1 } })),
        ),
        (
            Method::AddCrewMember,
            card(json!({ "avatar": { "kind": "hologram" } })),
        ),
        (
            Method::AddCrewMember,
            card(json!({ "avatar": { "kind": "image", "version": "../a.png" } })),
        ),
        (
            Method::CloseCrewTask,
            json!({ "task": TASK, "how": "burned" }),
        ),
        (
            Method::CloseCrewTask,
            json!({ "task": TASK, "how": "unknown" }),
        ),
        (
            Method::CloseCrewTask,
            json!({ "task": TASK, "how": "merged" }),
        ),
        (
            Method::CrewTaskText,
            json!({ "task": TASK, "of": "worktree" }),
        ),
        (Method::CrewGoal, json!({ "goal": "../o1" })),
        (Method::CrewGoal, json!({ "goal": "O1A2B3" })),
        (Method::StopCrewTask, json!({ "task": "g1a2b3" })),
        (Method::CrewHandbook, json!({ "project": "/Users/me" })),
        (Method::CrewTasks, json!({})),
        (Method::CrewTasks, json!({ "goal": GOAL, "limit": 51 })),
        (Method::CrewTasks, json!({ "goal": GOAL, "limit": 0 })),
        (
            Method::CrewGoals,
            json!({ "project": PROJECT, "limit": 51 }),
        ),
        (
            Method::CrewTranscript,
            json!({ "task": TASK, "after": 1, "before": 2 }),
        ),
        (Method::MergeCrewTasks, json!({ "tasks": [] })),
        (Method::MergeCrewTasks, json!({ "tasks": vec![TASK; 51] })),
        (
            Method::CreateCrewProject,
            json!({ "key": "k", "folders": [] }),
        ),
        (
            Method::CreateCrewProject,
            json!({ "key": "k", "folders": ["/Users/me/app"] }),
        ),
        (
            Method::StartCrewGoal,
            json!({ "key": "k", "project": PROJECT, "text": "x", "folder": "~/app" }),
        ),
        (
            Method::StartCrewGoal,
            json!({ "key": "k", "project": PROJECT, "text": "  " }),
        ),
        (
            Method::StartCrewGoal,
            json!({ "key": "a b", "project": PROJECT, "text": "x" }),
        ),
        (
            Method::SendCrewGoal,
            json!({ "goal": GOAL, "key": "k", "text": "/compact" }),
        ),
        (
            Method::SendCrewGoal,
            json!({ "goal": GOAL, "key": "k", "text": "x", "images": vec!["i"; 6] }),
        ),
        (
            Method::SendCrewTask,
            json!({ "key": "k", "task": TASK, "text": "x".repeat(16 * 1024 + 1) }),
        ),
        (
            Method::AnswerCrewTask,
            json!({ "task": TASK, "question": "q", "answer": "" }),
        ),
        (
            Method::BeginCrewImage,
            json!({ "for": { "kind": "task", "task": TASK, "x": 1 }, "mediaType": "image/png", "bytes": 1 }),
        ),
        (
            Method::BeginCrewImage,
            json!({ "for": { "kind": "task", "task": TASK }, "mediaType": "image/heic", "bytes": 1 }),
        ),
        (
            Method::BeginCrewImage,
            json!({ "for": { "kind": "task", "task": TASK }, "mediaType": "image/png", "bytes": 0 }),
        ),
        (
            Method::SetCrewMemberImage,
            json!({ "project": PROJECT, "member": MEMBER, "crop": { "x": 0, "y": 0, "size": 1 } }),
        ),
        (
            Method::UpdateCrewProject,
            json!({ "project": PROJECT, "capacities": [{ "name": "a", "limit": 1, "x": 1 }] }),
        ),
        (Method::SetVisible, json!({ "goal": "nope" })),
        (Method::SetVisible, json!({ "task": "o1a2b3" })),
    ];
    for (method, value) in cases {
        let decoded = ApiRequest::decode(method, value.to_string().as_bytes());
        assert!(decoded.is_err(), "{method:?} took {value}");
    }
    // Sizes are the phone's to know.
    let long = json!({ "key": "k", "task": TASK, "text": "x".repeat(16 * 1024 + 1) });
    let error = ApiRequest::decode(Method::SendCrewTask, long.to_string().as_bytes())
        .unwrap_err()
        .to_api_error();
    assert_eq!(
        error,
        ApiError::TooLarge {
            field: "text".to_owned(),
            limit: 16 * 1024
        }
    );
}

/// A phone looks for a goal's closed tasks with the project's id beside it.
#[test]
fn tasks_are_asked_for_by_project_and_goal_at_once() {
    let body = json!({ "project": PROJECT, "goal": GOAL, "closed": true });
    let read = ApiRequest::decode(Method::CrewTasks, body.to_string().as_bytes()).unwrap();
    let ApiRequest::CrewTasks(query) = &read else {
        panic!("{read:?}");
    };
    assert_eq!(query.project.as_deref(), Some(PROJECT));
    assert_eq!(query.goal.as_deref(), Some(GOAL));
    let written: Value = serde_json::from_slice(&read.encode().unwrap()).unwrap();
    assert_eq!(written, body);
}

/// A project of a computer that does not say it yet, or whose handbook the person wrote last.
#[test]
fn a_handbook_nobody_changed_leaves_its_time_out() {
    let mut said = crew::project_json();
    said.as_object_mut().unwrap().remove("handbookChangedAt");
    let project: CrewProject = from_json(said.clone());
    assert_eq!(project.handbook_changed_at, None);
    assert_eq!(serde_json::to_value(&project).unwrap(), said);
}

#[test]
fn a_draft_becomes_a_card_a_computer_takes() {
    let draft: CrewMemberDraft = from_json(json!({
        "name": "後端", "worker": { "account": INSTANCE },
        "avatar": { "kind": "addedLater" }, "engine": "addedLater", "seats": 2,
    }));
    let card = NewCrewMember::from(draft);
    assert_eq!((card.avatar.clone(), card.engine), (None, None));
    let body = json!({ "lineup": crew::LINEUP, "members": [serde_json::to_value(&card).unwrap()] });
    assert!(ApiRequest::decode(Method::ApplyCrewLineup, body.to_string().as_bytes()).is_ok());
}

#[test]
fn speaking_counts_as_sending_and_a_goal_as_a_conversation_started() {
    for method in [
        Method::SendCrewGoal,
        Method::SendCrewTask,
        Method::AnswerCrewTask,
    ] {
        assert_eq!(method.rate_classes(), [RateClass::Request, RateClass::Send]);
    }
    assert_eq!(
        Method::StartCrewGoal.rate_classes(),
        [RateClass::Request, RateClass::StartChat]
    );
    assert_eq!(
        Method::BeginCrewImage.rate_classes(),
        [RateClass::Request, RateClass::AddImage]
    );
    for method in crew_methods() {
        assert!(
            method.rate_classes().contains(&RateClass::Request),
            "{method:?}"
        );
    }
}

// --- a phone and its computer ------------------------------------------------------------------

struct Pair {
    client: PhoneClient<&'static str>,
    dispatcher: Dispatcher,
    computer: FakeComputer,
    limits: RateLimits,
}

fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(60)
}

impl Pair {
    fn new(capabilities: PhoneCapabilities) -> Self {
        let mut pair = Self {
            client: PhoneClient::new(),
            dispatcher: Dispatcher::new(capabilities),
            computer: FakeComputer::default(),
            limits: RateLimits::new(),
        };
        let hello = cm_chat_proto::ChatHello {
            protocol: 1,
            capabilities: cm_chat_proto::Capability::V1.to_vec(),
        };
        pair.call(GetComputer {
            chat: hello,
            features: Vec::new(),
        })
        .unwrap();
        pair.computer.calls.clear();
        pair
    }

    fn answer(&mut self, request: &Request) -> Reply<&'static str> {
        let result = self.dispatcher.handle(
            &mut self.computer,
            &mut self.limits,
            request,
            Instant::now(),
        );
        self.client
            .on_response(Response {
                id: request.id,
                result,
            })
            .unwrap()
    }

    fn call<R: Call>(&mut self, request: R) -> Result<ApiResponse, ApiError> {
        let (_, message) = self.client.call(request, deadline(), "test").unwrap();
        let Message::Request(request) = message else {
            panic!("not a request");
        };
        match self.answer(&request) {
            Reply::Answer { result, .. } => result.map_err(|error| match error {
                CallError::Refused(error) => error,
                CallError::Unreadable(_) => ApiError::Internal,
            }),
            Reply::Resynced(_) => panic!("not a resync"),
        }
    }

    fn deliver(&mut self, message: Option<Message>) -> Option<Delivery> {
        let Message::Event(event) = message? else {
            panic!("not an event");
        };
        Some(self.client.on_event(&event, deadline()))
    }

    fn change(&mut self, change: &CrewChange) -> Option<Delivery> {
        let message = self.dispatcher.streams().crew_event(change).unwrap();
        self.deliver(message)
    }

    fn batch(&mut self, batch: &CrewTaskEvents, queued: usize) -> Option<Delivery> {
        let message = self
            .dispatcher
            .streams()
            .task_events(batch, queued)
            .unwrap();
        self.deliver(message)
    }
}

fn batch(from: u64, text: &str) -> CrewTaskEvents {
    from_json(json!({
        "task": TASK, "from": from, "to": from + 1,
        "events": [{ "seq": from, "at": AT, "item": { "kind": "text", "text": { "text": text } } }],
    }))
}

#[test]
fn a_phone_follows_the_crew_and_starts_over_after_a_gap() {
    let mut pair = Pair::new(PhoneCapabilities::default());
    assert!(pair.client.serves(Method::CrewOverview));
    let change = CrewChange::Goal {
        goal: Box::new(goal()),
    };
    assert!(pair.change(&change).is_none(), "nothing before watching");
    let Ok(ApiResponse::WatchCrew(watching)) = pair.call(WatchCrew {}) else {
        panic!("not watching");
    };
    assert_eq!(
        pair.call(WatchCrew {}),
        Ok(ApiResponse::WatchCrew(watching)),
        "asking again keeps the subscription"
    );
    assert!(matches!(pair.change(&change), Some(Delivery::Crew(got)) if got == change));
    for each in [
        CrewChange::Project {
            project: Box::new(project()),
        },
        CrewChange::ProjectRemoved {
            project: PROJECT.to_owned(),
        },
        CrewChange::GoalRemoved {
            goal: GOAL.to_owned(),
        },
        CrewChange::Task {
            task: Box::new(task()),
        },
        CrewChange::Worker {
            worker: Box::new(from_json(crew::worker_json())),
        },
        CrewChange::WorkerRemoved {
            worker: CrewWorkerRef::Agent("a7k2".to_owned()),
        },
        CrewChange::Lineup {
            lineup: Box::new(from_json::<CrewLineup>(crew::lineup_json())),
        },
        CrewChange::Pause {
            pause: from_json(json!({ "isPaused": true })),
        },
        CrewChange::Handbook {
            project: PROJECT.to_owned(),
            updated_at: None,
            by: None,
        },
        CrewChange::Reload,
    ] {
        assert!(matches!(pair.change(&each), Some(Delivery::Crew(got)) if got == each));
        let event = ApiEvent::Crew(each);
        let body = event.encode().unwrap();
        assert_eq!(ApiEvent::decode(event.kind(), &body).unwrap(), event);
    }
    // One event goes missing on the way.
    let _lost = pair.dispatcher.streams().crew_event(&change).unwrap();
    let Some(Delivery::Resync(Message::Request(request))) = pair.change(&change) else {
        panic!("no resync");
    };
    assert_eq!(request.method, "crew.watch");
    assert!(matches!(
        pair.answer(&request),
        Reply::Resynced(Ok(ApiResponse::WatchCrew(again)))
            if again.subscription == watching.subscription
    ));
    assert!(matches!(pair.change(&change), Some(Delivery::Crew(_))));
    pair.call(UnwatchCrew {}).unwrap();
    assert!(pair.change(&change).is_none());
}

#[test]
fn a_phone_follows_a_task_and_fetches_what_it_missed() {
    let mut pair = Pair::new(PhoneCapabilities::default());
    let follow = || FollowCrewTask {
        task: TASK.to_owned(),
    };
    let Ok(ApiResponse::FollowCrewTask(following)) = pair.call(follow()) else {
        panic!("not following");
    };
    assert_eq!(following.sequence, 1);
    assert!(
        matches!(pair.batch(&batch(4, "好"), 0), Some(Delivery::CrewTask(got)) if got.events.len() == 1)
    );
    // Too large, or while the phone lags: out empty, so that the phone fetches it.
    let large = batch(5, &"x".repeat(limits::MAX_BATCH_BYTES));
    for (batch, queued) in [(large, 0), (batch(6, "y"), limits::MAX_LAG_BYTES + 1)] {
        let Some(Delivery::CrewTask(got)) = pair.batch(&batch, queued) else {
            panic!("not delivered");
        };
        assert!(got.events.is_empty());
        assert_eq!((got.from, got.to), (batch.to, batch.to));
    }
    let _lost = pair.dispatcher.streams().task_events(&batch(7, "z"), 0);
    let Some(Delivery::Resync(Message::Request(request))) = pair.batch(&batch(8, "z"), 0) else {
        panic!("no resync");
    };
    assert_eq!(request.method, "crew.followTask");
    assert!(matches!(
        pair.answer(&request),
        Reply::Resynced(Ok(ApiResponse::FollowCrewTask(CrewFollowing { subscription, .. })))
            if subscription == following.subscription
    ));
    assert!(matches!(
        pair.batch(&batch(9, "z"), 0),
        Some(Delivery::CrewTask(_))
    ));
    pair.call(UnfollowCrewTask {
        task: TASK.to_owned(),
    })
    .unwrap();
    assert!(pair.batch(&batch(10, "z"), 0).is_none());
}

#[test]
fn a_session_follows_a_few_tasks_and_none_that_is_not_there() {
    let mut pair = Pair::new(PhoneCapabilities::default());
    let follow = |id: &str| FollowCrewTask {
        task: id.to_owned(),
    };
    assert_eq!(
        pair.call(follow("tzzzzz")),
        Err(ApiError::NotFound {
            what: cm_remote::api::Missing::Task
        })
    );
    for index in 0..limits::MAX_FOLLOWED_TASKS {
        pair.call(follow(&format!("t0000{index}"))).unwrap();
    }
    assert_eq!(
        pair.call(follow(TASK)),
        Err(ApiError::Busy {
            reason: BusyReason::Subscriptions
        }),
        "the one that was not there took no place, and no more fit"
    );
    pair.call(follow("t00001")).unwrap();
}

#[test]
fn losing_the_switch_to_view_closes_the_crews_streams() {
    let mut pair = Pair::new(PhoneCapabilities::default());
    pair.call(WatchCrew {}).unwrap();
    pair.call(FollowCrewTask {
        task: TASK.to_owned(),
    })
    .unwrap();
    pair.dispatcher
        .set_capabilities(PhoneCapabilities::none())
        .unwrap();
    assert!(!pair.dispatcher.streams().is_watching_crew());
    assert!(!pair.dispatcher.streams().is_following_task(TASK));
}

/// A phone that may only stop may stop; what makes the crew move is refused before the computer
/// hears of it. Every method has its rows in `api_capabilities.rs`.
#[test]
fn a_new_phone_may_look_and_stop_but_not_command() {
    let mut pair = Pair::new(PhoneCapabilities::default());
    pair.call(StopCrewTask {
        task: TASK.to_owned(),
    })
    .unwrap();
    assert_eq!(
        pair.call(SendCrewGoal {
            goal: GOAL.to_owned(),
            key: "k".to_owned(),
            text: "做".to_owned(),
            images: Vec::new(),
        }),
        Err(ApiError::NotAllowed {
            capability: cm_remote::api::PhoneCapability::FullAccess
        })
    );
    assert_eq!(pair.computer.calls, ["crew"]);
}

#[test]
fn pictures_go_up_in_parts_for_whom_they_were_begun() {
    let mut pair = Pair::new(PhoneCapabilities::all());
    let data = png(100);
    let upload = |pair: &mut Pair, owner: CrewImageFor| {
        let image =
            OutgoingCrewImage::new(owner, cm_chat_proto::ImageType::Png, data.clone()).unwrap();
        let Ok(ApiResponse::BeginCrewImage(upload)) = pair.call(image.begin()) else {
            panic!("not begun");
        };
        let parts: Vec<_> = image.parts(&upload).collect();
        for part in parts {
            pair.call(part).unwrap();
        }
        upload
    };
    let goal = CrewImageFor::Goal {
        goal: GOAL.to_owned(),
    };
    let begun = upload(&mut pair, goal.clone());
    // It is no account's, and no member's picture.
    assert!(
        pair.call(cm_remote::api::OutgoingImage::finish(&begun))
            .is_err()
    );
    let set = |upload: &cm_remote::api::ImageUpload| SetCrewMemberImage {
        project: PROJECT.to_owned(),
        member: MEMBER.to_owned(),
        upload: Some(upload.upload.clone()),
        crop: None,
    };
    assert!(pair.call(set(&begun)).is_err());
    let finished = pair.call(OutgoingCrewImage::finish(&begun));
    assert!(matches!(finished, Ok(ApiResponse::FinishCrewImage(_))));
    assert_eq!(pair.computer.crew_images[0].owner, goal);
    assert_eq!(pair.computer.crew_images[0].bytes, data);

    let member = CrewImageFor::Member {
        project: PROJECT.to_owned(),
        member: MEMBER.to_owned(),
    };
    let begun = upload(&mut pair, member.clone());
    assert!(pair.call(OutgoingCrewImage::finish(&begun)).is_err());
    let mut other = set(&begun);
    other.member = "m00009".to_owned();
    assert!(pair.call(other).is_err(), "another member's");
    pair.call(set(&begun)).unwrap();
    assert_eq!(pair.computer.crew_images[1].owner, member);
    let half = BeginCrewImage {
        owner: goal,
        media_type: cm_chat_proto::ImageType::Png,
        bytes: 100,
    };
    let Ok(ApiResponse::BeginCrewImage(half)) = pair.call(half) else {
        panic!("not begun");
    };
    assert_eq!(
        pair.call(OutgoingCrewImage::finish(&half)),
        Err(ApiError::UploadOffset { expected: 0 })
    );
}

/// The largest of each thing a phone is sent whole.
#[test]
fn the_largest_project_goal_and_task_fit_where_they_go() {
    let wide = |count: usize| "漢".repeat(count);
    let mut member = crew::member_json();
    member["name"] = json!(wide(limits::MAX_CREW_NAME_CHARS));
    member["note"] = json!(wide(limits::MAX_CREW_NOTE_CHARS));
    let mut largest = crew::project_json();
    largest["members"] = json!(vec![member; 64]);
    let largest: CrewProject = from_json(largest);
    let response = ApiResponse::UpdateCrewProject(largest);
    assert!(response.encode().unwrap().len() <= limits::MAX_BODY_BYTES * 3 / 4);

    let cut = |bytes: usize| "x".repeat(bytes);
    let mut task = crew::task_json();
    task["question"]["text"]["text"] = json!(cut(limits::CREW_QUESTION_BYTES));
    task["question"]["options"] = json!(vec![wide(200); 6]);
    task["summary"] = json!(cut(limits::CREW_LINE_BYTES));
    let task: CrewTask = from_json(task);
    let body = ApiResponse::StopCrewTask(task.clone()).encode().unwrap();
    assert!(body.len() <= limits::MAX_BATCH_BYTES);
    let merges = CrewMerges { merges: Vec::new() };
    assert!(ApiResponse::MergeCrewTasks(merges).encode().is_ok());

    let mut handbook = answer_json(Method::CrewHandbook);
    handbook["text"] = json!("\"".repeat(limits::MAX_CREW_HANDBOOK_BYTES));
    handbook["before"] = json!("\n".repeat(limits::MAX_CREW_HANDBOOK_BYTES));
    let handbook: cm_remote::api::CrewHandbook = from_json(handbook);
    assert!(ApiResponse::CrewHandbook(handbook).encode().is_ok());
}

#[test]
fn a_refusal_of_the_crew_reads_back_and_an_older_phone_keeps_its_category() {
    let refusal = ApiError::Crew {
        reason: CrewRefusal::Secret,
        field: Some("note".to_owned()),
        line: Some(3),
    };
    assert_eq!(ApiError::from_remote(&refusal.to_remote()), refusal);
    let newer = cm_remote::RemoteError {
        code: cm_remote::ErrorCode::BadRequest,
        message: r#"{"code":"crew","params":{"reason":"addedLater"}}"#.to_owned(),
    };
    assert_eq!(
        ApiError::from_remote(&newer),
        ApiError::Crew {
            reason: CrewRefusal::Unknown,
            field: None,
            line: None
        }
    );
}

#[test]
fn debug_output_leaves_out_what_is_said() {
    for request in crew::sound_requests() {
        let printed = format!("{request:?}");
        assert!(!printed.contains("登入"), "{printed}");
    }
    let said = [
        format!(
            "{:?}",
            from_json::<SendCrewGoal>(crew::body(Method::SendCrewGoal).unwrap())
        ),
        format!(
            "{:?}",
            from_json::<cm_remote::api::CrewHandbook>(answer_json(Method::CrewHandbook))
        ),
    ];
    for printed in said {
        assert!(
            !printed.contains("表單") && !printed.contains("測試"),
            "{printed}"
        );
    }
    let _ = CrewGoalState::ALL;
}

/// A merge's result as a phone built before `isHandedIn` reads it.
#[derive(Debug, PartialEq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum OlderMergeResult {
    Merged,
    Nothing,
    Conflict,
    Refused,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, serde::Deserialize)]
struct OlderMerge {
    result: OlderMergeResult,
    #[serde(default)]
    reason: Option<String>,
}

/// A task the project's queue took: a phone that knows reads it was handed in; one built
/// before reads it went (`merged`), with the computer's words, never that it was refused.
#[test]
fn a_merge_handed_in_reads_as_gone_by_a_phone_that_does_not_know_it() {
    let handed = cm_remote::api::CrewMerge {
        task: task(),
        result: cm_remote::api::CrewMergeResult::Merged,
        files: Vec::new(),
        reason: Some("Handed in to the project's merge queue.".into()),
        is_handed_in: true,
    };
    let written = serde_json::to_value(&handed).unwrap();
    assert_eq!(written["isHandedIn"], true, "{written}");
    let read: cm_remote::api::CrewMerge = from_json(written.clone());
    assert!(read.is_handed_in);
    let older: OlderMerge = serde_json::from_value(written).unwrap();
    assert_eq!(older.result, OlderMergeResult::Merged);
    assert!(
        older
            .reason
            .is_some_and(|reason| reason.contains("merge queue"))
    );
    // Not handed in, the field is left out and reads false.
    let merged = cm_remote::api::CrewMerge {
        is_handed_in: false,
        ..handed
    };
    let written = serde_json::to_value(&merged).unwrap();
    assert!(written.get("isHandedIn").is_none(), "{written}");
    assert!(!from_json::<cm_remote::api::CrewMerge>(written).is_handed_in);
}
