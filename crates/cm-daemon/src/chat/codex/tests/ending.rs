//! The end of a conversation: the server would run on whatever it runs, so that is stopped
//! before the relay goes.

use std::sync::Arc;
use std::time::Duration;

use cm_proto::chat::ChatEndReason;
use cm_proto::{ApiError, ErrorCode};
use pretty_assertions::assert_eq;
use tokio::task::JoinHandle;
use tokio::time::Instant;

use super::replay::{
    AWAY, AWAY_CLOSED, BREAK, CLOSE, LEFT, LEFT_BACK, NEVER, NEVER_BACK, Played, Recording, play,
    play_out,
};
use super::rig::{LetGo, Rig, Talk, config, new};
use crate::chat::Live;
use crate::chat::runners::LaunchStart;

/// One in which a command runs.
async fn busy() -> (Rig, Talk, JoinHandle<Played>) {
    let mut rig = Rig::new();
    let talk = rig.start(new());
    let playing = tokio::spawn(play(rig.relay().await, Recording::of(CLOSE)));
    talk.is_open().await;
    talk.say("k1", "take your time").await;
    talk.has("Bash: Running").await;
    (rig, talk, playing)
}

fn assert_stopped_first(played: Played) {
    let played = played.checked();
    assert_eq!(
        played.deeds(),
        [
            "thread/start",
            "turn/start",
            "turn/interrupt",
            "thread/backgroundTerminals/clean",
            "tidy",
        ]
    );
    let is_all_through = played.let_go == Some(LetGo::InputEnded);
    assert!(is_all_through, "what was said last may not have got there");
}

#[tokio::test(start_paused = true)]
async fn one_the_person_ends_has_what_it_runs_stopped_first() {
    let (_rig, talk, playing) = busy().await;
    talk.runner.close().await;
    assert_stopped_first(playing.await.unwrap());
    talk.runner.finished().await;
}

#[tokio::test(start_paused = true)]
async fn its_host_is_not_removed_before_that() {
    let (rig, talk, playing) = busy().await;
    rig.host().until_let_go().await;
    assert!(playing.is_finished(), "its relay ended");
    assert_stopped_first(playing.await.unwrap());
    talk.runner.finished().await;
}

