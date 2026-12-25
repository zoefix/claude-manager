//! Three accounts' Codex whose usage runs out (`docs/crew.md`〈額度用完自動換帳號〉): a goal and what
//! had not started go on with the next account's by themselves only where the person turned that
//! on, and with none a second time.

use std::path::Path;
use std::time::Duration;

use cm_daemon::testing::GuestCodex;
use cm_model::InstanceId;
use cm_proto::{
    CreateAccountArchive, CrewGoal, CrewGoalState, CrewGoalWaitReason, CrewOutcome, CrewTaskState,
    NewCrewProject, OpenAccountArchive, OpenCrewGoal, TeamHandoverCause, TeamMemberRef,
    UpdateCrewProject, method,
};
use jiff::Timestamp;
use serde_json::json;
use tempfile::TempDir;

use crate::account_codex::is_resting;
use crate::codex_lead::{GOAL, Led, TAKEN_OVER, has_begun_a_conversation, taken_over, words_to};
use crate::common::{TestDaemon, backup, canonical, codex as accounts, ready_instance};
use crate::crew_chat::{filled, took, turn_end};
use crate::interruptions::{CONTINUE, end_rest};
use crate::support::{Whole, answer, call, commit, report, start};

/// What the pilot hears of a task that went to the next account, and of nothing else.
const WENT_ON: &str = "had not started, and";

/// Boss, Lucky and Extra, the last one's id beside it, somebody signed in to each one's Codex.
async fn three_accounts() -> (Whole, InstanceId) {
    let whole = Whole::start_with_codex().await;
    let extra = ready_instance(&whole.cli, "Extra").await.instance.id;
    whole.give_codex(extra, "extra@example.com").await;
    (whole, extra)
}

async fn turn_on(whole: &Whole, project: &str) {
    let change = UpdateCrewProject {
        project: project.into(),
        switch_codex_accounts: Some(true),
        ..UpdateCrewProject::default()
    };
    let changed = whole.cli.call::<method::CrewUpdateProject>(change).await;
    assert!(changed.unwrap().switch_codex_accounts);
}

/// Lucky's Codex and Extra's are the lead cards after Boss's.
async fn others_may_lead(whole: &Whole, project: &str, extra: InstanceId) {
    for (name, account) in [("駕駛員 2", whole.lucky), ("駕駛員 3", extra)] {
        let codex = json!({ "codex": account });
        whole.add_card(project, name, codex, true).await;
    }
}

fn later() -> Timestamp {
    Timestamp::from_second(Timestamp::now().as_second() + 3 * 3600).unwrap()
}

/// So much of its five hours is read as used now.
async fn used(whole: &Whole, account: InstanceId, percent: u8) {
    whole.guest(account).set_used(percent);
    let window = accounts::window(&whole.daemon).await;
    let target = accounts::target(account);
    window.call::<method::CodexRefresh>(target).await.unwrap();
}

/// There is more of it, and the person says to go on.
async fn has_more(whole: &Whole, account: InstanceId) {
    used(whole, account, 3).await;
    end_rest(whole, json!({ "codex": account })).await;
}

/// The goal while it waits for `worker` to have usage again.
async fn waits_for(whole: &Whole, project: &str, goal: &str, worker: &str) -> CrewGoal {
    let waits = whole
        .until_goal(project, goal, "waiting for a lead", |goal| {
            goal.state == CrewGoalState::Waiting && goal.waiting.is_some()
        })
        .await;
    let waiting = waits.waiting.as_ref().unwrap();
    assert_eq!(waiting.reason, CrewGoalWaitReason::Resting);
    assert_eq!(waiting.worker.as_ref().unwrap().name, worker);
    waits
}

/// The person opens the goal, all who wait look again whether they may go on, and what comes of
/// that has the time to.
async fn looked_again(whole: &Whole, goal: &str) {
    let open = OpenCrewGoal {
        goal: goal.into(),
        anew: false,
    };
    whole.cli.call::<method::CrewOpenGoal>(open).await.unwrap();
    // Nobody rests there: it only has everybody look.
    end_rest(whole, json!({ "helper": whole.lucky })).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
}

