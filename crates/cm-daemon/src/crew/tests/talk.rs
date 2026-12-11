//! Messages in every state, with exact receipts; questions; what a member's tools check.

use std::time::Duration;

use cm_proto::{
    AnswerCrewTask, CrewDelivery, CrewNext, CrewQuestionTo, CrewSpeaker, CrewTaskState,
    TeamDeliveryState,
};
use pretty_assertions::assert_eq;
use serde_json::json;

use super::{Fixture, fixture};
use crate::crew::engine::{End, Input, Output, Start};

async fn send(fixture: &Fixture, task: &str, text: &str, interrupt: bool) -> cm_proto::CrewSent {
    fixture
        .crew
        .send(task, CrewSpeaker::You, text, &[], interrupt)
        .await
        .unwrap()
}

#[tokio::test(start_paused = true)]
async fn a_member_that_reads_while_it_works_gets_messages_at_once() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    let sent = send(&fixture, &task, "use the other file", false).await;
    assert_eq!(
        (sent.when, sent.state),
        (CrewDelivery::NextStep, TeamDeliveryState::Sent)
    );
    assert_eq!(sent.task.unread, 1);
    let (id, text, interrupt) = run.message().await;
    assert_eq!(
        (id.as_str(), text.as_str(), interrupt),
        (sent.id.as_str(), "use the other file", false)
    );
    run.delivered(&id).await;
    fixture.until_that(&task, |view| view.unread == 0).await;

    let sent = send(&fixture, &task, "stop that", true).await;
    assert_eq!(sent.when, CrewDelivery::Interrupts);
    assert!(run.message().await.2);
}

#[tokio::test(start_paused = true)]
async fn a_member_that_cannot_read_while_it_works_gets_them_when_its_turn_ends() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Codex").await;
    let first = send(&fixture, &task, "one", false).await;
    let second = send(&fixture, &task, "two", false).await;
    assert_eq!(first.when, CrewDelivery::TurnEnd);
    assert_eq!(second.state, TeamDeliveryState::Queued);
    assert!(run.is_quiet());

    // It reports with messages unread: they come first, one a turn.
    let answer = fixture
        .member(
            &task,
            "report",
            json!({"outcome": "succeeded", "summary": "done"}),
        )
        .await
        .unwrap();
    assert!(answer["next"].as_str().unwrap().contains("not read"));
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Working);
    run.turn_ended("bye").await;
    assert_eq!(run.message().await.1, "one");
    run.delivered(&first.id).await;
    run.turn_ended("ok").await;
    assert_eq!(run.message().await.1, "two");
    run.delivered(&second.id).await;
    assert_eq!(fixture.news(), "", "not done yet");
    run.turn_ended("ok").await;
    let view = fixture.until(&task, CrewTaskState::Done).await;
    assert_eq!(view.unread, 0);
    assert!(fixture.news().contains("reports done"));

    // An interrupt goes in at once.
    let (task, mut run) = fixture.playing("Codex").await;
    let sent = send(&fixture, &task, "now", true).await;
    assert_eq!(sent.when, CrewDelivery::Interrupts);
    assert!(run.message().await.2);
}

#[tokio::test(start_paused = true)]
async fn a_report_held_for_a_message_outlives_a_restart() {
    let mut fixture = fixture().await;
    let (task, _run) = fixture.playing("Codex").await;
    let sent = send(&fixture, &task, "one more thing", false).await;
    fixture
        .member(
            &task,
            "report",
            json!({"outcome": "succeeded", "summary": "done"}),
        )
        .await
        .unwrap();
    fixture.restart().await;

    let resumed = fixture.engines.next().await;
    assert_eq!(resumed.spec.task, task);
    resumed.started("s-1").await;
    resumed.delivered(&sent.id).await;
    resumed.turn_ended("ok").await;
    // The report stands: nothing asks for it again.
    fixture.until(&task, CrewTaskState::Done).await;
    assert!(fixture.news().contains("reports done"));
}

