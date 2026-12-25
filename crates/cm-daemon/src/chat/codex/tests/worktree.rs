//! The worktree a conversation begins in, which its relay makes or opens, and the last that relay
//! is asked, as the tab closes: to remove the worktree, or to let it go.

use std::time::Duration;

use cm_chat::wire::{BridgeCommand, BridgeMessage, WorktreeMessage};
use cm_proto::chat::desktop::DesktopWorktreeBase;
use cm_proto::chat::{ChatEndReason, ItemBody, WorktreeChange};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use tokio::time::{Instant, sleep};

use super::ending::{away, stopped_from_afar};
use super::replay::{BLANK, CLOSE, RESUME, Recording, TALK, play, play_out};
use super::rig::{FakeRelay, LetGo, Rig, config, new};
use crate::chat::handle::{Answers, AskRefused, Question};
use crate::chat::runner::config::WorktreeBase;
use crate::chat::runners::{LaunchStart, RunnerConfig, WorktreeLaunch};
use crate::chat::worktree_paths::guest_folder;

const NAME: &str = "calm-river";

/// Where the relay has it for a tab in `folder`, as Linux names both.
pub(super) fn tree_in(folder: &str) -> String {
    format!("{folder}/.claude/worktrees/{NAME}")
}

/// A new conversation that is to begin in `worktree`.
pub(super) fn new_in(worktree: WorktreeLaunch) -> RunnerConfig {
    let mut config = new();
    config.launch.worktree = Some(worktree);
    config
}

/// What the relay says once it has made one at `tree`.
pub(super) fn made(tree: &str) -> Value {
    json!({
        "type": "worktree_opened",
        "path": tree,
        "name": NAME,
        "change": "created",
        "branch": format!("worktree-{NAME}"),
        "base": "fresh",
        "defaultBranch": "main",
    })
}

fn removal(tree: &str, wait: bool) -> Question {
    let path = tree.to_owned();
    Box::new(move |request_id| BridgeCommand::WorktreeRemove {
        request_id,
        path,
        force: false,
        wait,
    })
}

fn release(tree: &str) -> Question {
    let path = tree.to_owned();
    Box::new(move |request_id| BridgeCommand::WorktreeRelease {
        request_id,
        path,
        wait: true,
    })
}

/// The relay's answer to `asked`, a removal.
fn removed(asked: &Value) -> Value {
    json!({
        "type": "worktree_removed",
        "requestId": asked["requestId"],
        "ok": true,
        "reason": "",
        "isBranchDeleted": true,
    })
}

async fn is_removed(answers: &mut Answers) -> bool {
    let answer = answers.recv().await;
    matches!(
        answer,
        Some(BridgeMessage::Worktree(WorktreeMessage::WorktreeRemoved {
            ok: true,
            ..
        }))
    )
}