/// The news with `words` that the lead was given in `thread`, each of its turns being over as soon
/// as it began: some news waits for that.
async fn hears(lead: &GuestCodex, thread: &str, words: &str) -> String {
    loop {
        let mut given = lead.given(thread).into_iter();
        if let Some(news) = given.find(|given| given.contains(words)) {
            return news;
        }
        lead.turn("").await.ends();
    }
}

/// The guard of it all: a goal from the person's words to the work branch, while the Codex of its
/// member and then its own lead's are used up. Another account's could do either all along.
#[tokio::test(flavor = "multi_thread")]
async fn turned_off_a_whole_round_goes_on_with_no_other_accounts_codex() {
    let (whole, extra) = three_accounts().await;
    let mut led = Led::by_codex(&whole, GOAL).await;
    let (project, goal) = (led.project.clone(), led.goal.clone());
    assert!(!whole.project_now(&project).await.switch_codex_accounts);
    others_may_lead(&whole, &project, extra).await;
    for (name, account) in [("前端", whole.lucky), ("後端", extra)] {
        whole
            .add_member(&project, name, json!({ "codex": account }))
            .await;
    }
    let tasks = json!([{"title": "The page", "spec": "Write the page half.", "member": "前端"}]);
    let page = start(&mut led.tools, tasks).await.remove(0);
    let member = whole.guest(whole.lucky);
    let turn = member.turn("Write the page half.").await;
    let thread = turn.thread().to_owned();
    assert!(has_begun_a_conversation(&member));

    turn.uses_up(later());
    whole.until(&page, "resting", is_resting).await;
    let tasks = json!([{"title": "The form", "spec": "Write the form half.", "member": "前端"}]);
    let form = start(&mut led.tools, tasks).await.remove(0);
    whole.until(&form, "resting", is_resting).await;
    led.turn.uses_up(later());
    waits_for(&whole, &project, &goal, "Boss · Codex").await;
    looked_again(&whole, &goal).await;
    let waits = waits_for(&whole, &project, &goal, "Boss · Codex").await;
    assert_eq!(waits.session.as_deref(), Some(led.thread.as_str()));
    for task in [&page, &form] {
        assert!(is_resting(&whole.task(task).await));
    }
    assert!(!has_begun_a_conversation(&member));

    // Each goes on where it was once there is more.
    has_more(&whole, whole.boss).await;
    let turn = led.guest.turn("taken up again").await;
    assert_eq!(turn.thread(), led.thread);
    turn.ends();
    has_more(&whole, whole.lucky).await;
    let halves = [
        (&page, CONTINUE, "page.txt", "The page is blue"),
        (
            &form,
            "Write the form half.",
            "form.txt",
            "The form is short",
        ),
    ];
    for (task, words, file, done) in halves {
        let turn = member.turn(words).await;
        assert_eq!(turn.thread() == thread, task == &page);
        let at_work = whole
            .until(task, "in its conversation", |task| {
                task.state == CrewTaskState::Working && task.session.is_some()
            })
            .await;
        commit(Path::new(&at_work.worktree.unwrap()), file, "hello\n");
        let mut tools = whole.codex_tools(whole.lucky, turn.thread(), false).await;
        report(&mut tools, done).await;
        turn.ends();
        let done = whole.until_state(task, CrewTaskState::Done).await;
        assert_eq!(done.outcome, Some(CrewOutcome::Succeeded));
        assert_eq!(done.member_name, "前端");
        assert_eq!(done.worker, TeamMemberRef::Codex(whole.lucky));
    }
    hears(&led.guest, &led.thread, "The page is blue").await;
    let mut tools = whole.codex_tools(whole.boss, &led.thread, true).await;
    let merged = call(&mut tools, "merge", json!({ "tasks": [page, form] })).await;
    for result in merged["results"].as_array().unwrap() {
        assert_eq!(result["result"], "merged", "{merged}");
    }
    let landed = call(&mut tools, "land", json!({})).await;
    assert_eq!(landed["landing"]["state"], "landed", "{landed}");

    let now = whole.goal_now(&project, &goal).await;
    assert_eq!(now.lead_changes, []);
    assert_eq!(now.lead.unwrap().worker, TeamMemberRef::Codex(whole.boss));
    assert!(!has_begun_a_conversation(&whole.guest(extra)));
    let told = led.guest.given(&led.thread).join("\n");
    assert!(!told.contains(WENT_ON), "{told}");
    whole.stop().await;
}

