//! An account that is deleted takes the password of its keyring along, which `serve` keeps for the
//! accounts a person makes (`keyrings`): it is made as the account's browser first opens.

use std::path::Path;
use std::time::{Duration, Instant};

use super::account::Account;
use super::link::ACCOUNT;
use super::served::Served;
use super::{browser, delete_account, part, seconds};

/// `serve` looks every five seconds.
const LIMIT: Duration = Duration::from_secs(20);
const SOON: Duration = Duration::from_millis(500);

pub async fn on_a_served_daemon() {
    let served = Served::find("gone", "an account that is deleted").await;
    let account = served.account(ACCOUNT).await;
    let work = takes_it_along(&served, account);
    part(&served.report, "the password of its keyring", work).await;
    served.report.finish();
}

async fn takes_it_along(served: &Served, account: Account) -> Result<(), String> {
    let report = &served.report;
    let kept = served
        .home
        .aux
        .join("keyrings")
        .join(account.id.to_string());
    account.start().await?;
    browser::opens(&account, &account.guest(served.folder())).await?;
    let took = until(&kept, true).await;
    report.check(
        "it is kept once the browser was open",
        took.is_some(),
        format!("{took:?}"),
    );
    drop(account);
    delete_account(&served.client, ACCOUNT, true, report).await;
    let took = until(&kept, false).await;
    report.check(
        "it goes with the account",
        took.is_some(),
        took.map_or_else(|| "it is still there".to_owned(), seconds),
    );
    Ok(())
}

/// How long it took until the file is there, or is gone.
async fn until(file: &Path, is_there: bool) -> Option<Duration> {
    let began = Instant::now();
    while file.exists() != is_there {
        if began.elapsed() > LIMIT {
            return None;
        }
        tokio::time::sleep(SOON).await;
    }
    Some(began.elapsed())
}