#[tokio::test(start_paused = true)]
async fn a_message_to_a_settled_task_goes_on_with_it() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    fixture
        .member(
            &task,
            "report",
            json!({"outcome": "succeeded", "summary": "x"}),
        )
        .await
        .unwrap();
    run.turn_ended("bye").await;
    // Its run still goes: the same one reads it.
    let sent = send(&fixture, &task, "also this", false).await;
    assert_eq!(sent.when, CrewDelivery::Resumes);
    assert_eq!(sent.task.state, CrewTaskState::Working);
    assert_eq!(
        sent.task.outcome, None,
        "its report is not the answer any more"
    );
    assert_eq!(run.message().await.1, "also this");
    run.delivered(&sent.id).await;
    tokio::time::sleep(Duration::from_secs(120)).await;
    assert!(run.is_quiet(), "it is not ended for the report before");
    fixture
        .member(
            &task,
            "report",
            json!({"outcome": "succeeded", "summary": "y"}),
        )
        .await
        .unwrap();
    run.turn_ended("bye").await;
    tokio::time::sleep(Duration::from_secs(61)).await;
    assert!(matches!(run.heard().await, Input::Stop));
    run.end(End::Stopped);
    fixture.until(&task, CrewTaskState::Done).await;

    // Closed, it goes on in its conversation; its worktree is made again.
    fixture
        .lead("close", json!({"task": task, "how": "kept"}))
        .await
        .unwrap();
    assert_eq!(fixture.view(&task).await.state, CrewTaskState::Closed);
    assert_eq!(
        fixture.crew.goal_view(&fixture.goal).unwrap().counts.closed,
        1
    );
    let sent = send(&fixture, &task, "once more", false).await;
    assert_eq!(sent.when, CrewDelivery::Resumes);
    assert_eq!(
        fixture.crew.goal_view(&fixture.goal).unwrap().counts.closed,
        0
    );
    let run = fixture.engines.next().await;
    match &run.spec.start {
        Start::Resume { session, message } => {
            assert_eq!(
                (session.as_str(), message.as_ref().unwrap().text.as_str()),
                ("s-1", "once more")
            );
        }
        other @ Start::Fresh { .. } => panic!("{other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn a_message_to_a_task_without_a_seat_waits_with_it() {
    let fixture = fixture().await;
    let (first, run) = fixture.playing("Front").await;
    let second = fixture.start("Front").await;
    let sent = send(&fixture, &second, "read the docs first", false).await;
    assert_eq!(sent.when, CrewDelivery::WithStart);
    // A stopped one waits for the seat too.
    fixture.lead("stop", json!({"task": first})).await.unwrap();
    run.end(End::Stopped);
    let run = fixture.engines.next().await;
    assert_eq!(run.spec.task, second);
    assert!(
        matches!(&run.spec.start, Start::Fresh { prompt } if prompt.contains("read the docs first")),
        "a new conversation begins with it"
    );
    run.started("s-2").await;
    let carried = run.spec.carried.clone();
    assert_eq!(carried.len(), 1);
    assert_eq!(fixture.view(&second).await.unread, 1, "not read yet");
    run.delivered(&carried[0]).await;
    fixture.until_that(&second, |view| view.unread == 0).await;
    let sent = send(&fixture, &first, "go on", false).await;
    assert_eq!(sent.when, CrewDelivery::WithStart);
    assert_eq!(sent.task.state, CrewTaskState::Waiting);
    assert_eq!(sent.task.unread, 1);
}

#[tokio::test(start_paused = true)]
async fn what_a_run_did_not_read_comes_with_the_next() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    let sent = send(&fixture, &task, "hello", false).await;
    run.message().await;
    run.end(End::Exited {
        detail: "gone".into(),
    });
    let view = fixture.until(&task, CrewTaskState::Stopped).await;
    assert_eq!(view.unread, 1, "nothing is lost");
    send(&fixture, &task, "and this", false).await;
    let mut run = fixture.engines.next().await;
    match &run.spec.start {
        Start::Resume { message, .. } => {
            assert_eq!(message.as_ref().unwrap().id, sent.id, "oldest first");
        }
        other @ Start::Fresh { .. } => panic!("{other:?}"),
    }
    run.started("s-1").await;
    assert_eq!(run.message().await.1, "and this");

    run.say(Output::Undelivered {
        id: sent.id.clone(),
        reason: "the conversation was cleared".into(),
    })
    .await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    let detail = fixture.crew.task_detail(&task).await.unwrap();
    assert!(
        detail
            .history
            .iter()
            .filter_map(|event| event.text.as_deref())
            .any(|text| text.contains("was cleared"))
    );
}

