//! A turn that failed on something that passes by itself leaves the goal with its lead, which
//! goes on a little later, a few times in a row, unless something else got it going or stopped
//! it. A lead that takes the goal over before that goes on in its place, but not with what the
//! person stopped or cleared.

use std::time::Duration;

use cm_daemon::testing::ScriptedConversation;
use cm_model::InstanceId;
use cm_proto::TeamHandoverCause;
use jiff::Timestamp;
use serde_json::json;

use crate::common::eventually;
use crate::support::{
    Crew, GOAL, LIMIT, OTHER, PERSONAL_CARD, Setup, WORK_CARD, answered, entered, event, failed,
    failed_end, filled, filled_with, filling, hello, pressed, settle, took, turn_end, until_closed,
};

/// As Claude Code words it where the service itself holds requests back.
pub const PASSING: &str = "API Error: Server is temporarily limiting requests (not your usage \
                           limit) · Number of request tokens has exceeded your per-minute rate \
                           limit";
pub const GOES_ON: &str = "[Pilot taken up again: 駕駛員's last turn was cut short by an error \
                           that passes] Continue where you left off.";
/// How every line ends that has a lead go on with a turn cut short.
pub const CONTINUE: &str = "Continue where you left off.";
pub const DONE: &str = "[Crew] Fix the redirect: done";
pub const ASKED: &str = "How far is it?";
/// How a lead begins that has none of the conversation.
const BRIEF: &str = "could not come along]";
const SOON: Duration = Duration::from_millis(50);
/// Time enough for something else to come first.
const LATER: Duration = Duration::from_millis(600);
/// Longer than a test takes.
const MUCH_LATER: Duration = Duration::from_secs(60);

/// How often `words` went in.
pub fn count(work: &ScriptedConversation, words: &str) -> usize {
    let filled = filled(work).into_iter();
    filled.map(|filled| filled.matches(words).count()).sum()
}

/// How often a lead was told to go on, whatever for.
pub fn times(work: &ScriptedConversation) -> usize {
    count(work, CONTINUE)
}

/// A goal whose lead answered once, and goes on `after` a turn that failed.
async fn goal(after: Duration) -> (Crew, ScriptedConversation) {
    goal_with(Setup::default(), after).await
}

async fn goal_with(setup: Setup, after: Duration) -> (Crew, ScriptedConversation) {
    let crew = Crew::start(setup).await;
    crew.leads.time_again([after; 3]);
    let (_, work) = crew.answered(GOAL).await;
    eventually(|| async { crew.core.answered().len() == 1 }).await;
    settle().await;
    (crew, work)
}

/// A turn on the person's words fails.
async fn fails(crew: &Crew, work: &ScriptedConversation) {
    fails_on(crew, work, ASKED).await;
}

async fn fails_on(crew: &Crew, work: &ScriptedConversation, words: &str) {
    let spoken = crew.core.spoke().len();
    work.lines(failed("t2", words, PASSING));
    eventually(|| async { crew.core.spoke().len() > spoken }).await;
    settle().await;
}

/// Such a goal once that turn failed; another lead can take its conversation up.
async fn cut_short(after: Duration) -> (Crew, ScriptedConversation) {
    let (crew, work) = goal(after).await;
    crew.record(&crew.goal(GOAL).session.unwrap());
    fails(&crew, &work).await;
    (crew, work)
}

fn pause_its_card(crew: &Crew) {
    crew.core.edit_card(WORK_CARD, |card| card.is_held = true);
    crew.leads.recheck();
}

/// The lead on `account` that takes the goal over, once its Claude Code got going.
pub async fn next_lead(crew: &Crew, account: InstanceId) -> ScriptedConversation {
    let moved = crew.until_on(GOAL, account).await;
    let next = crew.conversation(moved.chat.as_ref().unwrap()).await;
    next.lines(hello());
    crew.until_running(GOAL).await;
    next
}

/// The same, which is told nothing: the goal goes idle.
pub async fn next_lead_waits(crew: &Crew, account: InstanceId) {
    let next = next_lead(crew, account).await;
    crew.until_idle(GOAL).await;
    assert!(filled(&next).is_empty(), "{:?}", filled(&next));
}

