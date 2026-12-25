//! Going on from a copy of a conversation and a project's worktrees, as a phone of the second
//! contract version does them (`remote.md`, 第二期契約, P2), over a real session against the
//! scripted chat service: the four ways of `chat.branch` and its refusal where the conversation
//! is open, the worktrees listed, looked at and removed through a conversation that runs in the
//! project, and a new conversation started in one.

use cm_chat::wire::{RemoveReason, SessionWorktree, WorktreeMessage, WorktreeRow};
use cm_proto::{RemoteAction, RemoteOutcome};
use cm_remote::api::{ApiError, BranchKind, Missing, OpenPlace};
use serde_json::{Value, json};

use super::api::{Api, chat_json};
use super::doing::{doing_more, recorded};
use super::list::{WORK_APP, fill};
use crate::remote::api::{BranchWay, BridgeMessage, ChatQuestion};
use crate::remote::testing::chats::{account, chat};
use crate::remote::testing::doing::branched_chat;

fn branch(key: &str, kind: BranchKind, from: Option<&str>) -> Value {
    let mut body = json!({"chat": chat_json(), "key": key, "kind": kind});
    if let Some(from) = from {
        body["from"] = json!(from);
    }
    body
}

#[tokio::test(start_paused = true)]
async fn a_conversation_goes_on_from_a_copy_four_ways() {
    let mut api = doing_more().await;
    api.switches(true, true).await;
    // Editing a message to send it again: it comes back as the draft.
    let edited = api
        .call("chat.branch", branch("b1", BranchKind::Rewind, Some("u1")))
        .await
        .unwrap();
    assert_eq!(
        edited["chat"],
        serde_json::to_value(branched_chat()).unwrap()
    );
    assert_eq!(edited["mode"], "plan");
    assert!(edited.get("previousMode").is_none(), "{edited}");
    assert_eq!(edited["draft"]["text"], "fix the login page");
    // Going back to a reply, going on beside it, and a copy of all of it: no draft.
    let rewound = api
        .call("chat.branch", branch("b2", BranchKind::Rewind, Some("a1")))
        .await
        .unwrap();
    assert!(rewound.get("draft").is_none());
    api.call("chat.branch", branch("b3", BranchKind::Fork, Some("a1")))
        .await
        .unwrap();
    api.call("chat.branch", branch("b4", BranchKind::Duplicate, None))
        .await
        .unwrap();
    assert_eq!(
        api.chats.doing.branches(),
        [
            (BranchWay::Rewind, Some("u1".to_owned())),
            (BranchWay::Rewind, Some("a1".to_owned())),
            (BranchWay::Fork, Some("a1".to_owned())),
            (BranchWay::Duplicate, None),
        ]
    );
    // Sent again with its key, the first answer comes back and nothing is done twice.
    let again = api
        .call("chat.branch", branch("b1", BranchKind::Rewind, Some("u1")))
        .await
        .unwrap();
    assert_eq!(again, edited);
    assert_eq!(api.chats.doing.branches().len(), 4);
    assert_eq!(
        api.call(
            "chat.branch",
            branch("b5", BranchKind::Duplicate, Some("u1"))
        )
        .await,
        Err(ApiError::Invalid {
            field: "from".to_owned()
        })
    );
    assert_eq!(
        recorded(&api, RemoteAction::Branch).await,
        [RemoteOutcome::Succeeded; 4],
        "a request that does not read is not an action"
    );
}

/// Going back takes the conversation's place: where it is open on the computer, a tab or the
/// Claude Code in the account's Linux, it is refused and nothing changes (已定 6.1).
#[tokio::test(start_paused = true)]
async fn going_back_is_refused_where_the_conversation_is_open_on_the_computer() {
    let mut api = doing_more().await;
    api.switches(true, true).await;
    for (place, expected) in [
        ("thisComputer", OpenPlace::ThisComputer),
        ("linux", OpenPlace::Linux),
        ("terminal", OpenPlace::Terminal),
    ] {
        api.chats
            .doing
            .refuse("branch", crate::chat::open_at(place));
        assert_eq!(
            api.call(
                "chat.branch",
                branch(&format!("open-{place}"), BranchKind::Rewind, Some("u1"))
            )
            .await,
            Err(ApiError::ChatOpen {
                place: expected,
                account: None
            })
        );
    }
    assert!(api.chats.doing.branches().is_empty());
    // A conversation of 協作's goes on through the crew alone.
    api.chats.give_to_crew(chat());
    assert_eq!(
        api.call("chat.branch", branch("c1", BranchKind::Fork, Some("a1")))
            .await,
        Err(ApiError::Unsupported {
            what: "crew".to_owned()
        })
    );
}

