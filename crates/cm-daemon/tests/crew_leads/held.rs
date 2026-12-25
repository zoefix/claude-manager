//! After the person stopped a goal its news waits, and the goal says so, until they say something,
//! open it anew or start something in it.

use std::time::Duration;

use cm_daemon::testing::ScriptedConversation;
use serde_json::{Value, json};

use crate::common::eventually;
use crate::support::{
    Crew, GOAL, Setup, answered, entered, event, filled, hello, read, said, send, settle, took,
    turn_end, user,
};

const DONE: &str = "[Crew] Fix the redirect: done";
const WORDS: &str = "Where are we?";

fn stopped(turn: &str) -> Value {
    event(
        json!({ "kind": "turn_end", "turn": turn, "reason": "aborted", "detail": "",
        "durationMs": 5 }),
    )
}

fn news(crew: &Crew, id: u64, text: &str) {
    crew.core.add_news(GOAL, id, text);
    crew.leads.news(GOAL);
}

fn times(work: &ScriptedConversation, text: &str) -> usize {
    let filled = filled(work).into_iter();
    filled.filter(|filled| filled.contains(text)).count()
}

/// A goal whose turn the person stopped, with news since.
async fn held(crew: &Crew) -> ScriptedConversation {
    let (_, work) = crew.mid_turn(GOAL).await;
    work.line(stopped("t1"));
    settle().await;
    news(crew, 41, DONE);
    crew.until(GOAL, "saying that news waits", |goal| goal.news_waits)
        .await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(times(&work, DONE), 0, "no turn of its own");
    work
}

