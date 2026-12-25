//! What goes on after something else: a conversation taken up, a fork of one, and one whose
//! relay broke, which the server ran on meanwhile.

use std::time::Duration;

use cm_chat::conversation::{PersonMessages, SendState};
use cm_proto::ChatRecoveryState;
use cm_proto::chat::desktop::DesktopAction;
use cm_proto::chat::{
    ChatAction, ChatCommandResult, ChatEndReason, ChatEventBody, ItemBody, PermissionDecision,
    STANDARD_TIER, TurnEndReason,
};
use pretty_assertions::assert_eq;
use serde_json::json;

use super::replay::{
    ASKED_AGAIN, BACK, BLANK, BLANK_BACK, BREAK, FIRST, FIRST_BACK, FIRST_LOST, FIRST_LOST_BACK,
    FORK, LEFT, LEFT_BACK, LOST, LOST_BACK, NEVER, NEVER_BACK, Played, RESUME, Recording, STEERED,
    STEERED_BACK, TALK, play, play_out,
};
use super::rig::{LetGo, Rig, Talk, config, new};
use crate::chat::handle::RunnerEvent;
use crate::chat::runners::LaunchStart;

#[tokio::test(start_paused = true)]
async fn one_from_before_is_taken_up_with_its_history() {
    let mut rig = Rig::new();
    let recording = Recording::of(RESUME);
    let thread = recording.thread();
    let start = LaunchStart::Resume {
        session: thread.clone(),
    };
    let talk = rig.start(config(start));
    assert_eq!(talk.now().chat.session, thread, "it has its name");
    let playing = tokio::spawn(play(rig.relay().await, recording));
    talk.is_open().await;
    let shown = talk.has("person: take your time").await;
    let turns = shown.iter().filter(|line| line.starts_with("end:")).count();
    talk.say("k2", "go on").await;
    let shown = talk.after(turns + 1).await;
    assert_eq!(
        shown[shown.len() - 3..],
        ["person: go on", "codex: Where were we?", "end: Done"]
    );
    let saved = rig.saved(|saved| saved.resume.is_some()).await;
    assert_eq!(saved.resume.as_deref(), Some(thread.as_str()));
    talk.runner.close().await;
    playing.await.unwrap().checked();
}

#[tokio::test(start_paused = true)]
async fn one_that_was_taken_off_the_list_is_brought_back_before_it_opens() {
    let mut rig = Rig::new();
    let recording = Recording::of(RESUME).up_to(|asked| asked["method"] == "thread/resume");
    let session = recording.thread();
    let mut start = config(LaunchStart::Resume {
        session: session.clone(),
    });
    start.brings_back = true;
    let talk = rig.start(start);
    let relay = rig.relay().await;
    assert_eq!(rig.accounts.brought_back(), [session.as_str()]);
    let playing = tokio::spawn(play_out(relay, recording));
    talk.is_open().await;
    // It is not brought back again as it goes on after a break.
    playing.await.unwrap().end();
    rig.relay().await;
    assert_eq!(rig.accounts.times_readied(), 2);
    assert_eq!(rig.accounts.brought_back(), [session.as_str()]);
}

#[tokio::test(start_paused = true)]
async fn a_fork_has_the_past_and_a_name_of_its_own() {
    let mut rig = Rig::new();
    let (source, recording) = (Recording::of(TALK).thread(), Recording::of(FORK));
    let thread = recording.thread();
    let talk = rig.start(config(LaunchStart::Fork {
        session: source.clone(),
    }));
    let stand_in = talk.now().chat.session;
    assert!(stand_in != source && stand_in != thread);
    let playing = tokio::spawn(play(rig.relay().await, recording));
    let status = talk.is_open().await;
    assert_eq!(status.chat.session, thread);
    assert_eq!(status.origin.as_deref(), Some(source.as_str()));
    // No list has it yet, and it can be gone on with all the same.
    assert!(rig.accounts.have_named(&thread));
    talk.has("person: hello").await;
    // The server keeps it from the start, unlike a new one.
    let saved = rig.saved(|saved| saved.resume.is_some()).await;
    assert_eq!(saved.resume.as_deref(), Some(thread.as_str()));

    talk.say("k1b", "another way").await;
    talk.has("codex: Here we part.").await;
    talk.runner.close().await;
    playing.await.unwrap().checked();
}

