//! What never opens: the conversation ends with a code the app has words for, and its host says
//! why. And what fails for the sign-in, which is read again.

use cm_chat_proto::notice;
use cm_proto::chat::ChatEndReason;
use cm_proto::{ApiError, ErrorCode};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::replay::{BLANK, LEFT, NEVER_BACK, Recording, play, play_out};
use super::rig::{FakeRelay, LetGo, Rig, Talk, config, new};
use super::worktree::{made, new_in, tree_in};
use crate::chat::runners::{LaunchStart, WorktreeLaunch};

/// The conversation ended with `code`, and nothing goes on in its host; the error it says.
async fn refused(rig: &mut Rig, talk: &Talk, code: ErrorCode) -> ApiError {
    let status = talk.until(|status| status.ended.is_some()).await;
    assert_eq!(status.ended, Some(ChatEndReason::Failed));
    assert_eq!(status.refused, Some(code));
    let error = rig.host().bridge_failure().expect("the host says why");
    assert_eq!(error.code, code);
    assert!(rig.next_relay().await.is_none(), "nobody tries again");
    error
}

/// A relay that is ready, and what the runner asks of it first.
async fn asked(rig: &mut Rig) -> (FakeRelay, Value) {
    let mut relay = rig.relay().await;
    relay.begin().await;
    relay.say(&[json!({ "type": "ready", "version": "0.180.0", "home": "/home/me/.codex" })]);
    let asked = relay.next().await.unwrap();
    assert_eq!(asked["method"], "thread/start");
    (relay, asked)
}

#[tokio::test(start_paused = true)]
async fn without_codex_in_the_account_no_relay_is_opened() {
    let mut rig = Rig::new();
    let error = ApiError::new(ErrorCode::CodexNotInstalled, "not installed");
    rig.accounts.are_unready(Some(error.clone()));
    let talk = rig.start(new());
    assert_eq!(
        refused(&mut rig, &talk, ErrorCode::CodexNotInstalled).await,
        error
    );
    assert_eq!(rig.servers.asked(), []);
}

#[tokio::test(start_paused = true)]
async fn what_keeps_its_relay_from_opening_is_told_as_it_is() {
    let mut rig = Rig::new();
    let error = ApiError::new(ErrorCode::FolderNotShared, "not shared");
    rig.opener.refuse_next(error.clone());
    let talk = rig.start(new());
    assert_eq!(
        refused(&mut rig, &talk, ErrorCode::FolderNotShared).await,
        error
    );
}

#[tokio::test(start_paused = true)]
async fn a_folder_linux_cannot_see_is_told_and_nothing_starts_for_it() {
    let folder = r"\\server\share\app";
    let mut rig = Rig::in_folder(folder);
    let talk = rig.start(new());
    let error = refused(&mut rig, &talk, ErrorCode::FolderForbidden).await;
    assert_eq!(error.param("path"), Some(folder));
    assert_eq!(rig.accounts.times_readied(), 0);
}