#[tokio::test(start_paused = true)]
async fn a_question_waits_for_its_answer_in_the_same_conversation() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    let answer = fixture
        .member(
            &task,
            "ask",
            json!({"question": "Which port?", "options": ["80", "8080"]}),
        )
        .await
        .unwrap();
    assert!(answer["next"].as_str().unwrap().contains("End your turn"));
    run.turn_ended("asked").await;
    let view = fixture.until(&task, CrewTaskState::Asking).await;
    assert_eq!(view.next, CrewNext::Lead);
    let question = view.question.unwrap();
    assert_eq!(question.options, ["80", "8080"]);
    assert!(fixture.read_news().await.contains("asks about"));
    let counts = fixture.crew.goal_view(&fixture.goal).unwrap().counts;
    assert_eq!(
        (counts.for_lead, counts.needs_you, counts.working),
        (1, 0, 0)
    );

    let answered = fixture
        .lead("answer", json!({"task": task, "answer": "8080"}))
        .await
        .unwrap();
    assert_eq!(answered["task"]["state"], "working");
    let (_, text, _) = run.message().await;
    assert!(text.contains("Which port?") && text.contains("8080"));
    assert_eq!(fixture.news(), "", "its own answer does not come back");
    // Answered once.
    let late = fixture
        .crew
        .answer(
            AnswerCrewTask {
                task: task.clone(),
                question: question.id,
                answer: "80".into(),
            },
            CrewSpeaker::You,
        )
        .await
        .unwrap_err();
    assert!(late.message.contains("not open any more"));
    // 駕駛員's late answer is not lost: it goes as a message.
    let late = fixture
        .lead("answer", json!({"task": task, "answer": "80"}))
        .await
        .unwrap();
    assert_eq!(late["as"], "message", "{late}");
    assert_eq!(run.message().await.1, "80");
}

fn answering(task: &str, question: &str, answer: &str) -> AnswerCrewTask {
    AnswerCrewTask {
        task: task.into(),
        question: question.into(),
        answer: answer.into(),
    }
}

#[tokio::test(start_paused = true)]
async fn of_answers_given_at_once_one_counts() {
    let mut fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    fixture
        .member(
            &task,
            "ask",
            json!({"question": "Which port?", "to": "you"}),
        )
        .await
        .unwrap();
    run.turn_ended("asked").await;
    let question = fixture.view(&task).await.question.unwrap().id;
    let crew = std::sync::Arc::clone(&fixture.crew);
    let (one, two, three) = tokio::join!(
        crew.answer(answering(&task, &question, "80"), CrewSpeaker::You),
        crew.answer(answering(&task, &question, "8080"), CrewSpeaker::You),
        crew.answer(answering(&task, &question, "443"), CrewSpeaker::Lead),
    );
    let all = [one, two, three];
    assert_eq!(all.iter().filter(|answer| answer.is_ok()).count(), 1);
    for error in all.into_iter().filter_map(Result::err) {
        assert_eq!(error.param("reason"), Some("answered"), "{error:?}");
    }
    let (id, _, _) = run.message().await;
    run.delivered(&id).await;
    fixture.until_that(&task, |view| view.unread == 0).await;
    assert!(run.is_quiet(), "one answer went in");

    // So after a restart.
    run.turn_ended("ok").await;
    fixture
        .member(
            &task,
            "ask",
            json!({"question": "Which host?", "to": "you"}),
        )
        .await
        .unwrap();
    run.turn_ended("asked").await;
    let question = fixture.view(&task).await.question.unwrap().id;
    fixture
        .crew
        .answer(answering(&task, &question, "This one"), CrewSpeaker::You)
        .await
        .unwrap();
    fixture.restart().await;
    let late = fixture
        .crew
        .answer(answering(&task, &question, "That one"), CrewSpeaker::You)
        .await
        .unwrap_err();
    assert_eq!(late.param("reason"), Some("answered"));
}

