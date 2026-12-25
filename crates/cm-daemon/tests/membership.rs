//! Signing in to Claude Manager, through the daemon's protocol, against the in-process
//! stand-in for the account server: what may start, account registration (also of accounts
//! made offline or before signing in), renaming and deleting, working offline, sessions the
//! server ends, restarts, the profile, and the component manifest.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use cm_client::Client;
use cm_daemon::auth::fake::{FakeAccountServer, TURNSTILE_TOKEN};
use cm_platform::{MemoryStore, SecretStore};
use cm_proto::method;
use cm_proto::{
    AuthPurpose, AuthState, AuthStatus, ComponentId, DeleteInstance, ErrorCode, Event,
    InstallComponent, InstancePatch, InstanceState, NoticeCode, RegisterAccount, SendAuthCode,
    SetAvatar, SignIn, StartInstance, UpdateInstance, UpdateProfile,
};
use common::membership::{self, EMAIL};
use common::{TestDaemon, create_proxy, eventually, fast_timing, next_event, ready_instance};
use jiff::{SignedDuration, Timestamp};
use tempfile::TempDir;

struct Setup {
    server: FakeAccountServer,
    daemon: TestDaemon,
    client: Client,
}

/// A daemon and a server that knows `EMAIL`, not yet signed in.
async fn setup() -> Setup {
    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    let daemon = membership::daemon(&server, fast_timing()).await;
    let client = daemon.client().await;
    Setup {
        server,
        daemon,
        client,
    }
}

async fn signed_in() -> Setup {
    let setup = setup().await;
    let status = membership::sign_in(&setup.client, &setup.server, EMAIL).await;
    assert_eq!(status.state, AuthState::SignedIn, "{status:?}");
    setup
}

