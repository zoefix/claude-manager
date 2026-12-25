//! A lead whose program breaks off in the middle of a turn and is begun again by itself: the
//! conversation says nothing of what became of the turn, and nobody may be there to ask. The lead
//! goes on with it once it is back, or once it is started again where that fails, and is told so
//! once. A turn that ended before, or that the person stopped, is left alone.

use std::time::Duration;

use cm_daemon::testing::ScriptedConversation;
use cm_model::Provider;

use crate::again::{CONTINUE, DONE, GOES_ON, next_lead_waits, times};
use crate::common::eventually;
use crate::late_tools::{led_by, started_again};
use crate::support::{Crew, GOAL, answered, entered, hello, settle, took, turn_end};

const SOON: Duration = Duration::from_millis(50);
/// Time enough to see a goal wait.
const LATER: Duration = Duration::from_millis(800);

/// A goal whose lead is in the turn that news of a task began.
async fn woken(provider: Provider) -> (Crew, ScriptedConversation) {
    let crew = led_by(provider).await;
    crew.leads.time_again([SOON; 3]);
    let (goal, work) = crew.answered(GOAL).await;
    eventually(|| async { crew.core.answered() == [GOAL] }).await;
    settle().await;
    crew.record(goal.session.as_deref().unwrap());
    crew.core.add_news(GOAL, 41, DONE);
    crew.leads.news(GOAL);
    let update = entered(&work, DONE).await;
    work.lines(took("t2", &update));
    settle().await;
    (crew, work)
}

/// Back again, `work` is told nothing: the goal goes idle.
async fn is_told_nothing(crew: Crew, work: &ScriptedConversation) {
    work.lines(hello());
    crew.until_idle(GOAL).await;
    settle().await;
    assert_eq!(times(work), 0);
    crew.stop().await;
}

/// `work` is told to go on, and does; once is enough.
async fn goes_on(crew: &Crew, work: &ScriptedConversation) {
    assert_eq!(entered(work, CONTINUE).await.trim_end(), GOES_ON);
    work.lines(answered("t3", GOES_ON, "Done."));
    settle().await;
    assert_eq!(times(work), 1);
    let now = crew.goal(GOAL);
    assert_eq!(now.lead, Some(crew.work));
    assert!(now.lead_changes.is_empty(), "{:?}", now.lead_changes);
}

/// However often it breaks off before it is back.
async fn goes_on_once_back(provider: Provider) {
    let (crew, work) = woken(provider).await;
    let before = crew.goal(GOAL);
    for _ in 0..2 {
        work.broke_off();
        settle().await;
    }
    assert_eq!(times(&work), 0, "nobody is there to be told");
    work.lines(hello());
    goes_on(&crew, &work).await;
    assert_eq!(crew.goal(GOAL).chat, before.chat, "the same conversation");
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_claude_goes_on_with_its_turn_once_it_is_back() {
    goes_on_once_back(Provider::Claude).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_codex_goes_on_with_its_turn_once_it_is_back() {
    goes_on_once_back(Provider::Codex).await;
}

/// Begun again, it was kept waiting for its tools until it was given up.
async fn goes_on_once_it_has_its_tools(provider: Provider) {
    let (crew, work) = woken(provider).await;
    crew.core.set_busy(crew.work, &[LATER]);
    work.broke_off();
    settle().await;
    let again = started_again(&crew, &work).await;
    again.lines(hello());
    goes_on(&crew, &again).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_claude_that_got_no_tools_after_it_broke_off_goes_on_later() {
    goes_on_once_it_has_its_tools(Provider::Claude).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_codex_that_got_no_tools_after_it_broke_off_goes_on_later() {
    goes_on_once_it_has_its_tools(Provider::Codex).await;
}

/// Nothing else would ever say so: the goal waits as after a first start that got nowhere.
#[tokio::test(flavor = "multi_thread")]
async fn one_that_does_not_get_going_again_goes_on_once_it_is_started_anew() {
    let (crew, work) = woken(Provider::Claude).await;
    crew.core.set_busy(crew.work, &[LATER]);
    work.broke_off();
    settle().await;
    work.claude_stuck();
    let waiting = crew.until_waiting(GOAL).await.waiting.unwrap();
    assert!(waiting.until.is_some(), "it says when: {waiting:?}");
    let goal = crew
        .until(GOAL, "started again", |goal| goal.chat.is_some())
        .await;
    let again = crew.conversation(goal.chat.as_ref().unwrap()).await;
    again.lines(hello());
    goes_on(&crew, &again).await;
    crew.stop().await;
}

/// Closed by the person during the turn, the goal waits for no start.
#[tokio::test(flavor = "multi_thread")]
async fn a_goal_closed_meanwhile_is_not_started_again() {
    let (crew, work) = woken(Provider::Claude).await;
    crew.core.edit_goal(GOAL, |goal| goal.is_archived = true);
    crew.leads.archive(GOAL);
    settle().await;
    assert!(!work.is_closed(), "the turn under way ends first");
    work.broke_off();
    work.claude_stuck();
    crew.until_idle(GOAL).await;
    assert!(crew.goal(GOAL).waiting.is_none());
    crew.stop().await;
}

/// The person hears of it as of any turn on their words.
#[tokio::test(flavor = "multi_thread")]
async fn the_turn_that_goes_on_answers_the_person() {
    let crew = led_by(Provider::Claude).await;
    crew.leads.time_again([SOON; 3]);
    let (_, work) = crew.mid_turn(GOAL).await;
    work.broke_off();
    settle().await;
    work.lines(hello());
    entered(&work, CONTINUE).await;
    assert!(crew.core.answered().is_empty(), "not answered yet");
    work.lines(answered("t2", GOES_ON, "Done."));
    eventually(|| async { crew.core.answered() == [GOAL] }).await;
    crew.stop().await;
}

/// Its end and the break may be heard of at once.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_that_ended_as_its_program_broke_off_is_over() {
    for provider in [Provider::Claude, Provider::Codex] {
        let (crew, work) = woken(provider).await;
        work.line(turn_end("t2"));
        work.broke_off();
        settle().await;
        is_told_nothing(crew, &work).await;
    }
}

/// They opened the goal since, before its program was back.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_the_person_stopped_meanwhile_is_left_alone() {
    for provider in [Provider::Claude, Provider::Codex] {
        let (crew, work) = woken(provider).await;
        work.broke_off();
        settle().await;
        crew.leads.interrupt(GOAL).await;
        crew.leads.open(GOAL).await.unwrap();
        is_told_nothing(crew, &work).await;
    }
}

/// The person closed it during its turn, or its account stopped: nothing breaks off there.
#[tokio::test(flavor = "multi_thread")]
async fn one_that_ended_is_told_nothing_once_it_is_opened_again() {
    for is_account in [false, true] {
        let (crew, work) = woken(Provider::Claude).await;
        if is_account {
            work.account_stopping();
        } else {
            work.ended();
        }
        crew.until_idle(GOAL).await;
        crew.leads.open(GOAL).await.unwrap();
        next_lead_waits(&crew, crew.work).await;
        crew.stop().await;
    }
}
