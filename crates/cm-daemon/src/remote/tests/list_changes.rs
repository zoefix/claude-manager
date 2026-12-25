//! What a phone changes in an account's list, through a real session: every change behind its
//! switches, checked again where the computer knows more, and recorded.

use cm_chat_proto::ChatRef;
use cm_proto::{RemoteAction, RemoteOutcome};
use cm_remote::api::{ApiError, Missing, OpenPlace, PhoneCapability};
use serde_json::json;

use super::api::{Api, connected, forbidden};
use super::list::{HOME_APP, WORK_APP, chat, fill, session};
use crate::remote::list::Running;
use crate::remote::testing::chats::account;
use crate::remote::testing::lists::in_use;

async fn activity_of(api: &Api) -> Vec<(RemoteAction, RemoteOutcome)> {
    api.activity()
        .await
        .into_iter()
        .filter(|entry| {
            !matches!(
                entry.action,
                RemoteAction::Paired | RemoteAction::SessionStarted
            )
        })
        .map(|entry| (entry.action, entry.outcome))
        .collect()
}

#[tokio::test(start_paused = true)]
async fn renaming_pinning_and_arranging_go_through_the_computers_handlers_and_are_recorded() {
    let mut api = connected().await;
    fill(&api);
    let page = api
        .call("list.get", json!({"account": account()}))
        .await
        .unwrap();
    api.call(
        "list.rename",
        json!({"chat": chat(1), "title": "  登入頁  "}),
    )
    .await
    .unwrap();
    api.call("list.rename", json!({"chat": chat(2), "title": " "}))
        .await
        .unwrap();
    api.call("list.pin", json!({"chat": chat(4), "pinned": true}))
        .await
        .unwrap();
    let sub = api
        .call("list.pin", json!({"chat": chat(3), "pinned": true}))
        .await;
    assert_eq!(
        sub,
        Err(ApiError::Unsupported {
            what: "subSession".to_owned()
        })
    );
    // Work/app, after the account's own folder went to the top with its one conversation.
    let second = page["projects"][2]["id"].as_str().unwrap();
    api.call(
        "list.moveProject",
        json!({"account": account(), "project": second, "direction": "up"}),
    )
    .await
    .unwrap();
    api.call("list.resetOrder", json!({"account": account()}))
        .await
        .unwrap();
    let calls = api.lists.calls();
    assert_eq!(
        calls,
        [
            format!("rename {} Some(\"登入頁\")", session(1)),
            format!("rename {} None", session(2)),
            format!("pin {} true", session(4)),
            format!("arrange [\"{WORK_APP}\", \"{HOME_APP}\"]"),
            "arrange []".to_owned(),
        ]
    );
    use RemoteAction::{ArrangeProjects, PinChat, RenameChat};
    use RemoteOutcome::{Refused, Succeeded};
    assert_eq!(
        activity_of(&api).await,
        [
            (ArrangeProjects, Succeeded),
            (ArrangeProjects, Succeeded),
            (PinChat, Refused),
            (PinChat, Succeeded),
            (RenameChat, Succeeded),
            (RenameChat, Succeeded),
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn deleting_needs_every_switch_a_running_account_and_the_persons_word() {
    let mut api = connected().await;
    fill(&api);
    let delete = json!({"chat": chat(4), "confirm": true});
    assert_eq!(
        api.call("list.delete", delete.clone()).await,
        forbidden(PhoneCapability::FullAccess)
    );
    api.switches(true, true).await;
    assert_eq!(
        api.call("list.delete", json!({"chat": chat(4), "confirm": false}))
            .await,
        Err(ApiError::Invalid {
            field: "confirm".to_owned()
        })
    );
    api.lists.set_running(account(), Running::No);
    assert_eq!(
        api.call("list.delete", delete.clone()).await,
        Err(ApiError::AccountStopped { account: account() })
    );
    api.lists.set_running(account(), Running::Starting);
    assert_eq!(
        api.call("list.delete", delete.clone()).await,
        Err(ApiError::AccountStarting { account: account() })
    );
    api.lists.set_running(account(), Running::Yes);
    let other = cm_chat_proto::InstanceId::from(uuid::Uuid::from_bytes([0xb2; 16]));
    api.lists.name("Home", other);
    for (refusal, place, named) in [
        (in_use("linux"), OpenPlace::Linux, None),
        (in_use("thisComputer"), OpenPlace::ThisComputer, None),
        (
            in_use("account").with_param("name", "Home"),
            OpenPlace::Account,
            Some(other),
        ),
    ] {
        api.lists.refuse_deletes(Some(refusal));
        assert_eq!(
            api.call("list.delete", delete.clone()).await,
            Err(ApiError::ChatOpen {
                place,
                account: named
            })
        );
    }
    api.lists.refuse_deletes(None);
    let deleted = api
        .call(
            "list.delete",
            json!({"chat": chat(4), "confirm": true, "stop": true}),
        )
        .await
        .unwrap();
    assert_eq!(deleted, json!({"removed": 2}));
    assert_eq!(
        api.lists.calls().last().unwrap(),
        &format!("delete {} true", session(4))
    );
    let deletes: Vec<RemoteOutcome> = activity_of(&api)
        .await
        .into_iter()
        .filter(|(action, _)| *action == RemoteAction::DeleteChat)
        .map(|(_, outcome)| outcome)
        .collect();
    use RemoteOutcome::{Failed, Refused, Succeeded};
    assert_eq!(
        deletes,
        [Succeeded, Failed, Failed, Failed, Failed, Failed, Refused]
    );
}

/// `codex exec` is at work in it in a terminal of the account's, which nothing here ends.
#[tokio::test(start_paused = true)]
async fn one_a_terminal_works_in_is_not_deleted_with_the_persons_word_either() {
    let mut api = connected().await;
    fill(&api);
    api.switches(true, true).await;
    api.lists.refuse_deletes(Some(in_use("terminal")));
    for stop in [false, true] {
        let delete = json!({"chat": chat(4), "confirm": true, "stop": stop});
        assert_eq!(
            api.call("list.delete", delete).await,
            Err(ApiError::ChatOpen {
                place: OpenPlace::Terminal,
                account: None
            })
        );
    }
}

/// As with Codex, which has a fork's past in the conversation it was made from.
#[tokio::test(start_paused = true)]
async fn a_phone_hears_that_one_is_only_off_the_list_for_now() {
    let mut api = connected().await;
    fill(&api);
    api.switches(true, true).await;
    api.lists.fork_all();
    let delete = json!({"chat": chat(4), "confirm": true});
    let deleted = api.call("list.delete", delete).await.unwrap();
    assert_eq!(deleted, json!({"removed": 0, "isKeptForForks": true}));
}

#[tokio::test(start_paused = true)]
async fn a_phone_that_only_looks_reads_the_list_but_changes_nothing() {
    let mut api = connected().await;
    fill(&api);
    api.harness
        .remote
        .set_phone(cm_proto::UpdatePairedPhone {
            phone: api.id.to_string(),
            name: None,
            can_send: Some(false),
            can_answer: None,
            can_use_full_access: None,
            can_start_stop: None,
            can_use_terminal: None,
        })
        .await
        .unwrap();
    assert!(
        api.call("list.get", json!({"account": account()}))
            .await
            .is_ok()
    );
    assert_eq!(
        api.call("list.rename", json!({"chat": chat(1), "title": "x"}))
            .await,
        forbidden(PhoneCapability::Send)
    );
    assert!(api.lists.calls().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_new_conversation_starts_in_a_projects_folder_named_by_its_id() {
    let mut api = connected().await;
    fill(&api);
    api.lists.change(account(), |parts| {
        parts.index.projects[0].is_linux_only = true;
    });
    let page = api
        .call(
            "list.get",
            json!({"account": account(), "background": true}),
        )
        .await
        .unwrap();
    let id_of = |path_is_linux: bool| {
        page["projects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|project| project["isLinuxOnly"] == path_is_linux)
            .map(|project| project["id"].as_str().unwrap().to_owned())
            .unwrap()
    };
    let start = |project: &str| json!({"account": account(), "project": project, "key": "k-1", "text": "寫測試"});
    api.call("list.start", start(&id_of(false))).await.unwrap();
    let started = api.chats.starts();
    assert_eq!(started.len(), 1);
    assert!(
        started[0].folder.starts_with("/Users/someone/"),
        "{}",
        started[0].folder
    );
    assert_eq!(
        api.call("list.start", start(&id_of(true))).await,
        Err(ApiError::Unsupported {
            what: "linuxOnly".to_owned()
        })
    );
    assert_eq!(
        api.call("list.start", start("j0123456789abcdef01234567"))
            .await,
        Err(ApiError::NotFound {
            what: Missing::Project
        })
    );
    let mut bypass = start(&id_of(false));
    bypass["mode"] = json!("bypass");
    bypass["confirmDangerous"] = json!(true);
    assert_eq!(
        api.call("list.start", bypass).await,
        forbidden(PhoneCapability::FullAccess)
    );
}

#[tokio::test(start_paused = true)]
async fn the_crews_conversations_are_in_no_list() {
    let mut api = connected().await;
    fill(&api);
    let crews: ChatRef = serde_json::from_value(chat(1)).unwrap();
    api.chats.give_to_crew(crews);
    assert_eq!(
        api.call("list.rename", json!({"chat": chat(1), "title": "x"}))
            .await,
        Err(ApiError::NotFound {
            what: Missing::Conversation
        })
    );
}
