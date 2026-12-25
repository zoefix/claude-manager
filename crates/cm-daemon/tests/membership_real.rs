//! The whole membership flow against the real account server of the backend repository,
//! running locally (docker compose: the server on 127.0.0.1:58080, Mailpit on 58025, with
//! Cloudflare's always-passing Turnstile test keys). Registers a new user each run.
//!
//! ```text
//! cargo test -p cm-daemon --features fake --test membership_real -- --ignored --nocapture
//! ```
//!
//! The run prints the email it registered.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use base64::Engine;
use cm_client::Client;
use cm_daemon::{
    Endpoints, Intervals, Membership, Options, RuntimeChoice, ServerConfig, SigningKeys,
};
use cm_proto::method;
use cm_proto::{
    AuthPurpose, AuthState, DeleteInstance, NewInstance, RegisterAccount, SendAuthCode, SetAvatar,
    SignIn, StartInstance, UpdateProfile,
};
use common::{TestDaemon, create_proxy, fast_timing, test_shortcuts};
use tempfile::TempDir;

const SERVER: &str = "http://127.0.0.1:58080";
const MAILPIT: &str = "http://127.0.0.1:58025";
const DEVELOPMENT_KEY: &str = "1427647942a6a4ea h1g4_sX4fmdxD27a-WLHpcNjoxVCYIrpVHodZBUWnuw";
/// What Cloudflare's test site key hands out.
const TURNSTILE: &str = "XXXX.DUMMY.TOKEN.XXXX";

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

async fn daemon() -> TestDaemon {
    let dir = TempDir::new().unwrap();
    let shortcuts = test_shortcuts(dir.path(), "/bin/zsh");
    let home = shortcuts.home.clone();
    let config = ServerConfig::new(
        &std::env::var("CM_TEST_SERVER_URL").unwrap_or_else(|_| SERVER.to_owned()),
        SigningKeys::parse(DEVELOPMENT_KEY).unwrap(),
    )
    .unwrap()
    .with_intervals(Intervals {
        refresh: Duration::from_secs(120),
        ..Intervals::default()
    });
    TestDaemon::launch_with(dir, |paths, secrets, open_app| Options {
        paths: paths.clone(),
        runtime: RuntimeChoice::Fake,
        secrets,
        home,
        timing: fast_timing(),
        shortcuts,
        endpoints: Endpoints {
            membership: Membership::Server(config),
            ..Endpoints::unchecked()
        },
        open_app,
    })
    .await
}

