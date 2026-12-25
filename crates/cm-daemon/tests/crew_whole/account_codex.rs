//! An account's Codex as a member: beside the same account's Claude, with a usage and a sign-in of
//! its own, and with what only the person answers it.

use std::path::Path;
use std::time::Duration;

use cm_daemon::testing::{CodexPerson, CodexTurn, GuestCodex};
use cm_proto::chat::{
    CardAnswer, PermissionDecision, PermissionModeId, PlanDecision, QuestionAnswer,
};
use cm_proto::{
    CodexSignIn, CrewActivityKind, CrewOutcome, CrewProblem, CrewQuestionKind, CrewQuestionTo,
    CrewStopReason, CrewTask, CrewTaskState, CrewWaitReason, CrewWorker, CrewWorkerState,
    TeamMemberRef, method,
};
use jiff::Timestamp;
use serde_json::{Value, json};

use crate::common::{codex as accounts, eventually};
use crate::crew_chat::{filled, said, settle, took, turn_end};
use crate::hidden::shown;
use crate::interruptions::CONTINUE;
use crate::support::{Lead, Whole, answer, commit, report, try_git};

const LUCKY: &str = "lucky@example.com";
/// A conversation of the person's own.
const OWN: &str = "01a2a27a-e147-7863-b5d1-9c1962e8cee8";

/// Lucky's Claude is 後端 and Lucky's Codex 前端, on a goal that Boss's Claude leads.
pub async fn led(whole: &Whole) -> (String, Lead) {
    let project = whole.project().await.id;
    let lucky = whole.lucky;
    whole
        .add_member(&project, "後端", json!({ "account": lucky }))
        .await;
    whole
        .add_member(&project, "前端", json!({ "codex": lucky }))
        .await;
    let lead = whole.goal(&project, "Fix the login page").await;
    (project, lead)
}

/// A task of 前端's, at work in the turn that its spec began.
pub async fn page(whole: &Whole, lead: &mut Lead) -> (String, CodexTurn) {
    let tasks = json!([{"title": "The page", "spec": "Write the page half.", "member": "前端"}]);
    let task = lead.start(tasks).await.remove(0);
    let turn = whole.guest(whole.lucky).turn("Write the page half.").await;
    let thread = turn.thread();
    whole
        .until(&task, "in its conversation", |task| {
            task.session.as_deref() == Some(thread)
        })
        .await;
    (task, turn)
}

async fn worker(whole: &Whole, worker: &TeamMemberRef) -> CrewWorker {
    let workers = whole.cli.call::<method::CrewWorkers>(()).await.unwrap();
    let mut workers = workers.into_iter();
    workers.find(|found| found.worker == *worker).unwrap()
}

pub fn is_resting(task: &CrewTask) -> bool {
    let wait = task.wait.as_ref();
    wait.is_some_and(|wait| wait.reason == CrewWaitReason::Resting)
}

/// What the task waits for only the person to answer, which 駕駛員 cannot.
async fn asks_the_person(whole: &Whole, lead: &mut Lead, task: &str, kind: CrewQuestionKind) {
    let asking = whole.until_state(task, CrewTaskState::Asking).await;
    let question = asking.question.unwrap();
    assert_eq!(
        (question.kind, question.to),
        (Some(kind), CrewQuestionTo::You)
    );
    let refused = lead
        .call("answer", json!({"task": task, "answer": "Go ahead."}))
        .await;
    assert_eq!(refused["answered"], false, "{refused}");
    tokio::time::sleep(Duration::from_secs(2)).await;
    let still = whole.task(task).await;
    assert_eq!(still.state, CrewTaskState::Asking, "nothing answers for it");
}

/// The person answers what `task`'s conversation asks.
async fn decides(whole: &Whole, task: &str, answer: CardAnswer) {
    let chat = whole.task(task).await.chat.unwrap();
    whole.decides(&chat, answer).await;
}