#[tokio::test(start_paused = true)]
async fn a_question_whose_answer_did_not_go_in_is_still_open() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Codex").await;
    let mut sent = Vec::new();
    for index in 0..50 {
        sent.push(send(&fixture, &task, &format!("m{index}"), false).await.id);
    }
    fixture
        .member(
            &task,
            "ask",
            json!({"question": "Which port?", "to": "you"}),
        )
        .await
        .unwrap();
    let question = fixture.view(&task).await.question.unwrap().id;
    let full = fixture
        .crew
        .answer(answering(&task, &question, "80"), CrewSpeaker::You)
        .await
        .unwrap_err();
    assert_eq!(full.param("reason"), Some("not_now"), "{full:?}");
    assert_eq!(fixture.view(&task).await.question.unwrap().id, question);
    // One it read makes room.
    run.delivered(&sent[0]).await;
    fixture.until_that(&task, |view| view.unread == 49).await;
    let answered = fixture
        .crew
        .answer(answering(&task, &question, "80"), CrewSpeaker::You)
        .await
        .unwrap();
    assert_eq!(answered.question, None);
}

#[tokio::test(start_paused = true)]
async fn a_question_for_the_person_does_not_wake_the_lead() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    fixture
        .member(&task, "ask", json!({"question": "Buy it?", "to": "you"}))
        .await
        .unwrap();
    run.turn_ended("asked").await;
    let view = fixture.until(&task, CrewTaskState::Asking).await;
    assert_eq!(view.next, CrewNext::You);
    assert_eq!(fixture.news(), "");
    assert_eq!(
        fixture
            .crew
            .goal_view(&fixture.goal)
            .unwrap()
            .counts
            .needs_you,
        1
    );
    let question = view.question.unwrap();
    assert_eq!(question.to, CrewQuestionTo::You);
    let view = fixture
        .crew
        .answer(
            AnswerCrewTask {
                task: task.clone(),
                question: question.id,
                answer: "No.".into(),
            },
            CrewSpeaker::You,
        )
        .await
        .unwrap();
    assert_eq!(view.state, CrewTaskState::Working);
    assert!(run.message().await.1.contains("Answer from the person"));
}

#[tokio::test(start_paused = true)]
async fn pictures_go_with_the_message_and_stay_until_it_is_read() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Codex").await;
    let mut png = Vec::new();
    image::DynamicImage::new_rgb8(2, 2)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    use base64::Engine as _;
    let added = fixture
        .crew
        .add_image(cm_proto::AddTeamImage {
            job: task.clone(),
            data: base64::engine::general_purpose::STANDARD.encode(&png),
        })
        .await
        .unwrap();
    let sent = fixture
        .crew
        .send(
            &task,
            CrewSpeaker::You,
            "see",
            std::slice::from_ref(&added.id),
            false,
        )
        .await
        .unwrap();
    run.turn_ended("CM-ASK: ok?").await;
    match run.heard().await {
        Input::Message { message, .. } => {
            assert_eq!(message.id, sent.id);
            assert_eq!(message.images.len(), 1);
            assert!(!message.images[0].data.is_empty());
        }
        other => panic!("{other:?}"),
    }
    let again = fixture
        .crew
        .send(&task, CrewSpeaker::You, "see", &[added.id], false)
        .await
        .unwrap_err();
    assert!(
        again.message.contains("attach it again"),
        "{}",
        again.message
    );
}

