//! The account's proxy goes away in the middle of Codex's download, and comes back.

use std::time::{Duration, Instant};

use cm_instance::testing::CODEX_VERSION;
use cm_model::Provider;
use cm_proto::{CodexSetup, CodexStatus, InstanceStatus, SetupState};

use super::account::{Account, codex_words};
use super::guest::Guest;
use super::{Walk, seconds};
use crate::report::megabytes;

const CLAUDE_LIMIT: Duration = Duration::from_secs(30 * 60);
const CODEX_LIMIT: Duration = Duration::from_secs(45 * 60);
/// Every try the installation makes by itself has failed by then.
const FAILURE_LIMIT: Duration = Duration::from_secs(20 * 60);
/// Enough to see that the next try goes on from there.
const PART: u8 = 20;

fn percent(codex: &CodexStatus) -> Option<u8> {
    match codex.setup {
        CodexSetup::Installing { percent } => percent,
        _ => None,
    }
}

pub async fn cut(walk: &Walk, account: &Account, guest: &Guest) -> Result<(), String> {
    let report = &walk.report;
    account.start().await?;
    let is_set_up = |status: &InstanceStatus| status.setup == Some(SetupState::Done);
    account
        .until("Claude Code is set up", CLAUDE_LIMIT, is_set_up)
        .await?;
    if account.codex().map(|codex| codex.setup) == Some(CodexSetup::Ready) {
        report.line("Claude Code took so long that Codex did not wait for it; once more");
        account.remove(Provider::Codex, true).await?;
        account.add(Provider::Codex).await?;
    }
    account
        .until_codex("part of Codex is there", CODEX_LIMIT, |codex| {
            percent(codex).is_some_and(|percent| percent >= PART)
                || codex.setup == CodexSetup::Ready
        })
        .await?;
    let reached = account.codex().as_ref().and_then(percent);
    let Some(reached) = reached else {
        return Err("the download was over before the proxy could go".to_owned());
    };
    walk.socks.stop().await;
    let cut = Instant::now();
    report.line(format!("the proxy is gone, at {reached}%"));
    let failed = account
        .until_codex("it says that it failed", FAILURE_LIMIT, |codex| {
            matches!(codex.setup, CodexSetup::Failed { .. })
        })
        .await;
    let codex = account.codex();
    let why = match codex.as_ref().map(|codex| &codex.setup) {
        Some(CodexSetup::Failed { error }) => format!("{} {:?}", error.code, error.params),
        _ => String::new(),
    };
    report.check(
        "it says why it could not be installed",
        failed.is_ok() && !why.is_empty(),
        format!("after {}: {why}", seconds(cut.elapsed())),
    );
    let claude = guest.sh("claude --version").await;
    report.check(
        "Claude Code is not touched by it",
        claude.is_ok() && account.status().setup == Some(SetupState::Done),
        format!("{claude:?}"),
    );
    let before = account.received();
    // As the run began: this network may need the proxy to look names up in its own way.
    let settings = std::env::var("CM_CHAIN_SOCKS_ARGS").unwrap_or_default();
    walk.socks.restart(&settings).await;
    report.line("the proxy is back; trying again");
    let again = Instant::now();
    account.add(Provider::Codex).await?;
    account
        .until_codex("Codex is installed", CODEX_LIMIT, |codex| {
            codex.setup == CodexSetup::Ready
        })
        .await?;
    let codex = account.codex();
    report.check(
        "trying again installs it",
        codex.as_ref().and_then(|codex| codex.version.as_deref()) == Some(CODEX_VERSION),
        format!(
            "after {}, {} more; {:?}",
            seconds(again.elapsed()),
            megabytes(account.received().saturating_sub(before)),
            codex.as_ref().map(codex_words)
        ),
    );
    Ok(())
}
