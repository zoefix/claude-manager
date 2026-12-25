//! An account's list between a phone and its computer: what each side writes is read back whole,
//! a newer computer's answers still read, a phone's requests are read strictly, the stream starts
//! over after a gap, and nothing a person wrote reaches a log.
#![allow(clippy::unwrap_used)]

mod api_support;

use std::time::{Duration, Instant};

use api_support::list::{self, CHILD, PROJECT, answer_json, child_json, row_json};
use api_support::{FakeComputer, INSTANCE, SESSION, chat, chat_json, from_json};
use cm_chat_proto::Provider;
use cm_remote::api::{
    AccountList, ApiError, ApiEvent, ApiRequest, ApiResponse, Call, CallError, Delivery,
    Dispatcher, GetComputer, ListChange, ListChanges, ListChat, ListOrigin, ListSource,
    ListTaskKind, ListTitleFrom, Method, OpenPlace, PhoneCapabilities, PhoneClient, RateLimits,
    Reply, UnwatchList, WatchList, limits,
};
use cm_remote::{ErrorCode, Message, Request, Response};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

fn list_methods() -> impl Iterator<Item = Method> {
    Method::ALL
        .iter()
        .copied()
        .filter(|method| method.name().starts_with("list."))
}

#[test]
fn every_method_has_a_sound_request_and_an_answer_that_go_through_the_codec_and_back() {
    let requests = list::sound_requests();
    let methods: Vec<Method> = requests.iter().map(ApiRequest::method).collect();
    assert_eq!(methods, list_methods().collect::<Vec<_>>());
    for request in requests {
        let body = request.encode().unwrap();
        assert_eq!(
            ApiRequest::decode(request.method(), &body).unwrap(),
            request
        );
        let answer = list::answer(request.method());
        let body = answer.encode().unwrap();
        assert_eq!(ApiResponse::decode(answer.method(), &body).unwrap(), answer);
    }
}

#[test]
fn what_the_computer_says_is_read_whole() {
    let ApiResponse::GetList(page) = list::answer(Method::GetList) else {
        panic!("not a list");
    };
    let written = serde_json::to_value(&page).unwrap();
    assert_eq!(written, answer_json(Method::GetList));
    let row = &page.rows[0];
    assert_eq!(row.chat, chat());
    assert_eq!(row.title_from, ListTitleFrom::Custom);
    assert_eq!(row.pin, Some(0));
    assert_eq!(
        row.origin,
        Some(ListOrigin::Account {
            account: INSTANCE.parse().unwrap()
        })
    );
    assert_eq!(row.tasks[0].kind, ListTaskKind::Agent);
    assert_eq!(row.more_tasks, 2);
    let child = &page.rows[1];
    assert_eq!(child.parent.as_deref(), Some(SESSION));
    assert_eq!(child.chat.session, CHILD);
    assert_eq!(
        page.summary.as_ref().map(|summary| summary.source),
        Some(ListSource::Live)
    );
}

#[test]
fn a_newer_computers_words_read_as_unknown_and_its_fields_are_left_aside() {
    let mut row = row_json();
    row["titleFrom"] = json!("dream");
    row["state"] = json!("dreaming");
    row["need"] = json!({ "kind": "telepathy" });
    row["origin"] = json!({ "kind": "watch", "wrist": "left" });
    row["tasks"][0]["kind"] = json!("swarm");
    row["glow"] = json!(true);
    let read: ListChat = from_json(row);
    assert_eq!(read.title_from, ListTitleFrom::Unknown);
    assert_eq!(read.state, cm_chat_proto::ConversationState::Unknown);
    assert_eq!(read.need, Some(cm_chat_proto::ChatNeed::Unknown));
    assert_eq!(read.origin, Some(ListOrigin::Unknown));
    assert_eq!(read.tasks[0].kind, ListTaskKind::Unknown);

    // A need of a kind it knows whose fields it cannot read is no need it can word.
    let mut row = row_json();
    row["need"] = json!({ "kind": "approval", "tool": 7 });
    assert_eq!(from_json::<ListChat>(row).need, None);

    let sparse: ListChat = from_json(json!({
        "chat": chat_json(), "project": PROJECT, "title": "x", "updatedAt": api_support::AT,
    }));
    assert_eq!(sparse.state, cm_chat_proto::ConversationState::Unknown);
    assert!(sparse.tasks.is_empty() && sparse.pin.is_none() && sparse.rev == 0);
    assert_eq!(sparse.provider, Provider::Claude);

    let mut page = answer_json(Method::GetList);
    page["summary"]["source"] = json!("cloud");
    page["mood"] = json!("calm");
    let page: AccountList = from_json(page);
    assert_eq!(
        page.summary.map(|summary| summary.source),
        Some(ListSource::Unknown)
    );

    let changes: ListChanges = from_json(json!({
        "account": INSTANCE, "revision": 9,
        "changes": [{ "kind": "sparkle", "at": 1 }, { "kind": "reload" }],
    }));
    assert_eq!(changes.changes, [ListChange::Unknown, ListChange::Reload]);
}

