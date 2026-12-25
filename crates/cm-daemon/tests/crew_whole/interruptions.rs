//! What stops a goal's work, and how it goes on: a usage limit, the person's stop and pause, a
//! daemon that stops in the middle.

use std::path::Path;

use cm_proto::{
    CrewActivityKind, CrewGoalState, CrewGoalTarget, CrewOutcome, CrewStopReason, CrewTaskState,
    CrewWaitReason, EndTeamRest, HostAgentTarget, SendCrewGoal, method,
};
use serde_json::{Value, json};

use crate::crew_chat::{LIMIT, entered, event, failed_end, filled, hello, said, took, turn_end};
use crate::support::{Lead, Whole, commit, report};

pub const CONTINUE: &str = "Continue where you left off.";

/// A goal with one task of Lucky's and one of Codex's under way, in this order.
async fn under_way(whole: &Whole, project: &str) -> (Lead, String, String) {
    whole.add_members(project).await;
    let mut lead = whole.goal(project, "Fix the login page").await;
    let mut ids = lead
        .start(json!([
            {"title": "The server", "spec": "Write the server half.", "member": "後端"},
            {"title": "The page", "spec": "Write the page half.", "member": "前端"},
        ]))
        .await;
    let page = ids.pop().unwrap();
    (lead, ids.pop().unwrap(), page)
}

/// Lucky's conversation took its task in and works on it.
pub async fn working(
    whole: &Whole,
    task: &str,
    text: &str,
) -> cm_daemon::testing::ScriptedConversation {
    let chat = whole.member(task, text).await;
    let words = filled(&chat).pop().unwrap();
    chat.lines(took("m1", &words));
    whole
        .until(task, "at work", |task| task.session.is_some())
        .await;
    chat
}