#[tokio::test(start_paused = true)]
async fn one_whose_relay_breaks_goes_on_where_the_server_has_it() {
    let mut rig = Rig::new();
    let talk = rig.start(new());
    let breaking = Recording::of(BREAK).breaking();
    let thread = breaking.thread();
    let playing = tokio::spawn(play(rig.relay().await, breaking));
    talk.is_open().await;
    talk.say("k1", "a long answer").await;
    playing.await.unwrap().checked();

    // The server went on with the answer; the next relay is let go of with a question open.
    let back = Recording::of(BACK).breaking();
    let playing = tokio::spawn(play(rig.relay().await, back));
    let shown = talk.after(1).await;
    assert_eq!(shown[0], "person: a long answer");
    assert!(shown[1].starts_with("codex: word0 word1 "), "{shown:?}");
    assert_eq!(shown[2..], ["end: Done"]);
    talk.say("k2", "write late.txt").await;
    playing.await.unwrap().checked();

    let playing = tokio::spawn(play(rig.relay().await, Recording::of(ASKED_AGAIN)));
    let status = talk.is_open().await;
    assert_eq!(status.chat.session, thread);
    assert!(status.chain.is_empty(), "it is the same all along");
    talk.decide("a1", PermissionDecision::Allow).await;
    let shown = talk.after(2).await;
    assert_eq!(
        shown[3..],
        [
            "person: write late.txt",
            "Bash: Done",
            "asked: Allow",
            "codex: Written after all.",
            "end: Done"
        ]
    );
    assert_eq!(rig.accounts.times_readied(), 3, "each time anew");
    talk.runner.close().await;
    playing.await.unwrap().checked();
}

#[tokio::test(start_paused = true)]
async fn one_nothing_was_said_in_gets_another_name_and_keeps_the_first_in_its_chain() {
    let mut rig = Rig::new();
    let talk = rig.start(new());
    let blank = Recording::of(BLANK).breaking();
    let first = blank.thread();
    let playing = tokio::spawn(play(rig.relay().await, blank));
    talk.until(|status| status.chat.session == first).await;
    playing.await.unwrap().checked();

    // The server forgot it: it begins again.
    let again = Recording::of(BLANK_BACK);
    let second = again.thread();
    let relay = rig.relay().await;
    let mut events = talk.watch().await.events;
    let playing = tokio::spawn(play(relay, again));
    let status = talk.until(|status| status.chat.session == second).await;
    let chain: Vec<&str> = status.chain.iter().map(|chat| &*chat.session).collect();
    assert_eq!(chain, [first.as_str()]);
    let named = loop {
        if let RunnerEvent::Named { stand_in, chat } = events.recv().await.unwrap() {
            break (stand_in.session, chat.session);
        }
    };
    assert_eq!(named, (first.clone(), second.clone()));

    // After a restart it is still a new one, of the name it has now.
    let saved = rig.saved(|saved| saved.chats.len() == 2).await;
    assert_eq!(saved.chats, [first.as_str(), second.as_str()]);
    assert_eq!(saved.resume, None);
    let next = saved.resume_config().unwrap();
    assert!(matches!(next.start, LaunchStart::New { .. }));
    assert_eq!(next.chain, [first.as_str()]);
    assert_eq!(next.named.as_deref(), Some(second.as_str()));
    talk.runner.close().await;
    playing.await.unwrap().checked();
}

const FIRST_WORDS: &str = "the first words";

/// A new conversation is given its first message, and the relay goes before the server says
/// anything of it; the name the server gave the conversation.
async fn begun(rig: &mut Rig, recording: &str) -> (Talk, String) {
    let talk = rig.start(new());
    let recording = Recording::of(recording).breaking();
    let thread = recording.thread();
    let playing = tokio::spawn(play(rig.relay().await, recording));
    talk.say("k1", FIRST_WORDS).await;
    let before = playing.await.unwrap().checked();
    assert_eq!(before.times_given(FIRST_WORDS), 1);
    (talk, thread)
}