/// Full access in the copy only once the phone asked the person, as `chat.resume`.
#[tokio::test(start_paused = true)]
async fn a_copy_runs_in_the_mode_a_phone_may_take_it_up_in() {
    let mut api = doing_more().await;
    api.switches(false, false).await;
    assert!(
        api.call("chat.branch", branch("b1", BranchKind::Fork, Some("a1")))
            .await
            .is_err(),
        "full access first"
    );
    api.switches(true, true).await;
    let answer = api
        .call("chat.branch", branch("b2", BranchKind::Fork, Some("a1")))
        .await
        .unwrap();
    assert_eq!(answer["mode"], "plan");
}

fn row(name: &str, last_active_at: u64, is_busy: bool) -> WorktreeRow {
    WorktreeRow {
        path: format!("{WORK_APP}/.claude/worktrees/{name}"),
        name: name.to_owned(),
        branch: Some(format!("worktree-{name}")),
        changes: None,
        ahead: None,
        last_active_at: Some(last_active_at),
        session: None,
        provider: cm_chat_proto::Provider::Claude,
        keeper: None,
        is_busy,
        is_locked: false,
    }
}

fn listed(rows: Vec<WorktreeRow>) -> BridgeMessage {
    BridgeMessage::Worktree(WorktreeMessage::WorktreeList {
        request_id: "r".to_owned(),
        is_partial: false,
        worktrees: rows,
    })
}

fn status(name: &str, changes: u64, ahead: u64) -> BridgeMessage {
    BridgeMessage::Worktree(WorktreeMessage::WorktreeStatus {
        request_id: "r".to_owned(),
        path: format!("{WORK_APP}/.claude/worktrees/{name}"),
        worktree: Some(SessionWorktree {
            path: format!("{WORK_APP}/.claude/worktrees/{name}"),
            name: name.to_owned(),
            branch: Some(format!("worktree-{name}")),
            is_managed: true,
            changes: Some(changes),
            insertions: Some(12),
            deletions: Some(3),
            ahead: Some(ahead),
        }),
    })
}

fn removed(ok: bool, reason: RemoveReason) -> BridgeMessage {
    BridgeMessage::Worktree(WorktreeMessage::WorktreeRemoved {
        request_id: "r".to_owned(),
        ok,
        reason,
        is_branch_deleted: ok,
    })
}

/// The id of the project in [`WORK_APP`].
async fn project_id(api: &mut Api) -> String {
    let page = api
        .call(
            "list.get",
            json!({"account": account(), "background": true}),
        )
        .await
        .unwrap();
    for project in page["projects"].as_array().unwrap() {
        let id = project["id"].as_str().unwrap().to_owned();
        let path = api
            .call("list.path", json!({"account": account(), "project": id}))
            .await
            .unwrap();
        if path["path"] == "~/Work/app" {
            return id;
        }
    }
    panic!("no project in {WORK_APP}: {page}");
}

#[tokio::test(start_paused = true)]
async fn a_projects_worktrees_are_listed_by_ids_that_say_no_path() {
    let mut api = doing_more().await;
    fill(&api);
    let project = project_id(&mut api).await;
    let list = json!({"account": account(), "project": project});
    assert_eq!(
        api.call("worktree.list", list.clone()).await,
        Err(ApiError::NotFound {
            what: Missing::Conversation
        }),
        "nothing runs in the project to ask"
    );
    api.chats.doing.run_in(&[WORK_APP]);
    api.chats.doing.bridge_says(listed(vec![
        row("old", 1_000, false),
        row("fix-login", 2_000, true),
    ]));
    let answer = api.call("worktree.list", list).await.unwrap();
    let worktrees = answer["worktrees"].as_array().unwrap();
    assert_eq!(worktrees[0]["name"], "fix-login", "the newest first");
    assert_eq!(worktrees[0]["isInUse"], true);
    assert_eq!(worktrees[1]["name"], "old");
    assert!(!answer.to_string().contains("/Users"), "{answer}");
    let id = worktrees[1]["id"].as_str().unwrap().to_owned();
    assert_eq!(id.len(), 32);

    api.chats
        .doing
        .bridge_says(listed(vec![row("old", 1_000, false)]));
    api.chats.doing.bridge_says(status("old", 2, 1));
    let looked = api
        .call(
            "worktree.status",
            json!({"account": account(), "worktree": id}),
        )
        .await
        .unwrap();
    assert_eq!(looked["changedFiles"], 2);
    assert_eq!(looked["added"], 12);
    assert_eq!(looked["ahead"], 1);
    assert_eq!(looked["merge"], "unmerged");
    assert!(!looked.to_string().contains("/Users"), "{looked}");
}