#[tokio::test(start_paused = true)]
async fn what_a_member_says_is_checked() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Front").await;
    for (tool, arguments, why) in [
        ("ask", json!({"question": "  "}), "empty"),
        (
            "ask",
            json!({"question": "?", "options": ["1", "2", "3", "4", "5", "6", "7"]}),
            "options",
        ),
        ("ask", json!({"question": "x".repeat(17 * 1024)}), "16 KiB"),
        (
            "report",
            json!({"outcome": "perhaps", "summary": "x"}),
            "not valid",
        ),
        (
            "report",
            json!({"outcome": "failed", "summary": " "}),
            "say what you did",
        ),
        (
            "report",
            json!({"outcome": "failed"}),
            "say what came of it",
        ),
        ("note", json!({"text": ""}), "empty"),
        ("note", json!({"words": "x"}), "not valid"),
        ("land", json!({}), "no tool named land"),
    ] {
        let error = fixture.member(&task, tool, arguments).await.unwrap_err();
        assert!(error.contains(why), "{tool}: {error}");
    }
    fixture
        .member(&task, "note", json!({"text": "half way\n there"}))
        .await
        .unwrap();
    assert_eq!(
        fixture.view(&task).await.summary.as_deref(),
        Some("half way there")
    );
    assert_eq!(fixture.news(), "", "progress wakes nobody");
    // Once it stopped, its tools change nothing.
    fixture.lead("stop", json!({"task": task})).await.unwrap();
    let late = fixture
        .member(
            &task,
            "report",
            json!({"outcome": "succeeded", "summary": "x"}),
        )
        .await
        .unwrap_err();
    assert!(late.contains("does not work now"));
    drop(run);
}

#[tokio::test(start_paused = true)]
async fn a_question_of_the_programs_own_is_answered_bare_while_it_is_open() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Codex").await;
    run.say(Output::Asked {
        text: "Which one?".into(),
        options: vec!["A".into(), "B".into()],
        to: CrewQuestionTo::Lead,
        is_open: true,
    })
    .await;
    let view = fixture.until(&task, CrewTaskState::Asking).await;
    assert_eq!(view.question.unwrap().options, ["A", "B"]);
    assert!(fixture.news().contains("Which one?"));
    fixture
        .lead("answer", json!({"task": task, "answer": "B"}))
        .await
        .unwrap();
    let (id, text, _) = run.message().await;
    assert_eq!(text, "B");
    run.delivered(&id).await;

    // Its program gone meanwhile, the conversation is told what was asked.
    run.say(Output::Asked {
        text: "And now?".into(),
        options: Vec::new(),
        to: CrewQuestionTo::Lead,
        is_open: true,
    })
    .await;
    fixture.until(&task, CrewTaskState::Asking).await;
    run.end(End::Stopped);
    fixture.until_that(&task, |view| view.chat.is_none()).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    fixture
        .lead("answer", json!({"task": task, "answer": "go on"}))
        .await
        .unwrap();
    let run = fixture.engines.next().await;
    match &run.spec.start {
        Start::Resume { message, .. } => {
            let text = &message.as_ref().unwrap().text;
            assert!(text.contains("And now?") && text.contains("go on"));
        }
        other @ Start::Fresh { .. } => panic!("{other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn what_only_the_person_can_answer_there_goes_on_once_they_did() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    run.say(Output::Asked {
        text: "Allow this command?".into(),
        options: Vec::new(),
        to: CrewQuestionTo::You,
        is_open: true,
    })
    .await;
    let view = fixture.until(&task, CrewTaskState::Asking).await;
    assert_eq!(view.next, CrewNext::You);
    assert_eq!(fixture.news(), "");
    tokio::time::sleep(Duration::from_secs(10 * 60)).await;
    assert!(run.is_quiet(), "its prompt stays open");
    run.say(Output::Activity {
        kind: cm_proto::CrewActivityKind::Command,
        text: None,
    })
    .await;
    let view = fixture.until(&task, CrewTaskState::Working).await;
    assert_eq!(view.question, None);
    run.turn_ended("CM-REPORT: succeeded\nDone.").await;
    fixture.until(&task, CrewTaskState::Done).await;
}