/// A phone that would take it up waits for that (`chat/take_up.rs`).
#[tokio::test(start_paused = true)]
async fn one_that_is_let_go_is_leaving_until_what_it_runs_is_stopped() {
    for is_host_removed in [false, true] {
        let (rig, talk, playing) = busy().await;
        let live = Live::new(Arc::clone(&talk.runner), Arc::clone(rig.host()), false);
        assert!(!live.is_leaving(false), "a command runs in it");
        let let_go = async {
            if is_host_removed {
                rig.host().until_let_go().await;
            } else {
                talk.runner.close().await;
            }
        };
        let looks = async {
            let mut looks = 0;
            while !talk.runner.is_finished() {
                let has_ended = talk.now().ended.is_some();
                assert!(live.is_leaving(false) || has_ended, "it takes nothing in");
                looks += 1;
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            looks
        };
        let ((), looks) = tokio::join!(let_go, looks);
        assert!(looks > 0);
        assert_stopped_first(playing.await.unwrap());
    }
}

#[tokio::test(start_paused = true)]
async fn a_server_that_does_not_answer_keeps_nobody_waiting_for_long() {
    let mut rig = Rig::new();
    let talk = rig.start(new());
    let recording = Recording::of(CLOSE).up_to(|asked| asked["method"] == "turn/start");
    let playing = tokio::spawn(play_out(rig.relay().await, recording));
    talk.is_open().await;
    talk.say("k1", "take your time").await;
    let mut relay = playing.await.unwrap();
    talk.has("Bash: Running").await;

    let listening = tokio::spawn(async move {
        let mut written = Vec::new();
        loop {
            match relay.next().await {
                Ok(line) => written.push(line),
                Err(let_go) => return (written, let_go),
            }
        }
    });
    let began = Instant::now();
    talk.runner.close().await;
    assert!(began.elapsed() <= Duration::from_secs(5));
    let (written, let_go) = listening.await.unwrap();
    assert_eq!(written[0]["method"], "turn/interrupt");
    let is_cleaned =
        |line: &serde_json::Value| line["method"] == "thread/backgroundTerminals/clean";
    assert!(written.iter().any(is_cleaned), "asked for all the same");
    assert_eq!(let_go, LetGo::InputEnded);
}

/// One whose relay broke as a command ran, which the server goes on with.
pub(super) async fn away(rig: &mut Rig) -> Talk {
    let talk = rig.start(new());
    let playing = tokio::spawn(play(rig.relay().await, Recording::of(AWAY).breaking()));
    talk.say("k1", "take your time").await;
    talk.has("Bash: Running").await;
    playing.await.unwrap().checked();
    talk
}

/// The same, once no relay of it could be opened again and it ended.
async fn cut_off(rig: &mut Rig) -> Talk {
    let talk = away(rig).await;
    is_cut_off(rig, &talk).await;
    talk
}

/// The relay broke, and no other can be opened.
async fn is_cut_off(rig: &Rig, talk: &Talk) {
    for _ in 0..3 {
        let refused = ApiError::new(ErrorCode::GuestUnreachable, "no answer");
        rig.opener.refuse_next(refused);
    }
    let status = talk.until(|status| status.ended.is_some()).await;
    assert_eq!(status.ended, Some(ChatEndReason::Failed));
    assert_eq!(status.refused, Some(ErrorCode::GuestUnreachable));
    assert_eq!(rig.accounts.times_readied(), 4);
}

/// The relay that is opened for nothing but to stop what the server runs.
pub(super) async fn stopped_from_afar(rig: &mut Rig) {
    let relay = rig.relay().await;
    assert_ne!(
        relay.host().id,
        rig.host().id,
        "one that ended opens nothing"
    );
    let played = play(relay, Recording::of(AWAY_CLOSED)).await.checked();
    assert_eq!(
        played.deeds(),
        [
            "thread/resume",
            "turn/interrupt",
            "thread/backgroundTerminals/clean",
            "tidy",
        ]
    );
    assert_eq!(played.let_go, Some(LetGo::InputEnded));
}

#[tokio::test(start_paused = true)]
async fn one_whose_relay_is_away_is_taken_up_at_once_to_stop_what_it_runs() {
    let mut rig = Rig::new();
    let talk = away(&mut rig).await;
    talk.until(|status| !status.is_linked).await;
    // What waits goes no more.
    talk.say("k2", "and then the tests").await;

    let ended = Instant::now();
    tokio::join!(talk.runner.close(), stopped_from_afar(&mut rig));
    let took = ended.elapsed();
    assert!(took < Duration::from_secs(1), "{took:?}");
    talk.runner.finished().await;
    let asked = rig.servers.asked();
    assert_eq!(asked.len(), 1, "nobody goes on with it: it needs no tools");
}

#[tokio::test(start_paused = true)]
async fn what_one_with_a_long_history_runs_is_stopped_before_the_history_is_read() {
    let mut rig = Rig::new();
    let talk = away(&mut rig).await;
    talk.until(|status| !status.is_linked).await;
    let long = Recording::of(AWAY_CLOSED).with_a_long_past();
    let stopping = async { play(rig.relay().await, long).await };
    let ((), played) = tokio::join!(talk.runner.close(), stopping);
    let played = played.checked();
    let asked = played.kinds();
    assert!(asked.iter().any(|kind| kind == "thread/turns/list"));
    assert_eq!(played.deeds()[..2], ["thread/resume", "turn/interrupt"]);
    assert_eq!(played.let_go, Some(LetGo::InputEnded));
    talk.runner.finished().await;
}

/// Lets go of one whose first message the server was given before `broken` ended, and has not
/// begun a turn for yet; `taken_up` is what comes of asking for it, in how long.
async fn closed_unheard(broken: Recording, words: &str, taken_up: Recording) -> (Played, Duration) {
    let mut rig = Rig::new();
    let talk = rig.start(new());
    let playing = tokio::spawn(play(rig.relay().await, broken));
    talk.say("k1", words).await;
    playing.await.unwrap().checked();
    talk.until(|status| !status.is_linked).await;
    let stopping = async { play(rig.relay().await, taken_up).await.checked() };
    let closed = Instant::now();
    let ((), played) = tokio::join!(talk.runner.close(), stopping);
    let took = closed.elapsed();
    talk.runner.finished().await;
    assert!(rig.next_relay().await.is_none(), "one relay is enough");
    (played, took)
}

#[tokio::test(start_paused = true)]
async fn a_first_turn_that_begins_only_after_it_was_let_go_is_stopped() {
    let broken = Recording::of(AWAY).up_to(|asked| asked["method"] == "turn/start");
    let late = Recording::of(AWAY_CLOSED).unknown_at_first(5);
    let (played, _) = closed_unheard(broken.unheard(), "take your time", late).await;
    let deeds = played.deeds();
    assert_eq!(deeds[..6], ["thread/resume"; 6]);
    assert_eq!(
        deeds[6..],
        ["turn/interrupt", "thread/backgroundTerminals/clean", "tidy"]
    );
}

#[tokio::test(start_paused = true)]
async fn a_first_message_that_begins_no_turn_is_waited_for_only_so_long() {
    let never = Recording::of(NEVER_BACK).up_to(|asked| asked["method"] == "thread/resume");
    let broken = Recording::of(NEVER).breaking();
    let (played, took) = closed_unheard(broken, "the first words", never).await;
    let kinds = played.kinds();
    assert!(kinds.len() > 20, "{kinds:?}");
    let is_same = kinds.iter().all(|kind| kind == "thread/resume");
    assert!(is_same, "no other is begun: {kinds:?}");
    assert_eq!(played.let_go, Some(LetGo::Stopped));
    assert!(took < Duration::from_secs(60), "{took:?}");
}

#[tokio::test(start_paused = true)]
async fn one_that_broke_too_often_has_what_it_runs_stopped_once_it_is_let_go() {
    for is_tab_closed in [false, true] {
        let mut rig = Rig::new();
        let talk = cut_off(&mut rig).await;
        let host = Arc::clone(rig.host());
        let let_go = async {
            if is_tab_closed {
                host.until_let_go().await;
                host.remove();
            } else {
                talk.runner.close().await;
            }
        };
        tokio::join!(let_go, stopped_from_afar(&mut rig));
        talk.runner.finished().await;
        assert!(rig.next_relay().await.is_none(), "once is enough");
    }
}

#[tokio::test(start_paused = true)]
async fn one_that_gives_way_to_another_leaves_what_it_runs_to_that() {
    let mut rig = Rig::new();
    let talk = cut_off(&mut rig).await;
    let thread = talk.now().chat.session;
    talk.runner.give_way().await;
    talk.runner.finished().await;
    assert!(rig.next_relay().await.is_none(), "nobody stops it");

    let mut rig = Rig::new();
    let talk = rig.start(config(LaunchStart::Resume { session: thread }));
    let is_open = |asked: &serde_json::Value| asked["method"] == "thread/resume";
    let _relay = play_out(rig.relay().await, Recording::of(AWAY_CLOSED).up_to(is_open)).await;
    talk.has("Bash: Running").await;
    assert!(talk.now().status.turn_started_at.is_some(), "it goes on");
}

/// Nobody watched it, so the daemon let it go itself.
#[tokio::test(start_paused = true)]
async fn what_was_done_after_it_was_let_go_is_there_once_the_person_goes_on() {
    let mut rig = Rig::new();
    let talk = rig.start(new());
    let recording = Recording::of(LEFT).breaking();
    let playing = tokio::spawn(play(rig.relay().await, recording));
    talk.say("k1", "a long answer").await;
    playing.await.unwrap().checked();
    is_cut_off(&rig, &talk).await;
    talk.runner.give_way().await;
    talk.runner.finished().await;
    assert!(rig.next_relay().await.is_none(), "nobody stops it");
    let saved = rig.saved(|saved| saved.ended_by.is_some()).await;

    let mut rig = Rig::new();
    let mut config = saved.resume_config().unwrap();
    config.owned = new().owned;
    let talk = rig.start(config);
    let playing = tokio::spawn(play(rig.relay().await, Recording::of(LEFT_BACK)));
    let shown = talk.after(1).await;
    assert_eq!(shown[0], "person: a long answer");
    assert!(shown[1].starts_with("codex: word0 word1 "), "{shown:?}");
    assert_eq!(shown[2..], ["end: Done"]);
    talk.say("k2", "thanks").await;
    talk.has("codex: You are welcome.").await;
    talk.runner.close().await;
    playing.await.unwrap().checked();
}

#[tokio::test(start_paused = true)]
async fn one_whose_account_was_stopped_has_nothing_left_to_stop() {
    for has_ended in [false, true] {
        let mut rig = Rig::new();
        let talk = if has_ended {
            cut_off(&mut rig).await
        } else {
            away(&mut rig).await
        };
        talk.until(|status| !status.is_linked).await;
        let readied = rig.accounts.times_readied();
        rig.accounts.go_down();
        talk.runner.close().await;
        assert!(rig.next_relay().await.is_none(), "nobody asked for it");
        assert_eq!(rig.accounts.times_readied(), readied);
    }
}

#[tokio::test(start_paused = true)]
async fn one_whose_account_stops_ends_and_does_not_start_it_again() {
    let mut rig = Rig::new();
    let talk = rig.start(new());
    let playing = tokio::spawn(play_out(rig.relay().await, Recording::of(BREAK)));
    talk.is_open().await;
    talk.say("k1", "a long answer").await;
    playing.await.unwrap().end_with_the_account();
    let status = talk.until(|status| status.ended.is_some()).await;
    assert_eq!(status.ended, Some(ChatEndReason::Exited));
    assert!(rig.next_relay().await.is_none(), "nobody asked for it");
    assert_eq!(rig.accounts.times_readied(), 1);
    assert!(rig.host().view().recovery.is_none());
}

#[tokio::test(start_paused = true)]
async fn one_whose_account_was_stopped_while_its_relay_was_away_does_not_start_it_again() {
    // Before the wait was over, or only while it was made ready again.
    for code in [
        None,
        Some(ErrorCode::InstanceNotRunning),
        Some(ErrorCode::Busy),
    ] {
        let mut rig = Rig::new();
        let talk = away(&mut rig).await;
        match code {
            Some(code) => {
                let stopped = ApiError::new(code, "the account is stopping");
                rig.accounts.are_unready(Some(stopped));
            }
            None => rig.accounts.go_down(),
        }
        let status = talk.until(|status| status.ended.is_some()).await;
        assert_eq!(status.ended, Some(ChatEndReason::Exited));
        assert_eq!(status.refused, None);
        assert!(rig.next_relay().await.is_none(), "nobody asked for it");
        let readied = if code.is_some() { 2 } else { 1 };
        assert_eq!(rig.accounts.times_readied(), readied);
        assert!(rig.host().view().recovery.is_none());
    }
}
