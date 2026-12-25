//! What was said in an account's conversations with Codex, as a window reads it, against an
//! in-process daemon with the simulated runtime: from Codex while Linux runs, from the copy the
//! daemon keeps while it is off, after the daemon started again too, and once Codex has the
//! conversation no more. Reading starts nothing.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::path::PathBuf;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_proto::chat::{
    CannotResume, ChatImageQuery, ChatItemsPage, ChatItemsQuery, ImageType, Provider,
};
use cm_proto::{ErrorCode, InstanceState, method};
use common::codex::{Talks, Work, at_home_in, status, stop, window};
use common::codex_chats::{chat, open, texts};
use common::eventually;

const FIRST: &str = "01a2a27a-e147-7863-b5d1-9c1962e8cee8";
/// Everything that was said in one, a question and its answer at a time.
const SAID: [(&str, &str); 3] = [
    ("Fix the login page", "The form had no action."),
    ("And its tests?", "They pass."),
    ("Thanks", "You are welcome."),
];

async fn page(work: &Work, session: &str, cursor: &str) -> ChatItemsPage {
    let query = ChatItemsQuery {
        chat: chat(work.id, session),
        cursor: cursor.to_owned(),
        limit: Some(4),
    };
    let page = work.window.call::<method::ChatItems>(query).await;
    page.unwrap()
}

/// A picture of one of its messages, whole.
async fn image(work: &Work, session: &str, id: &str) -> Result<(ImageType, Vec<u8>), ErrorCode> {
    let query = ChatImageQuery {
        chat: chat(work.id, session),
        image: id.to_owned(),
        offset: 0,
    };
    let read = work.window.call::<method::ChatImageGet>(query).await;
    let read = read.map_err(|error| error.code)?;
    assert_eq!(read.next, None);
    Ok((read.media_type, STANDARD.decode(read.data).unwrap()))
}

fn all() -> Vec<&'static str> {
    let said = SAID.iter();
    said.flat_map(|(asked, answer)| [*asked, *answer]).collect()
}

/// Where the daemon keeps its copies.
fn copies(work: &Work) -> PathBuf {
    let folder = work.daemon.paths.instance_dir(work.id);
    folder.join("codex-conversations")
}

/// An account whose Codex has the conversation, once the daemon keeps a copy of it.
async fn kept() -> Talks {
    let given = Talks::new().await;
    given.has(FIRST, 0);
    given.work.guest().put_turns(FIRST, &SAID);
    given.start().await;
    given.until_listed(&[FIRST]).await;
    let copy = copies(&given.work).join(format!("{FIRST}.jsonl"));
    eventually(|| async { copy.is_file() }).await;
    given
}

#[tokio::test]
async fn what_was_said_is_there_while_linux_is_off_too() {
    let given = kept().await;
    let work = &given.work;
    let running = open(&work.daemon, work.id, FIRST).await.unwrap();
    assert_eq!(texts(&running.items), all());
    assert_eq!(running.provider, Provider::Codex);
    assert_eq!(running.title, "Fix the login page");
    assert_eq!(running.cwd, given.project);
    assert_eq!(running.kept, None);

    stop(&work.window, work.id).await;
    let off = open(&work.daemon, work.id, FIRST).await.unwrap();
    assert_eq!(off.items, running.items);
    assert_eq!((&off.title, &off.cwd), (&running.title, &running.cwd));
    assert!(!off.kept.expect("it says that it is a copy").is_cut);

    // And on, a few at a time.
    let mut read = page(work, FIRST, "hn").await;
    assert_eq!(read.items.len(), 4);
    while let Some(cursor) = read.earlier.take() {
        let mut before = page(work, FIRST, &cursor).await;
        before.items.append(&mut read.items);
        read = before;
    }
    assert_eq!(texts(&read.items), all());

    let Talks { work, folder, .. } = given;
    let (id, Work { daemon: before, .. }) = (work.id, work);
    let after = at_home_in(before.stop().await).await;
    let again = open(&after, id, FIRST).await.unwrap();
    assert_eq!(again.items, running.items);
    assert_eq!(again.kept, off.kept);
    let now = status(&window(&after).await, id).await;
    assert_eq!(now.state, InstanceState::Stopped, "reading starts nothing");
    after.stop().await;
    drop(folder);
}

#[tokio::test]
async fn one_that_codex_lost_is_still_read_and_leaves_the_list() {
    let given = kept().await;
    let work = &given.work;
    // As after `codex delete` in a terminal, which nobody is told of.
    work.guest().lose_thread(FIRST);
    let blocked = Some(CannotResume::Missing);
    let lost = open(&work.daemon, work.id, FIRST).await.unwrap();
    assert_eq!(texts(&lost.items), all());
    assert_eq!(lost.status.cannot_resume, blocked);
    assert!(lost.kept.is_some());

    // Whoever read it found out for the list, too.
    given.until_listed(&[]).await;
    stop(&work.window, work.id).await;
    let later = open(&work.daemon, work.id, FIRST).await.unwrap();
    assert_eq!(later.items, lost.items);
    assert_eq!(later.status.cannot_resume, blocked);
    given.work.daemon.stop().await;
}

#[tokio::test]
async fn without_a_copy_it_waits_for_its_linux() {
    let given = kept().await;
    let work = &given.work;
    stop(&work.window, work.id).await;
    std::fs::remove_dir_all(copies(work)).unwrap();
    let refused = open(&work.daemon, work.id, FIRST).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::InstanceNotRunning);
    let account = work.id.to_string();
    assert_eq!(refused.param("account"), Some(account.as_str()));
    let now = status(&work.window, work.id).await;
    assert_eq!(now.state, InstanceState::Stopped);

    given.start().await;
    let running = open(&work.daemon, work.id, FIRST).await.unwrap();
    assert_eq!(texts(&running.items), all());
    given.work.daemon.stop().await;
}

/// Nobody has to go on with it to see them, and nobody starts Linux for one.
#[tokio::test]
async fn its_pictures_show_while_linux_runs() {
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nwhat the person showed, in more than one piece";
    let given = kept().await;
    let work = &given.work;
    for id in ["img-0a", "img-0b"] {
        work.guest().put_picture(FIRST, id, 0, PNG);
    }
    let shown = image(work, FIRST, "img-0a").await;
    assert_eq!(shown, Ok((ImageType::Png, PNG.to_vec())));
    let none = image(work, FIRST, "img-0c").await;
    assert_eq!(none, Err(ErrorCode::NotFound));

    stop(&work.window, work.id).await;
    let off = image(work, FIRST, "img-0b").await;
    assert_eq!(off, Err(ErrorCode::InstanceNotRunning));
    let now = status(&work.window, work.id).await;
    assert_eq!(now.state, InstanceState::Stopped);
    given.work.daemon.stop().await;
}
