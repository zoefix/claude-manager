//! What an account without Codex has in its Linux, and how long it takes to start. The account is
//! new, made by this program's daemon or by the one `serve_for_the_app` runs, which may be an
//! earlier version's: two lists then show what changed for such an account.

use std::path::Path;
use std::time::Duration;

use super::account::Account;
use super::served::Served;
use super::setup::is_set_up;
use super::{delete_account, new_account, seconds, terminal};

pub const ACCOUNT: &str = "Plain";
const MANIFEST: &str = include_str!("manifest.sh");
const STARTS: usize = 3;
const SETUP_LIMIT: Duration = Duration::from_secs(30 * 60);
const LIST_LIMIT: Duration = Duration::from_secs(5 * 60);
const TERMINAL_LIMIT: Duration = Duration::from_secs(60);
/// What starts with Linux has settled by then, but for Google Chrome's installation.
const SETTLE: Duration = Duration::from_secs(60);

/// By the daemon that is served, behind the proxy of the account it is served for.
pub async fn on_a_served_daemon() {
    let title = "an account without Codex, by the daemon that is served";
    let served = Served::find("list", title).await;
    let (home, report, client) = (&served.home, &served.report, &served.client);
    let proxy = home.saved().expect("serve an account first").proxy;
    delete_account(client, ACCOUNT, false, report).await;
    let share = home.share();
    let saved = new_account(client, ACCOUNT, proxy, false, &share, report).await;
    home.save(&saved);
    let account = Account::watch(served.options.clone(), saved.account, report).await;
    super::part(report, "what it has", list(&account, &share)).await;
    drop(account);
    report.finish();
}

/// `share`: the folder the list goes to.
pub async fn list(account: &Account, share: &Path) -> Result<(), String> {
    let report = &account.report;
    let began = report.elapsed();
    let first = account.start().await?;
    account
        .until("Claude Code is set up", SETUP_LIMIT, is_set_up)
        .await?;
    report.line(format!(
        "the first start: Linux runs after {}, all is set up after {}",
        seconds(first),
        seconds(report.elapsed() - began)
    ));
    for _ in 0..STARTS {
        account.stop().await?;
        report.line(format!("started in {}", seconds(account.start().await?)));
    }
    tokio::time::sleep(SETTLE).await;
    let out = share.join("manifest");
    let script = format!("out='{}'\n{MANIFEST}", out.display());
    let guest = account.guest(share.to_owned());
    guest.sh_within(&script, LIST_LIMIT).await?;
    let shown = terminal::claude(account, share, TERMINAL_LIMIT).await;
    let _ = std::fs::write(out.join("terminal.txt"), format!("{shown:?}\n"));
    report.check(
        "Claude's terminal comes up",
        terminal::is_up(&shown),
        format!("{shown:?}").chars().take(300).collect::<String>(),
    );
    let files = std::fs::read_to_string(out.join("files.txt")).unwrap_or_default();
    report.check(
        "the list is made",
        !files.is_empty(),
        format!("{} entries in {}", files.lines().count(), out.display()),
    );
    // The folder shared for this run may itself be called so.
    let is_share = |line: &str| {
        let path = line.splitn(5, ' ').nth(4);
        path.is_some_and(|path| share.starts_with(path))
    };
    let ours: Vec<_> = files
        .lines()
        .filter(|line| line.to_lowercase().contains("codex") && !is_share(line))
        .collect();
    report.check(
        "nothing of Codex is in it",
        ours.is_empty(),
        format!("{ours:?}"),
    );
    Ok(())
}
