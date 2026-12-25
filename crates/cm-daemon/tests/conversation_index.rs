//! `conversations.index`, `conversations.arrangeProjects` and `conversations.link` through the
//! protocol, with the simulated runtime and a temporary home folder whose Claude Code
//! conversation library the tests write: a stopped account's list read on this computer, the
//! person's order and sub-session links kept across restarts with their event, deleting
//! forgetting links and what waited for the conversation, the list Linux gave kept while sync is
//! off, conversations that ran headless flagged until taken up interactively, and refusals. How
//! transcripts are read and placed is tested in `src/conversations/index/` and
//! `cm-conversations`; the helper that lists Linux's own conversations in `cm-instance`'s
//! `conversation_list`.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::path::{Path, PathBuf};

use cm_daemon::{Endpoints, Options, RuntimeChoice};
use cm_model::InstanceId;
use cm_proto::{
    ArrangeProjects, ConversationIndex, ConversationIndexSource, ConversationStart,
    DeleteConversation, ErrorCode, Event, IndexedConversation, InstancePatch, InstanceTarget,
    LinkConversation, StartInstance, UpdateInstance, method,
};
use common::{TestDaemon, canonical, fast_timing, next_event, project_dir, ready_instance, share};
use tempfile::TempDir;

const FIRST: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
const SECOND: &str = "1c8d7a3f-9e2b-4d4c-8f60-2b3c4d5e6f70";
const THIRD: &str = "2d9e8b40-af3c-4e5d-9071-3c4d5e6f7081";
const ELSEWHERE: &str = "3eaf9c51-b04d-4f6e-8182-4d5e6f708192";

/// A daemon whose home folder, and so whose conversation library, is in `dir`.
async fn start(dir: TempDir) -> TestDaemon {
    let shortcuts = common::test_shortcuts(dir.path(), "/bin/zsh");
    let home = shortcuts.home.clone();
    TestDaemon::launch_with(dir, move |paths, secrets, open_app| Options {
        paths: paths.clone(),
        runtime: RuntimeChoice::Fake,
        secrets,
        home,
        timing: fast_timing(),
        shortcuts,
        endpoints: Endpoints::unchecked(),
        open_app,
    })
    .await
}

fn library(daemon: &TestDaemon) -> PathBuf {
    daemon.home().join(".claude").join("projects")
}

/// A record of one message in `cwd`, written by Claude Code run as `entrypoint` says.
fn message(cwd: &str, text: &str, entrypoint: Option<&str>) -> String {
    let mut record = serde_json::json!({
        "type": "user",
        "cwd": cwd,
        "timestamp": "2026-11-17T08:00:00.000Z",
        "message": {"role": "user", "content": text}
    });
    if let Some(entrypoint) = entrypoint {
        record["entrypoint"] = entrypoint.into();
    }
    format!("{record}\n")
}

/// A transcript of one message started in `cwd`, with Claude Code's title when given.
fn transcript(path: &Path, cwd: &str, text: &str, title: Option<&str>) {
    ran(path, cwd, text, title, None);
}

/// [`transcript`], written by Claude Code run as `entrypoint` says.
fn ran(path: &Path, cwd: &str, text: &str, title: Option<&str>, entrypoint: Option<&str>) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut lines = message(cwd, text, entrypoint);
    if let Some(title) = title {
        lines.push_str(&format!(
            "{}\n",
            serde_json::json!({"type": "ai-title", "aiTitle": title})
        ));
    }
    std::fs::write(path, lines).unwrap();
}

fn target(instance: &str) -> InstanceTarget {
    InstanceTarget {
        instance: instance.into(),
    }
}

fn conversation<'a>(index: &'a ConversationIndex, session: &str) -> &'a IndexedConversation {
    index
        .conversations
        .iter()
        .find(|conversation| conversation.session == session)
        .unwrap_or_else(|| panic!("{session} is not listed"))
}