/// Ends the rest of a worker as the person does.
pub async fn end_rest(whole: &Whole, worker: Value) {
    let worker: EndTeamRest = serde_json::from_value(worker).unwrap();
    whole.cli.call::<method::CrewEndRest>(worker).await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_limit_rests_the_member_and_its_task_goes_on_in_its_conversation() {
    let whole = Whole::start().await;
    let project = whole.project().await;
    let (mut lead, server, page) = under_way(&whole, &project.id).await;
    let lucky = working(&whole, &server, "Write the server half.").await;
    let codex = whole.codex.run(&page, 1).await;
    codex.tell("limit", "");
    let resting = |task: &cm_proto::CrewTask| {
        task.wait
            .as_ref()
            .is_some_and(|wait| wait.reason == CrewWaitReason::Resting)
    };
    let waits = whole.until(&page, "resting", resting).await;
    assert_eq!(waits.state, CrewTaskState::Waiting);
    assert_eq!(
        waits.wait.unwrap().until.unwrap().as_second(),
        1_900_000_000
    );
    // A member's limit can wait for the lead's turn to end.
    assert_eq!(lead.told("is at its usage limit"), 0);
    lead.hears_after("lead", "t2", "is at its usage limit until")
        .await;
    lucky.line(failed_end("m1", LIMIT));
    whole.until(&server, "resting", resting).await;
    lead.hears_after("t2", "t3", "Lucky").await;
    let workers = whole.cli.call::<method::CrewWorkers>(()).await.unwrap();
    assert!(
        workers
            .iter()
            .filter(|worker| worker.name != "Boss")
            .all(|worker| serde_json::to_value(worker).unwrap()["state"] == "resting"),
        "{workers:?}"
    );

    // The person tries them again: each goes on in its own conversation, once.
    end_rest(&whole, json!({"agent": whole.agent})).await;
    let again = whole.codex.run(&page, 2).await;
    assert_eq!(
        (again.how(), again.thread()),
        ("thread/resume", codex.thread())
    );
    again.given(CONTINUE).await;
    whole.until_state(&page, CrewTaskState::Working).await;
    end_rest(&whole, json!({"helper": whole.lucky})).await;
    let task = whole.until_state(&server, CrewTaskState::Working).await;
    let session = task.session.clone().unwrap();
    let resumed = whole.member(&server, CONTINUE).await;
    assert_eq!(resumed.started_with()["isResumed"], true);
    assert_eq!(resumed.started_with()["session"], session.as_str());
    assert_eq!(lead.told("is at its usage limit"), 2, "each told once");
    resumed.lines(took("m2", CONTINUE));
    let mut tools = whole.member_tools(whole.lucky, &resumed).await;
    report(&mut tools, "The server answers").await;
    resumed.line(turn_end("m2"));
    let done = whole.until_state(&server, CrewTaskState::Done).await;
    assert_eq!(done.outcome, Some(CrewOutcome::Succeeded));
    whole.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_a_goal_stops_its_lead_and_every_task_of_it() {
    let whole = Whole::start().await;
    let project = whole.project().await;
    let (lead, server, page) = under_way(&whole, &project.id).await;
    let lucky = working(&whole, &server, "Write the server half.").await;
    whole.codex.run(&page, 1).await;
    let goal = lead.goal.id.clone();
    let agent = HostAgentTarget {
        agent: whole.agent.clone(),
    };
    let refused = whole.cli.call::<method::TeamRemoveAgent>(agent.clone());
    assert_eq!(refused.await.unwrap_err().params["reason"], "working");
    whole
        .cli
        .call::<method::CrewStopGoal>(CrewGoalTarget { goal: goal.clone() })
        .await
        .unwrap();
    for task in [&server, &page] {
        let stopped = whole.until_state(task, CrewTaskState::Stopped).await;
        assert_eq!(stopped.stop.unwrap().reason, CrewStopReason::ByYou);
        assert!(Path::new(stopped.worktree.as_deref().unwrap()).is_dir());
    }
    crate::common::eventually(async || !lead.chat.sent("abort").is_empty()).await;
    crate::common::eventually(async || lucky.is_closed()).await;
    lead.chat.line(event(
        json!({ "kind": "turn_end", "turn": "lead", "reason": "aborted", "detail": "" }),
    ));
    // What the person did wakes nobody; the lead hears of it once the person speaks.
    tokio::time::sleep(std::time::Duration::from_secs(4)).await;
    assert_eq!(lead.told("[Crew update]"), 0);
    let now = whole.goal_now(&project.id, &goal).await;
    assert_eq!(now.state, CrewGoalState::Running);
    let words = SendCrewGoal {
        goal,
        key: "k1".into(),
        text: "Go on with the server only.".into(),
        images: Vec::new(),
    };
    whole.cli.call::<method::CrewSendGoal>(words).await.unwrap();
    let said = entered(&lead.chat, "Go on with the server only.").await;
    lead.chat.lines(took("lead2", &said));
    let news = entered(&lead.chat, "the person stopped it").await;
    assert!(news.contains(&server) && news.contains(&page), "{news}");
    let removed = whole.cli.call::<method::TeamRemoveAgent>(agent);
    removed.await.unwrap();
    whole.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_pause_stops_all_after_their_tools_and_the_work_goes_on_from_there() {
    let whole = Whole::start().await;
    let project = whole.project().await;
    let (mut lead, server, page) = under_way(&whole, &project.id).await;
    let lucky = working(&whole, &server, "Write the server half.").await;
    let codex = whole.codex.run(&page, 1).await;
    codex.tell("tool", "");
    whole
        .until(&page, "running a command", |task| {
            task.activity
                .as_ref()
                .is_some_and(|activity| activity.kind == CrewActivityKind::Command)
        })
        .await;
    assert!(
        whole
            .cli
            .call::<method::CrewPauseAll>(())
            .await
            .unwrap()
            .paused
    );
    crate::common::eventually(async || !lucky.sent("abort").is_empty()).await;
    lucky.line(event(
        json!({ "kind": "turn_end", "turn": "m1", "reason": "aborted", "detail": "" }),
    ));
    let paused = |task: &cm_proto::CrewTask| {
        task.wait
            .as_ref()
            .is_some_and(|wait| wait.reason == CrewWaitReason::Paused)
    };
    whole.until(&server, "paused", paused).await;
    assert!(
        codex
            .asked()
            .iter()
            .all(|(method, _)| method != "turn/interrupt")
    );
    codex.tell("tool-done", "");
    codex.interrupted().await;
    whole.until(&page, "paused", paused).await;
    let late = lead
        .start(json!([{"title": "Later", "spec": "Write the docs.", "member": "前端"}]))
        .await
        .remove(0);
    whole.until(&late, "paused", paused).await;

    assert!(
        !whole
            .cli
            .call::<method::CrewResumeAll>(())
            .await
            .unwrap()
            .paused
    );
    let again = whole.codex.run(&page, 2).await;
    assert_eq!(again.how(), "thread/resume");
    again.given(CONTINUE).await;
    whole.member(&server, CONTINUE).await;
    whole.until_state(&late, CrewTaskState::Working).await;
    let later = whole.codex.run(&late, 1).await;
    assert_eq!(later.how(), "thread/start");
    assert_eq!(
        lead.told("The person paused"),
        0,
        "resumed before it was told"
    );
    whole.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_that_starts_again_goes_on_with_what_worked() {
    let whole = Whole::start().await;
    let project = whole.project().await;
    let (mut lead, server, page) = under_way(&whole, &project.id).await;
    let lucky = working(&whole, &server, "Write the server half.").await;
    let codex = whole.codex.run(&page, 1).await;
    codex.given("Write the page half.").await;
    let goal = lead.goal.id.clone();
    let session = lead.goal.session.clone().unwrap();
    let done = lead
        .start(json!([{"title": "Notes", "spec": "Write notes.", "member": "前端"}]))
        .await
        .remove(0);
    let notes = whole.codex.run(&done, 1).await;
    let tree = whole.task(&done).await.worktree.unwrap();
    commit(Path::new(&tree), "notes.txt", "notes\n");
    let mut tools = whole.agent_tools(&notes.server()).await;
    report(&mut tools, "Notes are written").await;
    notes.tell("say", "Done.");
    whole.until_state(&done, CrewTaskState::Done).await;
    lead.chat
        .lines([said("lead", "Working."), turn_end("lead")]);
    drop((lead, tools));

    let whole = whole.restarted(|_| {}).await;
    assert!(lucky.is_closed());
    let again = whole.codex.run(&page, 2).await;
    assert_eq!(
        (again.how(), again.thread()),
        ("thread/resume", codex.thread())
    );
    again.given(CONTINUE).await;
    let resumed = whole.member(&server, CONTINUE).await;
    assert_eq!(resumed.started_with()["isResumed"], true);
    assert_eq!(whole.task(&done).await.state, CrewTaskState::Done);
    let kept = whole.goal_now(&project.id, &goal).await;
    assert_eq!(kept.session.as_deref(), Some(session.as_str()));
    // The lead's conversation is taken up for what it was not told.
    let woken = whole
        .until_goal(&project.id, &goal, "led", |goal| goal.chat.is_some())
        .await;
    let chat = whole.conversation(woken.chat.as_ref().unwrap()).await;
    assert_eq!(chat.started_with()["isResumed"], true);
    assert_eq!(woken.session.as_deref(), Some(session.as_str()));
    chat.lines(hello());
    entered(&chat, "Notes are written").await;
    whole.stop().await;
}
