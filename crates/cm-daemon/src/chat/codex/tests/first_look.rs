//! What a window is shown first: a conversation that has a past never passes for a new one.

use std::time::Duration;

use cm_proto::{ApiError, ErrorCode};
use pretty_assertions::assert_eq;
use tokio::time::{Instant, sleep};

use super::super::{FIRST_LOOK, NEXT_LOOK};
use super::replay::{FORK, LEFT, LEFT_BACK, RESUME, Recording, TALK, play};
use super::rig::{Rig, Talk, config, new};
use crate::chat::runners::LaunchStart;

/// One from before, taken up.
fn taken_up(rig: &Rig) -> (Talk, Recording) {
    let recording = Recording::of(RESUME);
    let session = recording.thread();
    let talk = rig.start(config(LaunchStart::Resume { session }));
    (talk, recording)
}

/// One made from another.
fn forked(rig: &Rig) -> (Talk, Recording) {
    let session = Recording::of(TALK).thread();
    let talk = rig.start(config(LaunchStart::Fork { session }));
    (talk, Recording::of(FORK))
}

#[tokio::test(start_paused = true)]
async fn one_that_is_taken_up_is_shown_with_its_past() {
    let mut rig = Rig::new();
    let (talk, recording) = taken_up(&rig);
    let thread = recording.thread();
    let slow = recording.with_pauses(Duration::from_secs(1));
    let looking = talk.look(FIRST_LOOK);
    let playing = tokio::spawn(play(rig.relay().await, slow));
    let shown = looking.await.unwrap();
    let has_past = shown.iter().any(|line| line == "person: take your time");
    assert!(has_past, "{shown:?}");
    assert_eq!(talk.now().chat.session, thread);
    talk.say("k2", "go on").await;
    talk.has("codex: Where were we?").await;
    talk.runner.close().await;
    playing.await.unwrap().checked();
}

#[tokio::test(start_paused = true)]
async fn a_fork_is_shown_with_what_it_was_made_from() {
    let mut rig = Rig::new();
    let (talk, recording) = forked(&rig);
    // The window asks under the name it has until the server gives it one.
    let looking = talk.look(FIRST_LOOK);
    let slow = recording.with_pauses(Duration::from_secs(1));
    let playing = tokio::spawn(play(rig.relay().await, slow));
    let shown = looking.await.unwrap();
    let has_past = shown.iter().any(|line| line == "person: hello");
    assert!(has_past, "{shown:?}");
    talk.say("k1b", "another way").await;
    talk.has("codex: Here we part.").await;
    talk.runner.close().await;
    playing.await.unwrap().checked();
}

#[tokio::test(start_paused = true)]
async fn a_fork_whose_past_the_server_keeps_back_is_shown_at_once() {
    let mut rig = Rig::new();
    let (talk, recording) = forked(&rig);
    let began = Instant::now();
    let looking = talk.look(FIRST_LOOK);
    let playing = tokio::spawn(play(rig.relay().await, recording.with_no_history()));
    assert_eq!(looking.await.unwrap(), ["notice: history_failed"]);
    let took = began.elapsed();
    assert!(took < Duration::from_secs(1), "{took:?}");
    talk.say("k1b", "another way").await;
    talk.has("codex: Here we part.").await;
    talk.runner.close().await;
    playing.await.unwrap().checked();
}

#[tokio::test(start_paused = true)]
async fn a_new_one_is_shown_at_once() {
    let rig = Rig::new();
    let talk = rig.start(new());
    let began = Instant::now();
    assert_eq!(talk.look(FIRST_LOOK).await.unwrap(), [""; 0]);
    assert_eq!(began.elapsed(), Duration::ZERO);
    talk.runner.close().await;
}

#[tokio::test(start_paused = true)]
async fn one_whose_relay_broke_is_shown_anew_once_the_next_has_its_past() {
    let mut rig = Rig::new();
    let talk = rig.start(new());
    let recording = Recording::of(LEFT).breaking();
    let playing = tokio::spawn(play(rig.relay().await, recording));
    talk.say("k1", "a long answer").await;
    playing.await.unwrap().checked();
    talk.until(|status| !status.is_linked).await;

    let looking = talk.look(NEXT_LOOK);
    let playing = tokio::spawn(play(rig.relay().await, Recording::of(LEFT_BACK)));
    let shown = looking.await.unwrap();
    assert_eq!(shown[0], "person: a long answer");
    assert!(shown[1].starts_with("codex: word0 word1 "), "{shown:?}");
    talk.say("k2", "thanks").await;
    talk.has("codex: You are welcome.").await;
    talk.runner.close().await;
    playing.await.unwrap().checked();
}

#[tokio::test(start_paused = true)]
async fn one_whose_past_does_not_come_is_shown_without() {
    // The server says nothing.
    let mut rig = Rig::new();
    let (talk, _) = taken_up(&rig);
    let began = Instant::now();
    assert_eq!(talk.look(FIRST_LOOK).await.unwrap(), [""; 0]);
    assert_eq!(began.elapsed(), FIRST_LOOK);
    let relay = rig.relay().await;
    talk.runner.close().await;
    drop(relay);

    // It is closed before the server says anything.
    let mut rig = Rig::new();
    let (talk, _) = taken_up(&rig);
    let looking = talk.look(FIRST_LOOK);
    let relay = rig.relay().await;
    sleep(Duration::from_secs(1)).await;
    talk.runner.close().await;
    assert_eq!(looking.await.unwrap(), [""; 0]);
    drop(relay);

    // It could not be reached: there is nothing to wait for.
    let rig = Rig::new();
    let refused = ApiError::new(ErrorCode::CodexServerFailed, "no answer");
    rig.opener.refuse_next(refused);
    let (talk, _) = taken_up(&rig);
    let began = Instant::now();
    talk.look(FIRST_LOOK).await.unwrap();
    assert!(began.elapsed() < Duration::from_secs(1));
    assert_eq!(talk.now().refused, Some(ErrorCode::CodexServerFailed));
}