#[tokio::test(start_paused = true)]
async fn the_first_turn_nobody_heard_begin_goes_on_where_it_began() {
    let mut rig = Rig::new();
    let (talk, thread) = begun(&mut rig, FIRST).await;
    let saved = rig.saved(|saved| !saved.queue.is_empty()).await;
    assert!(saved.queue[0].is_handed && saved.resume.is_none());

    let playing = tokio::spawn(play(rig.relay().await, Recording::of(FIRST_BACK)));
    let shown = talk.after(1).await;
    assert_eq!(
        shown,
        [
            "person: the first words",
            "Bash: Done",
            "codex: There you are.",
            "end: Done"
        ]
    );
    let status = talk.now();
    assert_eq!(status.chat.session, thread);
    assert!(status.chain.is_empty(), "it is the same all along");
    // Heard of by now, it is never begun anew.
    let saved = rig.saved(|saved| saved.queue.is_empty()).await;
    assert_eq!(saved.resume.as_deref(), Some(thread.as_str()));
    talk.say("k2", "thanks").await;
    talk.has("codex: You are welcome.").await;
    talk.runner.close().await;
    let after = playing.await.unwrap().checked();
    assert_eq!(after.times_given(FIRST_WORDS), 0);
}

#[tokio::test(start_paused = true)]
async fn the_first_turn_the_account_cut_off_unheard_is_not_begun_again() {
    let mut rig = Rig::new();
    let (talk, thread) = begun(&mut rig, FIRST_LOST).await;
    let saved = rig.saved(|saved| !saved.queue.is_empty()).await;
    rig.accounts.go_down();
    talk.runner.close().await;

    // The daemon began again, and the person goes on with it.
    let mut rig = Rig::new();
    let mut config = saved.resume_config().unwrap();
    config.owned = new().owned;
    let talk = rig.start(config);
    assert_eq!(talk.now().chat.session, thread, "it has its name");
    let playing = tokio::spawn(play(rig.relay().await, Recording::of(FIRST_LOST_BACK)));
    let shown = talk.after(1).await;
    assert_eq!(shown[0], "person: the first words");
    assert_eq!(shown.last().unwrap(), "end: Stopped");
    talk.say("k2", "go on").await;
    talk.has("codex: On we go.").await;
    talk.runner.close().await;
    let again = playing.await.unwrap().checked();
    assert_eq!(again.times_given(FIRST_WORDS), 0);
}

#[tokio::test(start_paused = true)]
async fn the_first_message_the_server_never_took_begins_another_conversation() {
    let mut rig = Rig::new();
    let (talk, first) = begun(&mut rig, NEVER).await;
    let again = Recording::of(NEVER_BACK);
    let second = again.thread();
    let playing = tokio::spawn(play(rig.relay().await, again));
    let shown = talk.after(1).await;
    assert_eq!(
        shown,
        [
            "person: the first words",
            "codex: Here at last.",
            "end: Done"
        ]
    );
    let status = talk.now();
    assert_eq!(status.chat.session, second);
    let chain: Vec<&str> = status.chain.iter().map(|chat| &*chat.session).collect();
    assert_eq!(chain, [first.as_str()]);
    talk.runner.close().await;
    let again = playing.await.unwrap().checked();
    assert_eq!(again.times_given(FIRST_WORDS), 1);
    let asked = again.kinds();
    let resumed = asked.iter().take_while(|kind| *kind == "thread/resume");
    assert!(resumed.count() > 1, "a turn may be there a moment later");
}

/// Longer than the engine waits for a turn that may be about to begin.
const LONG: Duration = Duration::from_secs(40);
const INTO_THE_TURN: &str = "and count it";

/// The model runs a command, and a message goes into its turn, which the relay's end leaves
/// unread.
async fn steered(rig: &mut Rig, recording: &str) -> (Talk, Played) {
    let mut config = new();
    let owned = config.owned.as_mut().unwrap();
    owned.person = PersonMessages::NextStep;
    let talk = rig.start(config);
    let recording = Recording::of(recording).breaking();
    let playing = tokio::spawn(play(rig.relay().await, recording));
    talk.say("k1", "take your time").await;
    talk.has("Bash: Running").await;
    talk.say("k2", INTO_THE_TURN).await;
    (talk, playing.await.unwrap().checked())
}

#[tokio::test(start_paused = true)]
async fn what_the_server_was_given_as_the_relay_broke_is_not_given_again() {
    let mut rig = Rig::new();
    let (talk, before) = steered(&mut rig, STEERED).await;
    assert_eq!(before.times_given(INTO_THE_TURN), 1);
    let saved = rig.saved(|saved| !saved.queue.is_empty()).await;
    assert!(saved.queue[0].is_handed, "the server may have it");
    assert!(saved.running_turn.is_some());

    // The next relay comes while the model is still at its command, and long before it reads.
    let back = Recording::of(STEERED_BACK).with_pauses(LONG);
    let playing = tokio::spawn(play(rig.relay().await, back));
    let shown = talk.after(1).await;
    assert_eq!(
        shown,
        [
            "person: take your time",
            "Bash: Done",
            "person: and count it",
            "codex: Taken my time, and counted.",
            "end: Done"
        ]
    );
    let saved = rig.saved(|saved| saved.queue.is_empty()).await;
    assert_eq!(saved.running_turn, None);
    talk.runner.close().await;
    let after = playing.await.unwrap().checked();
    assert_eq!(after.times_given(INTO_THE_TURN), 0);
}