async fn sync(client: &cm_client::Client, id: InstanceId, is_on: bool) {
    client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id,
            patch: InstancePatch {
                sync_host_sessions: Some(is_on),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();
}

/// An account "Work" with conversation sync on and a shared folder whose conversations are in
/// the library, a worktree's among them (which another account "Home" started headless, as a
/// delegated task); one in the account's own folder; and one of a folder it was not given.
struct Fixture {
    daemon: TestDaemon,
    work: InstanceId,
    home: InstanceId,
    project: String,
    _project: TempDir,
}

async fn fixture() -> Fixture {
    let daemon = start(TempDir::new().unwrap()).await;
    let client = daemon.client().await;
    let work = ready_instance(&client, "Work").await.instance.id;
    let home = ready_instance(&client, "Home").await.instance.id;
    sync(&client, work, true).await;
    let folder = project_dir();
    share(&client, folder.path(), work).await;
    let project = canonical(folder.path()).to_str().unwrap().to_owned();
    let worktree = format!("{project}/.claude/worktrees/fix-login");
    let key = cm_conversations::project_key;
    let library = library(&daemon);
    ran(
        &library.join(key(&project)).join(format!("{FIRST}.jsonl")),
        &project,
        "Fix the login",
        Some("Login fix"),
        Some("cli"),
    );
    ran(
        &library.join(key(&worktree)).join(format!("{SECOND}.jsonl")),
        &worktree,
        "[Image #1] Review the login",
        None,
        Some("sdk-cli"),
    );
    transcript(
        &daemon
            .paths
            .instance_dir(work)
            .join("conversations/-home-zoe-notes")
            .join(format!("{THIRD}.jsonl")),
        "/home/zoe/notes",
        "Plan the week",
        None,
    );
    transcript(
        &library
            .join(key("/Users/somebody/else"))
            .join(format!("{ELSEWHERE}.jsonl")),
        "/Users/somebody/else",
        "Not shared",
        None,
    );
    let origin = cm_conversations::Origin {
        session: SECOND.into(),
        project: key(&worktree),
        account: home.to_string(),
        at: 1,
    };
    let log = daemon
        .paths
        .instance_dir(home)
        .join("conversation-origins.jsonl");
    std::fs::write(log, origin.line()).unwrap();
    Fixture {
        daemon,
        work,
        home,
        project,
        _project: folder,
    }
}

#[tokio::test]
async fn a_stopped_account_s_list_is_read_on_this_computer() {
    let Fixture {
        daemon,
        work,
        home,
        project,
        _project,
    } = fixture().await;
    let client = daemon.client().await;
    let index = client
        .call::<method::ConversationsIndex>(target("Work"))
        .await
        .unwrap();
    assert_eq!(index.instance, work);
    assert_eq!(index.source, ConversationIndexSource::Live);
    assert!(!index.is_partial);
    assert!(!index.is_arranged);
    assert_eq!(index.conversations.len(), 3, "{:#?}", index.conversations);

    let first = conversation(&index, FIRST);
    assert_eq!(first.project, project);
    assert_eq!(first.title.as_deref(), Some("Login fix"));
    assert_eq!(first.prompt.as_deref(), Some("Fix the login"));
    assert_eq!(first.origin, Some(ConversationStart::Computer));
    assert!(!first.is_open, "a stopped account has nothing open");
    assert!(!first.is_headless);
    let second = conversation(&index, SECOND);
    assert_eq!(second.project, project);
    assert_eq!(second.worktree.as_deref(), Some("fix-login"));
    assert_eq!(
        second.origin,
        Some(ConversationStart::Account { instance: home })
    );
    assert!(second.is_headless);
    let third = conversation(&index, THIRD);
    assert_eq!(third.project, "/home/zoe/notes");
    assert_eq!(third.origin, None);
    assert!(!third.is_headless, "nothing says how it ran");

    let mut projects: Vec<(&str, bool, u32)> = index
        .projects
        .iter()
        .map(|found| {
            (
                found.path.as_str(),
                found.is_linux_only,
                found.conversations,
            )
        })
        .collect();
    projects.sort_unstable();
    let mut expected = vec![(project.as_str(), false, 2), ("/home/zoe/notes", true, 1)];
    expected.sort_unstable();
    assert_eq!(projects, expected);

    // Another account sees none of them: it was given no folder, and has none of its own.
    sync(&client, home, true).await;
    let other = client
        .call::<method::ConversationsIndex>(target("Home"))
        .await
        .unwrap();
    assert!(other.conversations.is_empty());
    daemon.stop().await;
}

#[tokio::test]
async fn the_person_s_order_is_kept_and_told() {
    let Fixture {
        daemon,
        work,
        project,
        _project,
        ..
    } = fixture().await;
    let client = daemon.client().await;
    let events_client = daemon.client().await;
    let mut events = events_client.subscribe(None).await.unwrap();
    let order = vec!["/home/zoe/notes".to_owned(), project.clone()];
    client
        .call::<method::ConversationsArrangeProjects>(ArrangeProjects {
            instance: "Work".into(),
            projects: order.clone(),
        })
        .await
        .unwrap();
    let told = next_event(&mut events, |event| {
        matches!(event, Event::ConversationIndexChanged(changed) if changed.instance == work)
    })
    .await;
    assert!(matches!(told, Event::ConversationIndexChanged(_)));
    let arranged = |index: &ConversationIndex| -> Vec<String> {
        index
            .projects
            .iter()
            .map(|found| found.path.clone())
            .collect()
    };
    let index = client
        .call::<method::ConversationsIndex>(target("Work"))
        .await
        .unwrap();
    assert!(index.is_arranged);
    assert_eq!(arranged(&index), order);

    drop(events);
    drop(client);
    drop(events_client);
    let dir = daemon.stop().await;
    let daemon = start(dir).await;
    let client = daemon.client().await;
    let index = client
        .call::<method::ConversationsIndex>(target("Work"))
        .await
        .unwrap();
    assert!(index.is_arranged, "kept across a restart");
    assert_eq!(arranged(&index), order);

    for (projects, why) in [
        (vec!["/a".to_owned(), "/a".to_owned()], "duplicate"),
        (vec![String::new()], "invalid"),
        (vec!["/a\n".to_owned()], "invalid"),
        (vec!["/".repeat(cm_proto::MAX_PROJECT_PATH + 1)], "tooLong"),
        (
            (0..=cm_proto::MAX_ARRANGED_PROJECTS)
                .map(|n| format!("/{n}"))
                .collect(),
            "tooMany",
        ),
    ] {
        let refused = client
            .call::<method::ConversationsArrangeProjects>(ArrangeProjects {
                instance: "Work".into(),
                projects,
            })
            .await
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidRequest, "{why}");
        assert_eq!(refused.param("projects"), Some(why));
    }
    // An empty order goes back to the order of their latest activity.
    client
        .call::<method::ConversationsArrangeProjects>(ArrangeProjects {
            instance: "Work".into(),
            projects: Vec::new(),
        })
        .await
        .unwrap();
    let index = client
        .call::<method::ConversationsIndex>(target("Work"))
        .await
        .unwrap();
    assert!(!index.is_arranged);
    daemon.stop().await;
}

