//! A conversation from its first word on: it opens under the server's name, what is said and
//! done shows, the person decides what is asked, an image goes along, and a stop ends what runs.

use cm_chat::codex::folder_as_here;
use cm_chat::wire::{BridgeCommand, BridgeMessage};
use cm_model::Provider;
use cm_proto::chat::{
    Card, CardState, ChatImage, ConversationState, ImageType, PermissionDecision,
};
use pretty_assertions::assert_eq;
use serde_json::Value;

use super::replay::{BREAK, Recording, STOP, TALK, play, play_out};
use super::rig::{LetGo, Rig, STAND_IN, new};
use crate::chat::current::waiting_cards;
use crate::chat::handle::{DeliveredImage, RunnerEvent};
use crate::remote::push::allow;

/// The relay's `MAX_LINE`: it shortens what is longer.
const LONGEST_LINE: usize = 1024 * 1024;
/// The folder of [`TALK`], which its commands name too.
const RECORDED_IN: &str = "/home/lab/work/talk";

#[tokio::test(start_paused = true)]
async fn a_new_conversation_goes_by_the_servers_name_once_it_is_open() {
    let mut rig = Rig::new();
    let recording = Recording::of(TALK).up_to(|asked| asked["method"] == "thread/start");
    let thread = recording.thread();
    let talk = rig.start(new());
    assert_eq!(talk.now().chat.session, STAND_IN);
    let mut events = talk.watch().await.events;
    let playing = tokio::spawn(play(rig.relay().await, recording));

    let status = talk.is_open().await;
    assert_eq!(status.chat.session, thread);
    assert!(status.chain.is_empty(), "a stand-in is no conversation");
    let named = loop {
        if let RunnerEvent::Named { stand_in, chat } = events.recv().await.unwrap() {
            break (stand_in.session, chat.session);
        }
    };
    assert_eq!(named, (STAND_IN.to_owned(), thread.clone()));
    let saved = rig.saved(|saved| saved.chats == [thread.as_str()]).await;
    assert_eq!(saved.resume, None, "nothing was said in it yet");
    assert_eq!(rig.accounts.times_readied(), 1);

    talk.runner.close().await;
    let played = playing.await.unwrap().checked();
    assert_eq!(played.init["role"], "chat");
    assert_eq!(played.init["cwd"], rig.host().cwd.as_str());
    assert_eq!(played.let_go, Some(LetGo::InputEnded));
}

#[tokio::test(start_paused = true)]
async fn what_is_said_and_done_shows_and_the_person_decides() {
    let mut rig = Rig::new();
    let recording = Recording::of(TALK);
    let (thread, picture) = (recording.thread(), recording.image());
    let talk = rig.start(new());
    let playing = tokio::spawn(play(rig.relay().await, recording));
    talk.is_open().await;

    talk.say("k1", "hello").await;
    let shown = talk.after(1).await;
    assert_eq!(
        shown,
        [
            "person: hello",
            "codex: Hello there, what shall we do?",
            "end: Done"
        ]
    );
    let saved = rig.saved(|saved| saved.resume.is_some()).await;
    assert_eq!(saved.resume.as_deref(), Some(thread.as_str()));
    assert_eq!(saved.chats, [thread.as_str()]);
    assert_eq!(talk.now().title, "hello");

    talk.say("k2", "write first.txt").await;
    let asking = |state| state == ConversationState::NeedsApproval;
    talk.until(|status| asking(status.status.state)).await;
    talk.decide("a1", PermissionDecision::Allow).await;
    let shown = talk.after(2).await;
    assert_eq!(
        shown[3..],
        [
            "person: write first.txt",
            "Bash: Done",
            "asked: Allow",
            "codex: Done with it.",
            "end: Done"
        ]
    );

    talk.say("k3", "write second.txt").await;
    talk.decide("a2", PermissionDecision::Deny).await;
    let shown = talk.after(3).await;
    assert_eq!(
        shown[8..],
        [
            "person: write second.txt",
            "Bash: Stopped",
            "asked: Deny",
            "codex: Then not.",
            "end: Done"
        ]
    );

    let image = ChatImage {
        id: "picture-1".to_owned(),
        media_type: ImageType::Png,
        bytes: u32::try_from(picture.len()).unwrap(),
        thumbnail: None,
    };
    let bytes = picture;
    talk.say_with("k4", "what is it", vec![DeliveredImage { image, bytes }])
        .await;
    let shown = talk.after(4).await;
    assert_eq!(
        shown[13..],
        [
            "person: what is it (+1)",
            "codex: A brown square.",
            "end: Done"
        ]
    );

    let question = Box::new(|request_id| BridgeCommand::ListFiles {
        request_id,
        query: "first".to_owned(),
        root: None,
        limit: 5,
    });
    let mut answers = talk.runner.ask(question).await.unwrap();
    let Some(BridgeMessage::Files { entries, .. }) = answers.recv().await else {
        panic!("not the files");
    };
    assert_eq!(entries[0].path, "first.txt");

    talk.runner.close().await;
    let played = playing.await.unwrap().checked();
    assert_eq!(played.let_go, Some(LetGo::InputEnded));
}