#[tokio::test(start_paused = true)]
async fn what_the_server_lost_with_the_account_is_given_again_and_the_cut_off_turn_is_no_news() {
    let mut rig = Rig::new();
    let (talk, _) = steered(&mut rig, LOST).await;
    let saved = rig.saved(|saved| !saved.queue.is_empty()).await;
    assert!(saved.queue[0].is_handed && saved.running_turn.is_some());
    rig.accounts.go_down();
    talk.runner.close().await;

    // The daemon began again, and the person goes on with it.
    let mut rig = Rig::new();
    let mut config = saved.resume_config().unwrap();
    config.owned = new().owned;
    let talk = rig.start(config);
    let playing = tokio::spawn(play(rig.relay().await, Recording::of(LOST_BACK)));
    assert!(!talk.is_open().await.is_unseen);
    let shown = talk.after(2).await;
    assert_eq!(
        shown[shown.len() - 5..],
        [
            "notice: turn_interrupted",
            "end: Stopped",
            "person: and count it",
            "codex: Counted now.",
            "end: Done"
        ]
    );
    talk.runner.close().await;
    let again = playing.await.unwrap().checked();
    assert_eq!(again.times_given(INTO_THE_TURN), 1);
}

#[tokio::test(start_paused = true)]
async fn a_message_taken_back_stays_so_over_a_restart() {
    let rig = Rig::new();
    let talk = rig.start(new());
    talk.say("k1", "on second thought").await;
    let back = ChatAction::Unqueue {
        entry: "k1".to_owned(),
        is_back_to_box: true,
    };
    let given_back = talk.act("k2", back, Vec::new()).await;
    let Ok(ChatCommandResult::Withdrawn { text, .. }) = &given_back else {
        panic!("{given_back:?}");
    };
    assert_eq!(text, "on second thought");
    let saved = rig.saved(|saved| !saved.withdrawn.is_empty()).await;
    assert_eq!(saved.queue, []);
    talk.runner.close().await;

    // The daemon began again. A window that never heard the answer asks, and sends it again.
    let rig = Rig::new();
    let mut config = saved.resume_config().unwrap();
    config.owned = new().owned;
    let talk = rig.start(config);
    let (state, _) = talk.runner.send_state("k1".to_owned()).await.unwrap();
    assert_eq!(state, SendState::Withdrawn);
    talk.say("k1", "on second thought").await;
    assert_eq!(talk.runner.waiting().await.unwrap(), []);
    // The next restart finds it too.
    let kept = rig.saved(|saved| !saved.withdrawn.is_empty()).await;
    assert_eq!(kept.withdrawn, saved.withdrawn);
    talk.runner.close().await;
}

/// The server only keeps the speed of a turn that ran at it.
#[tokio::test(start_paused = true)]
async fn the_speed_chosen_last_is_the_next_turns_over_a_restart() {
    let mut rig = Rig::new();
    let recording = Recording::of(RESUME).up_to(|asked| asked["method"] == "thread/resume");
    let start = LaunchStart::Resume {
        session: recording.thread(),
    };
    let talk = rig.start(config(start));
    let playing = tokio::spawn(play(rig.relay().await, recording));
    talk.is_open().await;
    assert_eq!(talk.now().running.tier, None);
    let tier = STANDARD_TIER.to_owned();
    talk.press("t1", DesktopAction::SetTier { tier }).await;
    let saved = rig
        .saved(|saved| saved.last_known().tier.as_deref() == Some(STANDARD_TIER))
        .await;
    talk.runner.close().await;
    playing.await.unwrap().checked();

    let mut rig = Rig::new();
    let mut config = saved.resume_config().unwrap();
    config.owned = new().owned;
    let talk = rig.start(config);
    let playing = tokio::spawn(play(rig.relay().await, Recording::of(RESUME)));
    talk.is_open().await;
    talk.say("k2", "go on").await;
    talk.has("codex: Where were we?").await;
    talk.runner.close().await;
    let played = playing.await.unwrap().checked();
    let mut written = played.written.iter();
    let asked = written.find(|line| line["method"] == "turn/start").unwrap();
    assert_eq!(asked["params"]["serviceTier"], STANDARD_TIER);
}

