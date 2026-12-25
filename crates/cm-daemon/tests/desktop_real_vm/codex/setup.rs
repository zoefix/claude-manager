//! Codex installed beside Claude Code on a fresh account, and what a conversation says while
//! nobody is signed in to it.

use std::time::{Duration, Instant};

use cm_instance::testing::CODEX_VERSION;
use cm_proto::{
    ChatHostRoleState, ChatHostState, CodexSetup, CodexSignIn, InstanceState, InstanceStatus,
    SetupState,
};

use super::account::{Account, Moment};
use super::guest::Guest;
use super::talk::{Opening, Talk};
use super::{Walk, seconds};
use crate::report::{Report, megabytes, rate};

const CLAUDE_LIMIT: Duration = Duration::from_secs(30 * 60);
const CODEX_LIMIT: Duration = Duration::from_secs(45 * 60);
const LOOK_LIMIT: Duration = Duration::from_secs(3 * 60);
/// However long OpenAI takes to say no: a person would have given up by then.
const REFUSAL_LIMIT: Duration = Duration::from_secs(90);
/// What the app takes for a missing sign-in: a tab's own words, and a failed turn's
/// (`turnErrors.ts`).
const SIGNED_OUT: [&str; 3] = ["codex_signed_out", "API Error: 401", "Not logged in"];

/// Claude Code works while Codex is still on its way, which shows how far it is.
pub async fn beside_claude_code(
    walk: &Walk,
    account: &Account,
    guest: &Guest,
) -> Result<(), String> {
    let report = &walk.report;
    let began = report.elapsed();
    let disk_before = walk.disk_of(account);
    account.start().await?;
    account
        .until("Claude Code is set up", CLAUDE_LIMIT, is_set_up)
        .await?;
    let then = account.status();
    let codex = then.codex.as_ref().map(|codex| codex.setup.clone());
    report.check(
        "Claude Code is ready first, and does not wait for Codex",
        then.setup == Some(SetupState::Done) && codex != Some(CodexSetup::Ready),
        format!("setup {:?}, Codex {codex:?}", then.setup),
    );
    let claude = guest.sh("claude --version").await;
    let codex = account.codex().map(|codex| codex.setup);
    report.check(
        "Claude Code works while Codex is on its way",
        claude.is_ok() && codex != Some(CodexSetup::Ready),
        format!("{claude:?}, Codex {codex:?}"),
    );
    account
        .until_codex("Codex is installed", CODEX_LIMIT, |codex| {
            codex.setup == CodexSetup::Ready
        })
        .await?;
    let looked = account
        .until_codex("who is signed in is known", LOOK_LIMIT, |codex| {
            codex.sign_in != CodexSignIn::Unread
        })
        .await;
    let codex = account.codex();
    report.check(
        "it is the release this app goes with, and nobody is signed in",
        codex.as_ref().is_some_and(|codex| {
            codex.version.as_deref() == Some(CODEX_VERSION)
                && codex.sign_in == CodexSignIn::SignedOut
        }),
        format!("{codex:?} {looked:?}"),
    );
    timeline(report, &account.history(began), began);
    let facts = guest.facts().await?;
    report.line(format!("in Linux: {}", facts.disk()));
    report.line(format!("in Linux: {}", facts.memory()));
    report.check(
        "`codex --version` says the same",
        facts.get("version").ends_with(CODEX_VERSION),
        facts.get("version"),
    );
    let disk_now = walk.disk_of(account);
    report.line(format!(
        "on this Mac the account takes {} MiB, {} MiB before it first started",
        disk_now / 1024,
        disk_before / 1024
    ));
    Ok(())
}

/// Whether Claude Code's part of the first-time setup is over, well or not.
pub fn is_set_up(status: &InstanceStatus) -> bool {
    let setup = status.setup.as_ref();
    matches!(setup, Some(SetupState::Done | SetupState::Failed { .. }))
}

type IsSo<'a> = &'a dyn Fn(&InstanceStatus) -> bool;