/// Before the account's Claude, which stands nearer in the lineup.
#[tokio::test(flavor = "multi_thread")]
async fn turned_on_a_goal_goes_on_with_the_next_codex_from_the_handover_page() {
    let whole = Whole::start_with_codex().await;
    let mut led = Led::by_codex(&whole, GOAL).await;
    let project = led.project.clone();
    let (claude, codex) = (
        json!({ "account": whole.lucky }),
        json!({ "codex": whole.lucky }),
    );
    for (name, worker) in [("駕駛員 2", claude.clone()), ("駕駛員 3", codex)] {
        whole.add_card(&project, name, worker, true).await;
    }
    whole.add_member(&project, "後端", claude).await;
    turn_on(&whole, &project).await;

    used(&whole, whole.boss, 93).await;
    led.turn.ends();
    let asked = "93% of its 5-hour usage, so the pilot card 駕駛員 3 takes this goal over";
    let turn = led.guest.turn(asked).await;
    turn.says("The form is half done; its tests are next.");
    turn.ends();
    let next = TeamMemberRef::Codex(whole.lucky);
    let moved = taken_over(&whole, &project, &led.goal, next.clone()).await;
    let [change] = moved.lead_changes.as_slice() else {
        panic!("it moved once: {:?}", moved.lead_changes);
    };
    assert_eq!(change.from.as_ref().unwrap().name, "Boss · Codex");
    assert_eq!(change.to.name, "Lucky · Codex");
    assert_eq!(change.cause, Some(TeamHandoverCause::NearlyFull));
    let late = led.tools.call("members", json!({})).await.and_then(answer);
    assert!(late.is_err(), "the goal is another's: {late:?}");

    // It knows how far the goal is, and leads it to the work branch.
    let said = words_to(led.goal.clone(), "How far is it?");
    whole.cli.call::<method::CrewSendGoal>(said).await.unwrap();
    let guest = whole.guest(whole.lucky);
    let turn = guest.turn("How far is it?").await;
    let thread = turn.thread().to_owned();
    assert_ne!(thread, led.thread);
    let brief = guest.given(&thread).join("\n");
    for words in [
        TAKEN_OVER,
        "Goal: Fix the login page",
        "its tests are next.",
    ] {
        assert!(brief.contains(words), "{brief}");
    }
    let mut tools = whole.codex_tools(whole.lucky, &thread, true).await;
    let tasks =
        json!([{"title": "The server", "spec": "Write the server half.", "member": "後端"}]);
    let task = start(&mut tools, tasks).await.remove(0);
    turn.ends();
    let member = whole.member(&task, "Write the server half.").await;
    member.lines(took("m1", &filled(&member).remove(0)));
    let at_work = whole
        .until(&task, "at work", |task| task.session.is_some())
        .await;
    commit(
        Path::new(&at_work.worktree.unwrap()),
        "app.txt",
        "hello, server\n",
    );
    let mut member_tools = whole.member_tools(whole.lucky, &member).await;
    report(&mut member_tools, "The server answers").await;
    member.line(turn_end("m1"));
    hears(&guest, &thread, "The server answers").await;
    let merged = call(&mut tools, "merge", json!({ "tasks": [task] })).await;
    assert_eq!(merged["results"][0]["result"], "merged", "{merged}");
    let landed = call(&mut tools, "land", json!({})).await;
    assert_eq!(landed["landing"]["state"], "landed", "{landed}");
    let now = whole.goal_now(&project, &led.goal).await;
    assert_eq!(now.lead_changes.len(), 1);
    assert_eq!(now.lead.unwrap().worker, next);
    whole.stop().await;
}