/// The model answers, and the relay ends in the middle of it.
async fn left(rig: &mut Rig) -> Talk {
    let talk = rig.start(new());
    let recording = Recording::of(LEFT).breaking();
    let playing = tokio::spawn(play(rig.relay().await, recording));
    talk.say("k1", "a long answer").await;
    playing.await.unwrap().checked();
    talk
}

#[tokio::test(start_paused = true)]
async fn a_turn_that_ended_while_no_relay_was_there_is_news() {
    let mut rig = Rig::new();
    let talk = left(&mut rig).await;
    assert!(!talk.now().is_unseen);
    let relay = rig.relay().await;
    let mut events = talk.watch().await.events;
    let playing = tokio::spawn(play(relay, Recording::of(LEFT_BACK)));
    let ended = 'heard: loop {
        let RunnerEvent::Events { events, .. } = events.recv().await.unwrap() else {
            continue;
        };
        for event in events.iter() {
            if let ChatEventBody::ItemAdded { item } = &event.body
                && let ItemBody::TurnEnd { reason, .. } = &item.body
            {
                break 'heard *reason;
            }
        }
    };
    assert_eq!(ended, TurnEndReason::Done);
    talk.until(|status| status.is_unseen).await;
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
async fn one_that_ended_before_the_person_took_the_conversation_up_again_is_not() {
    let mut rig = Rig::new();
    let talk = left(&mut rig).await;
    let saved = rig.saved(|saved| saved.running_turn.is_some()).await;
    rig.accounts.go_down();
    talk.runner.close().await;

    let mut rig = Rig::new();
    let mut config = saved.resume_config().unwrap();
    config.owned = new().owned;
    let talk = rig.start(config);
    let playing = tokio::spawn(play(rig.relay().await, Recording::of(LEFT_BACK)));
    talk.after(1).await;
    assert!(!talk.now().is_unseen);
    let saved = rig.saved(|saved| saved.running_turn.is_none()).await;
    assert!(!saved.is_unseen);
    talk.say("k2", "thanks").await;
    talk.has("codex: You are welcome.").await;
    talk.runner.close().await;
    playing.await.unwrap().checked();
}

#[tokio::test(start_paused = true)]
async fn one_that_breaks_again_and_again_stops_and_waits_for_the_person() {
    let mut rig = Rig::new();
    let talk = rig.start(new());
    let mut breaks = 0;
    let mut recording = BLANK;
    while let Some(relay) = rig.next_relay().await {
        play(relay, Recording::of(recording).breaking()).await;
        recording = BLANK_BACK;
        breaks += 1;
        assert!(breaks <= 5, "it never stops");
    }
    assert!(breaks > 1, "once is not too often");
    let status = talk.until(|status| status.ended.is_some()).await;
    assert_eq!(status.ended, Some(ChatEndReason::Exited));
    let recovery = rig.host().view().recovery.expect("the host says so");
    assert_eq!(recovery.state, ChatRecoveryState::Stopped);

    // Closed or taken up again, it asks nothing more of the server itself.
    talk.runner.close().await;
    talk.runner.finished().await;
    assert!(rig.next_relay().await.is_none());
}

#[tokio::test(start_paused = true)]
async fn one_whose_lines_went_by_unread_is_told_them_again() {
    let mut rig = Rig::new();
    let talk = rig.start(new());
    let playing = tokio::spawn(play_out(rig.relay().await, Recording::of(LEFT)));
    talk.say("k1", "a long answer").await;
    let mut relay = playing.await.unwrap();
    talk.until(|status| status.status.turn_started_at.is_some())
        .await;

    // More than is kept of them, before the runner gets to read any.
    let loud =
        json!({ "method": "item/commandExecution/outputDelta", "params": "x".repeat(1_000_000) });
    for _ in 0..40 {
        relay.say(std::slice::from_ref(&loud));
    }
    assert_eq!(relay.next().await, Err(LetGo::Stopped));
    relay.end();

    let playing = tokio::spawn(play(rig.relay().await, Recording::of(LEFT_BACK)));
    let shown = talk.after(1).await;
    assert!(shown[1].starts_with("codex: word0 word1 "), "{shown:?}");
    talk.say("k2", "thanks").await;
    talk.has("codex: You are welcome.").await;
    talk.runner.close().await;
    playing.await.unwrap().checked();
}
