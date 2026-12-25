//! Claude Manager's tools that do not get ready in time: one of the crew's is not opened without
//! them; a person's is, and says so.

use cm_proto::ErrorCode;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::replay::{BREAK, RESUME, Recording, play};
use super::rig::{Rig, Talk, config, new};
use crate::chat::runners::LaunchStart;
use crate::mcp::session::is_tools_late;

/// It ended as its tools were late, and nothing of it is opened.
async fn is_not_opened(rig: &mut Rig, talk: &Talk) {
    let status = talk.until(|status| status.ended.is_some()).await;
    assert_eq!(status.refused, Some(ErrorCode::Busy));
    let failure = rig.host().bridge_failure();
    assert!(failure.as_ref().is_some_and(is_tools_late), "{failure:?}");
    assert!(rig.next_relay().await.is_none());
}

#[tokio::test(start_paused = true)]
async fn one_of_the_crews_is_not_opened_without_them() {
    let mut rig = Rig::new();
    rig.servers.are_late(true);
    let talk = rig.start(new());
    is_not_opened(&mut rig, &talk).await;
}

/// Its relay broke, and the server does not have it open any more.
#[tokio::test(start_paused = true)]
async fn one_of_the_crews_is_not_opened_again_without_them_either() {
    let mut rig = Rig::new();
    let talk = rig.start(new());
    let relay = rig.relay().await;
    rig.servers.are_late(true);
    let playing = tokio::spawn(play(relay, Recording::of(BREAK).breaking()));
    talk.say("k1", "a long answer").await;
    playing.await.unwrap().checked();
    is_not_opened(&mut rig, &talk).await;
}

/// The person closes it and opens it again, as it tells them to.
#[tokio::test(start_paused = true)]
async fn a_persons_opens_without_them_and_has_them_the_next_time() {
    let tools = json!({ "notes": { "command": "notes" } });
    let is_opened = |asked: &Value| asked["method"] == "thread/resume";
    let session = Recording::of(RESUME).thread();
    let mut config = config(LaunchStart::Resume { session });
    config.owned = None;
    for are_late in [true, false] {
        let mut rig = Rig::new();
        rig.servers.give(&json!({ "mcp_servers": tools }), false);
        rig.servers.are_late(are_late);
        let talk = rig.start(config.clone());
        let recording = Recording::of(RESUME).up_to(is_opened);
        let playing = tokio::spawn(play(rig.relay().await, recording));
        talk.is_open().await;
        assert_eq!(talk.runner.desktop().await.unwrap().lacks_tools, are_late);
        assert_eq!(rig.servers.lacking(), [are_late]);
        talk.runner.close().await;

        let played = playing.await.unwrap();
        let given = &played.written[0]["params"]["config"]["mcp_servers"];
        let expected = if are_late { Value::Null } else { tools.clone() };
        assert_eq!(*given, expected);
    }
}
