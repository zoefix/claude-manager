//! Claude Code's terminal holding a member's conversation (`docs/crew.md`〈終端機卡住〉,
//! ): what answers take, what a message hears, and who is told when.

use std::time::Duration;

use cm_proto::chat::{AttentionReason, TerminalOption, TerminalPrompt};
use cm_proto::{CrewQuestionKind, CrewSpeaker, CrewTaskState, Event, Notice, NoticeCode};
use jiff::{SignedDuration, Timestamp};
use pretty_assertions::assert_eq;
use serde_json::json;

use super::play::Played;
use super::{Fixture, fixture};
use crate::crew::engine::{CLOSE_MENU, End, Input, MenuClosing, Output, TerminalHold};

fn hold(reason: AttentionReason) -> TerminalHold {
    let prompt = (reason == AttentionReason::Menu).then(|| TerminalPrompt {
        title: "Select model".into(),
        options: vec![TerminalOption {
            number: 1,
            text: "Default".into(),
            is_selected: true,
        }],
    });
    TerminalHold {
        since: Timestamp::now(),
        reason,
        prompt,
    }
}

/// What a run whose terminal `hold` holds says, as an account's does.
async fn say_held(run: &Played, hold: &TerminalHold) {
    run.say(Output::Held(Some(hold.clone()))).await;
    let (text, options) = match &hold.prompt {
        Some(prompt) => (
            format!(
                "Claude Code shows a menu of its own.\nMenu: {}",
                prompt.title
            ),
            vec![CLOSE_MENU.to_owned()],
        ),
        None => ("Claude Code waits in its terminal.".to_owned(), Vec::new()),
    };
    run.say(Output::Needs {
        kind: CrewQuestionKind::Terminal,
        text,
        options,
    })
    .await;
}

async fn held(fixture: &Fixture, hold: &TerminalHold) -> (String, Played) {
    let (task, run) = fixture.playing("Front").await;
    say_held(&run, hold).await;
    fixture.until(&task, CrewTaskState::Asking).await;
    (task, run)
}

