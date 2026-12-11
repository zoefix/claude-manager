//! What holds a member's conversation in its terminal: told as it starts and ends, and a menu of
//! Claude Code's own closed with Esc alone (X8DD9AT2).

use tokio::sync::oneshot;

use super::*;
use crate::crew::engine::{CLOSE_MENU, MenuClosing};

/// Waits until `text` is put into the box, and has the box turn it away as a menu of Claude
/// Code's own does.
async fn turned_away(conversation: &ScriptedConversation, text: &str) {
    let has = |fill: &Value| {
        fill["text"]
            .as_str()
            .is_some_and(|filled| filled.contains(text))
    };
    until(text, || fills(conversation).iter().any(has)).await;
    let fill = fills(conversation).into_iter().rev().find(has).unwrap();
    conversation.line(event(json!({
        "kind": "prompt_filled", "requestId": fill["requestId"], "isFilled": false, "refusal": "dialog",
    })));
}

#[tokio::test]
async fn a_menu_that_turned_a_message_away_is_put_as_a_question_and_closed_with_esc() {
    let member = Member::new();
    let (mut run, conversation) = member.started(fresh("Do it")).await;
    takes(&conversation, "Do it").await;
    conversation.lines([
        turn_start("t1"),
        says("t1", "Done."),
        turn_end("t1", "answer", ""),
    ]);
    assert_eq!(run.turn_ended().await.as_deref(), Some("Done."));

    run.send(message("m1", "One more thing"), false).await;
    turned_away(&conversation, "One more thing").await;
    let held = run
        .until("the hold", |output| matches!(output, Output::Held(Some(_))))
        .await;
    let Output::Held(Some(hold)) = held else {
        unreachable!();
    };
    assert_eq!(hold.reason, cm_proto::chat::AttentionReason::Menu);
    let needs = run
        .until("the question", |output| {
            matches!(output, Output::Needs { .. })
        })
        .await;
    let Output::Needs { kind, options, .. } = needs else {
        unreachable!();
    };
    assert_eq!(
        (kind, &options[..]),
        (CrewQuestionKind::Terminal, &[CLOSE_MENU.to_owned()][..])
    );

    let (reply, closing) = oneshot::channel();
    run.input.send(Input::CloseMenu(reply)).await.unwrap();
    assert_eq!(closing.await.unwrap(), MenuClosing::Closed);
    let escapes = || {
        conversation
            .typed()
            .iter()
            .filter(|typed| typed.contains("\\u{1b}"))
            .count()
    };
    until("Esc", || escapes() == 1).await;
    run.until("free", |output| matches!(output, Output::Held(None)))
        .await;

    // Nothing holds it now: closing again presses nothing.
    let (reply, closing) = oneshot::channel();
    run.input.send(Input::CloseMenu(reply)).await.unwrap();
    assert_eq!(closing.await.unwrap(), MenuClosing::Gone);
    assert_eq!(escapes(), 1);
    run.input.send(Input::Stop).await.unwrap();
}

#[tokio::test]
async fn what_only_the_person_answers_there_is_never_closed_with_esc() {
    let member = Member::new();
    let (mut run, conversation) = member.started(fresh("Do it")).await;
    takes(&conversation, "Do it").await;
    conversation.lines([
        turn_start("t1"),
        event(json!({ "kind": "attention", "reason": "elicitation", "message": "m", "skipped": false })),
    ]);
    run.until("the hold", |output| matches!(output, Output::Held(Some(_))))
        .await;
    let (reply, closing) = oneshot::channel();
    run.input.send(Input::CloseMenu(reply)).await.unwrap();
    assert_eq!(closing.await.unwrap(), MenuClosing::AnswerThere);
    assert!(
        conversation
            .typed()
            .iter()
            .all(|typed| !typed.contains("\\u{1b}"))
    );
    run.input.send(Input::Stop).await.unwrap();
}