/// What a phone that knows of Claude alone was sent before is what it is sent now.
#[test]
fn a_row_names_whom_it_is_with_unless_that_is_claude() {
    let claudes: ListChat = from_json(row_json());
    assert_eq!(claudes.provider, Provider::Claude);
    let sent = serde_json::to_value(&claudes).unwrap();
    assert_eq!(sent.get("provider"), None);
    for (said, read) in [("codex", Provider::Codex), ("another", Provider::Unknown)] {
        let mut row = row_json();
        row["provider"] = json!(said);
        assert_eq!(from_json::<ListChat>(row).provider, read);
    }
    let codexs = ListChat {
        provider: Provider::Codex,
        ..claudes
    };
    let sent = serde_json::to_value(&codexs).unwrap();
    assert_eq!(sent["provider"], "codex");
}

fn refused(method: Method, body: Value) -> ApiError {
    ApiRequest::decode(method, body.to_string().as_bytes())
        .map(|request| panic!("{method:?} took {request:?}"))
        .unwrap_err()
        .to_api_error()
}

fn invalid(field: &str) -> ApiError {
    ApiError::Invalid {
        field: field.to_owned(),
    }
}

#[test]
fn requests_are_read_strictly() {
    let with = |method: Method, extra: Value| {
        let mut body = list::body(method).unwrap();
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        body
    };
    for method in list_methods() {
        assert_eq!(
            refused(method, with(method, json!({ "path": "/etc" }))),
            invalid("body"),
            "{method:?} takes no field this version does not know"
        );
    }
    let over = limits::MAX_LIST_ROWS + 1;
    assert_eq!(
        refused(
            Method::GetList,
            with(Method::GetList, json!({ "rows": over }))
        ),
        invalid("rows")
    );
    assert_eq!(
        refused(
            Method::GetList,
            with(Method::GetList, json!({ "after": "../x" }))
        ),
        invalid("after")
    );
    for project in ["/Users/me/app", "g1a2b3", "J0123456789ABCDEF01234567", ""] {
        assert_eq!(
            refused(
                Method::ListRows,
                with(Method::ListRows, json!({ "project": project }))
            ),
            invalid("project"),
            "{project}"
        );
    }
    for limit in [0, limits::MAX_LIST_ROWS_PAGE + 1] {
        assert_eq!(
            refused(
                Method::ListRows,
                with(Method::ListRows, json!({ "limit": limit }))
            ),
            invalid("limit")
        );
    }
    assert_eq!(
        refused(
            Method::ListPath,
            json!({ "account": INSTANCE, "project": PROJECT, "session": SESSION })
        ),
        invalid("project"),
        "one of the two"
    );
    assert_eq!(
        refused(Method::ListPath, json!({ "account": INSTANCE })),
        invalid("project")
    );
    assert_eq!(
        refused(
            Method::ListPath,
            json!({ "account": INSTANCE, "session": "../../x" })
        ),
        invalid("session")
    );
    let long = "字".repeat(limits::MAX_CONVERSATION_TITLE_CHARS + 1);
    assert_eq!(
        refused(
            Method::RenameChat,
            with(Method::RenameChat, json!({ "title": long }))
        ),
        ApiError::TooLarge {
            field: "title".to_owned(),
            limit: limits::MAX_CONVERSATION_TITLE_CHARS as u64
        }
    );
    for bad in ["two\nlines", "bell\u{7}"] {
        assert_eq!(
            refused(
                Method::RenameChat,
                with(Method::RenameChat, json!({ "title": bad }))
            ),
            invalid("title")
        );
    }
    // Blanks around it are taken off before counting, and nothing at all is the automatic one.
    for fine in ["", "   ", "  修正登入頁  "] {
        let body = with(Method::RenameChat, json!({ "title": fine }));
        assert!(ApiRequest::decode(Method::RenameChat, body.to_string().as_bytes()).is_ok());
    }
    assert_eq!(
        refused(
            Method::RenameChat,
            with(
                Method::RenameChat,
                json!({ "chat": { "instance": INSTANCE, "session": "x" } })
            )
        ),
        invalid("chat.session")
    );
    assert_eq!(
        refused(
            Method::DeleteChat,
            with(Method::DeleteChat, json!({ "confirm": false }))
        ),
        invalid("confirm")
    );
    assert_eq!(
        refused(Method::DeleteChat, json!({ "chat": chat_json() })),
        invalid("body"),
        "a delete always says it was confirmed"
    );
    assert_eq!(
        refused(
            Method::MoveProject,
            with(Method::MoveProject, json!({ "direction": "top" }))
        ),
        invalid("body")
    );
    assert_eq!(
        refused(
            Method::StartInProject,
            with(Method::StartInProject, json!({ "mode": "bypass" }))
        ),
        invalid("confirmDangerous")
    );
}