#[tokio::test]
async fn sub_sessions_are_linked_and_deleting_forgets_their_links() {
    let Fixture {
        daemon,
        work,
        _project,
        ..
    } = fixture().await;
    let client = daemon.client().await;
    let events_client = daemon.client().await;
    let mut events = events_client.subscribe(None).await.unwrap();
    let link = |session: &str, parent: Option<&str>, title: Option<&str>| LinkConversation {
        instance: "Work".into(),
        session: session.into(),
        parent: parent.map(str::to_owned),
        title: title.map(str::to_owned),
    };
    client
        .call::<method::ConversationsLink>(link(
            &SECOND.to_ascii_uppercase(),
            Some(FIRST),
            Some("  Review  "),
        ))
        .await
        .unwrap();
    next_event(&mut events, |event| {
        matches!(event, Event::ConversationIndexChanged(changed) if changed.instance == work)
    })
    .await;
    let index = client
        .call::<method::ConversationsIndex>(target("Work"))
        .await
        .unwrap();
    let second = conversation(&index, SECOND);
    assert_eq!(second.parent.as_deref(), Some(FIRST));
    assert_eq!(second.given_title.as_deref(), Some("Review"));

    for (bad, param, why) in [
        (link(FIRST, Some(FIRST), None), "parent", "same"),
        (link("../x", Some(FIRST), None), "session", "invalid"),
        (link(FIRST, Some("x"), None), "parent", "invalid"),
        (link(FIRST, Some(SECOND), Some("a\nb")), "title", "invalid"),
    ] {
        let refused = client
            .call::<method::ConversationsLink>(bad)
            .await
            .unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidRequest);
        assert_eq!(refused.param(param), Some(why));
    }
    let refused = client
        .call::<method::ConversationsIndex>(target("Nobody"))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotFound);

    // Deleting the parent forgets the link, though the simulated account had no files.
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
    client
        .call::<method::ConversationsDelete>(DeleteConversation {
            instance: "Work".into(),
            session: FIRST.into(),
            stop: false,
        })
        .await
        .unwrap();
    next_event(&mut events, |event| {
        matches!(event, Event::ConversationIndexChanged(changed) if changed.instance == work)
    })
    .await;
    let index = client
        .call::<method::ConversationsIndex>(target("Work"))
        .await
        .unwrap();
    assert_eq!(conversation(&index, SECOND).parent, None);

    // Forgetting a link that is not there changes nothing.
    client
        .call::<method::ConversationsLink>(link(SECOND, None, None))
        .await
        .unwrap();
    daemon.stop().await;
}