/// The newest code Mailpit holds for `email`, from a message other than `seen`, and the
/// message's id.
async fn code_for(email: &str, seen: Option<&str>) -> (String, String) {
    let http = reqwest::Client::new();
    let get = |url: url::Url| {
        let http = http.clone();
        async move {
            let bytes = http.get(url).send().await.unwrap().bytes().await.unwrap();
            serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()
        }
    };
    for _ in 0..100 {
        let mut search = url::Url::parse(&format!("{MAILPIT}/api/v1/search")).unwrap();
        search
            .query_pairs_mut()
            .append_pair("query", &format!("to:\"{email}\""))
            .append_pair("limit", "1");
        let found = get(search).await;
        if let Some(id) = found["messages"][0]["ID"]
            .as_str()
            .filter(|id| Some(*id) != seen)
        {
            let message =
                get(url::Url::parse(&format!("{MAILPIT}/api/v1/message/{id}")).unwrap()).await;
            let text = message["Text"].as_str().unwrap_or_default();
            if let Some(code) = text
                .split(|character: char| !character.is_ascii_digit())
                .find(|run| run.len() == 6)
            {
                return (code.to_owned(), id.to_owned());
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("no code arrived for {email}");
}

async fn send_code(client: &Client, email: &str, purpose: AuthPurpose) {
    client
        .call::<method::AuthSendCode>(SendAuthCode {
            email: email.into(),
            purpose,
            turnstile_token: TURNSTILE.into(),
        })
        .await
        .unwrap();
}

/// A complete 2×2 RGBA PNG, every pixel 200, 200, 200, 200.
const TINY_PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x02\0\0\0\x02\x08\x06\0\0\0\x72\xb6\x0d\x24\
\0\0\0\x0eIDAT\x78\xda\x63\x38\x01\x05\x0c\x30\x06\0\x70\x92\x0c\x81\x27\xa6\x83\x9a\0\0\0\0IEND\xae\x42\x60\x82";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the local account server and Mailpit"]
async fn the_whole_flow_against_the_local_server() {
    let email = format!(
        "cm-client-test-{}@example.com",
        jiff::Timestamp::now().as_second()
    );
    println!("registering {email}");
    let daemon = daemon().await;
    let client = daemon.client().await;

    send_code(&client, &email, AuthPurpose::Register).await;
    let (code, first_message) = code_for(&email, None).await;
    let status = client
        .call::<method::AuthRegister>(RegisterAccount {
            email: email.clone(),
            code,
        })
        .await
        .unwrap();
    assert_eq!(status.state, AuthState::SignedIn, "{status:?}");

    let proxy = create_proxy(&client, "Proxy").await;
    let view = client
        .call::<method::InstanceCreate>(NewInstance {
            name: "Work".into(),
            proxy_id: Some(proxy),
            color: None,
            timezone: Some("Asia/Taipei".into()),
            locale: None,
            follow_proxy_region: None,
            resources: Default::default(),
            share_sessions: true,
            sync_host_sessions: false,
            claude_version: None,
            has_claude: true,
            has_codex: false,
        })
        .await
        .unwrap();
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();

    let status = client
        .call::<method::ProfileUpdate>(UpdateProfile {
            username: "Client test".into(),
        })
        .await
        .unwrap();
    assert_eq!(status.user.unwrap().username, "Client test");
    let status = client
        .call::<method::ProfileSetAvatar>(SetAvatar {
            image: base64::engine::general_purpose::STANDARD.encode(TINY_PNG),
            mime: "image/png".into(),
        })
        .await
        .unwrap();
    let avatar = status.user.unwrap().avatar.unwrap();
    assert!(avatar.starts_with("data:image/"), "{avatar}");

    let status = client.call::<method::AuthLogout>(()).await.unwrap();
    assert_eq!(status.state, AuthState::SignedOut);
    send_code(&client, &email, AuthPurpose::Login).await;
    let (code, _) = code_for(&email, Some(&first_message)).await;
    let status = client
        .call::<method::AuthLogin>(SignIn {
            email: email.clone(),
            code,
        })
        .await
        .unwrap();
    assert_eq!(status.state, AuthState::SignedIn);

    client
        .call::<method::InstanceDelete>(DeleteInstance {
            id: view.instance.id,
            confirm: view.instance.command(),
            delete_proxy: true,
        })
        .await
        .unwrap();
    client.call::<method::AuthLogout>(()).await.unwrap();
    println!("registered and used {email}");
    daemon.stop().await;
}

/// Signs in to a user registered before (`CM_TEST_EMAIL`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the local account server, Mailpit and a registered user"]
async fn signs_in_and_out_of_an_existing_user() {
    let email = env("CM_TEST_EMAIL");
    let daemon = daemon().await;
    let client = daemon.client().await;
    let seen = code_for(&email, None).await.1;
    send_code(&client, &email, AuthPurpose::Login).await;
    let (code, _) = code_for(&email, Some(&seen)).await;
    let status = client
        .call::<method::AuthLogin>(SignIn {
            email: email.clone(),
            code,
        })
        .await
        .unwrap();
    assert_eq!(status.state, AuthState::SignedIn, "{status:?}");
    assert!(
        status.user.unwrap().avatar.is_some(),
        "the picture comes back"
    );
    let status = client.call::<method::AuthLogout>(()).await.unwrap();
    assert_eq!(status.state, AuthState::SignedOut);
    daemon.stop().await;
}