/// Waits until the server has exactly `wanted` as `EMAIL`'s accounts: ids and names.
async fn until_registered(server: &FakeAccountServer, wanted: &[(String, &str)]) {
    let wanted: Vec<(String, String)> = wanted
        .iter()
        .map(|(id, name)| (id.clone(), (*name).to_owned()))
        .collect();
    let deadline = tokio::time::Instant::now() + common::WAIT;
    loop {
        let accounts = server.accounts(EMAIL);
        if accounts == wanted {
            return;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "the server has {accounts:?}, not {wanted:?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn new_account(name: &str, proxy: cm_model::ProxyId) -> cm_proto::NewInstance {
    cm_proto::NewInstance {
        name: name.into(),
        proxy_id: Some(proxy),
        color: None,
        timezone: None,
        locale: None,
        follow_proxy_region: None,
        resources: Default::default(),
        share_sessions: true,
        sync_host_sessions: false,
        claude_version: None,
        has_claude: true,
        has_codex: false,
    }
}

async fn auth_status(client: &Client) -> AuthStatus {
    client.call::<method::AuthStatusGet>(()).await.unwrap()
}

async fn until_state(client: &Client, wanted: AuthState) -> AuthStatus {
    let deadline = tokio::time::Instant::now() + common::WAIT;
    loop {
        let status = auth_status(client).await;
        if status.state == wanted {
            return status;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "never became {wanted:?}: {status:?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

fn start(name: &str) -> StartInstance {
    StartInstance {
        instance: name.into(),
        wait: true,
    }
}

async fn running(client: &Client, name: &str) {
    client
        .call::<method::InstanceStart>(start(name))
        .await
        .unwrap();
}

async fn state_of(client: &Client, name: &str) -> InstanceState {
    client
        .call::<method::InstanceGet>(cm_proto::InstanceTarget {
            instance: name.into(),
        })
        .await
        .unwrap()
        .status
        .state
}

#[tokio::test]
async fn nothing_can_be_made_or_started_before_signing_in() {
    let Setup {
        client,
        daemon,
        server: _server,
        ..
    } = setup().await;
    let status = auth_status(&client).await;
    assert_eq!(status.state, AuthState::SignedOut);
    assert!(status.user.is_none());
    assert!(status.server.turnstile_url.ends_with("/turnstile"));
    let proxy = create_proxy(&client, "Proxy").await;
    let refused = client
        .call::<method::InstanceCreate>(new_account("Work", proxy))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::AuthRequired);
    let listed = client.call::<method::InstanceList>(()).await.unwrap();
    assert!(listed.is_empty(), "no account appeared");
    daemon.stop().await;
}

#[tokio::test]
async fn new_accounts_are_registered_and_may_start() {
    let Setup {
        server,
        daemon,
        client,
        ..
    } = signed_in().await;
    let status = auth_status(&client).await;
    let user = status.user.clone().unwrap();
    assert_eq!(user.email, EMAIL);

    let work = ready_instance(&client, "Work").await;
    until_registered(&server, &[(work.instance.id.to_string(), "Work")]).await;
    running(&client, "Work").await;

    let requests = server.requests();
    let registration = requests
        .iter()
        .find(|request| request.path == "/v1/accounts" && request.method == "POST")
        .unwrap();
    assert!(registration.authorized);
    assert_eq!(registration.platform.as_deref(), Some("macos"));
    assert!(
        registration
            .device
            .as_deref()
            .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok())
    );
    assert!(
        !requests.iter().any(|request| request.path == "/v1/ticket"),
        "no pass is asked for"
    );
    daemon.stop().await;
}

#[tokio::test]
async fn there_is_no_limit_on_accounts() {
    let Setup {
        server,
        daemon,
        client,
        ..
    } = signed_in().await;
    let mut wanted = Vec::new();
    for name in ["One", "Two", "Three", "Four"] {
        let view = ready_instance(&client, name).await;
        wanted.push((view.instance.id.to_string(), name));
    }
    until_registered(&server, &wanted).await;
    running(&client, "Four").await;
    daemon.stop().await;
}

#[tokio::test]
async fn renames_and_deletions_reach_the_server_even_after_it_was_away() {
    let Setup {
        server,
        daemon,
        client,
        ..
    } = signed_in().await;
    let work = ready_instance(&client, "Work").await;
    let home = ready_instance(&client, "Home").await;
    until_registered(
        &server,
        &[
            (work.instance.id.to_string(), "Work"),
            (home.instance.id.to_string(), "Home"),
        ],
    )
    .await;
    client
        .call::<method::InstanceUpdate>(UpdateInstance {
            id: work.instance.id,
            patch: InstancePatch {
                name: Some("Office".into()),
                ..InstancePatch::default()
            },
        })
        .await
        .unwrap();
    assert!(
        server
            .accounts(EMAIL)
            .contains(&(work.instance.id.to_string(), "Office".to_owned()))
    );

    server.set_unreachable(true);
    client
        .call::<method::InstanceDelete>(DeleteInstance {
            id: home.instance.id,
            confirm: home.instance.command(),
            delete_proxy: false,
        })
        .await
        .unwrap();
    assert_eq!(server.accounts(EMAIL).len(), 2, "the server was away");
    server.set_unreachable(false);
    eventually(|| async { server.accounts(EMAIL).len() == 1 }).await;
    assert_eq!(server.accounts(EMAIL)[0].0, work.instance.id.to_string());
    daemon.stop().await;
}

/// An older server still checks a subscription when an account is registered; the refusal
/// changes nothing here, and the next sync registers the account.
#[tokio::test]
async fn a_refused_registration_is_tried_again_with_the_next_sync() {
    let Setup {
        server,
        daemon,
        client,
        ..
    } = signed_in().await;
    server.fail_next("/v1/accounts", "subscription_expired");
    let work = ready_instance(&client, "Work").await;
    running(&client, "Work").await;
    until_registered(&server, &[(work.instance.id.to_string(), "Work")]).await;
    assert_eq!(auth_status(&client).await.state, AuthState::SignedIn);
    daemon.stop().await;
}

#[tokio::test]
async fn offline_everything_keeps_working_and_new_accounts_register_once_back() {
    let Setup {
        server,
        daemon,
        client,
        ..
    } = signed_in().await;
    let work = ready_instance(&client, "Work").await;
    running(&client, "Work").await;
    until_registered(&server, &[(work.instance.id.to_string(), "Work")]).await;

    server.set_unreachable(true);
    let mut events = client.subscribe(None).await.unwrap();
    eventually(|| async { auth_status(&client).await.offline_since.is_some() }).await;
    // However long the server stays away changes nothing.
    server.advance(SignedDuration::from_hours(24 * 31));
    let home = ready_instance(&client, "Home").await;
    running(&client, "Home").await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(state_of(&client, "Work").await, InstanceState::Running);
    let status = auth_status(&client).await;
    assert_eq!(status.state, AuthState::SignedIn, "{status:?}");
    assert_eq!(status.user.unwrap().email, EMAIL);
    let ended = tokio::time::timeout(
        Duration::from_millis(200),
        next_event(
            &mut events,
            |event| matches!(event, Event::Notice(notice) if notice.code == NoticeCode::AccessEnded),
        ),
    )
    .await;
    assert!(ended.is_err(), "nothing stops: {ended:?}");

    server.set_unreachable(false);
    until_registered(
        &server,
        &[
            (work.instance.id.to_string(), "Work"),
            (home.instance.id.to_string(), "Home"),
        ],
    )
    .await;
    eventually(|| async { auth_status(&client).await.offline_since.is_none() }).await;
    daemon.stop().await;
}

#[tokio::test]
async fn a_session_the_server_ends_signs_out_and_stops_accounts() {
    let Setup {
        server,
        daemon,
        client,
        ..
    } = signed_in().await;
    ready_instance(&client, "Work").await;
    running(&client, "Work").await;
    server.revoke_sessions(EMAIL);
    // Asking for something the server must answer finds out at once.
    let refused = client
        .call::<method::ProfileUpdate>(UpdateProfile {
            username: "Zoe".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::AuthRequired);
    let status = until_state(&client, AuthState::SignedOut).await;
    // The sign-in screen says why: an administrator ended it; no phone was paired.
    assert_eq!(
        status.ended,
        Some(cm_proto::SignInEnded {
            reason: cm_proto::SignInEndReason::Admin,
            phones: 0,
        })
    );
    assert!(daemon.secrets.session_secret().unwrap().is_none());
    eventually(|| async { state_of(&client, "Work").await == InstanceState::Stopped }).await;
    daemon.stop().await;
}

#[tokio::test]
async fn signing_out_forgets_the_session_and_stops_accounts_at_once() {
    let Setup {
        server,
        daemon,
        client,
        ..
    } = signed_in().await;
    let work = ready_instance(&client, "Work").await;
    running(&client, "Work").await;
    assert!(daemon.secrets.session_secret().unwrap().is_some());
    let mut events = client.subscribe(None).await.unwrap();
    let status = client.call::<method::AuthLogout>(()).await.unwrap();
    assert_eq!(status.state, AuthState::SignedOut);
    assert_eq!(status.ended, None, "signing out here is no news");
    let notice = next_event(
        &mut events,
        |event| matches!(event, Event::Notice(notice) if notice.code == NoticeCode::AccessEnded),
    )
    .await;
    let Event::Notice(notice) = notice else {
        unreachable!()
    };
    assert_eq!(notice.params["reason"], "auth_required");
    assert!(!notice.params.contains_key("seconds"), "no waiting");
    assert_eq!(notice.instance, Some(work.instance.id));
    eventually(|| async { state_of(&client, "Work").await == InstanceState::Stopped }).await;
    assert!(daemon.secrets.session_secret().unwrap().is_none());
    assert!(
        server
            .requests()
            .iter()
            .any(|request| request.path == "/v1/auth/logout")
    );
    let refused = client
        .call::<method::InstanceStart>(start("Work"))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::AuthRequired);
    daemon.stop().await;
}

/// Accounts made before membership existed (a daemon that checked nothing), then a daemon
/// on the same data folder that checks it.
async fn accounts_from_before(names: &[&str]) -> (Setup, Vec<cm_proto::InstanceView>) {
    let dir = TempDir::new().unwrap();
    let before = TestDaemon::start_in(dir, fast_timing()).await;
    let client = before.client().await;
    let mut views = Vec::new();
    for name in names {
        views.push(ready_instance(&client, name).await);
    }
    drop(client);
    let dir = before.stop().await;
    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    let daemon = membership::daemon_in(dir, &server, fast_timing()).await;
    let client = daemon.client().await;
    let refused = client
        .call::<method::InstanceStart>(start(names[0]))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::AuthRequired);
    membership::sign_in(&client, &server, EMAIL).await;
    (
        Setup {
            server,
            daemon,
            client,
        },
        views,
    )
}

#[tokio::test]
async fn the_first_sign_in_registers_the_accounts_already_here() {
    let (setup, views) = accounts_from_before(&["One", "Two", "Three"]).await;
    let Setup {
        server,
        daemon,
        client,
        ..
    } = setup;
    // Registered in slot order, under their names here.
    until_registered(
        &server,
        &[
            (views[0].instance.id.to_string(), "One"),
            (views[1].instance.id.to_string(), "Two"),
            (views[2].instance.id.to_string(), "Three"),
        ],
    )
    .await;
    running(&client, "Three").await;
    daemon.stop().await;
}

/// The server keeps an account with whoever registered it first; signed in as someone else,
/// the account still works here, as every account on this computer does.
#[tokio::test]
async fn another_persons_accounts_on_this_computer_stay_registered_to_them() {
    let Setup {
        server,
        daemon,
        client,
        ..
    } = signed_in().await;
    let one = ready_instance(&client, "One").await;
    until_registered(&server, &[(one.instance.id.to_string(), "One")]).await;
    client.call::<method::AuthLogout>(()).await.unwrap();
    let before = server.requests().len();
    server.create_user("other@example.com");
    membership::sign_in(&client, &server, "other@example.com").await;
    eventually(|| async {
        server.requests()[before..]
            .iter()
            .any(|request| request.path == "/v1/accounts" && request.method == "POST")
    })
    .await;
    running(&client, "One").await;
    assert!(server.accounts("other@example.com").is_empty());
    assert_eq!(server.accounts(EMAIL).len(), 1);
    assert_eq!(auth_status(&client).await.state, AuthState::SignedIn);
    daemon.stop().await;
}

#[tokio::test]
async fn a_restart_keeps_the_sign_in_even_offline() {
    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    let secrets = Arc::new(MemoryStore::new());
    let daemon = membership::daemon_with_secrets(
        TempDir::new().unwrap(),
        Arc::clone(&secrets),
        &server,
        fast_timing(),
    )
    .await;
    let client = daemon.client().await;
    membership::sign_in(&client, &server, EMAIL).await;
    ready_instance(&client, "Work").await;
    drop(client);
    let dir = daemon.stop().await;

    server.set_unreachable(true);
    let daemon =
        membership::daemon_with_secrets(dir, Arc::clone(&secrets), &server, fast_timing()).await;
    let client = daemon.client().await;
    let status = auth_status(&client).await;
    assert_eq!(status.state, AuthState::SignedIn, "{status:?}");
    assert_eq!(status.user.unwrap().email, EMAIL);
    running(&client, "Work").await;
    drop(client);
    let dir = daemon.stop().await;

    // An edited saved state is ignored: still signed in, but who it is waits for the server.
    let state = dir.path().join("data/auth/state.json");
    let mut saved: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&state).unwrap()).unwrap();
    let body = base64::engine::general_purpose::STANDARD
        .decode(saved["body"].as_str().unwrap())
        .unwrap();
    let mut body: serde_json::Value = serde_json::from_slice(&body).unwrap();
    body["offlineSince"] = serde_json::Value::from("2020-01-01T00:00:00Z");
    saved["body"] = base64::engine::general_purpose::STANDARD
        .encode(serde_json::to_vec(&body).unwrap())
        .into();
    std::fs::write(&state, serde_json::to_vec(&saved).unwrap()).unwrap();
    let daemon = membership::daemon_with_secrets(dir, secrets, &server, fast_timing()).await;
    let client = daemon.client().await;
    let status = auth_status(&client).await;
    assert_eq!(status.state, AuthState::SignedIn, "{status:?}");
    assert!(status.user.is_none(), "{status:?}");
    running(&client, "Work").await;
    server.set_unreachable(false);
    eventually(|| async { auth_status(&client).await.user.is_some() }).await;
    daemon.stop().await;
}