/// A picture the app read, added for `owner`; its id.
async fn added(fixture: &Fixture, owner: &str) -> String {
    use base64::Engine as _;
    let mut png = Vec::new();
    image::DynamicImage::new_rgb8(2, 2)
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    let image = cm_proto::AddTeamImage {
        job: owner.into(),
        data: base64::engine::general_purpose::STANDARD.encode(&png),
    };
    fixture.crew.add_image(image).await.unwrap().id
}

#[tokio::test(start_paused = true)]
async fn what_a_conversation_would_never_take_is_not_said_to_a_goal() {
    let fixture = fixture().await;
    let project = fixture.crew.goal_view(&fixture.goal).unwrap().project;
    let start = |text: &str| cm_proto::StartCrewGoal {
        project: project.clone(),
        text: text.into(),
        images: Vec::new(),
        folder: None,
        lead: None,
        base: None,
    };
    let send = |text: &str| cm_proto::SendCrewGoal {
        goal: fixture.goal.clone(),
        key: "k1".into(),
        text: text.into(),
        images: Vec::new(),
    };
    let goals = fixture.crew.goals(&project).unwrap().len();
    for (text, reason) in [
        ("ring\u{7}", "control"),
        ("out\u{1b}[201~ of the paste", "control"),
        (" /clear", "command"),
        ("\u{feff}/clear", "command"),
    ] {
        let started = fixture.crew.start_goal(start(text)).await.unwrap_err();
        assert_eq!(started.param("reason"), Some(reason), "{text:?}");
        let sent = fixture.crew.send_goal(send(text)).await.unwrap_err();
        assert_eq!(sent.param("reason"), Some(reason), "{text:?}");
    }
    assert_eq!(fixture.crew.goals(&project).unwrap().len(), goals);
    fixture
        .crew
        .start_goal(start("One.\r\nTwo."))
        .await
        .unwrap();
    fixture.crew.send_goal(send("One.\r\nTwo.")).await.unwrap();
    let asked = fixture.leads.asked.lock().unwrap().join("|");
    assert!(
        asked.contains("One.\nTwo.") && !asked.contains('\r'),
        "{asked}"
    );
}

#[tokio::test(start_paused = true)]
async fn pictures_go_with_what_the_person_says_to_a_goal() {
    let fixture = fixture().await;
    let project = fixture.crew.goal_view(&fixture.goal).unwrap().project;
    let start = |text: &str, images: Vec<String>| cm_proto::StartCrewGoal {
        project: project.clone(),
        text: text.into(),
        images,
        folder: None,
        lead: None,
        base: None,
    };
    let image = added(&fixture, &project).await;
    let goal = fixture
        .crew
        .start_goal(start("", vec![image.clone()]))
        .await
        .unwrap();
    assert_eq!(goal.title, "", "the page has words for it");
    assert_eq!(fixture.leads.pictures.lock().unwrap().len(), 1);
    // Taken once, and only for what it was added for.
    for (text, images) in [
        ("again", vec![image]),
        ("", Vec::new()),
        ("many", vec![String::new(); 6]),
        ("another's", vec![added(&fixture, &goal.id).await]),
    ] {
        assert!(
            fixture.crew.start_goal(start(text, images)).await.is_err(),
            "{text}"
        );
    }
    let image = added(&fixture, &goal.id).await;
    let said = cm_proto::SendCrewGoal {
        goal: goal.id.clone(),
        key: "k1".into(),
        text: String::new(),
        images: vec![image],
    };
    fixture.crew.send_goal(said).await.unwrap();
    assert_eq!(fixture.leads.pictures.lock().unwrap().len(), 2);
    let nobody = cm_proto::AddTeamImage {
        job: "ozzzzz".into(),
        data: "iVBORw0KGgo=".into(),
    };
    assert!(fixture.crew.add_image(nobody).await.is_err());
}