/// How `guest` was asked to open `thread` last, in `how`'s words: as a member's conversation, with
/// nothing held back from it. It works in the task's folder, where one that is taken up stays.
fn is_opened_for_a_member(guest: &GuestCodex, thread: &str, how: &str, task: &CrewTask) {
    let opened = guest.opened(thread);
    assert_eq!(opened["how"], how, "{opened}");
    assert_eq!(guest.thread(thread).unwrap()["cwd"], json!(task.worktree));
    let params = &opened["params"];
    assert_eq!(params["approvalPolicy"], "never");
    assert_eq!(params["sandbox"], "danger-full-access");
    let told = params["developerInstructions"].as_str().unwrap();
    let begins = "You are 前端, a member of a crew in Claude Manager.";
    assert!(told.starts_with(begins), "{told}");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_account_works_on_a_goal_with_both_its_agents_at_once() {
    let whole = Whole::start_with_codex().await;
    let (project, mut lead) = led(&whole).await;
    let members = whole.project_now(&project).await.members;
    let called = members.iter().map(|card| card.worker_name.as_str());
    let called: Vec<&str> = called.collect();
    assert_eq!(called, ["Boss · Claude", "Lucky · Claude", "Lucky · Codex"]);

    let ids = lead
        .start(json!([
            {"title": "The server", "spec": "Write the server half.", "member": "後端"},
            {"title": "The page", "spec": "Write the page half.", "member": "前端"},
        ]))
        .await;
    let (server, page) = (ids[0].as_str(), ids[1].as_str());
    let claude = whole.member(server, "Write the server half.").await;
    claude.lines(took("m1", &filled(&claude).remove(0)));
    let guest = whole.guest(whole.lucky);
    let turn = guest.turn("Write the page half.").await;
    let thread = turn.thread().to_owned();
    let at_work = |task: &CrewTask| task.state == CrewTaskState::Working && task.session.is_some();
    let halves = [
        whole.until(server, "at work", at_work).await,
        whole.until(page, "at work", at_work).await,
    ];
    let by = |task: &CrewTask| (task.worker.clone(), task.worker_name.clone());
    assert_eq!(
        halves.each_ref().map(by),
        [
            (
                TeamMemberRef::Account(whole.lucky),
                "Lucky · Claude".to_owned()
            ),
            (
                TeamMemberRef::Codex(whole.lucky),
                "Lucky · Codex".to_owned()
            ),
        ]
    );
    assert_eq!(halves[1].session.as_deref(), Some(thread.as_str()));
    is_opened_for_a_member(&guest, &thread, "thread/start", &halves[1]);
    let told = guest.opened(&thread)["params"].to_string();
    for account in [whole.boss, whole.lucky] {
        assert!(!told.contains(&account.to_string()), "{told}");
    }

    // It is in no list of the account's, which has the person's own.
    guest.put_thread(json!({
        "id": OWN, "cwd": whole.repo, "preview": "Plan the week", "createdAt": 1_798_000_000,
        "updatedAt": 1_798_000_000, "recencyAt": 1_798_000_000,
    }));
    let active = json!({ "threadId": OWN, "status": { "type": "active", "activeFlags": [] } });
    guest.tell("thread/status/changed", active);
    eventually(|| async { !shown(&whole, &[OWN]).await.is_empty() }).await;
    assert_eq!(shown(&whole, &[OWN, &thread]).await, [OWN]);

    // It asks, ends its turn, and goes on with 駕駛員's answer.
    let mut tools = whole.codex_tools(whole.lucky, &thread, false).await;
    let asked = json!({"question": "Which colour?", "options": ["Red", "Blue"]});
    answer(tools.call("ask", asked).await.unwrap()).unwrap();
    turn.says("I asked.");
    turn.ends();
    whole.until_state(page, CrewTaskState::Asking).await;
    let news = lead.hears("Which colour?").await;
    assert!(news.contains(page), "{news}");
    let told = lead
        .call("answer", json!({"task": page, "answer": "Blue."}))
        .await;
    assert_eq!(told["task"]["state"], "working", "{told}");
    let turn = guest.turn("Blue.").await;
    assert_eq!(turn.thread(), thread);
    whole.until_state(page, CrewTaskState::Working).await;

    // Both change the same file and report.
    let trees = halves.each_ref().map(|task| task.worktree.clone().unwrap());
    let [server_tree, page_tree] = trees.each_ref().map(Path::new);
    commit(server_tree, "app.txt", "hello, server\n");
    commit(page_tree, "app.txt", "hello, page\n");
    report(&mut tools, "The page is blue").await;
    turn.says("Done.");
    turn.ends();
    let mut claude_tools = whole.member_tools(whole.lucky, &claude).await;
    report(&mut claude_tools, "The server answers").await;
    claude.lines([said("m1", "Done."), turn_end("m1")]);
    for task in [server, page] {
        let done = whole.until_state(task, CrewTaskState::Done).await;
        assert_eq!(done.outcome, Some(CrewOutcome::Succeeded));
    }

    // What does not merge goes back to it, in the same conversation, whose tools are open for as
    // long as it is at work.
    let merged = lead.call("merge", json!({"tasks": [server, page]})).await;
    assert_eq!(merged["results"][0]["result"], "merged", "{merged}");
    assert_eq!(merged["results"][1]["result"], "conflict", "{merged}");
    let note = json!({"text": "Nearly there"});
    let between = tools.call("note", note.clone()).await.and_then(answer);
    assert!(between.is_err(), "it is in no run: {between:?}");
    let words = "Merge the goal's branch into yours and solve app.txt.";
    let sent = lead
        .call("send", json!({"task": page, "text": words}))
        .await;
    assert_eq!(sent["sent"], "resumes", "{sent}");
    let turn = guest.turn("solve app.txt").await;
    assert_eq!(turn.thread(), thread);
    is_opened_for_a_member(&guest, &thread, "thread/resume", &halves[1]);
    answer(tools.call("note", note).await.unwrap()).unwrap();
    let goal_branch = format!("cm/goal/{}", lead.goal.id);
    assert!(!try_git(page_tree, &["merge", "-q", &goal_branch]).0);
    commit(page_tree, "app.txt", "hello, server and page\n");
    report(&mut tools, "Both halves are in").await;
    turn.ends();
    whole.until_state(page, CrewTaskState::Done).await;
    let merged = lead.call("merge", json!({"tasks": [page]})).await;
    assert_eq!(merged["results"][0]["result"], "merged", "{merged}");
    whole.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_used_up_codex_rests_while_the_accounts_claude_works_on() {
    let whole = Whole::start_with_codex().await;
    let (_, mut lead) = led(&whole).await;
    let tasks =
        json!([{"title": "The server", "spec": "Write the server half.", "member": "後端"}]);
    let server = lead.start(tasks).await.remove(0);
    let claude = whole.member(&server, "Write the server half.").await;
    claude.lines(took("m1", &filled(&claude).remove(0)));
    let (page, turn) = page(&whole, &mut lead).await;
    let (guest, thread) = (whole.guest(whole.lucky), turn.thread().to_owned());

    let resets_at = Timestamp::from_second(Timestamp::now().as_second() + 3 * 3600).unwrap();
    turn.uses_up(resets_at);
    let waits = whole.until(&page, "resting", is_resting).await;
    assert_eq!(waits.state, CrewTaskState::Waiting);
    assert_eq!(waits.wait.unwrap().until, Some(resets_at));
    let news = lead
        .hears_after("lead", "t2", "is at its usage limit until")
        .await;
    assert!(news.contains("Lucky · Codex (前端)"), "{news}");
    let codex = worker(&whole, &TeamMemberRef::Codex(whole.lucky)).await;
    assert_eq!(codex.state, CrewWorkerState::Resting);
    assert_eq!(codex.until, Some(resets_at));
    let beside = worker(&whole, &TeamMemberRef::Account(whole.lucky)).await;
    assert_eq!(beside.state, CrewWorkerState::Working);

    // The account's Claude ends what it has, and takes more.
    let mut tools = whole.member_tools(whole.lucky, &claude).await;
    report(&mut tools, "The server answers").await;
    claude.line(turn_end("m1"));
    whole.until_state(&server, CrewTaskState::Done).await;
    let more = json!([{"title": "Its tests", "spec": "Test the server half.", "member": "後端"}]);
    let more = lead.start(more).await.remove(0);
    whole.member(&more, "Test the server half.").await;
    assert!(is_resting(&whole.task(&page).await));

    // There is more of it, and the person says to go on.
    guest.set_used(10);
    let rest = serde_json::from_value(json!({ "codex": whole.lucky })).unwrap();
    whole.cli.call::<method::CrewEndRest>(rest).await.unwrap();
    let turn = guest.turn(CONTINUE).await;
    assert_eq!(turn.thread(), thread);
    assert_eq!(guest.opened(&thread)["how"], "thread/resume");
    whole.until_state(&page, CrewTaskState::Working).await;
    assert_eq!(lead.told("is at its usage limit"), 1, "told once");
    whole.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plan_waits_for_the_person_and_is_carried_out_in_the_same_conversation() {
    let whole = Whole::start_with_codex().await;
    let (_, mut lead) = led(&whole).await;
    let (task, turn) = page(&whole, &mut lead).await;
    let (guest, thread) = (whole.guest(whole.lucky), turn.thread().to_owned());

    turn.plans("1. Paint the page blue.");
    turn.ends();
    asks_the_person(&whole, &mut lead, &task, CrewQuestionKind::Plan).await;
    let then = PermissionModeId::AcceptEdits;
    let decision = PlanDecision::Approve { then };
    decides(&whole, &task, CardAnswer::Plan { decision }).await;
    let turn = guest.turn("Implement the plan.").await;
    assert_eq!(turn.thread(), thread);
    let goes_on = whole.until_state(&task, CrewTaskState::Working).await;
    assert_eq!(goes_on.question, None);

    // Put away with nobody there to say how to go on: it is asked whether it is done.
    turn.plans("2. Paint the door, too.");
    turn.ends();
    asks_the_person(&whole, &mut lead, &task, CrewQuestionKind::Plan).await;
    let decision = PlanDecision::KeepPlanning {
        note: String::new(),
    };
    decides(&whole, &task, CardAnswer::Plan { decision }).await;
    let turn = guest.turn("your turn ended without a report").await;
    assert_eq!(turn.thread(), thread);
    let mut tools = whole.codex_tools(whole.lucky, &thread, false).await;
    report(&mut tools, "The page is blue").await;
    turn.ends();
    whole.until_state(&task, CrewTaskState::Done).await;
    whole.stop().await;
}

/// It is asked for nothing, having full access; should it ask all the same, nobody but the person
/// says yes.
#[tokio::test(flavor = "multi_thread")]
async fn what_codex_itself_asks_is_answered_by_the_person_alone() {
    let whole = Whole::start_with_codex().await;
    let (_, mut lead) = led(&whole).await;
    let (task, turn) = page(&whole, &mut lead).await;

    let asked = turn.asks_to_run("rm -r build");
    asks_the_person(&whole, &mut lead, &task, CrewQuestionKind::Permission).await;
    assert!(asked.is_open());
    let allowed = CardAnswer::Permission {
        decision: PermissionDecision::Allow,
        option: None,
        note: None,
    };
    decides(&whole, &task, allowed).await;
    assert_eq!(asked.answer().await, json!({ "decision": "accept" }));
    whole.until_state(&task, CrewTaskState::Working).await;

    let asked = turn.asks("Which colour?", &["Red", "Blue"]);
    asks_the_person(&whole, &mut lead, &task, CrewQuestionKind::Question).await;
    assert!(asked.is_open());
    let blue = QuestionAnswer {
        labels: vec!["Blue".into()],
        other: None,
    };
    let answers = CardAnswer::Question {
        answers: vec![blue],
        is_skipped: false,
    };
    decides(&whole, &task, answers).await;
    let answered: Value = asked.answer().await;
    assert_eq!(answered["answers"]["question"]["answers"], json!(["Blue"]));
    whole.until_state(&task, CrewTaskState::Working).await;
    assert!(turn.is_running());
    whole.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_whose_conversation_is_gone_says_so_and_begins_another() {
    let whole = Whole::start_with_codex().await;
    let (_, mut lead) = led(&whole).await;
    let (task, turn) = page(&whole, &mut lead).await;
    let (guest, thread) = (whole.guest(whole.lucky), turn.thread().to_owned());
    lead.call("stop", json!({"task": task})).await;
    turn.is_stopped().await;
    whole.until_state(&task, CrewTaskState::Stopped).await;

    // As after `codex delete` in a terminal.
    guest.lose_thread(&thread);
    let on = json!({"task": task, "text": "Go on, in blue."});
    lead.call("send", on.clone()).await;
    let stopped = whole
        .until(&task, "stopped for want of it", |task| {
            let stop = task.stop.as_ref();
            stop.is_some_and(|stop| stop.reason == CrewStopReason::Exited)
        })
        .await;
    assert_eq!(stopped.session, None);
    lead.call("send", on).await;
    let turn = guest.turn("Go on, in blue.").await;
    assert_ne!(turn.thread(), thread);
    let again = whole.until_state(&task, CrewTaskState::Working).await;
    is_opened_for_a_member(&guest, turn.thread(), "thread/start", &again);
    whole.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn one_nobody_is_signed_in_to_waits_until_somebody_is() {
    let whole = Whole::start_with_codex().await;
    let (_, mut lead) = led(&whole).await;
    let (task, turn) = page(&whole, &mut lead).await;
    let (guest, thread) = (whole.guest(whole.lucky), turn.thread().to_owned());

    guest.set_person(CodexPerson::Ended(LUCKY.into()));
    let words = "Your access token could not be refreshed because your refresh token was already \
                 used. Please log out and sign in again.";
    turn.fails(json!("unauthorized"), words);
    let waits = whole.until(&task, "waiting for it", is_resting).await;
    assert_eq!(waits.wait.unwrap().problem, Some(CrewProblem::SignedOut));
    let codex = TeamMemberRef::Codex(whole.lucky);
    let down = worker(&whole, &codex).await;
    assert_eq!(down.state, CrewWorkerState::Unavailable);
    assert_eq!(down.problem, Some(CrewProblem::SignedOut));
    let beside = worker(&whole, &TeamMemberRef::Account(whole.lucky)).await;
    assert_eq!(beside.state, CrewWorkerState::Ready);

    // The account says so too before anybody signs in again.
    let window = accounts::window(&whole.daemon).await;
    accounts::until(&window, whole.lucky, |codex| {
        matches!(codex.sign_in, CodexSignIn::Ended { .. })
    })
    .await;
    settle().await;
    guest.set_person(CodexPerson::SignedIn(LUCKY.into()));
    let target = accounts::target(whole.lucky);
    window.call::<method::CodexRefresh>(target).await.unwrap();
    let turn = guest.turn(CONTINUE).await;
    assert_eq!(turn.thread(), thread);
    whole.until_state(&task, CrewTaskState::Working).await;
    whole.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_that_its_codex_took_along_goes_on_in_a_moment() {
    let whole = Whole::start_with_codex().await;
    let (_, mut lead) = led(&whole).await;
    let (task, turn) = page(&whole, &mut lead).await;
    let (guest, thread) = (whole.guest(whole.lucky), turn.thread().to_owned());
    guest.crash();
    whole
        .until(&task, "to be tried again", |task| {
            let now = task.activity.as_ref();
            now.is_some_and(|now| now.kind == CrewActivityKind::Retrying)
        })
        .await;
    let turn = guest.turn(CONTINUE).await;
    assert_eq!(turn.thread(), thread);
    assert_eq!(guest.opened(&thread)["how"], "thread/resume");
    let at_work = whole.until_state(&task, CrewTaskState::Working).await;
    assert_eq!(at_work.stop, None);
    whole.stop().await;
}
