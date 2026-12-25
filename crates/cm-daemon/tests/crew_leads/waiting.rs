//! Why a goal waits for a lead, and that it says so with whom and until when.

use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{
    CrewGoalState, CrewGoalWaitReason, CrewGoalWaitWhy, CrewGoalWaiting, CrewShortage,
    InstanceState,
};

use crate::common::{project_dir, share};
use crate::missing::{state_of, stop, waits};
use crate::support::{
    Crew, GOAL, LIMIT, OTHER, PERSONAL_CARD, Setup, WORK_CARD, answered, entered, failed,
    failed_end, filled, hello, settle,
};

/// Time enough to see a goal wait.
const LATER: Duration = Duration::from_millis(800);

fn alone() -> Setup {
    Setup {
        has_personal: false,
        ..Setup::default()
    }
}

async fn why(crew: &Crew, id: &str) -> CrewGoalWaiting {
    let goal = crew.until_waiting(id).await;
    assert!(goal.chat.is_none() && goal.host.is_none(), "{goal:?}");
    goal.waiting.unwrap()
}

/// The person stops the goal, which waits. Once they hear of it, it waits for them, and for
/// nothing else.
pub async fn stop_waiting(crew: &Crew) {
    assert_eq!(crew.goal(GOAL).state, CrewGoalState::Waiting);
    crew.leads.interrupt(GOAL).await;
    waits_for_the_person(crew);
}

pub fn waits_for_the_person(crew: &Crew) {
    let goal = crew.goal(GOAL);
    let stands = (goal.state, goal.waiting, goal.chat);
    assert_eq!(stands, (CrewGoalState::Waiting, None, None));
}

