//! A goal of 協作 on the iPhone's Live Activity (docs/live-activity.md §6.5): while 駕駛員 works
//! the goal is told with its tasks' counts and 駕駛員's turn; a member's command is the step,
//! with the member; the member's question is urgent, saying what its notification said; and once
//! everything stopped, `done` follows the grace.

use std::time::Duration;

use cm_remote::live::{LiveItemKind, LiveKey, LiveNeedKind, LivePhase, LiveStepKind, LiveSummary};
use cm_remote::{ComputerId, PushCrewNeed, PushMessageKind};
use serde_json::{Value, json};

use cm_proto::{CrewTaskState, method};

use crate::crew_chat::{event, filled, took, turn_end};
use crate::setup::Crewed;
use crate::support::{PATIENCE, answer};

/// This phone's summary in each submission, with the submission.
fn opened(crewed: &Crewed) -> Vec<(Value, LiveSummary)> {
    let key = LiveKey::derive(&crewed.phone.push_key);
    let device = crewed.phone.phone.device.to_string();
    crewed
        .lives()
        .into_iter()
        .filter_map(|submission| {
            let computer = ComputerId::parse(submission["computerId"].as_str()?).ok()?;
            let state = submission["phones"]
                .as_array()?
                .iter()
                .find(|one| one["device"] == device.as_str())?["state"]
                .as_str()?
                .to_owned();
            let summary = key.open(computer, &state).expect("the phone opens it");
            Some((submission, summary))
        })
        .collect()
}

async fn until(
    crewed: &mut Crewed,
    what: &str,
    wanted: impl Fn(&Value, &LiveSummary) -> bool,
) -> (Value, LiveSummary) {
    let deadline = tokio::time::Instant::now() + PATIENCE;
    loop {
        if let Some(found) = opened(crewed)
            .into_iter()
            .find(|(submission, summary)| wanted(submission, summary))
        {
            return found;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "never {what}: {:#?}",
            opened(crewed)
        );
        crewed.phone.idle(Duration::from_millis(200)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_goal_works_asks_and_finishes_on_the_live_activity() {
    let mut crewed = Crewed::with_full_access().await;
    let project = crewed.whole.project().await;
    crewed.whole.add_members(&project.id).await;
    let mut lead = crewed.whole.goal(&project.id, "Fix the login page").await;
    let goal = lead.goal.id.clone();

    // 駕駛員's turn: the goal works.
    let (first, summary) = until(&mut crewed, "a working goal", |_, summary| {
        summary.i.iter().any(|item| item.k == LiveItemKind::Goal)
    })
    .await;
    assert_eq!(
        (first["active"].clone(), first["urgent"].clone()),
        (json!(true), json!(false))
    );
    let item = &summary.i[0];
    assert_eq!(item.h.as_deref(), Some("Fix the login page"));
    assert_eq!(item.x.as_ref().unwrap().k, LiveStepKind::Lead);
    assert_eq!(item.r, Some(format!("g/{}/{goal}", project.id)));

    // A member runs a command: its goal's counts and step say so.
    let task = lead
        .start(json!([{"title": "The server", "spec": "Write it.", "member": "後端"}]))
        .await
        .remove(0);
    let lucky = crewed.whole.member(&task, "Write it.").await;
    lucky.lines(took("m1", &filled(&lucky).remove(0)));
    lucky.line(event(json!({
        "kind": "tool_start", "id": "c1", "tool": "Bash",
        "input": {"command": "cargo test"}, "agent": null,
    })));
    let (_, summary) = until(&mut crewed, "the member's command", |_, summary| {
        summary.i[0]
            .x
            .as_ref()
            .is_some_and(|step| step.k == LiveStepKind::Command)
    })
    .await;
    let step = summary.i[0].x.clone().unwrap();
    let working = crewed.whole.task(&task).await;
    let activity = working.activity.expect("it works on something");
    assert_eq!(step.t, activity.text);
    assert_eq!(step.m.as_deref(), Some("後端"));
    let shown = crewed.call("crew.goal", json!({"goal": goal})).await;
    let counts = &shown["counts"];
    let wanted: Vec<u32> = ["needsYou", "working", "waiting", "forLead", "closed"]
        .iter()
        .map(|part| u32::try_from(counts[part].as_u64().unwrap()).unwrap())
        .collect();
    assert_eq!(summary.i[0].g.unwrap().to_vec(), wanted, "{shown}");
    assert_eq!(wanted[1], 1);

    // The member asks: once its notification went, it is urgent.
    let mut tools = crewed.whole.member_tools(crewed.whole.lucky, &lucky).await;
    let ask = json!({"question": "C or D?", "to": "you"});
    answer(tools.call("ask", ask).await.unwrap()).unwrap();
    let asked = crewed
        .pushed(|push| push.kind == PushMessageKind::CrewTask)
        .await;
    let (urgent, summary) = until(&mut crewed, "the question", |submission, _| {
        submission["urgent"] == true
    })
    .await;
    assert_eq!(urgent["active"], true);
    assert_eq!(summary.i[0].s, cm_remote::live::LiveItemState::You);
    let need = summary.y.expect("a need");
    assert_eq!(need.k, LiveNeedKind::Crew);
    assert_eq!(need.c, Some(PushCrewNeed::Question.code()));
    assert_eq!(need.w.as_deref(), Some("後端"));
    assert_eq!(need.q.as_deref(), Some("C or D?"));
    assert_eq!((need.act, need.ans), (0, None), "answered in the app only");
    assert!(asked.crew.unwrap().need == Some(PushCrewNeed::Question));

    // Answered, the task stopped at the computer and 駕駛員's turn over: nothing works.
    let question = crewed
        .whole
        .until(&task, "asking", |task| task.question.is_some())
        .await
        .question
        .unwrap();
    let answered = cm_proto::AnswerCrewTask {
        task: task.clone(),
        question: question.id,
        answer: "C".into(),
    };
    crewed
        .whole
        .cli
        .call::<method::CrewAnswer>(answered)
        .await
        .unwrap();
    let stop = cm_proto::CrewTaskTarget { task: task.clone() };
    crewed
        .whole
        .cli
        .call::<method::CrewStopTask>(stop)
        .await
        .unwrap();
    crewed
        .whole
        .until_state(&task, CrewTaskState::Stopped)
        .await;
    lead.chat.line(turn_end("lead"));
    let (done, summary) = until(&mut crewed, "done", |_, summary| {
        summary.p == LivePhase::Done
    })
    .await;
    assert_eq!(
        (done["active"].clone(), done["urgent"].clone()),
        (json!(false), json!(false))
    );
    assert!(summary.i.is_empty());
    assert!(summary.d >= 1);
    crewed.whole.stop().await;
}