/// The server names the folder of a command as it names the conversation's own, which a phone's
/// notification then leaves out.
#[tokio::test(start_paused = true)]
async fn a_command_asked_about_runs_in_the_conversations_own_folder() {
    let mut rig = Rig::in_folder(RECORDED_IN);
    let talk = rig.start(new());
    let playing = tokio::spawn(play(rig.relay().await, Recording::of(TALK)));
    talk.is_open().await;
    talk.say("k1", "hello").await;
    talk.after(1).await;
    talk.say("k2", "write first.txt").await;
    let (waiting, folder) = talk
        .shows(|chat| {
            let card = waiting_cards(&chat.items).pop()?;
            Some((card, folder_as_here(&chat.cwd)))
        })
        .await;
    let card = Card {
        ask: waiting.ask,
        state: CardState::Pending,
        words: waiting.words,
    };
    let said = allow::as_notified(&card, Provider::Codex, &folder);
    assert_eq!(allow::whole_input(&said), Some("echo yes > first.txt"));
    assert!(allow::may_allow(&said) && !allow::may_allow(&card));
    assert!(
        !allow::is_plain(&card, Provider::Codex, &folder),
        "it says why, which the lock screen has no room for"
    );
    talk.runner.close().await;
    playing.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_stop_ends_the_command_that_runs_and_the_conversation_goes_on() {
    let mut rig = Rig::new();
    let talk = rig.start(new());
    let playing = tokio::spawn(play(rig.relay().await, Recording::of(STOP)));
    talk.is_open().await;
    talk.say("k1", "take your time").await;
    talk.has("Bash: Running").await;

    talk.stop("s1").await;
    let shown = talk.after(1).await;
    assert_eq!(shown.last().unwrap(), "end: Stopped");
    talk.say("k2", "be quick").await;
    let shown = talk.after(2).await;
    assert_eq!(
        shown[shown.len() - 3..],
        ["person: be quick", "codex: Quicker now.", "end: Done"]
    );

    talk.runner.close().await;
    let played = playing.await.unwrap().checked();
    assert_eq!(
        played.kinds(),
        [
            "thread/start",
            "skills/list",
            "turn/start",
            "turn/interrupt",
            "thread/backgroundTerminals/list",
            "thread/backgroundTerminals/terminate",
            "tidy",
            "turn/start",
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_flood_of_short_lines_is_read_whole_and_in_order() {
    let mut rig = Rig::new();
    let talk = rig.start(new());
    let recording = Recording::of(BREAK);
    let news = recording.news("turn/start");
    let mut piece = news.last().unwrap().clone();
    let playing = tokio::spawn(play_out(rig.relay().await, recording));
    talk.is_open().await;
    talk.say("k1", "a long answer").await;
    let relay = playing.await.unwrap();

    let mut whole = piece["params"]["delta"].as_str().unwrap().to_owned();
    for batch in 0..100 {
        let batch: Vec<Value> = (0..100)
            .map(|index| {
                let delta = format!("{}.", batch * 100 + index);
                whole.push_str(&delta);
                piece["params"]["delta"] = delta.into();
                piece.clone()
            })
            .collect();
        relay.say(&batch);
    }
    talk.has(&format!("codex: {whole}…")).await;
}

#[tokio::test(start_paused = true)]
async fn the_longest_line_the_relay_passes_on_is_read() {
    let mut rig = Rig::new();
    let talk = rig.start(new());
    let recording = Recording::of(BREAK);
    let (thread, turn) = (recording.thread(), recording.turn());
    let playing = tokio::spawn(play_out(rig.relay().await, recording));
    talk.is_open().await;
    talk.say("k1", "a long answer").await;
    let relay = playing.await.unwrap();

    let is_command = |line: &&Value| {
        line["method"] == "item/completed" && line["params"]["item"]["type"] == "commandExecution"
    };
    let mut command = Recording::of(TALK)
        .lines()
        .find(is_command)
        .unwrap()
        .clone();
    let params = &mut command["params"];
    (params["threadId"], params["turnId"]) = (thread.into(), turn.into());
    params["item"]["aggregatedOutput"] = "".into();
    let room = LONGEST_LINE - command.to_string().len();
    command["params"]["item"]["aggregatedOutput"] = "x".repeat(room).into();
    assert_eq!(command.to_string().len(), LONGEST_LINE);
    relay.say(&[command]);
    talk.has("Bash: Done").await;
}
