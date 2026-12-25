//! What a conversation finds: Codex installed and its one service listening, or why not.

use std::time::Duration;

use cm_instance::testing::{CODEX_VERSION, CodexService};
use cm_instance::{CodexError, InstanceError};
use tokio::time::Instant;

use super::{
    SOON, in_linux, installs, is_downloading, is_ready, reaches, refusal, restart, scripts,
    with_codex,
};
use crate::is_done;

#[tokio::test(start_paused = true)]
async fn a_codex_that_is_there_waits_for_nothing_and_is_not_installed_again() {
    let fixture = with_codex(|os| {
        os.codex.installed = Some(CODEX_VERSION.into());
        os.install_stalls = 1;
    });
    let fixture = fixture.ready().await;
    let asked = Instant::now();
    fixture.runtime.codex_ready().await.unwrap();
    assert!(asked.elapsed() < SOON, "{:?}", asked.elapsed());
    assert!(!is_done(&fixture.state()), "Claude Code still comes");

    restart(&fixture).await;
    reaches(&fixture, is_ready).await;
    assert_eq!(scripts(&fixture), "files start files");
}

/// Its settings count from the start, though Codex may trust them only then
/// (`codex/settings.py`).
#[tokio::test(start_paused = true)]
async fn linux_hears_where_a_conversation_is_about_to_open() {
    let fixture = with_codex(|os| os.codex.installed = Some(CODEX_VERSION.into()));
    let fixture = fixture.ready().await;
    fixture.runtime.codex_ready().await.unwrap();
    fixture.runtime.codex_ready_in("/work/app").await.unwrap();
    in_linux(&fixture, |codex| assert_eq!(codex.opens_in, ["/work/app"]));
}

#[tokio::test(start_paused = true)]
async fn conversations_wait_for_the_install_under_way() {
    let fixture = with_codex(|os| os.codex.install_time = Duration::from_secs(60));
    let fixture = fixture.ready().await;
    reaches(&fixture, is_downloading).await;
    let runtime = &fixture.runtime;
    let (first, second) = tokio::join!(runtime.codex_ready(), runtime.codex_ready());
    first.unwrap();
    second.unwrap();
    assert_eq!(installs(&fixture), 1);
    let service = CodexService {
        version: CODEX_VERSION.into(),
        locale: "C.UTF-8".into(),
    };
    in_linux(&fixture, |codex| assert_eq!(codex.service, Some(service)));
}

#[tokio::test(start_paused = true)]
async fn what_keeps_the_service_from_starting_is_told_in_its_own_words() {
    let settings = "invalid type: string \"loud\", expected a boolean";
    let service = "Address already in use (os error 98)";
    let fixture = with_codex(|os| {
        os.codex.installed = Some(CODEX_VERSION.into());
        os.codex.refused_settings = Some(settings.into());
        os.codex.service_failure = Some(service.into());
    });
    let fixture = fixture.ready().await;
    let refused = CodexError::Settings(settings.into());
    assert_eq!(refusal(&fixture).await, refused);
    // The person mends them, and the next conversation goes by that.
    in_linux(&fixture, |codex| codex.refused_settings = None);
    let failed = CodexError::Service(service.into());
    assert_eq!(refusal(&fixture).await, failed);
    in_linux(&fixture, |codex| codex.service_failure = None);
    fixture.runtime.codex_ready().await.unwrap();
    assert_eq!(installs(&fixture), 0);
}

#[tokio::test(start_paused = true)]
async fn the_accounts_mcp_servers_are_left_in_linux_for_as_long_as_it_has_codex() {
    let fixture = with_codex(|_| {}).ready().await;
    reaches(&fixture, is_ready).await;
    let servers = serde_json::json!({ "notes": { "command": "it's" }, "empty": {} });
    let servers = servers.as_object().unwrap();
    fixture.runtime.set_codex_servers(servers).await.unwrap();
    let piece = "\n[mcp_servers.notes]\ncommand = \"it's\"\n";
    in_linux(&fixture, |codex| {
        assert_eq!(codex.servers.len(), 1);
        assert_eq!(codex.servers["notes"], piece);
    });

    let none = serde_json::Map::new();
    fixture.runtime.set_codex_servers(&none).await.unwrap();
    in_linux(&fixture, |codex| assert!(codex.servers.is_empty()));

    fixture.runtime.remove_codex(false).await.unwrap();
    let before = scripts(&fixture);
    fixture.runtime.set_codex_servers(servers).await.unwrap();
    assert_eq!(scripts(&fixture), before);
}