#[tokio::test(flavor = "multi_thread")]
async fn after_a_stop_news_waits_for_the_persons_next_word() {
    let crew = Crew::start(Setup::default()).await;
    let work = held(&crew).await;
    let chat = crew.goal(GOAL).chat.unwrap();
    send(&crew, &chat, "k1", WORDS).await;
    entered(&work, WORDS).await;
    work.lines(took("t2", WORDS));
    entered(&work, DONE).await;
    crew.until(GOAL, "with its news told", |goal| !goal.news_waits)
        .await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_goal_stopped_while_idle_is_not_woken_until_it_is_opened() {
    let crew = Crew::start(Setup::default()).await;
    crew.answered(GOAL).await;
    crew.until_idle(GOAL).await;
    crew.leads.interrupt(GOAL).await;
    news(&crew, 41, DONE);
    crew.until(GOAL, "saying that news waits", |goal| goal.news_waits)
        .await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(crew.goal(GOAL).chat.is_none(), "not woken");
    crew.leads.open(GOAL).await.unwrap();
    let goal = crew.until_on(GOAL, crew.work).await;
    let again = crew.conversation(goal.chat.as_ref().unwrap()).await;
    again.lines(hello());
    entered(&again, DONE).await;
    assert!(!crew.goal(GOAL).news_waits);
    crew.stop().await;
}

/// A plugin is not the person: it never lets go of their stop, and opens only what they did not
/// stop.
#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_does_not_open_a_goal_the_person_stopped() {
    let crew = Crew::start(Setup::default()).await;
    crew.answered(GOAL).await;
    crew.until_idle(GOAL).await;
    crew.leads.interrupt(GOAL).await;
    news(&crew, 41, DONE);
    crew.until(GOAL, "saying that news waits", |goal| goal.news_waits)
        .await;
    let refused = crew.leads.open_for_plugin(GOAL).await.unwrap_err();
    assert_eq!(refused.param("reason"), Some("only_the_person"));
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(crew.goal(GOAL).chat.is_none(), "not woken");
    assert!(crew.goal(GOAL).news_waits);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_plugin_opens_a_goal_nobody_stopped() {
    let crew = Crew::start(Setup::default()).await;
    crew.answered(GOAL).await;
    crew.until_idle(GOAL).await;
    crew.leads.open_for_plugin(GOAL).await.unwrap();
    let goal = crew.until_on(GOAL, crew.work).await;
    let again = crew.conversation(goal.chat.as_ref().unwrap()).await;
    again.lines(hello());
    assert!(!crew.goal(GOAL).news_waits);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn starting_something_in_it_lets_its_news_in() {
    let crew = Crew::start(Setup::default()).await;
    let work = held(&crew).await;
    crew.leads.acted(GOAL);
    entered(&work, DONE).await;
    crew.until(GOAL, "with its news told", |goal| !goal.news_waits)
        .await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_that_starts_again_keeps_to_it() {
    let crew = Crew::start(Setup::default()).await;
    held(&crew).await;
    let crew = crew.restarted().await;
    crew.core.edit_goal(GOAL, |goal| goal.news_waits = false);
    news(&crew, 42, "[Crew] Fix the tests: done");
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(crew.goal(GOAL).chat.is_none(), "not woken");
    crew.leads.say(GOAL, "k1", WORDS).await.unwrap();
    let goal = crew.until_on(GOAL, crew.work).await;
    let again = crew.conversation(goal.chat.as_ref().unwrap()).await;
    again.lines(hello());
    entered(&again, WORDS).await;
    again.lines(answered("t2", WORDS, "Nearly there."));
    entered(&again, DONE).await;
    crew.stop().await;
}

/// However soon after that the person opens it.
#[tokio::test(flavor = "multi_thread")]
async fn one_opened_as_the_daemon_starts_again_is_held_no_longer() {
    let crew = Crew::start(Setup::default()).await;
    held(&crew).await;
    let crew = crew.restarted().await;
    crew.leads.open(GOAL).await.unwrap();
    let goal = crew.until_on(GOAL, crew.work).await;
    let again = crew.conversation(goal.chat.as_ref().unwrap()).await;
    again.lines(hello());
    entered(&again, DONE).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn held_news_keeps_no_program_running() {
    let crew = Crew::start(Setup::default()).await;
    let work = held(&crew).await;
    crew.until_idle(GOAL).await;
    assert!(work.is_closed());
    assert!(crew.goal(GOAL).news_waits);
    crew.stop().await;
}

/// The turn is stopped for the person's message: they are there.
#[tokio::test(flavor = "multi_thread")]
async fn a_turn_stopped_for_the_persons_message_holds_nothing() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.mid_turn(GOAL).await;
    send(&crew, goal.chat.as_ref().unwrap(), "k1", WORDS).await;
    entered(&work, WORDS).await;
    work.line(user(WORDS));
    settle().await;
    crew.core.add_news(GOAL, 41, DONE);
    work.lines([
        stopped("t1"),
        read(WORDS),
        event(json!({ "kind": "turn_start", "turn": "t2" })),
        said("t2", "Half way."),
        turn_end("t2"),
    ]);
    crew.leads.news(GOAL);
    entered(&work, DONE).await;
    assert!(!crew.goal(GOAL).news_waits);
    crew.stop().await;
}

/// News the conversation's queue still held as the turn was stopped is told anew, once.
#[tokio::test(flavor = "multi_thread")]
async fn news_on_its_way_in_comes_back_out() {
    let crew = Crew::start(Setup::default()).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    // A card of Claude Code's holds the terminal, so nothing goes in.
    work.line(json!({ "type": "permission", "id": "7", "tool": "Bash",
        "input": { "command": "make" }, "suggestions": [], "origin": null }));
    settle().await;
    news(&crew, 41, DONE);
    settle().await;
    let before = times(&work, DONE);
    work.lines([
        stopped("t1"),
        json!({ "type": "permission_cancel", "id": "7", "reason": "aborted" }),
    ]);
    crew.until(GOAL, "saying that news waits", |goal| goal.news_waits)
        .await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(times(&work, DONE), before);
    crew.leads.open(GOAL).await.unwrap();
    eventually(|| async { times(&work, DONE) == before + 1 }).await;
    settle().await;
    assert_eq!(times(&work, DONE), before + 1);
    crew.stop().await;
}

/// What the program raises by itself, and what the daemon itself put in, is not the person.
#[tokio::test(flavor = "multi_thread")]
async fn only_the_persons_own_words_end_a_stop() {
    let crew = Crew::start(Setup::default()).await;
    let work = held(&crew).await;
    let spoke = crew.core.spoke().len();
    for origin in ["scheduled", "peer", "plugin", ""] {
        work.line(event(json!({
            "kind": "user", "text": "Wake up and land it", "origin": origin, "images": 0,
        })));
    }
    settle().await;
    assert_eq!(times(&work, DONE), 0);
    assert!(crew.goal(GOAL).news_waits);
    assert_eq!(crew.core.spoke().len(), spoke);
    work.line(user(WORDS));
    entered(&work, DONE).await;
    assert_eq!(crew.core.spoke().len(), spoke + 1);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_counts_as_said_when_it_was_sent_not_when_it_is_read() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.mid_turn(GOAL).await;
    let before = crew.core.spoke().len();
    crew.leads.say(GOAL, "k1", WORDS).await.unwrap();
    // What is sent to the goal goes in a moment later than what is sent to its conversation.
    entered(&work, WORDS).await;
    send(&crew, &goal.chat.unwrap(), "k2", "And the docs?").await;
    let sent = jiff::Timestamp::now();
    tokio::time::sleep(Duration::from_millis(500)).await;
    work.lines([user(WORDS), read(WORDS)]);
    crate::support::entered(&work, "And the docs?").await;
    work.lines([user("And the docs?"), read("And the docs?")]);
    eventually(|| async { crew.core.spoke().len() == before + 2 }).await;
    let spoke = crew.core.spoke();
    assert!(
        spoke[before] <= sent && spoke[before + 1] <= sent,
        "{spoke:?} {sent}"
    );
    crew.stop().await;
}

/// A row may hold the person's words and the daemon's own.
#[tokio::test(flavor = "multi_thread")]
async fn the_persons_words_count_also_in_one_row_with_news() {
    let crew = Crew::start(Setup::default()).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    news(&crew, 41, DONE);
    entered(&work, DONE).await;
    let before = crew.core.spoke().len();
    work.line(user(DONE));
    work.line(read(DONE));
    settle().await;
    assert_eq!(crew.core.spoke().len(), before);
    work.line(user(&format!("{DONE}\n\n{WORDS}")));
    eventually(|| async { crew.core.spoke().len() == before + 1 }).await;
    crew.stop().await;
}
