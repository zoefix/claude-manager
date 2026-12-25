//! A lead whose tools do not get ready in time while a turn is under way, as its program is
//! started again in a busy Linux: the goal waits, and nobody may be there to say that the turn
//! went with it. Whoever leads the goal next goes on with that turn, unless the person stopped it.

use std::time::Duration;

use cm_daemon::testing::ScriptedConversation;
use cm_model::Provider;
use cm_proto::{CrewGoalWaitReason, CrewShortage};

use crate::again::{
    ASKED, CONTINUE, GOES_ON, count, next_lead, next_lead_waits, times, told_again,
};
use crate::common::eventually;
use crate::support::{Crew, GOAL, Setup, WORK_CARD, answered, entered, hello, settle, took};

/// Time enough to see a goal wait.
const LATER: Duration = Duration::from_millis(800);

pub async fn led_by(provider: Provider) -> Crew {
    let crew = Crew::start(Setup {
        provider,
        ..Setup::default()
    })
    .await;
    crew.boot(crew.work).await;
    crew
}

/// The goal's lead on Work once it was started again, the tools of `work` having been late.
pub async fn started_again(crew: &Crew, work: &ScriptedConversation) -> ScriptedConversation {
    work.tools_late();
    let waiting = crew.until_waiting(GOAL).await.waiting.unwrap();
    assert!(waiting.until.is_some(), "it says when: {waiting:?}");
    let goal = crew
        .until(GOAL, "started again", |goal| goal.chat.is_some())
        .await;
    let again = crew.conversation(goal.chat.as_ref().unwrap()).await;
    assert_eq!(again.started_with()["isResumed"], true);
    again
}