#[test]
fn a_refusal_to_delete_reads_back_and_an_older_phone_keeps_its_category() {
    for (place, account) in [
        (OpenPlace::ThisComputer, None),
        (OpenPlace::Account, Some(INSTANCE.parse().unwrap())),
        (OpenPlace::Linux, None),
        (OpenPlace::Terminal, None),
        (OpenPlace::Unknown, None),
    ] {
        let error = ApiError::ChatOpen { place, account };
        let remote = error.to_remote();
        assert_eq!(remote.code, ErrorCode::Busy);
        assert_eq!(ApiError::from_remote(&remote), error);
    }
    let newer: ApiError = from_json(json!({ "code": "chatOpen", "params": { "place": "moon" } }));
    assert_eq!(
        newer,
        ApiError::ChatOpen {
            place: OpenPlace::Unknown,
            account: None
        }
    );
}

#[test]
fn debug_output_leaves_out_what_is_said() {
    let ApiResponse::GetList(page) = list::answer(Method::GetList) else {
        panic!("not a list");
    };
    let row = page.rows[0].clone();
    let changes = ListChanges {
        account: INSTANCE.parse().unwrap(),
        background: false,
        revision: 8,
        changes: vec![
            ListChange::Row {
                row: Box::new(row.clone()),
            },
            ListChange::Project {
                project: Box::new(page.projects[0].clone()),
            },
        ],
    };
    let ApiResponse::ListPath(path) = list::answer(Method::ListPath) else {
        panic!("not a path");
    };
    let requests: Vec<String> = list::sound_requests()
        .into_iter()
        .map(|request| match request {
            ApiRequest::RenameChat(rename) => format!("{rename:?}"),
            ApiRequest::StartInProject(start) => format!("{start:?}"),
            other => format!("{other:?}"),
        })
        .collect();
    let shown = [
        format!("{page:?}"),
        format!("{row:?}"),
        format!("{:?}", page.projects[0]),
        format!("{:?}", row.tasks[0]),
        format!("{changes:?}"),
        format!("{path:?}"),
        requests.join("\n"),
        format!("{:?}", ApiEvent::List(changes.clone())),
    ]
    .join("\n");
    for said in [
        "修正登入頁",
        "Fix the login",
        "npm test",
        "Look for the handler",
        "~/Developer",
        "登入頁的錯誤處理",
        "寫 README",
        "Work",
    ] {
        assert!(!shown.contains(said), "{said} in {shown}");
    }
}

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

    fn changes(&mut self, changes: &ListChanges) -> Option<Delivery> {
        let message = self.dispatcher.streams().list_event(changes).unwrap();
        let Message::Event(event) = message? else {
            panic!("not an event");
        };
        Some(self.client.on_event(&event, deadline()))
    }
}

fn watch(background: bool) -> WatchList {
    WatchList {
        account: INSTANCE.parse().unwrap(),
        background,
    }
}

