//! What a member's run begins with, and that its host goes whatever becomes of it.

use super::super::super::Picture;
use super::super::launch::ready_wait;
use super::*;
use crate::chat_host::{NOT_MOUNTED, fixture};
use crate::mcp::session::TOOLS_LATE;
use crate::team::integration::tests::local::IDLE;
use crate::team::linux::LinuxCapacity;

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n and the rest";

fn picture(data: &'static [u8]) -> Picture {
    Picture {
        view: serde_json::from_value(json!({
            "mediaType": "image/png",
        }))
        .unwrap(),
        media_type: "image/png".into(),
        data: Arc::from(data),
    }
}

fn is_undelivered(rest: &[Output], id: &str) -> bool {
    rest.iter()
        .any(|output| matches!(output, Output::Undelivered { id: given, .. } if given == id))
}

impl Member {
    fn only_conversation(&self) -> ScriptedConversation {
        let chat = self.world.chat.lives().remove(0).chat();
        self.runners.find(&chat).unwrap()
    }

    fn wait_for_turns(&self, wait: Duration) {
        *self.world.turn_wait.lock().unwrap() = wait;
    }

    async fn has_no_host(&self) {
        let hosts = || async { self.world.chat.surroundings.hosts.team_hosts().await };
        tokio::time::timeout(PATIENCE, async {
            while !hosts().await.is_empty() || !self.world.chat.lives().is_empty() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .expect("its host goes");
    }
}

#[tokio::test]
async fn whatever_a_spec_holds_goes_in_as_words() {
    for (prompt, filled) in [
        ("Fix\r\nthe login\r", "Fix\nthe login"),
        ("\u{1b}[31mred\u{1b}[0m\u{7} text", "[31mred[0m text"),
        ("! run this", "[Claude Manager] ! run this"),
        ("# remember this", "[Claude Manager] # remember this"),
        ("/clear", "[Claude Manager] /clear"),
        ("\u{0}@agent do it", "\u{ff20}agent do it"),
    ] {
        let member = Member::new();
        let (mut run, conversation) = member.started(fresh(prompt)).await;
        takes(&conversation, filled).await;
        let fill = fills(&conversation).pop().unwrap();
        assert_eq!(fill["text"].as_str().unwrap().trim(), filled, "{prompt:?}");
        run.until("its session", |output| matches!(output, Output::Session(_)))
            .await;
        conversation.lines([
            turn_start("t1"),
            says("t1", "Ok."),
            turn_end("t1", "answer", ""),
        ]);
        assert_eq!(run.turn_ended().await.as_deref(), Some("Ok."));
        // And a message.
        run.send(message("m1", "\u{1b}[1mgo\r\non"), false).await;
        takes(&conversation, "[1mgo\non").await;
        run.delivered("m1").await;
    }
}

#[tokio::test]
async fn a_message_refused_on_resume_leaves_the_conversation_to_go_on() {
    let member = Member::new();
    let long = "x".repeat(200_001);
    let (mut run, conversation) = member.started(resume(Some(message("m1", &long)))).await;
    run.until(
        "a refusal",
        |output| matches!(output, Output::Undelivered { id, .. } if id == "m1"),
    )
    .await;
    takes(&conversation, "Continue where you left off.").await;
    conversation.lines([
        turn_start("t1"),
        says("t1", "Going on."),
        turn_end("t1", "answer", ""),
    ]);
    assert_eq!(run.turn_ended().await.as_deref(), Some("Going on."));
    // Refused between turns, it begins none: the run waits again, and says so.
    run.send(message("m2", &long), false).await;
    run.until(
        "a refusal",
        |output| matches!(output, Output::Undelivered { id, .. } if id == "m2"),
    )
    .await;
    assert_eq!(run.turn_ended().await, None);
}

#[tokio::test]
async fn a_prompt_refused_for_good_cannot_start() {
    let member = Member::new();
    let (end, _) = member
        .start(member.spec(fresh(&"x".repeat(200_001))))
        .ended()
        .await;
    let End::CannotStart { detail } = end else {
        panic!("{end:?}");
    };
    assert!(detail.contains("text"), "{detail}");
    member.has_no_host().await;
}

#[tokio::test]
async fn a_picture_that_is_none_is_left_out() {
    let member = Member::new();
    let mut first = message("m1", "look");
    first.images = vec![picture(b"no picture")];
    let (mut run, conversation) = member.started(resume(Some(first))).await;
    takes(
        &conversation,
        "look\n\n[A picture that came with this could not be attached.]",
    )
    .await;
    run.delivered("m1").await;
}

#[tokio::test]
async fn pictures_that_do_not_attach_let_the_words_go_alone() {
    let member = Member::new();
    let mut first = message("m1", "look");
    first.images = vec![picture(PNG), picture(PNG)];
    let (mut run, conversation) = member.started(resume(Some(first))).await;
    // The bridge can save none of them, however often it is asked.
    let live = member.world.chat.lives().remove(0);
    let refusing = tokio::spawn({
        let conversation = conversation.clone();
        async move {
            while let Ok(waiting) = live.runner.waiting().await {
                for image in waiting.iter().flat_map(|message| &message.images) {
                    conversation
                        .line(json!({ "type": "image_failed", "id": image.id, "reason": "x" }));
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        }
    });
    takes(
        &conversation,
        "look\n\n[2 pictures that came with this could not be attached.]",
    )
    .await;
    run.delivered("m1").await;
    refusing.abort();
}

#[tokio::test]
async fn a_prompt_that_begins_no_turn_ends_the_run() {
    let member = Member::new();
    member.wait_for_turns(Duration::from_millis(1500));
    let (run, conversation) = member.started(fresh("Do it")).await;
    takes(&conversation, "Do it").await;
    let (end, _) = run.ended().await;
    assert!(matches!(end, End::CannotStart { .. }), "{end:?}");
    member.has_no_host().await;

    // Later it was going: the same conversation may go on.
    let (mut run, conversation) = member.started(fresh("Do it")).await;
    takes(&conversation, "Do it").await;
    conversation.lines([
        turn_start("t1"),
        says("t1", "Ok."),
        turn_end("t1", "answer", ""),
    ]);
    run.turn_ended().await;
    tokio::time::sleep(Duration::from_millis(2500)).await;
    run.send(message("m1", "more"), false).await;
    until("the message", || fills(&conversation).len() == 2).await;
    let (end, rest) = run.ended().await;
    assert!(matches!(end, End::Transient { .. }), "{end:?}");
    assert!(!is_delivered(&rest, "m1"), "it goes again");
    assert!(!is_undelivered(&rest, "m1"));
}

#[tokio::test]
async fn a_turn_under_way_is_no_wait_for_one() {
    let member = Member::new();
    member.wait_for_turns(Duration::from_millis(1500));
    let (mut run, conversation) = member.started(fresh("Do it")).await;
    takes(&conversation, "Do it").await;
    conversation.line(turn_start("t1"));
    run.send(message("m1", "more"), false).await;
    takes(&conversation, "more").await;
    run.delivered("m1").await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    conversation.lines([says("t1", "Ok."), turn_end("t1", "answer", "")]);
    assert_eq!(run.turn_ended().await.as_deref(), Some("Ok."));
    tokio::time::sleep(Duration::from_secs(3)).await;
    run.input.send(Input::Stop).await.unwrap();
    assert_eq!(run.ended().await.0, End::Stopped);
}

#[tokio::test]
async fn messages_in_the_prompt_are_read_once_claude_code_took_it() {
    let member = Member::new();
    let spec = || {
        let mut spec = member.spec(fresh("Do it\n\nFrom your lead: and the docs"));
        spec.carried = vec!["m1".into(), "m2".into()];
        spec
    };
    let (run, _conversation) = member.started_as(spec()).await;
    run.input.send(Input::Stop).await.unwrap();
    let (end, rest) = run.ended().await;
    assert_eq!(end, End::Stopped);
    assert!(!is_delivered(&rest, "m1") && !is_delivered(&rest, "m2"));

    let (mut run, conversation) = member.started_as(spec()).await;
    takes(&conversation, "Do it").await;
    run.until("its session", |output| matches!(output, Output::Session(_)))
        .await;
    run.delivered("m1").await;
    run.delivered("m2").await;
}

#[tokio::test]
async fn a_conversation_that_is_gone_says_so() {
    let member = Member::new();
    let (run, conversation) = {
        let mut run = member.start(member.spec(resume(None)));
        run.started().await;
        let chat = member.world.chat.lives()[0].chat();
        (run, member.runners.find(&chat).unwrap())
    };
    conversation.claude_refused(&format!("No conversation found with session ID: {SESSION}"));
    let (end, _) = run.ended().await;
    assert!(matches!(end, End::ConversationGone { .. }), "{end:?}");
}

#[tokio::test]
async fn an_answer_too_long_for_its_dialog_follows_as_a_message() {
    let member = Member::new();
    let (mut run, conversation) = member.started(fresh("Do it")).await;
    takes(&conversation, "Do it").await;
    conversation.lines([
        turn_start("t1"),
        json!({ "type": "permission", "id": "p1", "kind": "question", "tool": "AskUserQuestion", "input": { "questions": [
            { "question": "Which one?", "header": "Pick", "multiSelect": false, "options": [
                { "label": "A", "description": "a" }, { "label": "B", "description": "b" },
            ] },
        ] }, "suggestions": [], "toolUseId": "c9" }),
    ]);
    run.until("a question", |output| {
        matches!(output, Output::Asked { .. })
    })
    .await;
    let long = "word ".repeat(1000);
    run.send(message("m1", &long), false).await;
    takes(&conversation, "word word").await;
    run.delivered("m1").await;
}

#[tokio::test]
async fn a_stop_is_heeded_while_the_conversation_starts_and_nothing_stays() {
    let member = Member::new();
    let closed = member.world.gate.clone().acquire_owned().await.unwrap();
    let run = member.start(member.spec(fresh("Do it")));
    tokio::time::sleep(Duration::from_millis(200)).await;
    let asked = Instant::now();
    run.input.send(Input::Stop).await.unwrap();
    let (end, rest) = run.ended().await;
    assert_eq!(end, End::Stopped);
    assert!(asked.elapsed() < Duration::from_secs(8));
    assert!(
        !rest
            .iter()
            .any(|output| matches!(output, Output::Started { .. }))
    );
    // It starts after all, with nobody there.
    drop(closed);
    tokio::time::sleep(Duration::from_millis(300)).await;
    member.has_no_host().await;

    // Stopped as it is about to start: it is ended before the run is.
    let closed = member.world.gate.clone().acquire_owned().await.unwrap();
    let run = member.start(member.spec(fresh("Do it")));
    tokio::time::sleep(Duration::from_millis(200)).await;
    run.input.send(Input::Stop).await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    drop(closed);
    assert_eq!(run.ended().await.0, End::Stopped);
    assert!(member.world.chat.lives().is_empty());
}

#[tokio::test]
async fn a_run_that_is_let_go_of_leaves_no_host() {
    let member = Member::new();
    let (run, conversation) = member.started(fresh("Do it")).await;
    takes(&conversation, "Do it").await;
    conversation.line(turn_start("t1"));
    run.abort().await;
    member.has_no_host().await;
    assert!(conversation.is_closed());

    let closed = member.world.gate.clone().acquire_owned().await.unwrap();
    let run = member.start(member.spec(fresh("Do it")));
    tokio::time::sleep(Duration::from_millis(200)).await;
    run.abort().await;
    drop(closed);
    tokio::time::sleep(Duration::from_millis(300)).await;
    member.has_no_host().await;
}

/// What its `claude` got for Code Mode besides the account's own option.
fn code_mode(conversation: &ScriptedConversation) -> Option<String> {
    let env = conversation.started_with()["env"].clone();
    let env: Vec<(String, String)> = serde_json::from_value(env).unwrap();
    env.into_iter()
        .find(|(name, _)| name == "CLAUDE_CODE_EXPERIMENTAL_CODE_MODE")
        .map(|(_, value)| value)
}

/// The conversation of a run that has not got going.
async fn opening(member: &Member, start: Start) -> (Running, ScriptedConversation) {
    let mut run = member.start(member.spec(start));
    let started = run
        .until("a start", |output| matches!(output, Output::Started { .. }))
        .await;
    let Output::Started { host, .. } = started else {
        unreachable!();
    };
    let conversation = member.runners.conversation(&host.unwrap()).unwrap();
    (run, conversation)
}

#[tokio::test]
async fn a_conversation_code_mode_keeps_from_resuming_starts_the_other_way_from_the_next_try() {
    const OFF: &str = "This session was started in Code Mode (experimental), which is off, so it \
        can't be resumed.";
    let member = Member::new();
    let (run, conversation) = opening(&member, resume(None)).await;
    assert_eq!(code_mode(&conversation), None, "the account's own option");
    conversation.claude_refused(OFF);
    let (end, _) = run.ended().await;
    assert_eq!(end, End::CannotStart { detail: OFF.into() });
    // As the crew tries a start that failed again.
    let (mut run, conversation) = member.started(resume(Some(message("m1", "go on")))).await;
    assert_eq!(code_mode(&conversation).as_deref(), Some("1"));
    takes(&conversation, "go on").await;
    run.delivered("m1").await;
    run.input.send(Input::Stop).await.unwrap();
    run.ended().await;
    // And from then on, whatever else ends it.
    let (run, conversation) = opening(&member, resume(None)).await;
    assert_eq!(code_mode(&conversation).as_deref(), Some("1"));
    conversation.claude_stuck();
    run.ended().await;
    let (run, conversation) = opening(&member, resume(None)).await;
    assert_eq!(code_mode(&conversation).as_deref(), Some("1"));
    drop(run);

    // On in the account, yet nobody agreed to it.
    let member = Member::new();
    member.world.has_code_mode.store(true, Ordering::Relaxed);
    let (run, conversation) = opening(&member, fresh("Do it")).await;
    assert_eq!(code_mode(&conversation), None);
    conversation.asks_code_mode();
    assert!(matches!(run.ended().await.0, End::CannotStart { .. }));
    let (run, conversation) = opening(&member, fresh("Do it")).await;
    assert_eq!(code_mode(&conversation).as_deref(), Some("0"));
    drop(run);
}

#[tokio::test]
async fn claude_code_gets_longer_to_be_ready_in_a_busy_linux() {
    let is_as = |load| {
        let now = LinuxCapacity { load, ..IDLE };
        ready_wait(Some(now)).as_secs()
    };
    assert_eq!((is_as(0), is_as(7)), (90, 90));
    assert_eq!((is_as(8), is_as(60)), (300, 300));
    assert_eq!(ready_wait(None).as_secs(), 300, "too busy to say so");

    let member = Member::new();
    let seconds = |conversation: &ScriptedConversation| {
        let with = conversation.started_with();
        with["readySeconds"].as_u64().unwrap()
    };
    let (run, conversation) = opening(&member, fresh("Do it")).await;
    assert_eq!(seconds(&conversation), 90);
    drop(run);
    *member.world.ready_wait.lock().unwrap() = Duration::from_mins(5);
    let (run, conversation) = opening(&member, fresh("Do it")).await;
    assert_eq!(seconds(&conversation), 300);
    drop(run);
}

/// Its Claude Code would go on from an old copy: the task says what it waits for.
#[tokio::test]
async fn a_conversation_that_is_not_started_before_it_is_mounted_says_so() {
    let member = Member::new();
    let (run, conversation) = opening(&member, resume(None)).await;
    let live = member.world.chat.lives().remove(0);
    let code = cm_proto::ErrorCode::ConversationsNotMounted;
    fixture::fail_terminal(&live.host, ApiError::new(code, NOT_MOUNTED));
    conversation.ended();
    let (end, _) = run.ended().await;
    let detail = NOT_MOUNTED.into();
    assert_eq!(end, End::CannotStart { detail });
}

/// Without them it could neither report nor ask.
#[tokio::test]
async fn a_member_whose_tools_are_not_ready_is_not_started_and_nothing_is_taken_as_read() {
    let late = || End::CannotStart {
        detail: TOOLS_LATE.into(),
    };
    let member = Member::new();
    let mut spec = member.spec(resume(Some(message("m1", "And the tests"))));
    spec.carried = vec!["m1".into()];
    let mut run = member.start(spec);
    run.until("a start", |output| matches!(output, Output::Started { .. }))
        .await;
    let conversation = member.only_conversation();
    conversation.tools_late();
    let (end, rest) = run.ended().await;
    assert_eq!(end, late());
    assert!(!is_delivered(&rest, "m1"));
    member.has_no_host().await;

    // Nor is one that only had to be started again.
    let (run, conversation) = member.started(fresh("Do it")).await;
    takes(&conversation, "Do it").await;
    conversation.tools_late();
    assert_eq!(run.ended().await.0, late());
}

/// It was there when the run looked: the conversation's bridge met it, before any terminal.
#[tokio::test]
async fn an_account_whose_disk_goes_away_as_it_starts_says_so() {
    let gone = std::io::Error::from(std::io::ErrorKind::NotFound);
    let root = std::path::Path::new("/Volumes/T7/Claude Manager Linux");
    for error in [
        crate::disk_locations::Away::told_by(&gone).error("claude1", root),
        crate::disk_move::in_progress("claude1"),
    ] {
        let member = Member::new();
        let (run, conversation) = opening(&member, resume(None)).await;
        let live = member.world.chat.lives().remove(0);
        fixture::bridge(&live.host);
        let detail = error.message.clone();
        let failed = cm_proto::ChatHostRoleState::Failed { error };
        live.host.lock().bridge.as_mut().unwrap().state = failed;
        conversation.ended();
        let (end, _) = run.ended().await;
        assert_eq!(end, End::CannotStart { detail });
    }
}

/// Else a list would show it once the daemon starts again.
#[tokio::test]
async fn a_conversation_that_cannot_be_kept_as_the_crews_does_not_start() {
    let member = Member::new();
    *member.world.kept.lock().unwrap() = Err("no room".into());
    let run = member.start(member.spec(fresh("Do it")));
    let (end, _) = run.ended().await;
    assert!(
        matches!(&end, End::CannotStart { detail } if detail == "no room"),
        "{end:?}"
    );
    member.has_no_host().await;
}

#[tokio::test]
async fn a_conversation_grown_too_large_is_not_taken_up_again() {
    let member = Member::new();
    *member.world.record_bytes.lock().unwrap() = Some(crate::chat::record_size::LIMIT_BYTES);
    let run = member.start(member.spec(resume(None)));
    let (end, _) = run.ended().await;
    assert!(matches!(end, End::Anew { .. }), "{end:?}");
    assert_eq!(member.runners.count(), 0, "nothing started");
}