#[tokio::test(start_paused = true)]
async fn codex_never_starts_linux() {
    let fixture = with_codex(|_| {}).created().await;
    let refused = [
        fixture.runtime.codex_ready().await,
        fixture.runtime.rest_codex().await.map(|_| ()),
        fixture.runtime.remove_codex(false).await,
        fixture
            .runtime
            .set_codex_servers(&serde_json::Map::new())
            .await,
    ];
    for result in refused {
        assert!(
            matches!(result, Err(InstanceError::NotRunning)),
            "{result:?}"
        );
    }
    assert_eq!(fixture.hypervisor.launches(), 0);
}

#[tokio::test(start_paused = true)]
async fn a_service_nobody_uses_ends_until_the_next_conversation() {
    let fixture = with_codex(|os| os.codex.installed = Some(CODEX_VERSION.into()));
    let fixture = fixture.ready().await;
    let runs = || in_linux(&fixture, |codex| codex.service.is_some());
    fixture.runtime.codex_ready().await.unwrap();
    in_linux(&fixture, |codex| codex.is_in_use = true);
    assert!(!fixture.runtime.rest_codex().await.unwrap());
    assert!(runs());

    in_linux(&fixture, |codex| codex.is_in_use = false);
    assert!(fixture.runtime.rest_codex().await.unwrap());
    assert!(!runs());
    fixture.runtime.codex_ready().await.unwrap();
    assert!(runs());
    assert_eq!(installs(&fixture), 0);
}

#[tokio::test(start_paused = true)]
async fn a_program_deleted_in_linux_comes_back_for_the_next_conversation() {
    let fixture = with_codex(|_| {}).ready().await;
    reaches(&fixture, is_ready).await;
    in_linux(&fixture, |codex| codex.installed = None);
    fixture.runtime.codex_ready().await.unwrap();
    assert_eq!(installs(&fixture), 2);
}

/// The conversations in its service end with the release they began with.
#[tokio::test(start_paused = true)]
async fn an_older_release_makes_way_and_its_service_follows_once_it_is_free() {
    let fixture = with_codex(|os| {
        os.provisioned = true;
        os.codex.installed = Some("0.1.0".into());
        os.codex.install_time = Duration::from_secs(60);
        os.codex.busy_renewals = 1;
    });
    let fixture = fixture.ready().await;
    reaches(&fixture, is_downloading).await;
    // Somebody types `codex` in a terminal meanwhile.
    in_linux(&fixture, |codex| {
        codex.service = Some(CodexService {
            version: "0.1.0".into(),
            locale: "C.UTF-8".into(),
        });
    });
    let release = || in_linux(&fixture, |codex| codex.service.clone().unwrap().version);
    reaches(&fixture, is_ready).await;
    assert_eq!(release(), "0.1.0");
    tokio::time::sleep(Duration::from_secs(61)).await;
    assert_eq!(release(), CODEX_VERSION);
}

#[tokio::test(start_paused = true)]
async fn a_new_language_reaches_the_service_once_nothing_goes_on_in_it() {
    let fixture = with_codex(|os| {
        os.codex.installed = Some(CODEX_VERSION.into());
        os.codex.busy_renewals = 1;
    });
    let fixture = fixture.ready().await;
    fixture.runtime.codex_ready().await.unwrap();
    let language = || in_linux(&fixture, |codex| codex.service.clone().unwrap().locale);
    fixture
        .runtime
        .set_environment("Asia/Tokyo", "ja_JP.UTF-8")
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_secs(59)).await;
    assert_eq!(language(), "C.UTF-8");
    // Whoever asks for Codex meanwhile does not put that off.
    fixture.runtime.want_codex();
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(language(), "ja_JP.UTF-8");
    assert_eq!(scripts(&fixture), "files start renew files renew");
}