fn waits_notices(events: &mut tokio::sync::broadcast::Receiver<Event>) -> Vec<Notice> {
    std::iter::from_fn(|| events.try_recv().ok())
        .filter_map(|event| match event {
            Event::Notice(notice) if notice.code == NoticeCode::CrewTerminalWaits => Some(notice),
            _ => None,
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn a_menu_closes_when_answered_so_and_takes_no_other_answer() {
    let fixture = fixture().await;
    let (task, mut run) = held(&fixture, &hold(AttentionReason::Menu)).await;
    let view = fixture.view(&task).await;
    assert!(view.held_since.is_some());
    assert_eq!(view.question.as_ref().unwrap().options, [CLOSE_MENU]);

    let refused = fixture
        .lead("answer", json!({"task": task, "answer": "1"}))
        .await
        .unwrap();
    assert_eq!(refused["answered"], false, "{refused}");
    assert!(
        refused["next"].as_str().unwrap().contains("close the menu"),
        "{refused}"
    );
    assert!(run.is_quiet(), "words do not reach a menu");

    let closing = async {
        match run.heard().await {
            Input::CloseMenu(reply) => reply.send(MenuClosing::Closed).unwrap(),
            other => panic!("not closing: {other:?}"),
        }
    };
    let answering = fixture.lead("answer", json!({"task": task, "answer": "Close the menu."}));
    let (closed, ()) = tokio::join!(answering, closing);
    let closed = closed.unwrap();
    assert_eq!(closed["menu"], "closed", "{closed}");

    // Esc freed the terminal: the question it held closes, and the task goes on.
    run.say(Output::Held(None)).await;
    let view = fixture.until(&task, CrewTaskState::Working).await;
    assert_eq!((view.question, view.held_since), (None, None));
}

/// Never for a moment a question that words answer.
#[tokio::test(start_paused = true)]
async fn what_only_the_person_answers_there_says_so_from_the_first() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Front").await;
    let mut events = fixture.events.subscribe();
    run.say(Output::Needs {
        kind: CrewQuestionKind::Plan,
        text: "Claude Code asks for its plan to be reviewed.".into(),
        options: Vec::new(),
    })
    .await;
    fixture.until(&task, CrewTaskState::Asking).await;
    let mut told = std::iter::from_fn(|| events.try_recv().ok());
    let first = told.find_map(|event| match event {
        Event::CrewTask(shown) if shown.id == task => shown.question,
        _ => None,
    });
    assert_eq!(first.unwrap().kind, Some(CrewQuestionKind::Plan));
}

#[tokio::test(start_paused = true)]
async fn a_menu_already_gone_or_what_only_the_person_answers_is_said_as_it_is() {
    let fixture = fixture().await;
    let (task, mut run) = held(&fixture, &hold(AttentionReason::Menu)).await;
    let closing = async {
        match run.heard().await {
            Input::CloseMenu(reply) => reply.send(MenuClosing::Gone).unwrap(),
            other => panic!("not closing: {other:?}"),
        }
    };
    let answering = fixture.lead("answer", json!({"task": task, "answer": CLOSE_MENU}));
    let (gone, ()) = tokio::join!(answering, closing);
    let gone = gone.unwrap();
    assert_eq!(gone["answered"], false, "{gone}");
    assert!(gone["why"].as_str().unwrap().contains("no menu"), "{gone}");

    // A permission in the terminal: neither 駕駛員 nor anyone's words answer it.
    let fixture = super::fixture().await;
    let (task, mut run) = held(&fixture, &hold(AttentionReason::Permission)).await;
    let refused = fixture
        .lead("answer", json!({"task": task, "answer": "yes"}))
        .await
        .unwrap();
    assert_eq!(refused["answered"], false, "{refused}");
    assert!(
        refused["why"].as_str().unwrap().contains("only the person"),
        "{refused}"
    );
    assert!(
        refused["next"].as_str().unwrap().contains("ask_user"),
        "{refused}"
    );
    let question = fixture.view(&task).await.question.unwrap();
    let params = cm_proto::AnswerCrewTask {
        task: task.clone(),
        question: question.id,
        answer: "yes".into(),
    };
    let error = fixture
        .crew
        .answer(params, CrewSpeaker::You)
        .await
        .unwrap_err();
    assert_eq!(error.param("reason"), Some("in_terminal"));
    assert!(run.is_quiet());
}

#[tokio::test(start_paused = true)]
async fn closing_a_menu_whose_run_ended_says_it_is_gone() {
    let fixture = fixture().await;
    let (task, run) = held(&fixture, &hold(AttentionReason::Menu)).await;
    run.end(End::Stopped);
    fixture
        .until_that(&task, |view| view.held_since.is_none())
        .await;
    let gone = fixture
        .lead("answer", json!({"task": task, "answer": CLOSE_MENU}))
        .await
        .unwrap();
    assert_eq!(gone["answered"], false, "{gone}");
    assert!(gone["why"].as_str().unwrap().contains("no menu"), "{gone}");
    assert!(gone.get("menu").is_none(), "nothing closed: {gone}");
}

#[tokio::test(start_paused = true)]
async fn a_message_while_the_terminal_holds_it_says_it_waits_for_that() {
    let fixture = fixture().await;
    let (task, _run) = held(&fixture, &hold(AttentionReason::Menu)).await;
    let sent = fixture
        .lead("send", json!({"task": task, "text": "use the other file"}))
        .await
        .unwrap();
    assert_eq!(sent["sent"], "held", "{sent}");
    assert!(
        sent["when"].as_str().unwrap().contains("terminal"),
        "{sent}"
    );
    assert!(
        sent["task"]["held_in_terminal"].is_string(),
        "the task's row says so: {sent}"
    );
}

#[tokio::test(start_paused = true)]
async fn the_pilot_hears_once_of_a_terminal_that_holds_a_task_long() {
    let fixture = fixture().await;
    let hold = hold(AttentionReason::Menu);
    let (task, run) = held(&fixture, &hold).await;
    assert_eq!(fixture.read_news().await, "", "a person's question");
    tokio::time::sleep(Duration::from_secs(80)).await;
    assert_eq!(fixture.read_news().await, "", "not yet");
    // Said again, as a message to it makes it: the same hold.
    say_held(&run, &hold).await;
    tokio::time::sleep(Duration::from_secs(15)).await;
    let news = fixture.read_news().await;
    assert!(news.contains(&task), "{news}");
    assert!(news.contains("Select model"), "{news}");
    assert!(news.contains("answer \"close the menu\""), "{news}");
    tokio::time::sleep(Duration::from_secs(300)).await;
    assert_eq!(fixture.read_news().await, "", "once for each hold");
}

#[tokio::test(start_paused = true)]
async fn the_person_is_reminded_at_ten_minutes_and_at_an_hour_once_each() {
    let mut fixture = fixture().await;
    let (task, run) = held(&fixture, &hold(AttentionReason::Menu)).await;
    let asked = fixture.view(&task).await.question.unwrap().at;
    let after = |minutes: i64| asked + SignedDuration::from_mins(minutes);
    let mut events = fixture.events.subscribe();
    fixture.crew.remind_held(after(9)).await;
    assert!(waits_notices(&mut events).is_empty(), "not yet");
    for _ in 0..2 {
        fixture.crew.remind_held(after(11)).await;
    }
    let notices = waits_notices(&mut events);
    assert_eq!(notices.len(), 1, "once a stage");
    let said = |key: &str| notices[0].params.get(key).cloned();
    assert_eq!(
        (said("minutes"), said("task"), said("kind"), said("menu")),
        (
            Some("10".into()),
            Some(task.clone()),
            Some("terminal".into()),
            Some("Select model".into())
        )
    );
    let reminded = fixture
        .view(&task)
        .await
        .question
        .unwrap()
        .reminded
        .unwrap();
    assert_eq!(reminded.minutes, 10);

    // Kept with the question, so that a restart tells it no more.
    fixture.restart().await;
    let kept = fixture
        .view(&task)
        .await
        .question
        .unwrap()
        .reminded
        .unwrap();
    assert_eq!(kept.minutes, 10);
    drop(run);
}

#[tokio::test(start_paused = true)]
async fn an_hour_is_told_once_and_what_the_terminal_freed_is_not() {
    let fixture = fixture().await;
    let (task, run) = held(&fixture, &hold(AttentionReason::Permission)).await;
    let asked = fixture.view(&task).await.question.unwrap().at;
    let after = |minutes: i64| asked + SignedDuration::from_mins(minutes);
    let mut events = fixture.events.subscribe();
    fixture.crew.remind_held(after(10)).await;
    fixture.crew.remind_held(after(61)).await;
    fixture.crew.remind_held(after(120)).await;
    let minutes: Vec<String> = waits_notices(&mut events)
        .into_iter()
        .filter_map(|notice| notice.params.get("minutes").cloned())
        .collect();
    assert_eq!(minutes, ["10", "60"]);

    run.say(Output::Held(None)).await;
    fixture.until(&task, CrewTaskState::Working).await;
    say_held(&run, &hold(AttentionReason::Permission)).await;
    fixture.until(&task, CrewTaskState::Asking).await;
    run.say(Output::Held(None)).await;
    fixture.until(&task, CrewTaskState::Working).await;
    fixture.crew.remind_held(after(600)).await;
    assert!(waits_notices(&mut events).is_empty(), "nothing holds it");
}