/// Not in the tab's own folder instead, and not once more by itself, as after a break.
#[tokio::test(start_paused = true)]
async fn a_worktree_that_cannot_be_opened_is_told_with_why() {
    for has_broken in [false, true] {
        for git in [None, Some("fatal: could not create leading directories")] {
            let mut rig = Rig::new();
            let talk = rig.start(new_in(WorktreeLaunch::default()));
            if has_broken {
                let tree = tree_in(&rig.host().cwd);
                let blank = Recording::of(BLANK).breaking().in_worktree(made(&tree));
                play(rig.relay().await, blank).await.checked();
            }
            let mut relay = rig.relay().await;
            relay.begin().await;
            let failed = json!({
                "type": "failed",
                "reason": "worktree",
                "message": "failed",
                "said": git,
            });
            relay.say(&[json!({ "type": "worktree_opening" }), failed]);
            relay.end();
            let error = refused(&mut rig, &talk, ErrorCode::WorktreeFailed).await;
            assert_eq!(error.param("reason"), Some("failed"));
            assert_eq!(error.param("detail"), git);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_server_that_is_not_there_is_told() {
    let mut rig = Rig::new();
    let talk = rig.start(new());
    let mut relay = rig.relay().await;
    relay.begin().await;
    relay
        .say(&[json!({ "type": "failed", "reason": "no_server", "message": "FileNotFoundError" })]);
    relay.end();
    refused(&mut rig, &talk, ErrorCode::CodexServerFailed).await;
}

/// One that the person's own `codex` began was there first. Of that and of nothing else the
/// version is told.
#[tokio::test(start_paused = true)]
async fn a_server_of_another_version_that_does_not_open_it_is_named() {
    let unknown = "Invalid request: unknown variant `thread/start`";
    let signed_out = "Not logged in";
    for (ours, words, named) in [
        (Some("0.180.0"), unknown, None),
        (None, unknown, None),
        (Some("0.171.0"), unknown, Some("0.180.0")),
        (Some("0.171.0"), signed_out, None),
    ] {
        let mut rig = Rig::new();
        if let Some(ours) = ours {
            rig.accounts.have_version(ours);
        }
        let talk = rig.start(new());
        let (mut relay, asked) = asked(&mut rig).await;
        let error = json!({ "code": -32600, "message": words });
        relay.say(&[json!({ "id": asked["id"], "error": error })]);
        assert_eq!(relay.next().await, Err(LetGo::Stopped));
        relay.end();
        let code = if words == signed_out {
            ErrorCode::CodexSignedOut
        } else {
            ErrorCode::CodexServerFailed
        };
        let error = refused(&mut rig, &talk, code).await;
        assert_eq!(error.param("version"), named, "{ours:?}: {words}");
    }
}

/// It answers, though not as the versions this app knows do, or never. Nobody waits for it for
/// good.
#[tokio::test(start_paused = true)]
async fn a_server_that_nobody_understands_is_given_up_on() {
    for answer in [Some(json!({ "conversation": "01a2" })), None] {
        let mut rig = Rig::new();
        rig.accounts.have_version("0.171.0");
        let talk = rig.start(new());
        let (mut relay, asked) = asked(&mut rig).await;
        if let Some(answer) = answer {
            relay.say(&[json!({ "id": asked["id"], "result": answer })]);
        }
        assert_eq!(relay.next().await, Err(LetGo::Stopped));
        relay.end();
        let error = refused(&mut rig, &talk, ErrorCode::CodexServerFailed).await;
        assert_eq!(error.param("version"), Some("0.180.0"));
    }
}

#[tokio::test(start_paused = true)]
async fn settings_it_cannot_read_are_told_with_its_reason() {
    let mut rig = Rig::new();
    let talk = rig.start(new());
    let (mut relay, asked) = asked(&mut rig).await;
    let words = "failed to load configuration: config.toml:3:1: invalid key";
    let error = json!({ "code": -32600, "message": words });
    relay.say(&[json!({ "id": asked["id"], "error": error })]);
    assert_eq!(relay.next().await, Err(LetGo::Stopped));
    relay.end();
    let error = refused(&mut rig, &talk, ErrorCode::CodexSettingsBroken).await;
    assert!(error.params["reason"].contains("config.toml:3:1"));
    assert_eq!(error.param("server"), None);
}

/// As the official server says it. No file is wrong then, and another try may go through.
#[tokio::test(start_paused = true)]
async fn a_server_two_of_the_settings_reach_in_different_ways_is_named() {
    let mut rig = Rig::new();
    let talk = rig.start(new());
    let (mut relay, asked) = asked(&mut rig).await;
    let words =
        "failed to load configuration: url is not supported for stdio\nin `mcp_servers.my notes`\n";
    let error = json!({ "code": -32600, "message": words });
    relay.say(&[json!({ "id": asked["id"], "error": error })]);
    assert_eq!(relay.next().await, Err(LetGo::Stopped));
    relay.end();
    let error = refused(&mut rig, &talk, ErrorCode::CodexSettingsBroken).await;
    assert_eq!(error.param("server"), Some("my notes"));
}

#[tokio::test(start_paused = true)]
async fn where_nobody_is_signed_in_that_is_told_and_read_again() {
    let mut rig = Rig::new();
    let talk = rig.start(new());
    let (mut relay, asked) = asked(&mut rig).await;
    let info = json!({ "codexErrorInfo": "unauthorized" });
    let error = json!({ "code": -32603, "message": "no", "data": info });
    relay.say(&[json!({ "id": asked["id"], "error": error })]);
    assert_eq!(relay.next().await, Err(LetGo::Stopped));
    relay.end();
    refused(&mut rig, &talk, ErrorCode::CodexSignedOut).await;
    assert_eq!(rig.accounts.times_doubted(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_turn_that_fails_for_the_sign_in_has_it_read_again() {
    for (info, times) in [
        (json!("unauthorized"), 1),
        (
            json!({ "httpConnectionFailed": { "httpStatusCode": 401 } }),
            1,
        ),
        (json!("serverOverloaded"), 0),
    ] {
        let mut rig = Rig::new();
        let talk = rig.start(new());
        let recording = Recording::of(LEFT);
        let (thread, turn) = (recording.thread(), recording.turn());
        let playing = tokio::spawn(play_out(rig.relay().await, recording));
        talk.say("k1", "a long answer").await;
        let relay = playing.await.unwrap();
        let error = json!({ "message": "no", "codexErrorInfo": info, "additionalDetails": null });
        let turn = json!({ "id": turn, "status": "failed", "error": error });
        let params = json!({ "threadId": thread, "turn": turn });
        relay.say(&[json!({ "method": "turn/completed", "params": params })]);
        talk.after(1).await;
        assert_eq!(rig.accounts.times_doubted(), times, "{info}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_turn_refused_for_the_sign_in_has_it_read_again() {
    let mut rig = Rig::new();
    let talk = rig.start(new());
    let recording = Recording::of(LEFT).up_to(|asked| asked["method"] == "thread/start");
    let mut relay = play_out(rig.relay().await, recording).await;
    talk.say("k1", "a long answer").await;
    // It waits for no answer about its skills.
    assert_eq!(relay.next().await.unwrap()["method"], "skills/list");
    let asked = relay.next().await.unwrap();
    assert_eq!(asked["method"], "turn/start");
    let error = json!({ "code": -32600, "message": "Not logged in" });
    relay.say(&[json!({ "id": asked["id"], "error": error })]);
    talk.has(&format!("notice: {}", notice::SUBMIT_FAILED))
        .await;
    assert_eq!(rig.accounts.times_doubted(), 1);
}

#[tokio::test(start_paused = true)]
async fn one_from_before_whose_record_is_gone_is_not_begun_anew() {
    let mut rig = Rig::new();
    let recording = Recording::of(NEVER_BACK).up_to(|asked| asked["method"] == "thread/resume");
    let gone = recording
        .lines()
        .find(|line| line["method"] == "thread/resume");
    let session = gone.unwrap()["params"]["threadId"]
        .as_str()
        .unwrap()
        .to_owned();
    let talk = rig.start(config(LaunchStart::Resume { session }));
    let played = play(rig.relay().await, recording).await.checked();
    assert_eq!(played.let_go, Some(LetGo::Stopped));
    refused(&mut rig, &talk, ErrorCode::CodexConversationMissing).await;
}

#[tokio::test(start_paused = true)]
async fn one_from_before_that_is_archived_says_so() {
    const SESSION: &str = "01a2a5b0-1dad-7f70-a177-de70cc159190";
    let mut rig = Rig::new();
    let session = SESSION.to_owned();
    let talk = rig.start(config(LaunchStart::Resume { session }));
    let mut relay = rig.relay().await;
    relay.begin().await;
    relay.say(&[json!({ "type": "ready", "version": "0.180.0", "home": "/home/me/.codex" })]);
    let asked = relay.next().await.unwrap();
    assert_eq!(asked["method"], "thread/resume");
    let words = format!(
        "session {SESSION} is archived. Run `codex unarchive {SESSION}` to unarchive it first."
    );
    let error = json!({ "code": -32600, "message": words });
    relay.say(&[json!({ "id": asked["id"], "error": error })]);
    assert_eq!(relay.next().await, Err(LetGo::Stopped));
    relay.end();
    refused(&mut rig, &talk, ErrorCode::CodexConversationArchived).await;
}
