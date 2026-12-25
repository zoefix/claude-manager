//! `cm auth` and what starting accounts says without a Claude Manager sign-in, against the
//! in-process stand-in for the account server.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use cm_daemon::auth::fake::{FakeAccountServer, TURNSTILE_TOKEN};
use cm_daemon::{Endpoints, Membership};
use cm_model::LanguagePreference;
use cm_proto::method;
use cm_proto::{
    AuthPurpose, NewInstance, NewProxy, PreferencesPatch, ResourcesPatch, SendAuthCode, SignIn,
};
use common::{TestDaemon, output, project_dir};

const STEP: Duration = Duration::from_millis(5);
const EMAIL: &str = "zoe@example.com";

async fn setup() -> (FakeAccountServer, TestDaemon) {
    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    let daemon = TestDaemon::with_endpoints(
        STEP,
        Endpoints {
            membership: Membership::Server(server.config()),
            ..Endpoints::unchecked()
        },
    )
    .await;
    daemon
        .client()
        .await
        .call::<method::PrefsUpdate>(PreferencesPatch {
            language: Some(LanguagePreference::En),
            ..PreferencesPatch::default()
        })
        .await
        .unwrap();
    (server, daemon)
}

async fn sign_in(daemon: &TestDaemon, server: &FakeAccountServer) {
    let client = daemon.client().await;
    client
        .call::<method::AuthSendCode>(SendAuthCode {
            email: EMAIL.into(),
            purpose: AuthPurpose::Login,
            turnstile_token: TURNSTILE_TOKEN.into(),
        })
        .await
        .unwrap();
    client
        .call::<method::AuthLogin>(SignIn {
            email: EMAIL.into(),
            code: server.code_for(EMAIL).unwrap(),
        })
        .await
        .unwrap();
}

async fn add_account(daemon: &TestDaemon) {
    let client = daemon.client().await;
    let proxy = client
        .call::<method::ProxyCreate>(NewProxy {
            name: "fake".into(),
            host: "127.0.0.1".into(),
            port: 1080,
            credentials: None,
            link: None,
            front: None,
        })
        .await
        .unwrap();
    client
        .call::<method::InstanceCreate>(NewInstance {
            name: "Test".into(),
            proxy_id: Some(proxy.id),
            color: None,
            timezone: Some("UTC".into()),
            locale: None,
            follow_proxy_region: None,
            resources: ResourcesPatch::default(),
            share_sessions: true,
            sync_host_sessions: false,
            claude_version: None,
            has_claude: true,
            has_codex: false,
        })
        .await
        .unwrap();
}

