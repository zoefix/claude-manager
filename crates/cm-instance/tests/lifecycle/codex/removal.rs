//! Taking an account's Codex out of Linux again.

use std::time::Duration;

use cm_instance::testing::CODEX_VERSION;
use cm_instance::{CodexError, CodexInstall};
use tokio::time::Instant;

use super::{
    LONG, SOON, holds, in_linux, install_state, installs, is_downloading, is_ready, reaches,
    refusal, restart, scripts, with_codex,
};
use crate::fixture::Fixture;

/// Taking it out once more changes nothing, and the person's records are still there.
#[tokio::test(start_paused = true)]
async fn codex_stays_out_until_it_is_wanted_again() {
    let fixture = with_codex(|_| {}).ready().await;
    fixture.runtime.codex_ready().await.unwrap();
    for _ in 0..2 {
        fixture.runtime.remove_codex(false).await.unwrap();
        assert_eq!(install_state(&fixture), CodexInstall::Waiting);
        in_linux(&fixture, |codex| {
            assert!(codex.installed.is_none() && codex.service.is_none());
            assert!(!codex.has_launcher && codex.has_records);
        });
    }
    let refusal = refusal(&fixture).await;
    assert!(
        matches!(refusal, CodexError::NotInstalled(_)),
        "{refusal:?}"
    );
    restart(&fixture).await;
    tokio::time::sleep(LONG).await;
    assert_eq!(installs(&fixture), 1);

    fixture.runtime.want_codex();
    fixture.runtime.codex_ready().await.unwrap();
    assert!(in_linux(&fixture, |codex| codex.has_records));
}

#[tokio::test(start_paused = true)]
async fn taking_codex_out_ends_an_install_under_way() {
    let fixture = with_codex(|os| os.codex.install_time = LONG).ready().await;
    reaches(&fixture, is_downloading).await;
    let asked = Instant::now();
    fixture.runtime.remove_codex(false).await.unwrap();
    assert!(asked.elapsed() < SOON, "{:?}", asked.elapsed());
    assert_eq!(install_state(&fixture), CodexInstall::Waiting);
    assert_eq!(holds(&fixture), 0);
    assert_eq!(scripts(&fixture), "files stop install stop remove");

    in_linux(&fixture, |codex| codex.install_time = Duration::ZERO);
    fixture.runtime.want_codex();
    reaches(&fixture, is_ready).await;
    assert_eq!(installs(&fixture), 2);
}

/// Here from an account that has no Codex any more, but still what one left behind.
#[tokio::test(start_paused = true)]
async fn the_records_go_only_when_that_is_asked_for() {
    let fixture = Fixture::new();
    in_linux(&fixture, |codex| {
        codex.installed = Some(CODEX_VERSION.into());
        codex.has_records = true;
    });
    let fixture = fixture.ready().await;
    for deletes_records in [false, true, true] {
        let runtime = &fixture.runtime;
        runtime.remove_codex(deletes_records).await.unwrap();
        in_linux(&fixture, |codex| {
            let told = codex.removals.last().unwrap();
            assert_eq!(told["deletes_records"] == "yes", deletes_records);
            assert_eq!(codex.has_records, !deletes_records);
            assert_eq!(codex.installed, None);
        });
    }
}