/// What the relay is still given, and how it is let go then.
async fn last_lines(relay: &mut FakeRelay) -> (Vec<Value>, LetGo) {
    let mut written = Vec::new();
    loop {
        match relay.next().await {
            Ok(line) => written.push(line),
            Err(let_go) => return (written, let_go),
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_new_conversation_works_in_the_one_made_for_it() {
    let mut rig = Rig::new();
    let talk = rig.start(new_in(WorktreeLaunch::default()));
    let tabs = rig.host().cwd.clone();
    let tree = tree_in(&tabs);
    let recording = Recording::of(TALK)
        .up_to(|asked| asked["method"] == "turn/start")
        .in_worktree(made(&tree));
    let playing = tokio::spawn(play(rig.relay().await, recording));
    let status = talk.is_open().await;
    assert_eq!(status.worktree.as_deref(), Some(NAME));
    assert_eq!(status.cwd, tabs);
    talk.say("k1", "hello").await;
    talk.after(1).await;
    let chat = talk.snapshot().await;
    assert_eq!(chat.cwd, tree);
    let first = ItemBody::Worktree {
        change: WorktreeChange::Created,
        name: NAME.to_owned(),
        branch: Some(format!("worktree-{NAME}")),
        base: Some(DesktopWorktreeBase::Fresh),
        default_branch: Some("main".to_owned()),
    };
    assert_eq!(chat.items[0].body, first);
    talk.runner.close().await;

    let played = playing.await.unwrap().checked();
    assert_eq!(played.init["cwd"], tabs);
    let asked = json!({ "name": null, "base": "fresh", "isExisting": false });
    assert_eq!(played.init["worktree"], asked);
    assert_eq!(played.written[0]["method"], "thread/start");
    assert_eq!(played.written[0]["params"]["cwd"], tree);
}

/// It starts as it first did, but for a name the relay gave.
#[tokio::test(start_paused = true)]
async fn one_nothing_was_said_in_goes_back_to_its_own_while_that_is_there() {
    let unnamed = WorktreeLaunch {
        base: WorktreeBase::Head,
        ..WorktreeLaunch::default()
    };
    let named = WorktreeLaunch {
        name: Some("fix-login".to_owned()),
        ..WorktreeLaunch::default()
    };
    let cases = [
        (
            unnamed.clone(),
            true,
            json!({ "name": NAME, "base": "head", "isExisting": true }),
        ),
        (
            unnamed,
            false,
            json!({ "name": null, "base": "head", "isExisting": false }),
        ),
        (
            named,
            false,
            json!({ "name": "fix-login", "base": "fresh", "isExisting": false }),
        ),
    ];
    for (worktree, is_there, asked_again) in cases {
        let folder = tempfile::tempdir().unwrap();
        if is_there {
            let tree = folder.path().join(".claude").join("worktrees").join(NAME);
            std::fs::create_dir_all(tree.join(".git")).unwrap();
        }
        let mut rig = Rig::in_folder(folder.path().to_str().unwrap());
        let tree = tree_in(&guest_folder(&rig.host().cwd).unwrap());
        let talk = rig.start(new_in(worktree));
        let broken = Recording::of(BLANK).breaking().in_worktree(made(&tree));
        play(rig.relay().await, broken).await.checked();
        let init = rig.relay().await.begin().await;
        assert_eq!(init["worktree"], asked_again);
        drop(talk);
    }
}

#[tokio::test(start_paused = true)]
async fn one_that_is_taken_up_is_still_in_its_own() {
    let mut rig = Rig::new();
    let tree = tree_in(&rig.host().cwd);
    let recording = Recording::of(RESUME)
        .up_to(|asked| asked["method"] == "thread/resume")
        .in_folder(&tree);
    let mut start = config(LaunchStart::Resume {
        session: recording.thread(),
    });
    start.launch.worktree = Some(WorktreeLaunch::default());
    let talk = rig.start(start);
    let playing = tokio::spawn(play(rig.relay().await, recording));
    assert_eq!(talk.is_open().await.worktree.as_deref(), Some(NAME));
    assert_eq!(talk.snapshot().await.cwd, tree);
    talk.runner.close().await;

    let played = playing.await.unwrap().checked();
    assert_eq!(played.init.get("worktree"), None, "none is made for it");
    // Told a folder, the server would move it there.
    assert_eq!(played.written[0]["params"].get("cwd"), None);
}

#[tokio::test(start_paused = true)]
async fn a_tab_in_a_worktree_itself_shows_none() {
    let mut rig = Rig::in_folder(&tree_in("/Users/me/app"));
    let recording = Recording::of(RESUME)
        .up_to(|asked| asked["method"] == "thread/resume")
        .in_folder(&rig.host().cwd);
    let session = recording.thread();
    let talk = rig.start(config(LaunchStart::Resume { session }));
    let playing = tokio::spawn(play(rig.relay().await, recording));
    assert_eq!(talk.is_open().await.worktree, None);
    talk.runner.close().await;
    playing.await.unwrap().checked();
}

#[tokio::test(start_paused = true)]
async fn as_the_tab_closes_all_that_runs_ends_before_the_relay_sees_to_it() {
    for is_removal in [true, false] {
        let mut rig = Rig::new();
        let tree = tree_in(&rig.host().cwd);
        let (question, asked, said) = if is_removal {
            let asked = json!({
                "type": "worktree_remove",
                "requestId": "w-1",
                "path": tree,
                "force": false,
                "wait": true,
            });
            let said = removed(&asked);
            (removal(&tree, true), asked, said)
        } else {
            let asked = json!({
                "type": "worktree_release",
                "requestId": "w-1",
                "path": tree,
                "wait": true,
            });
            let said = json!({ "type": "worktree_released", "requestId": "w-1", "ok": true });
            (release(&tree), asked, said)
        };
        let last = asked["type"].as_str().unwrap().to_owned();
        let recording = Recording::of(CLOSE)
            .in_worktree(made(&tree))
            .then(asked, said);
        let talk = rig.start(new_in(WorktreeLaunch::default()));
        let playing = tokio::spawn(play(rig.relay().await, recording));
        talk.is_open().await;
        talk.say("k1", "take your time").await;
        talk.has("Bash: Running").await;

        let mut answers = talk.runner.ask(question).await.unwrap();
        let played = playing.await.unwrap().checked();
        assert_eq!(
            played.deeds(),
            [
                "thread/start",
                "turn/start",
                "turn/interrupt",
                "thread/backgroundTerminals/clean",
                "tidy",
                &last,
            ]
        );
        assert_eq!(played.let_go, Some(LetGo::InputEnded));
        let answer = answers.recv().await;
        assert!(matches!(answer, Some(BridgeMessage::Worktree(_))));
        // Whoever else watches hears that it is over, though its host is still there.
        talk.runner.finished().await;
        assert_eq!(talk.now().ended, Some(ChatEndReason::Exited));
    }
}

/// One in a worktree at `tree` that runs a command, whose server says nothing any more.
async fn silent(rig: &mut Rig, tree: &str) -> (super::rig::Talk, FakeRelay) {
    let talk = rig.start(new_in(WorktreeLaunch::default()));
    let recording = Recording::of(CLOSE)
        .up_to(|asked| asked["method"] == "turn/start")
        .in_worktree(made(tree));
    let playing = tokio::spawn(play_out(rig.relay().await, recording));
    talk.is_open().await;
    talk.say("k1", "take your time").await;
    let relay = playing.await.unwrap();
    talk.has("Bash: Running").await;
    (talk, relay)
}

#[tokio::test(start_paused = true)]
async fn a_server_that_does_not_answer_keeps_no_worktree_from_being_removed() {
    let mut rig = Rig::new();
    let tree = tree_in(&rig.host().cwd);
    let (talk, mut relay) = silent(&mut rig, &tree).await;
    let began = Instant::now();
    let mut answers = talk.runner.ask(removal(&tree, true)).await.unwrap();
    let (written, let_go) = last_lines(&mut relay).await;
    assert!(began.elapsed() <= Duration::from_secs(5));
    assert_eq!(let_go, LetGo::InputEnded);
    let asked = written.last().unwrap();
    assert_eq!(asked["type"], "worktree_remove");
    let refused = talk.runner.ask(removal(&tree, false)).await.err();
    assert_eq!(refused, Some(AskRefused::NotRunning));

    // A large one takes a while to go.
    sleep(Duration::from_secs(170)).await;
    relay.say(&[removed(asked)]);
    relay.end();
    assert!(is_removed(&mut answers).await);
    talk.runner.finished().await;
}

#[tokio::test(start_paused = true)]
async fn a_relay_that_never_comes_to_an_end_is_ended() {
    let mut rig = Rig::new();
    let tree = tree_in(&rig.host().cwd);
    let (talk, mut relay) = silent(&mut rig, &tree).await;
    let mut answers = talk.runner.ask(removal(&tree, true)).await.unwrap();
    assert_eq!(last_lines(&mut relay).await.1, LetGo::InputEnded);
    let began = Instant::now();
    assert_eq!(last_lines(&mut relay).await, (Vec::new(), LetGo::Stopped));
    let took = began.elapsed();
    let most = cm_proto::WORKTREE_REMOVE_TIMEOUT;
    assert!(took >= most && took < most * 2, "{took:?}");
    assert!(answers.recv().await.is_none());
    talk.runner.finished().await;
}

#[tokio::test(start_paused = true)]
async fn one_that_never_opened_leaves_its_worktree_to_the_relay_all_the_same() {
    let mut rig = Rig::new();
    let tree = tree_in(&rig.host().cwd);
    let talk = rig.start(new_in(WorktreeLaunch::default()));
    let mut relay = rig.relay().await;
    relay.begin().await;
    relay.say(&[
        made(&tree),
        json!({ "type": "ready", "version": "0.180.0" }),
    ]);
    assert_eq!(relay.next().await.unwrap()["method"], "thread/start");
    let mut answers = talk.runner.ask(removal(&tree, true)).await.unwrap();
    let (written, let_go) = last_lines(&mut relay).await;
    assert_eq!(let_go, LetGo::InputEnded);
    assert_eq!(written.len(), 1);
    assert_eq!(written[0]["type"], "worktree_remove");
    relay.say(&[removed(&written[0])]);
    relay.end();
    assert!(is_removed(&mut answers).await);
    talk.runner.finished().await;
    assert!(rig.next_relay().await.is_none(), "it never ran anything");
}

/// It was not opened again in time after its relay broke, and a command of it runs on.
#[tokio::test(start_paused = true)]
async fn what_the_server_runs_on_is_stopped_once_the_relay_is_through() {
    let mut rig = Rig::new();
    let talk = away(&mut rig).await;
    let mut relay = rig.relay().await;
    relay.begin().await;
    relay.say(&[json!({ "type": "ready", "version": "0.180.0" })]);
    assert_eq!(relay.next().await.unwrap()["method"], "thread/resume");
    let tree = tree_in(&rig.host().cwd);
    let mut answers = talk.runner.ask(removal(&tree, true)).await.unwrap();
    let (written, _) = last_lines(&mut relay).await;
    relay.say(&[removed(written.last().unwrap())]);
    relay.end();
    assert!(is_removed(&mut answers).await);
    stopped_from_afar(&mut rig).await;
    talk.runner.finished().await;
}

#[tokio::test(start_paused = true)]
async fn a_removal_from_the_list_leaves_the_conversation_open() {
    let mut rig = Rig::new();
    let talk = rig.start(new());
    let recording = Recording::of(TALK).up_to(|asked| asked["method"] == "thread/start");
    let playing = tokio::spawn(play_out(rig.relay().await, recording));
    talk.is_open().await;
    let mut relay = playing.await.unwrap();
    let tree = tree_in(&rig.host().cwd);
    let mut answers = talk.runner.ask(removal(&tree, false)).await.unwrap();
    let asked = loop {
        let line = relay.next().await.unwrap();
        if line["method"] != "skills/list" {
            break line;
        }
        // As it opens it asks the server for its skills, of which there are none here.
        let folder = json!({ "cwd": line["params"]["cwds"][0], "skills": [], "errors": [] });
        relay.say(&[json!({ "id": line["id"], "result": { "data": [folder] } })]);
    };
    assert_eq!(asked["type"], "worktree_remove");
    relay.say(&[removed(&asked)]);
    assert!(is_removed(&mut answers).await);
    sleep(Duration::from_secs(60)).await;
    let status = talk.now();
    assert!(status.is_linked && status.ended.is_none());
}