/// The server the stored sign-in names, read from the secret store.
fn stored_server(secrets: &MemoryStore) -> Option<String> {
    let bytes = secrets.session_secret().unwrap()?;
    let stored: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    Some(stored["server"].as_str().unwrap().to_owned())
}

#[tokio::test]
async fn a_sign_in_made_at_the_servers_former_address_carries_over() {
    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    let former = server.url().to_string();
    let current = format!("http://localhost:{}/", server.url().port().unwrap());
    let secrets = Arc::new(MemoryStore::new());
    let daemon = membership::daemon_with_secrets(
        TempDir::new().unwrap(),
        Arc::clone(&secrets),
        &server,
        fast_timing(),
    )
    .await;
    let client = daemon.client().await;
    membership::sign_in(&client, &server, EMAIL).await;
    ready_instance(&client, "Work").await;
    drop(client);
    let dir = daemon.stop().await;
    assert_eq!(stored_server(&secrets).as_deref(), Some(former.as_str()));

    // The update to a build for the new address: still signed in even before the server
    // answers, and the first renewal keeps the sign-in for the new address.
    let moved = || {
        server
            .config_at(&current)
            .with_former_urls(&[former.as_str()])
            .unwrap()
    };
    server.set_unreachable(true);
    let daemon =
        membership::daemon_with_config(dir, Arc::clone(&secrets), moved(), fast_timing()).await;
    let client = daemon.client().await;
    let status = auth_status(&client).await;
    assert_eq!(status.state, AuthState::SignedIn, "{status:?}");
    assert_eq!(status.server.url, current.trim_end_matches('/'));
    assert_eq!(status.user.unwrap().email, EMAIL);
    running(&client, "Work").await;
    server.set_unreachable(false);
    eventually(|| async { stored_server(&secrets).as_deref() == Some(current.as_str()) }).await;
    eventually(|| async { auth_status(&client).await.offline_since.is_none() }).await;
    assert_eq!(auth_status(&client).await.state, AuthState::SignedIn);
    drop(client);
    let dir = daemon.stop().await;

    // Any other address is another server: its sign-in is never sent there.
    let daemon = membership::daemon_with_config(
        dir,
        Arc::clone(&secrets),
        server.config_at(&former),
        fast_timing(),
    )
    .await;
    let client = daemon.client().await;
    assert_eq!(auth_status(&client).await.state, AuthState::SignedOut);
    drop(client);
    daemon.stop().await;
}