/// It is told so once, however often it is started until it has its tools, and what it says then
/// answers the person.
async fn goes_on_with_its_turn(provider: Provider) {
    let crew = led_by(provider).await;
    let (goal, work) = crew.mid_turn(GOAL).await;
    crew.record(goal.session.as_deref().unwrap());
    crew.core.set_busy(crew.work, &[LATER; 2]);
    let again = started_again(&crew, &work).await;
    let last = started_again(&crew, &again).await;
    last.lines(hello());
    crew.until_running(GOAL).await;
    assert_eq!(entered(&last, CONTINUE).await.trim_end(), GOES_ON);
    last.lines(answered("t2", GOES_ON, "Done."));
    eventually(|| async { crew.core.answered() == [GOAL] }).await;
    settle().await;
    assert_eq!(times(&last), 1);
    let now = crew.goal(GOAL);
    assert_eq!(now.session, goal.session, "in the same conversation");
    assert_eq!((now.lead, now.lead_provider), (Some(crew.work), provider));
    assert!(now.lead_changes.is_empty(), "{:?}", now.lead_changes);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_claude_goes_on_with_the_turn_it_was_in() {
    goes_on_with_its_turn(Provider::Claude).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_codex_goes_on_with_the_turn_it_was_in() {
    goes_on_with_its_turn(Provider::Codex).await;
}

/// One that was in none has nothing to go on with: no usage goes into asking it to.
#[tokio::test(flavor = "multi_thread")]
async fn a_lead_that_was_in_no_turn_is_told_nothing() {
    let crew = led_by(Provider::Claude).await;
    let (goal, work) = crew.answered(GOAL).await;
    settle().await;
    crew.record(goal.session.as_deref().unwrap());
    crew.core.set_busy(crew.work, &[LATER]);
    started_again(&crew, &work).await;
    next_lead_waits(&crew, crew.work).await;
    crew.stop().await;
}

/// The person stops the goal while nothing runs it, from a phone or by a plugin. Opened again, its
/// lead begins no turn.
async fn stopped_then_opened(crew: Crew) {
    crew.leads.interrupt(GOAL).await;
    crew.leads.open(GOAL).await.unwrap();
    next_lead_waits(&crew, crew.work).await;
    crew.stop().await;
}

/// A lead of Work in a turn; `busy`: how long the goal waits by itself each time.
async fn in_a_turn(busy: &[Duration]) -> (Crew, ScriptedConversation) {
    let crew = led_by(Provider::Claude).await;
    let (goal, work) = crew.mid_turn(GOAL).await;
    crew.record(goal.session.as_deref().unwrap());
    crew.core.set_busy(crew.work, busy);
    (crew, work)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_the_person_stopped_since_is_not_gone_on_with() {
    let (crew, work) = in_a_turn(&[Duration::from_secs(600)]).await;
    work.tools_late();
    crew.until_waiting(GOAL).await;
    stopped_then_opened(crew).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nor_is_one_stopped_while_the_goal_only_waits_to_be_opened() {
    for is_restarted in [false, true] {
        let (mut crew, work) = in_a_turn(&[]).await;
        work.tools_late();
        let waiting = crew.until_waiting(GOAL).await.waiting.unwrap();
        assert_eq!(waiting.until, None, "until someone opens it");
        if is_restarted {
            crew.leads.interrupt(GOAL).await;
            crew = crew.restarted().await;
        }
        stopped_then_opened(crew).await;
    }
}

/// What was to have it go on waited to go in by then.
#[tokio::test(flavor = "multi_thread")]
async fn nor_is_one_stopped_after_its_lead_was_started_again() {
    for is_late in [false, true] {
        let (crew, work) = in_a_turn(&[LATER]).await;
        let again = started_again(&crew, &work).await;
        if is_late {
            again.tools_late();
            crew.until_waiting(GOAL).await;
        }
        stopped_then_opened(crew).await;
    }
}

/// The person opens the goal, and stops it as it waits for memory with nobody to lead it.
async fn stopped_short_of_memory(crew: Crew) {
    crew.core.set_short(Some(CrewShortage::Computer));
    crew.leads.open(GOAL).await.unwrap();
    crew.until(GOAL, "waiting for memory", |goal| {
        let waiting = goal.waiting.as_ref();
        waiting.is_some_and(|waiting| waiting.reason == CrewGoalWaitReason::Memory)
    })
    .await;
    crew.leads.interrupt(GOAL).await;
    crew.core.set_short(None);
    crew.leads.open(GOAL).await.unwrap();
    next_lead_waits(&crew, crew.work).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nor_is_one_stopped_while_its_lead_waits_for_memory() {
    let (crew, work) = in_a_turn(&[]).await;
    work.tools_late();
    crew.until_waiting(GOAL).await;
    stopped_short_of_memory(crew).await;

    let (crew, work) = in_a_turn(&[LATER]).await;
    started_again(&crew, &work).await.tools_late();
    crew.until_waiting(GOAL).await;
    stopped_short_of_memory(crew).await;
}

/// The daemon stopped as a lead was started to go on with it: what that one was to begin with is
/// all that is left of the turn.
#[tokio::test(flavor = "multi_thread")]
async fn nor_is_one_a_lead_of_an_earlier_daemon_was_to_go_on_with() {
    let (crew, work) = in_a_turn(&[LATER]).await;
    started_again(&crew, &work).await;
    stopped_short_of_memory(crew.restarted().await).await;
}

/// A goal opened again on Personal after the tools of its lead on Work, another agent, were late
/// in a turn on what the person asked: the conversation cannot go along from one to the other.
async fn opened_on_another_agent() -> Crew {
    let crew = led_by(Provider::Codex).await;
    let (_, work) = crew.answered(GOAL).await;
    work.lines(took("t2", ASKED));
    settle().await;
    work.tools_late();
    let waiting = crew.until_waiting(GOAL).await.waiting.unwrap();
    assert_eq!(waiting.until, None, "until someone opens it");
    crew.core.edit_card(WORK_CARD, |card| card.is_held = true);
    crew.leads.open(GOAL).await.unwrap();
    crew
}

/// Its brief waits for what the person says next.
#[tokio::test(flavor = "multi_thread")]
async fn nor_does_a_new_conversation_begin_with_one_stopped_before_it_got_going() {
    for is_late in [false, true] {
        let crew = opened_on_another_agent().await;
        let goal = crew.until_on(GOAL, crew.personal).await;
        if is_late {
            // Only in a Linux that runs are they late, and a scripted lead starts none.
            crew.boot(crew.personal).await;
            let personal = crew.conversation(goal.chat.as_ref().unwrap()).await;
            personal.tools_late();
            crew.until_waiting(GOAL).await;
        }
        crew.leads.interrupt(GOAL).await;
        crew.leads.open(GOAL).await.unwrap();
        next_lead_waits(&crew, crew.personal).await;

        crew.leads.say(GOAL, "k1", "And Safari?").await.unwrap();
        let personal = next_lead(&crew, crew.personal).await;
        told_again(&personal, "And Safari?").await;
        assert_eq!(count(&personal, ASKED), 0, "that turn was stopped");
        crew.stop().await;
    }
}

/// Its brief goes in at once, and the words the turn was to answer.
#[tokio::test(flavor = "multi_thread")]
async fn whoever_takes_the_goal_over_goes_on_with_the_turn() {
    let crew = opened_on_another_agent().await;
    let personal = next_lead(&crew, crew.personal).await;
    let asked = told_again(&personal, ASKED).await;
    personal.lines(answered("t2", &asked, "Half way."));
    eventually(|| async { crew.core.answered() == [GOAL; 2] }).await;
    crew.stop().await;
}