#[test]
fn a_phone_follows_a_list_and_starts_over_after_a_gap() {
    let mut pair = Pair::new(PhoneCapabilities::default());
    assert!(pair.client.serves(Method::GetList));
    let changes = ListChanges {
        account: INSTANCE.parse().unwrap(),
        background: false,
        revision: 3,
        changes: vec![
            ListChange::Row {
                row: Box::new(from_json(child_json())),
            },
            ListChange::RowRemoved {
                session: SESSION.to_owned(),
            },
            ListChange::Order {
                projects: vec![PROJECT.to_owned()],
            },
            ListChange::ProjectRemoved {
                project: PROJECT.to_owned(),
            },
            ListChange::Summary {
                summary: from_json(list::summary_json()),
            },
            ListChange::Reload,
        ],
    };
    assert!(pair.changes(&changes).is_none(), "nothing before watching");
    let Ok(ApiResponse::WatchList(watching)) = pair.call(watch(false)) else {
        panic!("not watching");
    };
    assert_eq!(pair.computer.watched_list, Some(watch(false)));
    assert_eq!(
        pair.call(watch(true)),
        Ok(ApiResponse::WatchList(watching)),
        "asking again keeps the subscription"
    );
    assert_eq!(pair.computer.watched_list, Some(watch(true)));
    assert!(matches!(pair.changes(&changes), Some(Delivery::List(got)) if got == changes));
    let event = ApiEvent::List(changes.clone());
    let body = event.encode().unwrap();
    assert_eq!(ApiEvent::decode(event.kind(), &body).unwrap(), event);

    // One event goes missing on the way: the phone asks for the list it last asked for.
    let _lost = pair.dispatcher.streams().list_event(&changes).unwrap();
    let Some(Delivery::Resync(Message::Request(request))) = pair.changes(&changes) else {
        panic!("no resync");
    };
    assert_eq!(request.method, "list.watch");
    let asked: WatchList = serde_json::from_slice(&request.body).unwrap();
    assert_eq!(asked, watch(true));
    assert!(matches!(
        pair.answer(&request),
        Reply::Resynced(Ok(ApiResponse::WatchList(again)))
            if again.subscription == watching.subscription
    ));
    assert!(matches!(pair.changes(&changes), Some(Delivery::List(_))));
    pair.call(UnwatchList {}).unwrap();
    assert!(pair.changes(&changes).is_none());
    assert_eq!(pair.computer.watched_list, None);
}

#[test]
fn losing_the_switch_to_view_closes_the_lists_stream() {
    let mut pair = Pair::new(PhoneCapabilities::default());
    pair.call(watch(false)).unwrap();
    assert!(pair.dispatcher.streams().is_watching_list());
    pair.dispatcher
        .set_capabilities(PhoneCapabilities::none())
        .unwrap();
    assert!(!pair.dispatcher.streams().is_watching_list());
    assert_eq!(
        pair.call(watch(false)),
        Err(ApiError::NotAllowed {
            capability: cm_remote::api::PhoneCapability::View
        })
    );
}

#[test]
fn a_new_phone_may_rename_pin_and_arrange_but_not_delete() {
    let mut dispatcher = Dispatcher::new(PhoneCapabilities::default());
    let mut computer = FakeComputer::default();
    let mut limits = RateLimits::new();
    let mut ask = |request: &ApiRequest, computer: &mut FakeComputer| {
        let request = Request {
            id: cm_remote::RequestId(1),
            method: request.method().name().to_owned(),
            body: request.encode().unwrap(),
        };
        dispatcher
            .handle(computer, &mut limits, &request, Instant::now())
            .map_err(|error| ApiError::from_remote(&error))
    };
    for request in list::sound_requests() {
        let result = ask(&request, &mut computer);
        if request.method() == Method::DeleteChat {
            assert_eq!(
                result.unwrap_err(),
                ApiError::NotAllowed {
                    capability: cm_remote::api::PhoneCapability::FullAccess
                }
            );
        } else {
            assert!(result.is_ok(), "{:?}", request.method());
        }
    }
    assert!(
        computer
            .list
            .iter()
            .all(|request| request.method() != Method::DeleteChat),
        "the computer never heard of the delete"
    );
}

#[test]
fn starting_in_a_project_counts_as_starting_a_conversation() {
    let classes = Method::StartInProject.rate_classes();
    assert_eq!(classes, Method::StartChat.rate_classes());
    assert_eq!(
        Method::StartInProject.capabilities(),
        Method::StartChat.capabilities()
    );
}