/// What both goals waited for is over: the one nobody stopped goes on, as [`GOAL`] would have.
pub async fn only_the_other_goes_on(crew: &Crew, account: InstanceId) {
    crew.leads.recheck();
    crew.until_on(OTHER, account).await;
    settle().await;
    waits_for_the_person(crew);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_without_a_lead_waits_for_one() {
    let crew = Crew::start(alone()).await;
    crew.core.remove_card(WORK_CARD);
    crew.start_goal(GOAL, "Fix the login page").await;
    assert_eq!(why(&crew, GOAL).await.reason, CrewGoalWaitReason::NoLead);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_limit_with_no_other_lead_waits_until_it_resets() {
    let crew = Crew::start(alone()).await;
    let (_, work) = crew.running(GOAL).await;
    work.lines(failed("t1", "Fix the login page", LIMIT));
    let waiting = why(&crew, GOAL).await;
    assert_eq!(waiting.reason, CrewGoalWaitReason::Resting);
    assert_eq!(waiting.worker.unwrap().name, "Work");
    assert!(waiting.until.is_some());
    assert!(work.is_closed());
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_that_ended_is_said_and_told_to_the_core() {
    let crew = Crew::start(alone()).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    work.line(failed_end("t1", "Invalid API key · Please run /login"));
    let waiting = why(&crew, GOAL).await;
    assert_eq!(waiting.reason, CrewGoalWaitReason::SignedOut);
    assert_eq!(waiting.worker.unwrap().name, "Work");
    assert_eq!(crew.core.observed(), [(crew.work, true)]);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_that_do_not_load_are_said_and_told_to_the_core() {
    let crew = Crew::start(alone()).await;
    crew.boot(crew.work).await;
    let goal = crew.start_goal(GOAL, "Fix the login page").await;
    let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
    work.claude_refused(
        "Your organization requires remote managed\n settings, which did not load.",
    );
    let waiting = why(&crew, GOAL).await;
    assert_eq!(waiting.reason, CrewGoalWaitReason::Unavailable);
    assert_eq!(waiting.worker.unwrap().name, "Work");
    assert_eq!(crew.core.observed(), [(crew.work, true)]);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_held_card_and_a_full_one_say_so_and_give_way_once_free() {
    let crew = Crew::start(Setup {
        seats: 1,
        ..alone()
    })
    .await;
    crew.core.edit_card(WORK_CARD, |card| card.is_held = true);
    crew.start_goal(GOAL, "Fix the login page").await;
    let waiting = why(&crew, GOAL).await;
    assert_eq!(waiting.reason, CrewGoalWaitReason::Held);
    crew.core.edit_card(WORK_CARD, |card| card.is_held = false);
    crew.leads.recheck();
    let goal = crew.until_on(GOAL, crew.work).await;
    let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
    work.lines(hello());
    entered(&work, "Fix the login page").await;
    work.lines(answered("t1", "Fix the login page", "On it."));
    crew.start_goal(OTHER, "Write the release notes").await;
    let waiting = why(&crew, OTHER).await;
    assert_eq!(waiting.reason, CrewGoalWaitReason::SeatsFull);
    assert_eq!(waiting.worker.unwrap().name, "Work");
    crew.leads.archive(GOAL);
    crew.until_on(OTHER, crew.work).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lead_is_not_given_a_folder_wider_than_the_project() {
    let crew = Crew::start(Setup {
        is_personal_shared: false,
        ..Setup::default()
    })
    .await;
    // The project is a folder inside the one shared with Work.
    let wide = crew.folder();
    let inner = format!("{wide}/app");
    std::fs::create_dir(&inner).unwrap();
    let cards = [crate::support::card(
        PERSONAL_CARD,
        "駕駛員 2",
        crew.personal,
        "Personal",
        2,
    )];
    crew.core.set_project(cards.to_vec(), vec![inner.clone()]);
    crew.core
        .add_goal(GOAL, crate::support::PROJECT, "Fix it", &inner);
    crew.leads.start(GOAL, "Fix it").await.unwrap();
    let waiting = why(&crew, GOAL).await;
    assert_eq!(waiting.reason, CrewGoalWaitReason::FolderNotShared);
    let wider = waiting.wider.unwrap();
    assert_eq!(
        (wider.path.as_str(), wider.account),
        (&*wide, crew.personal)
    );
    assert_eq!(wider.name, "Personal");
    let folders = || async {
        crew.cli
            .call::<cm_proto::method::FolderList>(())
            .await
            .unwrap()
    };
    let given = |folders: &[cm_proto::FolderView]| {
        folders
            .iter()
            .any(|folder| folder.path == wide && folder.instances.contains(&crew.personal))
    };
    assert!(!given(&folders().await));

    // Once the person gives it, the goal goes on.
    share(&crew.cli, crew.project.path(), crew.personal).await;
    crew.leads.recheck();
    crew.until_on(GOAL, crew.personal).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_the_project_no_longer_has_is_given_to_nobody() {
    let crew = Crew::start(Setup {
        is_personal_shared: false,
        ..Setup::default()
    })
    .await;
    let (_, work) = crew.running(GOAL).await;
    let other = project_dir();
    share(&crew.cli, other.path(), crew.work).await;
    let cards = [
        crate::support::card(WORK_CARD, "駕駛員", crew.work, "Work", 2),
        crate::support::card(PERSONAL_CARD, "駕駛員 2", crew.personal, "Personal", 2),
    ];
    crew.core
        .set_project(cards.to_vec(), vec!["/elsewhere".into()]);
    work.lines(failed("t1", "Fix the login page", LIMIT));
    let waiting = why(&crew, GOAL).await;
    // Work will be back; the detail of whoever comes first is said.
    assert_eq!(waiting.reason, CrewGoalWaitReason::Resting);
    crew.core.remove_card(WORK_CARD);
    crew.leads.recheck();
    let goal = crew
        .until(GOAL, "told why Personal cannot", |goal| {
            goal.waiting
                .as_ref()
                .is_some_and(|waiting| waiting.reason == CrewGoalWaitReason::FolderNotShared)
        })
        .await;
    let waiting = goal.waiting.unwrap();
    assert_eq!(waiting.worker.unwrap().name, "Personal");
    assert_eq!(waiting.why, Some(cm_proto::CrewGoalWaitWhy::NotTheProjects));
    assert!(waiting.detail.unwrap().contains("add it to the project"));
    let folders = crew
        .cli
        .call::<cm_proto::method::FolderList>(())
        .await
        .unwrap();
    let project = crew.folder();
    let folder = folders
        .iter()
        .find(|folder| folder.path == project)
        .unwrap();
    assert!(!folder.instances.contains(&crew.personal));
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lead_whose_claude_code_cannot_get_going_waits_until_opened_again() {
    let crew = Crew::start(Setup::default()).await;
    crew.boot(crew.work).await;
    let goal = crew.start_goal(GOAL, "Fix the login page").await;
    let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
    // The bridge is ready and `claude` started, but its plugin never says `hello`.
    let [ready, _] = cm_daemon::testing::ready_and_hello();
    work.line(ready);
    settle().await;
    assert_eq!(
        crew.goal(GOAL).state,
        CrewGoalState::Starting,
        "not running before its Claude Code got going"
    );
    work.claude_stuck();
    let waiting = why(&crew, GOAL).await;
    assert_eq!(waiting.reason, CrewGoalWaitReason::ClaudeNotReady);
    assert_eq!(waiting.why, Some(cm_proto::CrewGoalWaitWhy::TimedOut));
    assert_eq!(waiting.worker.unwrap().name, "Work");
    assert!(
        waiting
            .detail
            .unwrap()
            .contains("open the goal to try again")
    );
    assert_eq!(crew.goal(GOAL).lead, Some(crew.work), "it stays");
    assert!(work.is_closed());
    // Rechecks and news do not start it again to stall once more.
    crew.core.add_news(GOAL, 1, "[Crew] a task is done");
    crew.leads.news(GOAL);
    crew.leads.recheck();
    settle().await;
    assert_eq!(crew.goal(GOAL).state, CrewGoalState::Waiting);
    // Opening it does, and the first message that waited goes in.
    crew.leads.open(GOAL).await.unwrap();
    let chat = crew.goal(GOAL).chat.unwrap();
    assert_eq!(chat.instance, Crew::instance(crew.work));
    let again = crew.conversation(&chat).await;
    again.lines(hello());
    crew.until_running(GOAL).await;
    entered(&again, "Fix the login page").await;
    crew.stop().await;
}

/// Nothing is wrong with its Claude Code there, as with a member's, and nobody has to open the
/// goal.
#[tokio::test(flavor = "multi_thread")]
async fn a_lead_too_slow_in_a_busy_linux_is_started_again_by_itself() {
    let crew = Crew::start(Setup::default()).await;
    crew.boot(crew.work).await;
    crew.core.set_busy(crew.work, &[LATER; 2]);
    let mut goal = crew.start_goal(GOAL, "Fix the login page").await;
    for _ in 0..2 {
        let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
        assert_eq!(work.started_with()["readySeconds"], 300);
        work.claude_stuck();
        let waiting = why(&crew, GOAL).await;
        assert_eq!(waiting.reason, CrewGoalWaitReason::ClaudeNotReady);
        assert_eq!(waiting.why, Some(CrewGoalWaitWhy::TimedOut));
        assert!(waiting.until.is_some(), "it says when");
        let detail = waiting.detail.unwrap();
        assert!(
            detail.contains("within 300 seconds") && detail.contains("its Linux is busy"),
            "{detail}"
        );
        goal = crew
            .until(GOAL, "started again", |goal| goal.chat.is_some())
            .await;
        assert_eq!(goal.lead, Some(crew.work), "on the same lead");
    }
    // Busy for too long, someone should look.
    let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
    work.claude_stuck();
    let waiting = why(&crew, GOAL).await;
    assert_eq!(waiting.until, None);
    let detail = waiting.detail.unwrap();
    assert!(detail.contains("open the goal to try again"), "{detail}");
    tokio::time::sleep(LATER * 3 / 2).await;
    assert_eq!(crew.goal(GOAL).state, CrewGoalState::Waiting);

    // Opened, it has all its tries again, and what the person says does not wait for the next.
    crew.core.set_busy(crew.work, &[Duration::from_secs(600)]);
    crew.leads.open(GOAL).await.unwrap();
    let work = crew.conversation(&crew.goal(GOAL).chat.unwrap()).await;
    work.claude_stuck();
    assert!(why(&crew, GOAL).await.until.is_some());
    crew.core.set_busy(crew.work, &[]);
    crew.leads.say(GOAL, "k1", "And the tests").await.unwrap();
    let goal = crew
        .until(GOAL, "started again", |goal| goal.chat.is_some())
        .await;
    let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
    assert_eq!(work.started_with()["readySeconds"], 90);
    work.lines(hello());
    crew.until_running(GOAL).await;
    entered(&work, "Fix the login page").await;
    crew.stop().await;
}

/// Without its tools it could lead nobody. Another lead would have them no sooner, and what
/// the person said waits for this one.
#[tokio::test(flavor = "multi_thread")]
async fn a_lead_whose_tools_are_not_ready_is_started_again_with_all_it_was_told() {
    let crew = Crew::start(Setup::default()).await;
    crew.boot(crew.work).await;
    crew.core.set_busy(crew.work, &[LATER; 2]);
    let mut goal = crew.start_goal(GOAL, "Fix the login page").await;
    for tries in 0..2 {
        let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
        work.tools_late();
        let waiting = why(&crew, GOAL).await;
        assert_eq!(waiting.reason, CrewGoalWaitReason::ClaudeNotReady);
        assert_eq!(waiting.why, Some(CrewGoalWaitWhy::TimedOut));
        assert!(waiting.until.is_some(), "it says when");
        let detail = waiting.detail.unwrap();
        assert!(detail.contains("its tools did not get ready"), "{detail}");
        assert!(detail.contains("tried again by itself"), "{detail}");
        if tries == 1 {
            crew.leads.say(GOAL, "k1", "And the tests").await.unwrap();
        }
        goal = crew
            .until(GOAL, "started again", |goal| goal.chat.is_some())
            .await;
        assert_eq!(goal.lead, Some(crew.work), "on the same lead");
    }
    let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
    work.lines(hello());
    crew.until_running(GOAL).await;
    let told = entered(&work, "Fix the login page").await;
    assert!(told.contains("And the tests"), "{told}");
    crew.stop().await;
}

/// One that ran and was only started again goes on in its conversation.
#[tokio::test(flavor = "multi_thread")]
async fn a_lead_started_again_without_its_tools_goes_on_in_its_conversation() {
    let crew = Crew::start(Setup::default()).await;
    crew.boot(crew.work).await;
    let (goal, work) = crew.running(GOAL).await;
    work.lines(answered("t1", "Fix the login page", "Done."));
    let session = goal.chat.unwrap().session;
    crew.record(&session);
    crew.core.set_busy(crew.work, &[LATER]);
    work.tools_late();
    assert!(why(&crew, GOAL).await.until.is_some());
    let goal = crew
        .until(GOAL, "started again", |goal| goal.chat.is_some())
        .await;
    assert_eq!(goal.lead, Some(crew.work), "on the same lead");
    let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
    let with = work.started_with();
    assert_eq!(
        (&with["session"], &with["isResumed"]),
        (&session.into(), &true.into())
    );
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lead_slowed_as_it_started_is_started_again_though_its_linux_is_free_by_then() {
    let crew = Crew::start(Setup::default()).await;
    crew.boot(crew.work).await;
    crew.core.set_busy(crew.work, &[LATER; 2]);
    let goal = crew.start_goal(GOAL, "Fix the login page").await;
    let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
    assert_eq!(work.started_with()["readySeconds"], 300);
    crew.core.no_longer_busy(crew.work);
    work.claude_stuck();
    assert!(why(&crew, GOAL).await.until.is_some());
    let goal = crew
        .until(GOAL, "started again", |goal| goal.chat.is_some())
        .await;
    // With nothing to slow it, what is wrong is its own.
    let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
    assert_eq!(work.started_with()["readySeconds"], 90);
    work.claude_stuck();
    assert_eq!(why(&crew, GOAL).await.until, None);
    crew.stop().await;
}

/// From a phone or by a plugin: the app shows no stop for a goal that waits.
#[tokio::test(flavor = "multi_thread")]
async fn a_lead_the_person_stopped_meanwhile_is_not_started_again_by_itself() {
    let crew = Crew::start(Setup::default()).await;
    crew.boot(crew.work).await;
    crew.core.set_busy(crew.work, &[LATER; 3]);
    let goal = crew.start_goal(GOAL, "Fix the login page").await;
    let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
    work.claude_stuck();
    assert!(why(&crew, GOAL).await.until.is_some());
    crew.leads.interrupt(GOAL).await;
    // Whoever stopped it hears so once the goal says it.
    let waiting = crew.goal(GOAL).waiting.unwrap();
    assert_eq!(waiting.reason, CrewGoalWaitReason::ClaudeNotReady);
    assert_eq!(waiting.until, None);
    let detail = waiting.detail.unwrap();
    assert!(detail.contains("open the goal to try again"), "{detail}");
    tokio::time::sleep(LATER * 3 / 2).await;
    assert_eq!(crew.goal(GOAL).state, CrewGoalState::Waiting);

    // Nor is one stopped while it starts, which waits for them alone.
    crew.leads.open(GOAL).await.unwrap();
    let work = crew.conversation(&crew.goal(GOAL).chat.unwrap()).await;
    crew.leads.interrupt(GOAL).await;
    waits_for_the_person(&crew);
    assert!(work.is_closed());
    tokio::time::sleep(LATER * 3 / 2).await;
    waits_for_the_person(&crew);

    // Opened again, it is tried by itself as before.
    crew.leads.open(GOAL).await.unwrap();
    let work = crew.conversation(&crew.goal(GOAL).chat.unwrap()).await;
    work.claude_stuck();
    assert!(why(&crew, GOAL).await.until.is_some());
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_goal_stopped_while_its_leads_rest_waits_for_the_person() {
    let crew = Crew::start(Setup::default()).await;
    let hold = |is_held| {
        crew.core
            .edit_card(PERSONAL_CARD, |card| card.is_held = is_held);
    };
    hold(true);
    let (goal, work) = crew.mid_turn(GOAL).await;
    crew.record(goal.session.as_deref().unwrap());
    work.line(failed_end("t1", LIMIT));
    assert_eq!(why(&crew, GOAL).await.reason, CrewGoalWaitReason::Resting);
    crew.start_goal(OTHER, "Write the release notes").await;
    assert_eq!(why(&crew, OTHER).await.reason, CrewGoalWaitReason::Resting);
    stop_waiting(&crew).await;

    hold(false);
    only_the_other_goes_on(&crew, crew.personal).await;
    crew.core
        .add_news(GOAL, 41, "[Crew] Fix the redirect: done");
    crew.leads.news(GOAL);
    crew.until(GOAL, "saying that news waits", |goal| goal.news_waits)
        .await;
    waits_for_the_person(&crew);

    // Opened, it goes on from where the limit cut it short.
    crew.leads.open(GOAL).await.unwrap();
    let moved = crew.until_on(GOAL, crew.personal).await;
    let personal = crew.conversation(moved.chat.as_ref().unwrap()).await;
    personal.lines(hello());
    let words = entered(&personal, "[Pilot handed over from 駕駛員 to 駕駛員 2").await;
    assert!(words.contains("Continue where you left off."), "{words}");
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_goal_stopped_while_it_waits_for_memory_waits_for_the_person() {
    let crew = Crew::start(Setup::default()).await;
    crew.core.set_short(Some(CrewShortage::Computer));
    for goal in [GOAL, OTHER] {
        crew.start_goal(goal, "Fix the login page").await;
        assert_eq!(why(&crew, goal).await.reason, CrewGoalWaitReason::Memory);
    }
    stop_waiting(&crew).await;

    crew.core.set_short(None);
    only_the_other_goes_on(&crew, crew.work).await;

    // So does something they start in it.
    crew.leads.acted(GOAL);
    let goal = crew.until_on(GOAL, crew.work).await;
    let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
    work.lines(hello());
    entered(&work, "Fix the login page").await;
    crew.stop().await;
}

/// Its Claude Code got going no further, so it began on nothing.
#[tokio::test(flavor = "multi_thread")]
async fn a_goal_stopped_while_its_lead_starts_waits_for_the_person() {
    let crew = Crew::start(Setup::default()).await;
    let goal = crew.start_goal(GOAL, "Fix the login page").await;
    let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
    assert_eq!(crew.goal(GOAL).state, CrewGoalState::Starting);
    crew.leads.interrupt(GOAL).await;
    waits_for_the_person(&crew);
    assert!(work.is_closed(), "nobody is there to begin");
    crew.leads.recheck();
    settle().await;
    waits_for_the_person(&crew);

    // Both what they began it with and what they say now go in, each once.
    crew.leads.say(GOAL, "k1", "And the footer.").await.unwrap();
    let goal = crew.until_on(GOAL, crew.work).await;
    let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
    work.lines(hello());
    let first = entered(&work, "Fix the login page").await;
    if !first.contains("And the footer.") {
        work.lines(answered("t1", &first, "On it."));
        entered(&work, "And the footer.").await;
    }
    settle().await;
    for words in ["Fix the login page", "And the footer."] {
        let times: usize = filled(&work)
            .iter()
            .map(|filled| filled.matches(words).count())
            .sum();
        assert_eq!(times, 1, "{words}: {:?}", filled(&work));
    }
    crew.stop().await;
}

/// Perhaps for all it had to do.
#[tokio::test(flavor = "multi_thread")]
async fn an_account_stopped_meanwhile_is_not_started_again_for_it() {
    let crew = Crew::start(Setup::default()).await;
    crew.boot(crew.work).await;
    crew.core.set_busy(crew.work, &[LATER; 3]);
    let goal = crew.start_goal(GOAL, "Fix the login page").await;
    let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
    work.claude_stuck();
    assert!(why(&crew, GOAL).await.until.is_some());
    stop(&crew, crew.work).await;
    let waiting = waits(&crew, CrewGoalWaitWhy::RecordsAccountStopped).await;
    assert_eq!(waiting.until, None);
    let detail = waiting.detail.unwrap();
    assert!(detail.contains("opening the goal starts it"), "{detail}");
    tokio::time::sleep(LATER * 3 / 2).await;
    assert_eq!(crew.goal(GOAL).state, CrewGoalState::Waiting);
    assert_eq!(state_of(&crew, crew.work).await, InstanceState::Stopped);
    // Unless the person opens the goal.
    crew.leads.open(GOAL).await.unwrap();
    crew.conversation(&crew.goal(GOAL).chat.unwrap()).await;
    crew.stop().await;
}

/// Such as to give it more processors.
#[tokio::test(flavor = "multi_thread")]
async fn a_lead_whose_account_was_restarted_meanwhile_is_started_again_by_itself() {
    let crew = Crew::start(Setup::default()).await;
    crew.boot(crew.work).await;
    // Long after this test.
    crew.core.set_busy(crew.work, &[Duration::from_secs(600)]);
    let mut goal = crew.start_goal(GOAL, "Fix the login page").await;
    for _ in 0..2 {
        let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
        work.claude_stuck();
        assert!(
            why(&crew, GOAL).await.until.is_some(),
            "with all its tries each time"
        );
        stop(&crew, crew.work).await;
        waits(&crew, CrewGoalWaitWhy::RecordsAccountStopped).await;
        crew.boot(crew.work).await;
        goal = crew
            .until(GOAL, "started again", |goal| goal.chat.is_some())
            .await;
        assert_eq!(goal.lead, Some(crew.work), "on the same lead");
    }
    let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
    work.lines(hello());
    crew.until_running(GOAL).await;
    entered(&work, "Fix the login page").await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_goal_stopped_as_well_as_its_account_waits_for_the_person() {
    let crew = Crew::start(Setup::default()).await;
    crew.boot(crew.work).await;
    crew.core.set_busy(crew.work, &[Duration::from_secs(600)]);
    let goal = crew.start_goal(GOAL, "Fix the login page").await;
    let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
    work.claude_stuck();
    assert!(why(&crew, GOAL).await.until.is_some());
    stop(&crew, crew.work).await;
    waits(&crew, CrewGoalWaitWhy::RecordsAccountStopped).await;
    crew.leads.interrupt(GOAL).await;
    let waiting = crew.goal(GOAL).waiting.unwrap();
    assert_eq!(waiting.why, Some(CrewGoalWaitWhy::TimedOut));
    crew.boot(crew.work).await;
    settle().await;
    assert_eq!(crew.goal(GOAL).state, CrewGoalState::Waiting);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_claude_code_that_ends_before_it_got_going_gives_way_to_the_next_lead() {
    let crew = Crew::start(Setup::default()).await;
    crew.boot(crew.work).await;
    let goal = crew.start_goal(GOAL, "Fix the login page").await;
    let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
    work.ended();
    let moved = crew.until_on(GOAL, crew.personal).await;
    let personal = crew.conversation(moved.chat.as_ref().unwrap()).await;
    personal.lines(hello());
    entered(&personal, "Fix the login page").await;
    crew.stop().await;
}

/// The program of a run that ended in a turn, its account still up: the goal waits idle on the
/// same lead.
#[tokio::test(flavor = "multi_thread")]
async fn a_claude_code_that_ends_during_a_turn_leaves_the_goal_on_its_lead() {
    let crew = Crew::start(Setup::default()).await;
    crew.boot(crew.work).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    work.ended();
    let idle = crew.until_idle(GOAL).await;
    assert_eq!(idle.lead, Some(crew.work));
    assert!(idle.lead_changes.is_empty());
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_trust_prompt_that_cannot_be_answered_waits_for_the_person() {
    let crew = Crew::start(Setup::default()).await;
    let goal = crew.start_goal(GOAL, "Fix the login page").await;
    let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
    work.stuck_on_trust();
    let waiting = why(&crew, GOAL).await;
    assert_eq!(waiting.reason, CrewGoalWaitReason::ClaudeNotReady);
    assert_eq!(waiting.why, Some(cm_proto::CrewGoalWaitWhy::TrustPrompt));
    let detail = waiting.detail.unwrap();
    assert!(detail.contains("trust the goal's folder"), "{detail}");
    // Closed by the person meanwhile, it is taken up no more.
    crew.core.edit_goal(GOAL, |goal| goal.is_archived = true);
    crew.leads.archive(GOAL);
    crew.until_idle(GOAL).await;
    assert!(crew.goal(GOAL).waiting.is_none());
    crew.stop().await;
}

/// What holds its Claude Code in the terminal before it begins is no turn of it: the goal closes at
/// once, as it does while its lead starts, and waits for no end of a turn.
#[tokio::test(flavor = "multi_thread")]
async fn a_lead_held_in_its_terminal_as_it_starts_is_in_no_turn() {
    let crew = Crew::start(Setup::default()).await;
    crew.boot(crew.work).await;
    let goal = crew.start_goal(GOAL, "Fix the login page").await;
    let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
    let [ready, _] = cm_daemon::testing::ready_and_hello();
    work.line(ready);
    work.stays_in_terminal();
    settle().await;
    assert_eq!(crew.goal(GOAL).state, CrewGoalState::Starting);
    assert!(!work.is_closed(), "the person may still answer there");
    crew.core.edit_goal(GOAL, |goal| goal.is_archived = true);
    crew.leads.archive(GOAL);
    crew.until_idle(GOAL).await;
    crew.stop().await;
}

/// A goal another goal's lead opened begins with that lead's brief: none of it is shown as the
/// person's words while the goal waits.
#[tokio::test(flavor = "multi_thread")]
async fn a_brief_another_lead_wrote_is_not_shown_as_the_persons_while_it_waits() {
    let crew = Crew::start(alone()).await;
    crew.core.edit_card(WORK_CARD, |card| card.is_held = true);
    let brief = "[Pilot of goal “Login” (oabc12) opened this goal; its brief to you is below, \
                 that pilot's words and not the user's. The user was told and may rename or \
                 archive it.]\n<brief 0a1b2c3d4e5f>\nMake the sign-up form.\n</brief 0a1b2c3d4e5f>";
    crew.start_goal(GOAL, brief).await;
    crew.leads.say(GOAL, "k1", "And docs").await.unwrap();
    crew.until(GOAL, "showing the person's alone", |goal| {
        let keys = goal
            .waiting_messages
            .iter()
            .map(|message| message.key.as_str());
        keys.collect::<Vec<_>>() == ["k1"]
    })
    .await;
    crew.stop().await;
}
