//! Both ways to sign in, begun and given up. What they show the person stays in memory, and is
//! then looked for where it must not be.

use std::time::Duration;

use cm_proto::{CodexSignIn, CodexSignInStep, CodexSignInWay, CodexStatus};

use super::account::{Account, codex_words};
use super::guest::Guest;
use super::traces::{self, Trace};
use super::{Walk, browser, seconds};

/// The browser is installed first where there is none.
const PERSON_LIMIT: Duration = Duration::from_secs(20 * 60);
const CANCEL_LIMIT: Duration = Duration::from_secs(20);
const READY_LIMIT: Duration = Duration::from_secs(3 * 60);

/// In what Codex's official sign-in asks for, whichever way.
const PAGES: [(&str, &str); 3] = [
    ("the sign-in page", "auth.openai.com/oauth/authorize?"),
    ("the page for the code", "auth.openai.com/codex/device"),
    ("what proves who asked", "code_challenge="),
];

pub async fn both_ways(walk: &Walk, account: &Account, guest: &Guest) -> Result<(), String> {
    account.start().await?;
    account
        .until_codex(
            "it is known that nobody is signed in",
            READY_LIMIT,
            |codex| codex.sign_in == CodexSignIn::SignedOut,
        )
        .await?;
    let mut traces: Vec<Trace> = PAGES
        .map(|(name, text)| Trace::new(name, text.to_owned()))
        .into();
    // Nobody opens those of a sign-in, so what an open one leaves is seen on two of our own. They
    // come first, and the browser is closed again: from when a sign-in begins until it is over,
    // its page waits for one.
    if browser::is_installed(guest).await? {
        if let Err(why) = browser::opens(account, guest).await {
            walk.report
                .check("two pages of our own in the browser", false, why);
        }
        let ours = browser::PAGES.map(|(name, told)| Trace::new(name, told.to_owned()));
        traces.extend(ours);
    } else {
        let line = "no browser yet, which the sign-in installs: run this again for pages in it";
        walk.report.line(line);
    }
    for way in [CodexSignInWay::Browser, CodexSignInWay::DeviceCode] {
        match one_way(account, guest, way).await {
            Ok(shown) => traces.extend(shown),
            Err(why) => {
                walk.report.check(&format!("sign in, {way:?}"), false, why);
                let _ = account.cancel_sign_in().await;
            }
        }
    }
    traces::search(&walk.report, &walk.home.root, "a sign-in", &traces);
    traces::search_linux(&walk.report, guest, &browser::PAGES).await
}

/// Begins one way until it is the person's turn, and gives it up; what must leave no trace.
async fn one_way(
    account: &Account,
    guest: &Guest,
    way: CodexSignInWay,
) -> Result<Vec<Trace>, String> {
    let report = &account.report;
    let wanted = account.browser_wanted();
    account.sign_in(way).await?;
    let took = account
        .until_codex("it is the person's turn", PERSON_LIMIT, |codex| {
            matches!(
                step(codex),
                Some(CodexSignInStep::Waiting { .. } | CodexSignInStep::Failed { .. })
            )
        })
        .await?;
    let codex = account.codex();
    let Some(CodexSignInStep::Waiting { user_code, page }) = codex.as_ref().and_then(step) else {
        let words = codex.as_ref().map(codex_words);
        return Err(format!("no sign-in to wait for: {words:?}"));
    };
    let has_both = user_code.is_some() && page.is_some();
    let is_asked = account.browser_wanted() > wanted;
    report.check(
        &format!("{way:?} gets as far as the person"),
        match way {
            CodexSignInWay::Browser => is_asked,
            CodexSignInWay::DeviceCode => has_both,
        },
        format!(
            "after {}; a code: {}, its page: {}, the window was asked for the browser: {is_asked}",
            seconds(took),
            user_code.is_some(),
            page.is_some()
        ),
    );
    let mut shown = Vec::new();
    if let Some(code) = user_code {
        shown.push(Trace::new("the code", code.clone()));
        shown.push(Trace::new(
            "the code without its dash",
            code.replace('-', ""),
        ));
    }
    let service = guest.facts().await?;
    account.cancel_sign_in().await?;
    let took = account
        .until_codex("it is given up", CANCEL_LIMIT, |codex| {
            codex.signing_in.is_none()
        })
        .await?;
    // The official server hears of it a moment later.
    tokio::time::sleep(Duration::from_secs(5)).await;
    let codex = account.codex();
    let now = guest.facts().await?;
    report.check(
        &format!("{way:?} is given up, and nobody is signed in"),
        codex.as_ref().is_some_and(|codex| {
            codex.signing_in.is_none() && codex.sign_in == CodexSignIn::SignedOut
        }),
        format!(
            "after {}: {:?}",
            seconds(took),
            codex.as_ref().map(codex_words)
        ),
    );
    report.check(
        &format!("the service goes on after {way:?}"),
        now.is_serving() && now.get("MainPID") == service.get("MainPID"),
        format!(
            "{} as process {}, {} before",
            now.get("state"),
            now.get("MainPID"),
            service.get("MainPID")
        ),
    );
    Ok(shown)
}

fn step(codex: &CodexStatus) -> Option<&CodexSignInStep> {
    codex.signing_in.as_ref().map(|signing_in| &signing_in.step)
}