#[tokio::test(start_paused = true)]
async fn a_worktree_an_agent_keeps_for_itself_is_none_of_a_phones() {
    let mut api = doing_more().await;
    fill(&api);
    let project = project_id(&mut api).await;
    api.chats.doing.run_in(&[WORK_APP]);
    let codexs = WorktreeRow {
        path: "/home/me/.codex/worktrees/8f5e/app".to_owned(),
        name: "8f5e".to_owned(),
        keeper: Some(cm_chat_proto::Provider::Codex),
        ..row("8f5e", 2_000, false)
    };
    let rows = || listed(vec![row("old", 1_000, false), codexs.clone()]);
    api.chats.doing.bridge_says(rows());
    let list = json!({"account": account(), "project": project});
    let answer = api.call("worktree.list", list).await.unwrap();
    let worktrees = answer["worktrees"].as_array().unwrap();
    let names: Vec<_> = worktrees.iter().map(|row| &row["name"]).collect();
    assert_eq!(names, ["old"]);

    api.chats.doing.bridge_says(rows());
    let looked = json!({"account": account(), "worktree": "8f5e"});
    assert_eq!(
        api.call("worktree.status", looked).await,
        Err(ApiError::NotFound {
            what: Missing::Worktree
        }),
    );
}

#[tokio::test(start_paused = true)]
async fn a_worktree_that_holds_work_goes_only_once_the_person_confirmed_that_too() {
    let mut api = doing_more().await;
    api.switches(true, true).await;
    api.chats.doing.run_in(&[WORK_APP]);
    let remove = |key: &str, unmerged: bool| {
        json!({"account": account(), "worktree": "old", "key": key, "confirm": true,
            "unmerged": unmerged})
    };
    // Holding work, without the second word: nothing is removed.
    api.chats
        .doing
        .bridge_says(listed(vec![row("old", 1_000, false)]));
    api.chats.doing.bridge_says(status("old", 2, 1));
    let kept = api
        .call("worktree.remove", remove("r1", false))
        .await
        .unwrap();
    assert_eq!(
        kept,
        json!({"outcome": "unmerged", "ahead": 1, "changedFiles": 2})
    );
    assert!(
        !api.chats
            .doing
            .asked()
            .iter()
            .any(|asked| matches!(asked, ChatQuestion::WorktreeRemove { .. }))
    );
    // With it, removed whatever it holds.
    api.chats
        .doing
        .bridge_says(listed(vec![row("old", 1_000, false)]));
    api.chats.doing.bridge_says(status("old", 2, 1));
    api.chats
        .doing
        .bridge_says(removed(true, RemoveReason::None));
    let gone = api
        .call("worktree.remove", remove("r2", true))
        .await
        .unwrap();
    assert_eq!(gone, json!({"outcome": "removed"}));
    let asked = api.chats.doing.asked();
    assert!(matches!(
        asked.last(),
        Some(ChatQuestion::WorktreeRemove {
            force: true,
            wait: false,
            ..
        })
    ));
    // Sent again, the first answer; nothing is asked again.
    let before = api.chats.doing.asked().len();
    assert_eq!(
        api.call("worktree.remove", remove("r2", true))
            .await
            .unwrap(),
        gone
    );
    assert_eq!(api.chats.doing.asked().len(), before);
    // Without confirming, refused as it is read.
    let unconfirmed = json!({"account": account(), "worktree": "old", "key": "r3",
        "confirm": false});
    assert_eq!(
        api.call("worktree.remove", unconfirmed).await,
        Err(ApiError::Invalid {
            field: "confirm".to_owned()
        })
    );
    // One a program works in is open in Linux.
    api.chats
        .doing
        .bridge_says(listed(vec![row("old", 1_000, true)]));
    assert_eq!(
        api.call("worktree.remove", remove("r4", true)).await,
        Err(ApiError::ChatOpen {
            place: OpenPlace::Linux,
            account: None
        })
    );
    assert_eq!(
        recorded(&api, RemoteAction::Worktree).await,
        [
            RemoteOutcome::Succeeded,
            RemoteOutcome::Succeeded,
            RemoteOutcome::Failed
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_new_conversation_starts_in_a_worktree_only_in_a_repository() {
    let mut api = doing_more().await;
    api.switches(true, true).await;
    let folder = tempfile::tempdir().unwrap();
    let app = folder.path().join("app");
    std::fs::create_dir_all(app.join(".claude/worktrees/kept")).unwrap();
    api.machine.put_app_at(app.to_str().unwrap());
    let start = |key: &str, name: &str| {
        json!({"account": account(), "folder": "f-app", "key": key, "text": "fix it",
            "worktree": {"name": name, "base": "head"}})
    };
    assert_eq!(
        api.call("chat.start", start("n1", "fix")).await,
        Err(ApiError::Unsupported {
            what: "worktree".to_owned()
        }),
        "no repository there"
    );
    std::fs::create_dir(app.join(".git")).unwrap();
    api.call("chat.start", start("n2", "fix")).await.unwrap();
    api.call("chat.start", start("n3", "kept")).await.unwrap();
    let started = api.chats.doing.worktree_starts();
    assert_eq!(started.len(), 2);
    assert_eq!(started[0].1.name.as_deref(), Some("fix"));
    assert!(!started[0].1.is_existing && started[0].1.sets_base);
    assert!(started[1].1.is_existing && !started[1].1.sets_base);
    assert!(started[0].0.worktree.is_none() && started[0].0.worktree_start.is_none());
    assert!(api.chats.starts().is_empty(), "never as a plain start");
}