async fn run(daemon: &TestDaemon, args: &[&str]) -> std::process::Output {
    let project = project_dir();
    let mut command = daemon.cm(project.path());
    command.args(args);
    output(command).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn status_says_who_is_signed_in_and_signing_in_happens_in_the_app() {
    let (server, daemon) = setup().await;
    let signed_out = run(&daemon, &["auth", "status"]).await;
    assert_eq!(signed_out.status.code(), Some(1));
    let text = String::from_utf8_lossy(&signed_out.stdout);
    assert!(text.contains("Not signed in to Claude Manager."), "{text}");
    assert!(text.contains("Open the app to sign in"), "{text}");

    let login = run(&daemon, &["auth", "login"]).await;
    assert_ne!(login.status.code(), Some(0));
    let text = String::from_utf8_lossy(&login.stderr);
    assert!(
        text.contains("only the Claude Manager app can show"),
        "{text}"
    );

    sign_in(&daemon, &server).await;
    add_account(&daemon).await;
    let active = run(&daemon, &["auth", "status"]).await;
    assert_eq!(active.status.code(), Some(0));
    let text = String::from_utf8_lossy(&active.stdout);
    assert!(text.contains("Signed in to Claude Manager."), "{text}");
    assert!(text.contains(EMAIL), "{text}");
    for gone in ["Plan", "Accounts:", "until"] {
        assert!(!text.contains(gone), "{text}");
    }

    let json = run(&daemon, &["auth", "status", "--json"]).await;
    assert_eq!(json.status.code(), Some(0));
    let status: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert_eq!(status["state"], "signedIn");
    assert_eq!(status["user"]["email"], EMAIL);
    for gone in [
        "plan",
        "expiresAt",
        "accounts",
        "allowedAccounts",
        "ticketValidUntil",
    ] {
        assert!(status.get(gone).is_none(), "{status}");
    }
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn starting_without_a_sign_in_says_so() {
    let (server, daemon) = setup().await;
    sign_in(&daemon, &server).await;
    add_account(&daemon).await;
    let signed_out = run(&daemon, &["auth", "logout"]).await;
    assert_eq!(signed_out.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&signed_out.stdout).contains("Signed out"));

    let start = run(&daemon, &["start", "Test"]).await;
    assert_ne!(start.status.code(), Some(0));
    let text = String::from_utf8_lossy(&start.stderr);
    assert!(text.contains("Sign in first"), "{text}");

    let shell = run(&daemon, &["shell", "Test", "--", "true"]).await;
    assert_ne!(shell.status.code(), Some(0));
    let text = String::from_utf8_lossy(&shell.stderr);
    assert!(text.contains("Sign in first"), "{text}");
    daemon.stop().await;
}

/// A browser's GET of `url` (plain HTTP on this computer): the status and the `Location`.
async fn get(url: &str) -> (u16, Option<String>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let rest = url.strip_prefix("http://").unwrap();
    let (address, target) = rest.split_at(rest.find('/').unwrap());
    let mut stream = tokio::net::TcpStream::connect(address).await.unwrap();
    let request = format!("GET {target} HTTP/1.1\r\nHost: {address}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).await.unwrap();
    let answer = String::from_utf8_lossy(&answer).into_owned();
    let status = answer.split(' ').nth(1).unwrap().parse().unwrap();
    let location = answer
        .lines()
        .find_map(|line| {
            line.strip_prefix("location: ")
                .or_else(|| line.strip_prefix("Location: "))
        })
        .map(str::to_owned);
    (status, location)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn signs_in_in_the_browser_and_waits_for_it() {
    use std::io::BufRead;
    use std::process::Stdio;

    let (server, daemon) = setup().await;
    server.set_web_sign_in(cm_daemon::auth::fake::FakeWebSignIn::As(EMAIL.into()));
    let project = project_dir();
    let mut command = std::process::Command::new(common::cm_binary());
    command
        .current_dir(project.path())
        .envs(daemon.env())
        .args(["auth", "login", "--github", "--no-browser"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command.spawn().unwrap();
    let stdout = child.stdout.take().unwrap();
    let (url, stdout) = tokio::task::spawn_blocking(move || {
        let mut lines = std::io::BufReader::new(stdout);
        let mut text = String::new();
        loop {
            let mut line = String::new();
            assert_ne!(
                lines.read_line(&mut line).unwrap(),
                0,
                "no address in {text}"
            );
            text.push_str(&line);
            if let Some(url) = line.trim().strip_prefix("http") {
                return (format!("http{url}"), lines);
            }
        }
    })
    .await
    .unwrap();
    assert!(url.contains("/auth/app?method=github"), "{url}");
    let (status, back) = get(&url).await;
    assert_eq!(status, 302);
    let (status, _) = get(&back.unwrap()).await;
    assert_eq!(status, 200);
    let output = tokio::task::spawn_blocking(move || {
        let mut rest = String::new();
        std::io::Read::read_to_string(&mut stdout.into_inner(), &mut rest).unwrap();
        (child.wait().unwrap(), rest)
    })
    .await
    .unwrap();
    assert_eq!(output.0.code(), Some(0), "{}", output.1);
    assert!(
        output
            .1
            .contains(&format!("Signed in to Claude Manager as {EMAIL}.")),
        "{}",
        output.1
    );

    // Signed in, it says so and opens nothing.
    let again = run(&daemon, &["auth", "login", "--google", "--no-browser"]).await;
    assert_eq!(again.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&again.stdout).contains("Already signed in"));
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failed_sign_in_in_the_browser_says_why() {
    let (server, daemon) = setup().await;
    server.set_web_sign_in(cm_daemon::auth::fake::FakeWebSignIn::Fails(
        "access_denied".into(),
    ));
    let project = project_dir();
    let mut command = std::process::Command::new(common::cm_binary());
    command
        .current_dir(project.path())
        .envs(daemon.env())
        .args(["auth", "login", "--passkey", "--no-browser"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = command.spawn().unwrap();
    let stdout = child.stdout.take().unwrap();
    let url = tokio::task::spawn_blocking(move || {
        use std::io::BufRead;
        std::io::BufReader::new(stdout)
            .lines()
            .map(Result::unwrap)
            .find_map(|line| {
                line.trim()
                    .starts_with("http")
                    .then(|| line.trim().to_owned())
            })
            .unwrap()
    })
    .await
    .unwrap();
    let (_, back) = get(&url).await;
    get(&back.unwrap()).await;
    let output = tokio::task::spawn_blocking(move || child.wait_with_output().unwrap())
        .await
        .unwrap();
    assert_eq!(output.status.code(), Some(125));
    let text = String::from_utf8_lossy(&output.stderr);
    assert!(text.contains("cancelled in the browser"), "{text}");

    // A server that doesn't offer it is refused before anything starts.
    server.set_web_sign_in_methods(Some(cm_proto::SignInMethods::default()));
    let refused = run(&daemon, &["auth", "login", "--google", "--no-browser"]).await;
    assert_eq!(refused.status.code(), Some(125));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("doesn't offer"));
    daemon.stop().await;
}
