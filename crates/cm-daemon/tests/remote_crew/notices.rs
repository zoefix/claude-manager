//! What of 協作 a phone is notified of, and what takes it down again.

use std::path::Path;
use std::time::Duration;

use cm_proto::{UpdateCrewProject, method};
use cm_remote::{PushCrewNeed, PushMessageKind};
use serde_json::json;

use crate::crew_chat::{entered, filled, said, took, turn_end};
use crate::setup::Crewed;
use crate::support::{commit, report};

/// Past when something that needs the person is told.
const PAST_TELLING: Duration = Duration::from_secs(7);

#[tokio::test(flavor = "multi_thread")]
async fn a_goal_that_waits_to_land_and_what_the_lead_answered_are_told() {
    let mut crewed = Crewed::with_full_access().await;
    let project = crewed.whole.project().await;
    crewed.whole.add_members(&project.id).await;
    let ask_first: UpdateCrewProject =
        serde_json::from_value(json!({"project": project.id, "askBeforeLanding": true})).unwrap();
    crewed
        .whole
        .cli
        .call::<method::CrewUpdateProject>(ask_first)
        .await
        .unwrap();
    let mut lead = crewed.whole.goal(&project.id, "Fix the login page").await;
    let goal = lead.goal.id.clone();
    lead.chat
        .lines([said("lead", "Looking into it."), turn_end("lead")]);
    let replied = crewed
        .pushed(|push| push.kind == PushMessageKind::CrewReply)
        .await;
    let of = replied.crew.clone().unwrap();
    assert_eq!(of.goal.as_deref(), Some(goal.as_str()));
    assert!(
        replied.fallback.contains("駕駛員回覆了：Looking into it."),
        "{}",
        replied.fallback
    );

    // Seen on the phone, it comes down; its conversation is in no list all the while.
    let chat = crewed.call("crew.goal", json!({"goal": goal})).await["chat"].clone();
    let before = crewed.call("chat.list", json!({})).await;
    assert!(
        !before
            .to_string()
            .contains(chat["session"].as_str().unwrap()),
        "{before}"
    );
    let seen = json!({"chat": chat});
    crewed.call("chat.seen", seen).await;
    crewed
        .pushed(|push| {
            push.kind == PushMessageKind::Withdraw && push.collapse_id == replied.collapse_id
        })
        .await;
    let after = crewed.call("chat.list", json!({})).await;
    assert!(
        !after
            .to_string()
            .contains(chat["session"].as_str().unwrap()),
        "{after}"
    );
    assert!(
        crewed
            .pushes()
            .iter()
            .all(|push| push.conversation.is_none()),
        "{:#?}",
        crewed.pushes()
    );

    // Work done and landed by the lead waits for the person.
    let words = json!({"goal": goal, "key": "k1", "text": "Go on."});
    crewed.call("crew.sendGoal", words).await;
    let heard = entered(&lead.chat, "Go on.").await;
    lead.chat.lines(took("t2", &heard));
    let server = lead
        .start(json!([{"title": "The server", "spec": "Write it.", "member": "後端"}]))
        .await
        .remove(0);
    let lucky = crewed.whole.member(&server, "Write it.").await;
    lucky.lines(took("m1", &filled(&lucky).remove(0)));
    let tree = crewed.whole.task(&server).await.worktree.unwrap();
    commit(Path::new(&tree), "app.txt", "hello, server\n");
    let mut tools = crewed.whole.member_tools(crewed.whole.lucky, &lucky).await;
    report(&mut tools, "It answers").await;
    lucky.lines([said("m1", "Done."), turn_end("m1")]);
    // The report waits for the lead's turn to end.
    lead.hears_after("t2", "t3", "It answers").await;
    lead.call("merge", json!({"tasks": [server]})).await;
    lead.call("land", json!({})).await;
    let waits = crewed
        .until("crew.goal", json!({"goal": goal}), |goal| {
            goal["need"] == "ask_first"
        })
        .await;
    assert_eq!(waits["landing"]["state"], "blocked", "{waits}");
    let asked = crewed
        .pushed(|push| push.kind == PushMessageKind::CrewGoal)
        .await;
    assert_eq!(
        asked.crew.as_ref().unwrap().need,
        Some(PushCrewNeed::AskFirst)
    );
    assert!(
        asked.fallback.contains("做好了，等你同意合併"),
        "{}",
        asked.fallback
    );
    crewed.call("crew.landGoal", json!({"goal": goal})).await;
    crewed
        .pushed(|push| {
            push.kind == PushMessageKind::Withdraw && push.collapse_id == asked.collapse_id
        })
        .await;
    let told = crewed
        .pushes()
        .iter()
        .filter(|push| push.kind == PushMessageKind::CrewGoal)
        .count();
    assert_eq!(told, 1, "one need, once");
    crewed.assert_kept_to_itself(&[tree]);
    crewed.whole.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_person_looks_at_or_settles_in_time_is_not_told() {
    let mut crewed = Crewed::with_full_access().await;
    let project = crewed.whole.project().await;
    crewed.whole.add_members(&project.id).await;
    let mut lead = crewed.whole.goal(&project.id, "Fix the login page").await;
    let tasks = lead
        .start(json!([
            {"title": "One", "spec": "Write one.", "member": "前端"},
            {"title": "Two", "spec": "Write two.", "member": "後端"},
        ]))
        .await;
    let codex = crewed.whole.codex.run(&tasks[0], 1).await;
    codex.given("Write one.").await;
    let lucky = crewed.whole.member(&tasks[1], "Write two.").await;
    lucky.lines(took("m1", &filled(&lucky).remove(0)));
    // The phone shows the first one's task; the second is answered at the computer at once.
    crewed
        .call("viewer.visible", json!({"task": tasks[0]}))
        .await;
    let ask = |words: &str| json!({"question": words, "to": "you"});
    let mut tools = crewed.whole.agent_tools(&codex.server()).await;
    crate::support::answer(tools.call("ask", ask("A or B?")).await.unwrap()).unwrap();
    let mut lucky_tools = crewed.whole.member_tools(crewed.whole.lucky, &lucky).await;
    crate::support::answer(lucky_tools.call("ask", ask("C or D?")).await.unwrap()).unwrap();
    let question = crewed
        .whole
        .until(&tasks[1], "asking", |task| task.question.is_some())
        .await
        .question
        .unwrap();
    let answer = cm_proto::AnswerCrewTask {
        task: tasks[1].clone(),
        question: question.id,
        answer: "C".into(),
    };
    crewed
        .whole
        .cli
        .call::<method::CrewAnswer>(answer)
        .await
        .unwrap();
    crewed.phone.idle(PAST_TELLING).await;
    let mut told = crewed.pushes();
    if cfg!(target_os = "linux") {
        // Linux watches no folder: the git guard says so, which is an alert of its own.
        told.retain(|push| push.kind != PushMessageKind::NeedsYou);
    }
    assert_eq!(told.len(), 0, "{told:#?}");
    crewed.whole.stop().await;
}