/// One after the other: it stops at the third, and usage that comes back moves it nowhere but on
/// with that one.
#[tokio::test(flavor = "multi_thread")]
async fn turned_on_a_goal_waits_once_all_three_are_used_up_and_goes_back_to_none() {
    let (whole, extra) = three_accounts().await;
    let led = Led::by_codex(&whole, GOAL).await;
    let (project, goal) = (led.project.as_str(), led.goal.as_str());
    others_may_lead(&whole, project, extra).await;
    turn_on(&whole, project).await;

    let mut turn = led.turn;
    for next in [whole.lucky, extra] {
        turn.uses_up(later());
        let moved = taken_over(&whole, project, goal, TeamMemberRef::Codex(next)).await;
        let change = moved.lead_changes.last().unwrap();
        assert_eq!(change.cause, Some(TeamHandoverCause::FiveHourLimit));
        turn = whole.guest(next).turn(TAKEN_OVER).await;
        assert!(has_begun_a_conversation(&whole.guest(next)));
    }
    let last = turn.thread().to_owned();
    assert!(has_begun_a_conversation(&led.guest), "its first one");
    turn.uses_up(later());
    waits_for(&whole, project, goal, "Extra · Codex").await;

    for back in [whole.boss, whole.lucky] {
        has_more(&whole, back).await;
        looked_again(&whole, goal).await;
        waits_for(&whole, project, goal, "Extra · Codex").await;
        assert!(!has_begun_a_conversation(&whole.guest(back)));
    }
    has_more(&whole, extra).await;
    let turn = whole.guest(extra).turn("taken up again").await;
    assert_eq!(turn.thread(), last);
    let now = whole.goal_now(project, goal).await;
    let led_by: Vec<&str> = now
        .lead_changes
        .iter()
        .map(|change| change.to.name.as_str())
        .collect();
    assert_eq!(led_by, ["Lucky · Codex", "Extra · Codex"]);
    whole.stop().await;
}