#[tokio::test]
async fn registration_signs_in_with_an_email_code() {
    let server = FakeAccountServer::start().await;
    let daemon = membership::daemon(&server, fast_timing()).await;
    let client = daemon.client().await;
    let email = "new@example.com";
    client
        .call::<method::AuthSendCode>(SendAuthCode {
            email: email.into(),
            purpose: AuthPurpose::Register,
            turnstile_token: TURNSTILE_TOKEN.into(),
        })
        .await
        .unwrap();
    let code = server.code_for(email).unwrap();
    let wrong = if code == "000000" { "111111" } else { "000000" };
    let refused = client
        .call::<method::AuthRegister>(RegisterAccount {
            email: email.into(),
            code: wrong.into(),
        })
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::EmailCodeInvalid);
    let status = client
        .call::<method::AuthRegister>(RegisterAccount {
            email: email.into(),
            code,
        })
        .await
        .unwrap();
    assert_eq!(status.state, AuthState::SignedIn);
    assert_eq!(status.user.unwrap().email, email);
    daemon.stop().await;
}

#[tokio::test]
async fn the_servers_refusals_reach_clients_under_their_own_codes() {
    let Setup {
        server,
        daemon,
        client,
        ..
    } = setup().await;
    server.fail_next("/v1/auth/code", "rate_limited");
    let limited = client
        .call::<method::AuthSendCode>(SendAuthCode {
            email: EMAIL.into(),
            purpose: AuthPurpose::Login,
            turnstile_token: TURNSTILE_TOKEN.into(),
        })
        .await
        .unwrap_err();
    assert_eq!(limited.code, ErrorCode::RateLimited);
    assert_eq!(limited.param("retryAfter"), Some("60"));
    let taken = client
        .call::<method::AuthSendCode>(SendAuthCode {
            email: EMAIL.into(),
            purpose: AuthPurpose::Register,
            turnstile_token: TURNSTILE_TOKEN.into(),
        })
        .await
        .unwrap_err();
    assert_eq!(taken.code, ErrorCode::EmailTaken);
    client
        .call::<method::AuthSendCode>(SendAuthCode {
            email: EMAIL.into(),
            purpose: AuthPurpose::Login,
            turnstile_token: TURNSTILE_TOKEN.into(),
        })
        .await
        .unwrap();
    let wrong = client
        .call::<method::AuthLogin>(SignIn {
            email: EMAIL.into(),
            code: "000000".into(),
        })
        .await;
    if server.code_for(EMAIL).as_deref() != Some("000000") {
        assert_eq!(wrong.unwrap_err().code, ErrorCode::EmailCodeInvalid);
    }
    let malformed = client
        .call::<method::AuthLogin>(SignIn {
            email: "not an email".into(),
            code: "123456".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(malformed.code, ErrorCode::InvalidRequest);
    server.set_unreachable(true);
    let away = client
        .call::<method::AuthLogin>(SignIn {
            email: EMAIL.into(),
            code: "123456".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(away.code, ErrorCode::ServerUnreachable);
    daemon.stop().await;
}

#[tokio::test]
async fn the_profile_and_its_picture() {
    let Setup {
        daemon,
        client,
        server: _server,
        ..
    } = signed_in().await;
    let mut events = client.subscribe(None).await.unwrap();
    let status = client
        .call::<method::ProfileUpdate>(UpdateProfile {
            username: "  Zoe  ".into(),
        })
        .await
        .unwrap();
    assert_eq!(status.user.unwrap().username, "Zoe");
    next_event(&mut events, |event| {
        matches!(event, Event::AuthChanged(status)
            if status.user.as_ref().is_some_and(|user| user.username == "Zoe"))
    })
    .await;

    let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0";
    let status = client
        .call::<method::ProfileSetAvatar>(SetAvatar {
            image: base64::engine::general_purpose::STANDARD.encode(png),
            mime: "image/png".into(),
        })
        .await
        .unwrap();
    let avatar = status.user.unwrap().avatar.unwrap();
    assert!(avatar.starts_with("data:image/png;base64,"), "{avatar}");
    let refused = client
        .call::<method::ProfileSetAvatar>(SetAvatar {
            image: base64::engine::general_purpose::STANDARD.encode(b"GIF89a"),
            mime: "image/gif".into(),
        })
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::AvatarInvalid);
    let status = client
        .call::<method::ProfileRemoveAvatar>(())
        .await
        .unwrap();
    assert!(status.user.unwrap().avatar.is_none());
    daemon.stop().await;
}

#[tokio::test]
async fn announcements_come_with_the_status() {
    let server = FakeAccountServer::start().await;
    server.set_announcements(vec![cm_proto::Announcement {
        id: "a1".into(),
        level: cm_proto::AnnouncementLevel::Warning,
        title: "Maintenance".into(),
        body: "Tonight".into(),
        starts_at: None,
        ends_at: Some(Timestamp::now() + SignedDuration::from_hours(1)),
    }]);
    let daemon = membership::daemon(&server, fast_timing()).await;
    let client = daemon.client().await;
    eventually(|| async { !auth_status(&client).await.announcements.is_empty() }).await;
    assert_eq!(
        auth_status(&client).await.announcements[0].title,
        "Maintenance"
    );
    daemon.stop().await;
}

#[tokio::test]
async fn announcements_for_who_is_signed_in_go_with_the_sign_in() {
    let Setup {
        server,
        daemon,
        client,
    } = setup().await;
    let announcement = |id: &str| cm_proto::Announcement {
        id: id.into(),
        level: cm_proto::AnnouncementLevel::Info,
        title: id.into(),
        body: "x".into(),
        starts_at: None,
        ends_at: None,
    };
    server.set_announcements(vec![announcement("all")]);
    server.set_seat_announcements(vec![announcement("seats")]);
    let shown = async || -> Vec<String> {
        let listed = auth_status(&client).await.announcements;
        listed.into_iter().map(|item| item.id).collect()
    };
    eventually(|| async { shown().await == ["all"] }).await;
    membership::sign_in(&client, &server, EMAIL).await;
    eventually(|| async { shown().await == ["all", "seats"] }).await;
    client.call::<method::AuthLogout>(()).await.unwrap();
    eventually(|| async { shown().await == ["all"] }).await;
    daemon.stop().await;
}

#[tokio::test]
async fn without_a_manifest_nothing_downloads() {
    let Setup {
        daemon,
        client,
        server: _server,
        ..
    } = signed_in().await;
    let mut events = client.subscribe(None).await.unwrap();
    client
        .call::<method::ComponentsInstall>(InstallComponent {
            id: ComponentId::Linux,
        })
        .await
        .unwrap();
    let failed = next_event(&mut events, |event| {
        matches!(event, Event::ComponentChanged(info)
            if info.id == ComponentId::Linux && matches!(info.state, cm_proto::ComponentState::Failed { .. }))
    })
    .await;
    let Event::ComponentChanged(info) = failed else {
        unreachable!()
    };
    let cm_proto::ComponentState::Failed { error } = info.state else {
        unreachable!()
    };
    assert_eq!(error.code, ErrorCode::DownloadFailed, "{error:?}");
    assert_eq!(error.param("component"), Some("Linux"));
    daemon.stop().await;
}

#[tokio::test]
async fn terminal_sessions_need_the_sign_in_too() {
    let Setup {
        daemon,
        client,
        server: _server,
        ..
    } = signed_in().await;
    let work = ready_instance(&client, "Work").await;
    client.call::<method::AuthLogout>(()).await.unwrap();
    let project = common::project_dir();
    common::share(&client, project.path(), work.instance.id).await;
    let refused = cm_client::attach(
        &daemon.options(),
        cm_proto::AttachParams {
            instance: "Work".into(),
            cwd: project.path().to_str().unwrap().into(),
            program: cm_proto::Program::Shell { argv: None },
            tty: None,
            env: Default::default(),
            origin: "test".into(),
            clipboard: false,
            sub_session: false,
        },
    )
    .await;
    let error = refused.err().expect("the session is refused");
    assert_eq!(error.code, ErrorCode::AuthRequired, "{error:?}");
    daemon.stop().await;
}