/// The goal the person stopped waits for them. Once they open it the next lead takes it up, and
/// waits too.
async fn waits_for_the_person(crew: &Crew) {
    let goal = crew.until_waiting(GOAL).await;
    assert_eq!(goal.waiting, None, "for them alone");
    crew.leads.open(GOAL).await.unwrap();
    next_lead_waits(crew, crew.personal).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rate_limit_of_the_service_keeps_the_lead_which_goes_on_by_itself() {
    let (crew, work) = goal(SOON).await;
    let before = crew.goal(GOAL);
    work.lines(failed("t2", "How far is it?", PASSING));
    assert_eq!(entered(&work, GOES_ON).await.trim_end(), GOES_ON);
    work.lines(answered("t3", GOES_ON, "Half way."));
    settle().await;
    let now = crew.goal(GOAL);
    assert_eq!(now.chat, before.chat, "the same conversation");
    assert_eq!(now.lead_changes, before.lead_changes, "on the same lead");
    assert!(crew.core.observed().is_empty(), "whose account may work on");
    assert!(!work.is_closed());
    assert_eq!(times(&work), 1, "a turn that went well ends it");
    crew.stop().await;
}

/// As any turn that read the person's words does: the computer and the phones tell of it.
#[tokio::test(flavor = "multi_thread")]
async fn the_turn_that_goes_on_in_the_end_answers_the_person() {
    let (crew, work) = goal(SOON).await;
    let _plugin = filling(&work);
    work.lines(failed("t2", "How far is it?", PASSING));
    pressed(&work, 2).await;
    work.lines(failed("t3", GOES_ON, PASSING));
    pressed(&work, 3).await;
    settle().await;
    assert_eq!(crew.core.answered().len(), 1, "not answered yet");
    work.lines(answered("t4", GOES_ON, "Half way."));
    eventually(|| async { crew.core.answered().len() == 2 }).await;
    // Told once: what fails after that without their words answers nobody.
    work.lines(failed("t5", GOES_ON, PASSING));
    pressed(&work, 4).await;
    work.lines(answered("t6", GOES_ON, "All of it."));
    settle().await;
    assert_eq!(crew.core.answered().len(), 2);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn it_goes_on_only_a_few_times_in_a_row() {
    let (crew, work) = goal(SOON).await;
    let _plugin = filling(&work);
    work.lines(failed("t2", "How far is it?", PASSING));
    for tried in 1..=3 {
        pressed(&work, 1 + tried).await;
        assert_eq!(times(&work), tried);
        work.lines(failed(&format!("t{}", 2 + tried), GOES_ON, PASSING));
    }
    settle().await;
    assert_eq!(times(&work), 3, "then it waits for news or the person");
    // Once a turn went well, the next failure is the first again.
    work.lines(answered("t6", "And now?", "Half way."));
    settle().await;
    work.lines(failed("t7", "Go on", PASSING));
    eventually(|| async { times(&work) == 4 }).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn it_is_not_told_so_once_news_got_it_going() {
    let (crew, work) = goal(LATER).await;
    work.lines(failed("t2", "How far is it?", PASSING));
    crew.core.add_news(GOAL, 41, DONE);
    crew.leads.news(GOAL);
    let update = entered(&work, DONE).await;
    work.lines(took("t3", &update));
    // Due while that turn runs, and never after it.
    tokio::time::sleep(LATER * 3 / 2).await;
    work.line(turn_end("t3"));
    settle().await;
    assert_eq!(times(&work), 0);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_persons_stop_comes_before_it() {
    let (crew, work) = goal(LATER).await;
    work.lines(failed("t2", "How far is it?", PASSING));
    settle().await;
    crew.leads.interrupt(GOAL).await;
    tokio::time::sleep(LATER).await;
    assert_eq!(times(&work), 0);
    crew.stop().await;
}

/// They wait for no answer any more, whatever the lead does next.
#[tokio::test(flavor = "multi_thread")]
async fn what_the_person_stopped_is_owed_no_answer() {
    let (crew, work) = goal(Duration::from_secs(60)).await;
    work.lines(failed("t2", "How far is it?", PASSING));
    settle().await;
    crew.leads.interrupt(GOAL).await;
    crew.leads.open(GOAL).await.unwrap();
    crew.core.add_news(GOAL, 41, DONE);
    crew.leads.news(GOAL);
    let update = entered(&work, DONE).await;
    work.lines(answered("t3", &update, "Good."));
    settle().await;
    assert_eq!(crew.core.answered().len(), 1);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn while_all_work_is_paused_it_waits() {
    let (crew, work) = goal(SOON).await;
    crew.core.set_paused(true);
    work.lines(failed("t2", "How far is it?", PASSING));
    settle().await;
    assert_eq!(times(&work), 0);
    crew.core.set_paused(false);
    entered(&work, GOES_ON).await;
    crew.stop().await;
}

/// What only another prompt, or the person, helps is not tried again as it is.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_that_fails_the_same_again_is_left_to_the_person() {
    let (crew, work) = goal(SOON).await;
    work.lines(failed("t2", "Read all of it", "Prompt is too long"));
    settle().await;
    assert_eq!(times(&work), 0);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_goal_says_when_its_lead_goes_on_by_itself() {
    let (crew, work) = goal(MUCH_LATER).await;
    assert_eq!(crew.goal(GOAL).goes_on_at, None);
    fails(&crew, &work).await;
    let at = crew.goal(GOAL).goes_on_at.unwrap();
    let ahead = at.duration_since(Timestamp::now()).as_secs();
    assert!((40..=60).contains(&ahead), "{ahead} s ahead");

    // While all is paused no time is known; it is the same one again after.
    crew.core.set_paused(true);
    eventually(|| async { crew.goal(GOAL).goes_on_at.is_none() }).await;
    crew.core.set_paused(false);
    eventually(|| async { crew.goal(GOAL).goes_on_at == Some(at) }).await;

    work.lines(took("t3", "Never mind."));
    eventually(|| async { crew.goal(GOAL).goes_on_at.is_none() }).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_goal_says_no_time_once_its_lead_does_not_go_on() {
    for is_stopped in [true, false] {
        let (crew, _) = cut_short(MUCH_LATER).await;
        assert!(crew.goal(GOAL).goes_on_at.is_some());
        if is_stopped {
            crew.leads.interrupt(GOAL).await;
        } else {
            pause_its_card(&crew);
            next_lead(&crew, crew.personal).await;
        }
        eventually(|| async { crew.goal(GOAL).goes_on_at.is_none() }).await;
        crew.stop().await;
    }
}

/// Before its lead was told to go on. A turn that went well ends it for every lead: the one after
/// that waits.
#[tokio::test(flavor = "multi_thread")]
async fn a_lead_that_takes_over_meanwhile_goes_on_in_its_place_once() {
    let (crew, _) = cut_short(MUCH_LATER).await;
    let before = crew.goal(GOAL);
    pause_its_card(&crew);
    let personal = next_lead(&crew, crew.personal).await;
    let line = entered(&personal, CONTINUE).await;
    let moved = crew.goal(GOAL);
    assert_eq!(moved.session, before.session, "the same conversation");
    assert_eq!(
        moved.lead_changes.last().unwrap().cause,
        Some(TeamHandoverCause::MemberHeld)
    );
    assert_eq!(crew.core.answered().len(), 1, "not answered yet");
    personal.lines(answered("t3", &line, "Half way."));
    eventually(|| async { crew.core.answered().len() == 2 }).await;
    settle().await;
    assert_eq!(times(&personal), 1);

    crew.core.edit_card(WORK_CARD, |card| card.is_held = false);
    crew.core.remove_card(PERSONAL_CARD);
    crew.leads.recheck();
    next_lead_waits(&crew, crew.work).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_turn_that_fails_after_its_lead_was_paused_is_the_next_ones_to_go_on_with() {
    let (crew, work) = goal(MUCH_LATER).await;
    crew.record(&crew.goal(GOAL).session.unwrap());
    work.lines(took("t2", ASKED));
    settle().await;
    pause_its_card(&crew);
    settle().await;
    assert!(!work.is_closed(), "the turn under way ends first");
    work.line(failed_end("t2", PASSING));
    let personal = next_lead(&crew, crew.personal).await;
    let line = entered(&personal, CONTINUE).await;
    personal.lines(answered("t3", &line, "Half way."));
    settle().await;
    assert_eq!(times(&personal), 1);
    crew.stop().await;
}

/// The person's draft stands in the box, which takes no words then.
#[tokio::test(flavor = "multi_thread")]
async fn a_lead_told_so_that_never_began_leaves_it_to_the_next() {
    let (crew, work) = cut_short(SOON).await;
    let fill = filled_with(&work, GOES_ON).await;
    work.line(event(json!({
        "kind": "prompt_filled", "requestId": fill["requestId"],
        "isFilled": false, "refusal": "draft",
    })));
    pause_its_card(&crew);
    let personal = next_lead(&crew, crew.personal).await;
    let line = entered(&personal, CONTINUE).await;
    personal.lines(answered("t3", &line, "Half way."));
    settle().await;
    assert_eq!(times(&personal), 1);
    crew.stop().await;
}

/// What went in with the person's `words` where the lead has none of the conversation they were
/// in. Nobody speaks again: the brief goes in at once, and their words with it or after its turn.
pub async fn told_again(work: &ScriptedConversation, words: &str) -> String {
    let asked = entered(work, BRIEF).await;
    if asked.contains(words) {
        return asked;
    }
    work.lines(answered("t1", &asked, "On it."));
    entered(work, words).await
}

/// A turn on `words` failed, and the next lead goes on in a new conversation, which knows nothing
/// of them: what went in there with them.
async fn asked_anew(words: &str) -> (Crew, ScriptedConversation, String) {
    let unsynced = Setup {
        is_personal_synced: false,
        ..Setup::default()
    };
    let (crew, work) = goal_with(unsynced, MUCH_LATER).await;
    fails_on(&crew, &work, words).await;
    crew.core.remove_card(WORK_CARD);
    crew.leads.recheck();
    let personal = next_lead(&crew, crew.personal).await;
    let asked = told_again(&personal, words).await;
    (crew, personal, asked)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lead_without_the_conversation_is_asked_again_once() {
    let (crew, personal, asked) = asked_anew(ASKED).await;
    personal.lines(answered("t2", &asked, "Half way."));
    eventually(|| async { crew.core.answered().len() == 2 }).await;
    settle().await;
    let went_in = [BRIEF, ASKED, CONTINUE].map(|words| count(&personal, words));
    assert_eq!(went_in, [1, 1, 0], "{:?}", filled(&personal));
    assert_eq!(crew.core.answered().len(), 2, "told of once");
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lead_without_the_conversation_is_told_that_it_lacks_its_pictures() {
    let (crew, _, asked) = asked_anew("[Image #1] Like this?").await;
    let note = "[A picture that came with this could not be attached.]";
    assert!(asked.contains(note), "{asked}");
    crew.stop().await;
}

/// Another goal that has nothing to do goes idle meanwhile; this one is told to go on after.
#[tokio::test(flavor = "multi_thread")]
async fn it_outlasts_a_pause_longer_than_a_goal_may_be_idle() {
    let (crew, work) = goal(LATER).await;
    work.lines(took("t2", ASKED));
    let (_, other) = crew.mid_turn(OTHER).await;
    crew.core.set_paused(true);
    work.line(failed_end("t2", PASSING));
    other.line(turn_end("t1"));
    crew.until_idle(OTHER).await;
    settle().await;
    assert!(!work.is_closed(), "it still has a turn to go on with");
    assert_eq!(times(&work), 0);
    crew.core.set_paused(false);
    entered(&work, GOES_ON).await;
    work.lines(answered("t3", GOES_ON, "Half way."));
    eventually(|| async { crew.core.answered() == [GOAL, OTHER, GOAL] }).await;
    settle().await;
    assert_eq!(times(&work), 1);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_person_stopped_no_lead_goes_on_with() {
    let (crew, _) = cut_short(MUCH_LATER).await;
    crew.leads.interrupt(GOAL).await;
    pause_its_card(&crew);
    waits_for_the_person(&crew).await;
    crew.stop().await;
}

/// Opening the goal begins no turn, on whichever lead.
#[tokio::test(flavor = "multi_thread")]
async fn what_the_person_stopped_stays_so_though_they_opened_the_goal_since() {
    let (crew, _) = cut_short(MUCH_LATER).await;
    crew.leads.interrupt(GOAL).await;
    crew.leads.open(GOAL).await.unwrap();
    pause_its_card(&crew);
    next_lead_waits(&crew, crew.personal).await;
    crew.stop().await;
}

/// The turn ran into it before their stop came through.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_the_person_stopped_is_not_gone_on_with_after_a_limit() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.mid_turn(GOAL).await;
    crew.record(goal.session.as_deref().unwrap());
    crew.leads.interrupt(GOAL).await;
    work.line(failed_end("t1", LIMIT));
    until_closed(&work).await;
    waits_for_the_person(&crew).await;
    crew.stop().await;
}

/// The next lead starts anew, and its brief waits for what the person says.
#[tokio::test(flavor = "multi_thread")]
async fn what_the_person_cleared_no_lead_goes_on_with() {
    let (crew, work) = cut_short(MUCH_LATER).await;
    let session = crew.goal(GOAL).session;
    work.line(event(json!({
        "kind": "command_output", "name": "clear", "args": "", "text": "",
    })));
    settle().await;
    pause_its_card(&crew);
    next_lead_waits(&crew, crew.personal).await;
    assert_ne!(crew.goal(GOAL).session, session, "a new conversation");
    crew.stop().await;
}