/// Those it would go on with were used up before its own lead's was. It goes to neither once
/// there is more, nor after the daemon started again.
#[tokio::test(flavor = "multi_thread")]
async fn turned_on_a_goal_does_not_go_later_to_one_it_found_used_up() {
    let (whole, extra) = three_accounts().await;
    let led = Led::by_codex(&whole, GOAL).await;
    let (project, goal) = (led.project.as_str(), led.goal.as_str());
    others_may_lead(&whole, project, extra).await;
    turn_on(&whole, project).await;
    for other in [whole.lucky, extra] {
        used(&whole, other, 100).await;
    }
    led.turn.uses_up(later());
    waits_for(&whole, project, goal, "Boss · Codex").await;
    has_more(&whole, whole.lucky).await;
    looked_again(&whole, goal).await;
    waits_for(&whole, project, goal, "Boss · Codex").await;

    let all = [whole.boss, whole.lucky, extra];
    let before = all.map(|account| whole.guest(account));
    let whole = whole.restarted(|_| {}).await;
    let after: [GuestCodex; 3] = all.map(|account| whole.guest(account));
    for (before, after) in before.iter().zip(&after) {
        before.goes_on_as(after);
    }
    waits_for(&whole, project, goal, "Boss · Codex").await;
    looked_again(&whole, goal).await;
    let waits = waits_for(&whole, project, goal, "Boss · Codex").await;
    assert_eq!(waits.lead_changes, []);
    assert_eq!(waits.session.as_deref(), Some(led.thread.as_str()));
    for guest in before.iter().skip(1).chain(&after) {
        assert!(!has_begun_a_conversation(guest));
    }
    whole.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn turned_on_what_did_not_start_goes_to_the_next_codex_and_what_did_waits() {
    let (whole, extra) = three_accounts().await;
    let mut led = Led::by_codex(&whole, GOAL).await;
    let project = led.project.clone();
    for (name, account) in [("前端", whole.lucky), ("後端", extra)] {
        whole
            .add_member(&project, name, json!({ "codex": account }))
            .await;
    }
    turn_on(&whole, &project).await;
    let tasks = json!([
        {"title": "The page", "spec": "Write the page half.", "member": "前端"},
        {"title": "The form", "spec": "Write the form half.", "member": "前端"},
        {"title": "The tests", "spec": "Test them both.", "member": "前端"},
    ]);
    let ids = start(&mut led.tools, tasks).await;
    let [page, form, tests] = ids.as_slice() else {
        panic!("three tasks: {ids:?}");
    };
    let member = whole.guest(whole.lucky);
    let turn = member.turn("Write the page half.").await;
    member.turn("Write the form half.").await;
    let has_no_seat = |task: &cm_proto::CrewTask| task.wait.is_some() && task.started_at.is_none();
    whole.until(tests, "waiting for a seat", has_no_seat).await;

    turn.uses_up(later());
    let next = whole.guest(extra);
    let moved = next.turn("Test them both.").await;
    let at_work = whole
        .until(tests, "in its conversation", |task| {
            task.session.as_deref() == Some(moved.thread())
        })
        .await;
    assert_eq!(at_work.member_name, "後端");
    assert_eq!(at_work.worker_name, "Extra · Codex");
    let news = hears(&led.guest, &led.thread, WENT_ON).await;
    let line = format!(
        "“The tests” ({tests}) had not started, and Lucky · Codex (前端) is at its usage limit, \
         so it went to Extra · Codex (後端) by itself."
    );
    assert!(news.contains(&line), "{news}");
    whole.until(page, "resting", is_resting).await;
    looked_again(&whole, &led.goal).await;
    for (task, card) in [(page, "前端"), (form, "前端"), (tests, "後端")] {
        assert_eq!(whole.task(task).await.member_name, card);
    }

    // What had started goes on in its own conversation once there is more.
    has_more(&whole, whole.lucky).await;
    let again = member.turn(CONTINUE).await;
    assert_eq!(again.thread(), turn.thread());
    commit(
        Path::new(&at_work.worktree.unwrap()),
        "tests.txt",
        "they pass\n",
    );
    let mut tools = whole.codex_tools(extra, moved.thread(), false).await;
    report(&mut tools, "They pass").await;
    moved.ends();
    whole.until_state(tests, CrewTaskState::Done).await;
    let merged = call(&mut led.tools, "merge", json!({ "tasks": [tests] })).await;
    assert_eq!(merged["results"][0]["result"], "merged", "{merged}");
    whole.stop().await;
}

/// Whoever turned it on read on this computer what may come of it, and whoever uses another did
/// not: a backup of the settings does not hold it, nor does the copy of an account.
#[tokio::test(flavor = "multi_thread")]
async fn it_is_turned_off_on_another_computer_whatever_was_brought_there() {
    let whole = Whole::start().await;
    let project = whole.project().await.id;
    turn_on(&whole, &project).await;
    let files = TempDir::new().unwrap();
    let folder = canonical(files.path());

    let settings = folder.join("settings.cmbackup");
    backup::create(&whole.cli, &settings).await.unwrap();
    let held = backup::decrypt(&settings, backup::PASSWORD).to_string();
    for word in ["switchCodexAccounts", "Editor"] {
        assert!(!held.contains(word), "{word}: {held}");
    }
    let copy = OpenAccountArchive {
        path: backup::text(&folder.join("boss.cmaccount")),
        password: backup::password(backup::PASSWORD),
        operation: None,
    };
    let create = CreateAccountArchive {
        instance_id: whole.boss,
        path: copy.path.clone(),
        password: copy.password.clone(),
        overwrite: false,
        without_browser: false,
        without_codex_worktrees: false,
        operation: None,
    };
    let created = whole.cli.call::<method::AccountArchiveCreate>(create).await;
    created.unwrap();

    let there = TestDaemon::start().await;
    let client = there.client().await;
    backup::restore(&client, &settings).await.unwrap();
    let imported = client.call::<method::AccountArchiveImport>(copy).await;
    let brought = [whole.boss, imported.unwrap().id];
    let projects = client.call::<method::CrewProjects>(()).await.unwrap();
    assert_eq!(projects, []);
    for lead in brought {
        let new = NewCrewProject {
            name: Some("Editor".into()),
            folders: vec![whole.repo.to_str().unwrap().into()],
            lead: Some(lead),
            lead_provider: None,
        };
        let made = client.call::<method::CrewCreateProject>(new).await;
        assert!(!made.unwrap().switch_codex_accounts);
    }
    there.stop().await;
    whole.stop().await;
}
