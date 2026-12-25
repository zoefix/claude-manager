//! The MCP servers of a conversation: found each time before it is opened, their programs with
//! one token for as long as there is the conversation.

use cm_proto::chat::PermissionModeId;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::replay::{BLANK, BLANK_BACK, BREAK, RESUME, Recording, TALK, play};
use super::rig::{Rig, config, new};
use crate::chat::runners::LaunchStart;

/// Up to where the server has the conversation, or has been given its first message.
fn up_to(sample: &str, method: &str) -> Recording {
    Recording::of(sample).up_to(|asked| asked["method"] == method)
}

fn notes() -> Value {
    json!({ "mcp_servers": { "notes": { "command": "notes" } } })
}

/// The server is asked for one it keeps open, with nothing it would open it afresh for, nor a
/// folder it would move it to.
fn assert_asked_as_it_is(line: &Value) {
    assert_eq!(line["method"], "thread/resume");
    let given = line["params"].as_object().unwrap();
    let names: Vec<&str> = given.keys().map(String::as_str).collect();
    let expected = [
        "approvalsReviewer",
        "excludeTurns",
        "initialTurnsPage",
        "threadId",
    ];
    assert_eq!(names, expected);
}

#[tokio::test(start_paused = true)]
async fn one_is_opened_with_the_servers_it_is_given() {
    let mut rig = Rig::new();
    rig.servers.give(&notes(), false);
    let talk = rig.start(new());
    let playing = tokio::spawn(play(rig.relay().await, up_to(TALK, "thread/start")));
    talk.is_open().await;
    let asked = rig.servers.asked();
    assert_eq!(asked.len(), 1);
    assert_eq!((&asked[0].thread, asked[0].is_rejoined), (&None, false));
    assert_eq!(asked[0].own, new().owned.map(|owned| owned.server));
    talk.runner.close().await;

    let played = playing.await.unwrap().checked();
    let opened = &played.written[0];
    assert_eq!(opened["method"], "thread/start");
    let mut expected = notes();
    expected["shell_environment_policy.set"] = json!({ "CM_TOOLS": "on" });
    assert_eq!(opened["params"]["config"], expected);
}

/// The server may run its programs on, with what they were given, whoever opens it next.
#[tokio::test(start_paused = true)]
async fn it_shows_one_token_under_every_name_and_after_a_restart() {
    let mut rig = Rig::new();
    let talk = rig.start(new());
    let recording = up_to(TALK, "turn/start");
    let thread = recording.thread();
    let playing = tokio::spawn(play(rig.relay().await, recording));
    talk.say("k1", "hello").await;
    talk.after(1).await;
    let token = rig.servers.asked()[0].token.clone();
    let account = rig.host().instance;
    assert_eq!(rig.servers.known.token(account, &thread, None), token);
    let saved = rig.saved(|saved| saved.resume.is_some()).await;
    talk.runner.close().await;
    playing.await.unwrap().checked();

    // The daemon began again, and the person has it now.
    let mut rig = Rig::new();
    let _talk = rig.start(saved.resume_config().unwrap());
    let _relay = rig.relay().await;
    let asked = rig.servers.asked();
    assert_eq!(asked[0].token, token);
    assert_eq!(asked[0].thread, Some(thread));
    assert_eq!((asked[0].is_rejoined, &asked[0].own), (false, &None));
}

#[tokio::test(start_paused = true)]
async fn one_the_server_forgot_begins_anew_with_its_token() {
    let mut rig = Rig::new();
    let talk = rig.start(new());
    let blank = Recording::of(BLANK).breaking();
    let first = blank.thread();
    let playing = tokio::spawn(play(rig.relay().await, blank));
    talk.until(|status| status.chat.session == first).await;
    playing.await.unwrap().checked();
    let again = Recording::of(BLANK_BACK);
    let second = again.thread();
    let playing = tokio::spawn(play(rig.relay().await, again));
    talk.until(|status| status.chat.session == second).await;
    let account = rig.host().instance;
    let asked = rig.servers.asked();
    assert_eq!(asked[1].token, asked[0].token);
    assert_eq!(
        rig.servers.known.token(account, &second, None),
        asked[0].token
    );
    talk.runner.close().await;
    playing.await.unwrap().checked();
}

/// Given its settings again, the server would open it afresh and end what it left running.
#[tokio::test(start_paused = true)]
async fn one_the_server_keeps_open_is_asked_for_without_its_settings() {
    let mut rig = Rig::new();
    let talk = rig.start(new());
    let breaking = Recording::of(BREAK).breaking();
    let thread = breaking.thread();
    let playing = tokio::spawn(play(rig.relay().await, breaking));
    talk.say("k1", "a long answer").await;
    playing.await.unwrap().checked();
    rig.servers.give(&notes(), true);

    let mut relay = rig.relay().await;
    let asked = rig.servers.asked();
    assert_eq!(asked[1].token, asked[0].token);
    assert_eq!(asked[1].thread.as_ref(), Some(&thread));
    assert!(asked[1].is_rejoined);
    relay.begin().await;
    relay.say(&[json!({ "type": "ready", "version": "0.180.0", "home": "/home/me/.codex" })]);
    assert_asked_as_it_is(&relay.next().await.unwrap());
}

/// Another mode or model, chosen after its last turn and before the daemon began again, is no
/// reason to end what that turn left running either.
#[tokio::test(start_paused = true)]
async fn what_was_chosen_since_goes_with_the_next_turn_of_one_kept_open() {
    let mut rig = Rig::new();
    rig.servers.give(&notes(), true);
    let recording = Recording::of(RESUME);
    let session = recording.thread();
    let mut config = config(LaunchStart::Resume { session });
    config.launch.mode = Some(PermissionModeId::Bypass);
    config.launch.model = Some("gpt-5.4".to_owned());
    let talk = rig.start(config);
    let playing = tokio::spawn(play(rig.relay().await, recording));
    talk.has("person: take your time").await;
    talk.say("k2", "go on").await;
    talk.has("codex: Where were we?").await;
    talk.runner.close().await;

    let played = playing.await.unwrap();
    assert_asked_as_it_is(&played.written[0]);
    let mut turns = played.written.iter();
    let turn = turns.find(|line| line["method"] == "turn/start").unwrap();
    assert_eq!(turn["params"]["approvalPolicy"], "never");
    assert_eq!(turn["params"]["sandboxPolicy"]["type"], "dangerFullAccess");
    assert_eq!(turn["params"]["model"], "gpt-5.4");
}