/// What waits for a conversation is kept by its session alone. Another account's copy may be the
/// one it is for: it goes with the last of them.
#[tokio::test]
async fn what_waits_for_a_conversation_goes_with_the_last_copy_of_it() {
    let Fixture {
        daemon, _project, ..
    } = fixture().await;
    let client = daemon.client().await;
    let kept = daemon.paths.data_dir().join("sub_sessions");
    std::fs::create_dir_all(&kept).unwrap();
    let waits = kept.join(format!("{SECOND}.json"));
    std::fs::write(&waits, "{}").unwrap();
    for account in ["Work", "Home"] {
        client
            .call::<method::ConversationsLink>(LinkConversation {
                instance: account.into(),
                session: SECOND.into(),
                parent: Some(FIRST.into()),
                title: None,
            })
            .await
            .unwrap();
        client
            .call::<method::InstanceStart>(StartInstance {
                instance: account.into(),
                wait: true,
            })
            .await
            .unwrap();
    }
    for (account, is_left) in [("Work", true), ("Home", false)] {
        client
            .call::<method::ConversationsDelete>(DeleteConversation {
                instance: account.into(),
                session: SECOND.into(),
                stop: false,
            })
            .await
            .unwrap();
        assert_eq!(waits.exists(), is_left, "deleted in {account}");
    }
    daemon.stop().await;
}

#[tokio::test]
async fn with_sync_off_the_list_linux_gave_is_kept() {
    let daemon = start(TempDir::new().unwrap()).await;
    let client = daemon.client().await;
    let work = ready_instance(&client, "Work").await.instance.id;
    sync(&client, work, false).await;
    let index = client
        .call::<method::ConversationsIndex>(target("Work"))
        .await
        .unwrap();
    assert_eq!(index.source, ConversationIndexSource::Unknown);
    assert!(index.conversations.is_empty() && index.projects.is_empty());

    client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
    // The simulated Linux keeps no conversations.
    let live = client
        .call::<method::ConversationsIndex>(target("Work"))
        .await
        .unwrap();
    assert_eq!(live.source, ConversationIndexSource::Live);
    assert!(live.conversations.is_empty());
    let saved = daemon
        .paths
        .instance_dir(work)
        .join("conversation-index.json");
    common::eventually(|| async { saved.exists() }).await;

    // A restart stops the account.
    let dir = daemon.stop().await;
    let daemon = start(dir).await;
    let client = daemon.client().await;
    let kept = client
        .call::<method::ConversationsIndex>(target("Work"))
        .await
        .unwrap();
    assert_eq!(kept.source, ConversationIndexSource::Saved);
    assert_eq!(kept.read_at, live.read_at);
    daemon.stop().await;
}

#[tokio::test]
async fn a_list_someone_looks_at_tells_when_a_conversation_comes() {
    let Fixture {
        daemon,
        work,
        project,
        _project,
        ..
    } = fixture().await;
    let client = daemon.client().await;
    let events_client = daemon.client().await;
    let mut events = events_client.subscribe(None).await.unwrap();
    let before = client
        .call::<method::ConversationsIndex>(target("Work"))
        .await
        .unwrap();
    assert_eq!(before.conversations.len(), 3);
    let added = "4fb0ad62-c15e-4a7f-9293-5e6f708192a3";
    transcript(
        &library(&daemon)
            .join(cm_conversations::project_key(&project))
            .join(format!("{added}.jsonl")),
        &project,
        "Something new",
        None,
    );
    next_event(&mut events, |event| {
        matches!(event, Event::ConversationIndexChanged(changed) if changed.instance == work)
    })
    .await;
    let after = client
        .call::<method::ConversationsIndex>(target("Work"))
        .await
        .unwrap();
    assert_eq!(
        conversation(&after, added).prompt.as_deref(),
        Some("Something new")
    );
    assert!(conversation(&after, SECOND).is_headless);

    // The delegated task is taken up at a terminal: it is headless no more, and that is told.
    let worktree = format!("{project}/.claude/worktrees/fix-login");
    let path = library(&daemon)
        .join(cm_conversations::project_key(&worktree))
        .join(format!("{SECOND}.jsonl"));
    let mut file = std::fs::File::options().append(true).open(path).unwrap();
    std::io::Write::write_all(
        &mut file,
        message(&worktree, "Go on", Some("cli")).as_bytes(),
    )
    .unwrap();
    drop(file);
    next_event(&mut events, |event| {
        matches!(event, Event::ConversationIndexChanged(changed) if changed.instance == work)
    })
    .await;
    let resumed = client
        .call::<method::ConversationsIndex>(target("Work"))
        .await
        .unwrap();
    assert!(!conversation(&resumed, SECOND).is_headless);
    daemon.stop().await;
}
