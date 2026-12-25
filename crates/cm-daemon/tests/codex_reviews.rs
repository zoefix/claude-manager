//! What reviews (`/review`) in an account's conversations with Codex leave, against an in-process
//! daemon with the simulated runtime: it goes with the conversation that each was asked for in,
//! once that is really gone, and never with another.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_daemon::testing::CodexTroubles;
use common::codex::{Talks, stop};
use common::codex_chats::{delete, gone, off_the_list};
use common::eventually;
use serde_json::json;

const FIRST: &str = "01a2a27a-e147-7863-b5d1-9c1962e8cee8";
const FORK: &str = "01a2a27a-e2d7-7c91-8af3-68f05c719ae6";
const OTHER: &str = "01a2a27a-e66e-7281-9b57-fb69d0b40274";

/// Its Codex has one that was asked for in `talk`, the later begun the higher its number.
fn review(given: &Talks, number: u32, talk: Option<&str>) -> String {
    let id = format!("01a2a27a-f000-7000-8000-{number:012}");
    given.work.guest().put_thread(json!({
        "id": id, "source": { "subAgent": "review" }, "parentThreadId": talk,
        "createdAt": number, "preview": "Review the current code changes",
    }));
    id
}

fn has(given: &Talks, id: &str) -> bool {
    given.work.guest().thread(id).is_some()
}

/// What its Codex was asked of reviews since a test last wanted to know: how often which there
/// are, and which of them it was to say more about.
fn asked(given: &Talks) -> (usize, Vec<String>) {
    let (mut lists, mut read) = (0, Vec::new());
    for (method, params) in given.work.guest().take_asked() {
        let id = params["threadId"].as_str().unwrap_or_default();
        match method.as_str() {
            "thread/list" if params["sourceKinds"] == json!(["subAgentReview"]) => lists += 1,
            "thread/read" if ![FIRST, FORK, OTHER].contains(&id) => read.push(id.to_owned()),
            _ => {}
        }
    }
    (lists, read)
}

/// An account that runs, whose Codex has these conversations, the last spoken in first.
async fn with(talks: &[&str]) -> Talks {
    let given = Talks::new().await;
    for (talk, minutes) in talks.iter().rev().zip(0..) {
        given.has(talk, 60 * minutes);
    }
    if talks.contains(&FORK) {
        let forked = json!({ "id": FORK, "forkedFromId": FIRST });
        given.work.guest().put_thread(forked);
    }
    given.start().await;
    given.until_listed(talks).await;
    asked(&given);
    given
}

#[tokio::test]
async fn every_review_in_a_deleted_one_goes_with_it() {
    let given = with(&[FIRST]).await;
    let reviews = [1, 2].map(|number| review(&given, number, Some(FIRST)));
    assert_eq!(delete(&given.work, FIRST, false).await, Ok(gone()));
    assert!(!has(&given, FIRST));
    assert_eq!(reviews.map(|review| has(&given, &review)), [false, false]);
    given.work.daemon.stop().await;
}

#[tokio::test]
async fn those_in_others_stay_and_so_does_one_that_says_nobodys() {
    let given = with(&[OTHER, FIRST]).await;
    let its = review(&given, 1, Some(FIRST));
    let others = [(2, Some(OTHER)), (3, None)];
    let others = others.map(|(number, talk)| review(&given, number, talk));
    assert_eq!(delete(&given.work, FIRST, false).await, Ok(gone()));
    assert!(!has(&given, &its));
    assert_eq!(others.map(|review| has(&given, &review)), [true, true]);
    assert_eq!(given.listed().await, [OTHER]);
    given.work.daemon.stop().await;
}

#[tokio::test]
async fn where_none_was_ever_asked_for_codex_only_says_so() {
    let given = with(&[FIRST]).await;
    assert_eq!(delete(&given.work, FIRST, false).await, Ok(gone()));
    assert_eq!(asked(&given), (1, Vec::new()));
    given.work.daemon.stop().await;
}

#[tokio::test]
async fn while_forks_need_a_conversation_its_reviews_stay_as_it_does() {
    let given = with(&[FORK, FIRST]).await;
    let work = &given.work;
    let reviews = [(2, FORK), (1, FIRST)];
    let reviews = reviews.map(|(number, talk)| review(&given, number, Some(talk)));
    let are_there = || reviews.each_ref().map(|review| has(&given, review));
    assert_eq!(delete(work, FIRST, false).await, Ok(off_the_list()));
    assert_eq!(are_there(), [true, true]);
    assert_eq!(asked(&given), (0, Vec::new()));

    // The last that needed it goes, and it goes along: they are looked at once for both.
    assert_eq!(delete(work, FORK, false).await, Ok(gone()));
    assert!(!has(&given, FIRST));
    assert_eq!(are_there(), [false, false]);
    assert_eq!(asked(&given), (1, reviews.to_vec()));
    given.work.daemon.stop().await;
}

/// `codex delete` in a terminal tells nobody, and leaves its own reviews.
#[tokio::test]
async fn they_go_too_once_a_terminal_deleted_the_last_that_needed_it() {
    let given = with(&[FORK, FIRST]).await;
    let work = &given.work;
    let its = review(&given, 1, Some(FIRST));
    assert_eq!(delete(work, FIRST, false).await, Ok(off_the_list()));
    work.guest().lose_thread(FORK);
    stop(&work.window, work.id).await;
    given.start().await;
    eventually(|| async { !has(&given, &its) }).await;
    assert!(!has(&given, FIRST));
    given.work.daemon.stop().await;
}

#[tokio::test]
async fn one_is_deleted_though_codex_does_not_say_which_reviews_there_are() {
    let given = with(&[FIRST]).await;
    let its = review(&given, 1, Some(FIRST));
    given.work.guest().trouble(CodexTroubles {
        cannot_list: true,
        ..CodexTroubles::default()
    });
    assert_eq!(delete(&given.work, FIRST, false).await, Ok(gone()));
    assert!(!has(&given, FIRST));
    assert!(given.listed().await.is_empty());
    assert!(has(&given, &its), "nobody knows of it");
    given.work.daemon.stop().await;
}

#[tokio::test]
async fn they_are_found_on_every_page_of_the_list() {
    let given = with(&[OTHER, FIRST]).await;
    let its = [1, 102].map(|number| review(&given, number, Some(FIRST)));
    let others: Vec<_> = (2..102)
        .map(|number| review(&given, number, Some(OTHER)))
        .collect();
    assert_eq!(delete(&given.work, FIRST, false).await, Ok(gone()));
    assert_eq!(its.map(|review| has(&given, &review)), [false, false]);
    assert!(others.iter().all(|review| has(&given, review)));
    let (lists, read) = asked(&given);
    assert_eq!((lists, read.len()), (2, 102));
    given.work.daemon.stop().await;
}
