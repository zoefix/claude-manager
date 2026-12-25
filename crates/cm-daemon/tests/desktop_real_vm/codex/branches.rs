//! A conversation that goes on from one of its earlier answers: beside the one it comes from, or
//! in its place. The window opens a copy the moment it has its id, before any list can know it.

use std::path::Path;
use std::time::Duration;

use cm_model::Provider;

use super::account::Account;
use super::past::{row, until_listed};
use super::talk::{Opening, Talk};
use super::talks::{Thread, count, go_on, numbers};

const TURN_LIMIT: Duration = Duration::from_secs(2 * 60);
const ONE: &str = "count 4 30 #trunk-one";
const TWO: &str = "count 5 30 #trunk-two";
const THREE: &str = "count 6 30 #trunk-three";

pub async fn opened_at_once(account: &Account, folder: &Path) -> Result<(), String> {
    let report = &account.report;
    let talk = Talk::open(account, "trunk", Opening::new(folder, ONE)).await?;
    talk.until_answered(ONE, TURN_LIMIT).await?;
    let session = talk.session();
    let mut trunk = Thread::of(&session, &[(ONE, 4)]);
    count(account, &talk, &mut trunk, TWO, numbers(5)).await?;
    count(account, &talk, &mut trunk, THREE, numbers(6)).await?;

    let (beside, _) = talk.copy(Some(TWO)).await?;
    let mut beside = Thread::of(&beside, &[(ONE, 4)]);
    let tab = go_on(account, "beside it", folder, &beside).await?;
    let later = [TWO, THREE].map(|said| tab.seen().times_said(said));
    report.check(
        "one that branches off ends where it was made to",
        later == [0, 0] && beside.session != session,
        format!("what came after it is there {later:?} times"),
    );
    count(account, &tab, &mut beside, "count 3 30 #beside", numbers(3)).await?;
    tab.close().await?;

    let (back, words) = talk.copy(Some(THREE)).await?;
    let mut back = Thread::of(&back, &[(ONE, 4), (TWO, 5)]);
    let tab = go_on(account, "gone back", folder, &back).await?;
    let wrong = trunk.wrong_in(&talk.seen());
    talk.close().await?;
    report.check(
        "one gone back gives the sentence it ends before, and the old one keeps all of its own",
        words == THREE && tab.seen().times_said(THREE) == 0 && wrong.is_empty(),
        format!("{words:?}; wrong in the old one: {wrong:?}"),
    );
    count(account, &tab, &mut back, "count 3 30 #back", numbers(3)).await?;

    let (whole, _) = tab.copy(None).await?;
    let whole = Thread::of(&whole, &[(ONE, 4), (TWO, 5), ("count 3 30 #back", 3)]);
    let last = go_on(account, "from the last answer", folder, &whole).await?;
    last.close().await?;
    tab.close().await?;

    let all = [&trunk, &beside, &back, &whole].map(|thread| thread.session.clone());
    let listed = until_listed(account, |index| {
        let mut all = all.iter();
        all.all(|session| row(index, session).is_some_and(|row| row.provider == Provider::Codex))
    });
    let listed = listed.await.map(|index| index.conversations.len());
    report.check(
        "the list has all four",
        listed.is_ok(),
        format!("{listed:?}"),
    );
    Ok(())
}