/// When each thing was there, and how the download went.
fn timeline(report: &Report, history: &[Moment], began: Duration) {
    let first = |is_so: IsSo| history.iter().find(|moment| is_so(&moment.status));
    let setup = |status: &InstanceStatus| status.codex.as_ref().map(|codex| codex.setup.clone());
    let milestones: [(&str, IsSo); 5] = [
        ("Linux runs", &|status| {
            status.state == InstanceState::Running
        }),
        ("Claude Code is ready", &|status| {
            status.setup == Some(SetupState::Done)
        }),
        ("Codex begins", &|status| {
            matches!(setup(status), Some(CodexSetup::Installing { .. }))
        }),
        ("Codex is ready", &|status| {
            setup(status) == Some(CodexSetup::Ready)
        }),
        ("nobody is signed in", &|status| {
            let codex = status.codex.as_ref();
            codex.is_some_and(|codex| codex.sign_in == CodexSignIn::SignedOut)
        }),
    ];
    for (name, is_so) in milestones {
        match first(is_so) {
            Some(moment) => report.line(format!(
                "{:>7}: {name}; {} had come in",
                seconds(moment.at - began),
                megabytes(moment.received)
            )),
            None => report.line(format!("      -: {name}")),
        }
    }
    let mut percents: Vec<(Duration, u8, u64)> = Vec::new();
    for moment in history {
        let Some(CodexSetup::Installing {
            percent: Some(percent),
        }) = setup(&moment.status)
        else {
            continue;
        };
        if percents.last().is_none_or(|(_, last, _)| *last != percent) {
            percents.push((moment.at, percent, moment.received));
        }
    }
    let marks: Vec<_> = percents
        .iter()
        .map(|(at, percent, _)| format!("{percent}% {}", seconds(*at - began)))
        .collect();
    report.line(format!("the download: {}", marks.join(", ")));
    if let (Some(first), Some(last)) = (percents.first(), percents.last()) {
        let (came, took) = (last.2.saturating_sub(first.2), last.0 - first.0);
        report.line(format!(
            "from {}% to {}%: {} in {}, {}",
            first.1,
            last.1,
            megabytes(came),
            seconds(took),
            rate(came, took)
        ));
    }
    let is_rising = percents.windows(2).all(|pair| pair[0].1 < pair[1].1);
    report.check(
        "the progress of Codex goes on and never back",
        is_rising && percents.len() >= 10,
        format!("{} different percentages", percents.len()),
    );
}

/// A conversation without a sign-in says so soon, and does not go on for ever.
pub async fn says_who_is_missing(account: &Account, guest: &Guest) -> Result<(), String> {
    let report = &account.report;
    let talk = match Talk::open(
        account,
        "signed out",
        Opening::new(&guest.folder, "Say hello."),
    )
    .await
    {
        Ok(talk) => talk,
        Err(refused) => {
            let says_so = is_signed_out(&refused);
            report.check(
                "the conversation says nobody is signed in",
                says_so,
                refused,
            );
            return Ok(());
        }
    };
    let began = Instant::now();
    let mut told = String::new();
    let (why, is_over) = loop {
        let host = talk.host_now().await?;
        let bridge = host.as_ref().and_then(|host| host.bridge.as_ref());
        let now = format!(
            "host {:?}, bridge {:?}, recovery {:?}",
            host.as_ref().map(|host| &host.state),
            bridge.map(|bridge| &bridge.state),
            host.as_ref().and_then(|host| host.recovery.as_ref())
        );
        if now != told {
            report.line(format!("signed out: {now}"));
            told = now;
        }
        if let Some(ChatHostRoleState::Failed { error }) = bridge.map(|bridge| &bridge.state) {
            break (format!("the tab says {}", error.code), true);
        }
        let seen = talk.seen();
        if seen
            .turn("Say hello.")
            .is_some_and(|turn| turn.end.is_some())
        {
            break (format!("the turn ended: {}", seen.words()), true);
        }
        if host.is_none_or(|host| host.state != ChatHostState::Live) {
            break (format!("the tab ended: {}", seen.words()), true);
        }
        if began.elapsed() >= REFUSAL_LIMIT {
            break (seen.words(), false);
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    let took = seconds(began.elapsed());
    report.check(
        "a conversation without a sign-in does not go on for ever",
        is_over,
        format!("after {took}: {why}"),
    );
    report.check(
        "it says that nobody is signed in",
        is_signed_out(&why),
        &why,
    );
    talk.close().await
}

fn is_signed_out(words: &str) -> bool {
    SIGNED_OUT.iter().any(|said| words.contains(said))
}
