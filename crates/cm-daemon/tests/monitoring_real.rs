//! Reporting a team-managed seat end to end: the daemon, with accounts on cm-instance's fake
//! hypervisor, against the real account server of the backend repository running locally,
//! which pushes to a receiver in this test. Two Claude Manager users are registered through
//! Mailpit each run.
//!
//! The test resets the mailbox `seat@example.com` on the server it is pointed at (deleting it
//! and its events) and makes a receiver of its own, so point it only at a development server
//! with a database of its own:
//!
//! ```text
//! CM_TEST_SERVER_URL=http://127.0.0.1:58090        # started with CMB_MONITOR_ALLOW_LOCAL_RECEIVERS=true
//! CM_TEST_SERVER_KEYS=<backend>/.dev/signing-public.json
//! CM_TEST_MAILPIT_URL=http://127.0.0.1:58035
//! CM_TEST_ADMIN_USERNAME=… CM_TEST_ADMIN_PASSWORD=… CM_TEST_ADMIN_TOTP=<base32 secret>   # an owner
//! CM_TEST_DATABASE_URL=postgres://…/<database>     # read with psql
//! TMPDIR=/private/tmp/cmt cargo test -p cm-daemon --features fake --test monitoring_real -- --ignored --nocapture
//! ```
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use bytes::Bytes;
use cm_client::Client;
use cm_daemon::{
    Endpoints, Intervals, Membership, MonitoringIntervals, Options, RuntimeChoice, ServerConfig,
    SigningKeys,
};
use cm_instance::testing::{FakeHypervisor, MockSocks, SocksReply, fake_image};
use cm_model::{
    Environment, HardwareArch, HardwareProfile, InstanceId, InstanceName, Locale, Resources,
    Timezone,
};
use cm_proto::method;
use cm_proto::{
    AuthPurpose, AuthState, AuthStatus, InstancePatch, InstanceStatus, InstanceTarget, NewProxy,
    PreferencesPatch, RegisterAccount, SendAuthCode, StartInstance, StopInstance, UpdateInstance,
};
use cm_store::{NewInstanceRecord, Store};
use cm_vm::{Hypervisor, HypervisorCaps, LaunchedVm, VmError, VmSpec};
use common::real::{exit_ip_service, own_choice, real_timing};
use common::{TestDaemon, test_shortcuts};
use hmac::{Hmac, KeyInit, Mac};
use http_body_util::{BodyExt, Full};
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::TokioIo;
use reqwest::Method;
use serde_json::{Value, json};
use sha2::Sha256;
use tempfile::TempDir;
use tokio::net::TcpListener;
use tokio::time::Instant;

const SEAT: &str = "seat@example.com";
const OTHER: &str = "other@example.com";
const RECEIVER_PREFIX: &str = "monitoring_real";
/// Deliveries run every 5 seconds; a failed one waits a minute.
const LONG_WAIT: Duration = Duration::from_secs(90);
const SESSION: &str = "0f6c2a8e-3b1d-4c47-9a63-1e5c0b7d2f90";
const SECOND_SESSION: &str = "7d0b6f1e-52c4-4e8a-b1a9-5c3e2f4d6a17";

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

fn http() -> reqwest::Client {
    reqwest::Client::builder().no_proxy().build().unwrap()
}

/// Polls `condition` every quarter second until it holds, failing after [`LONG_WAIT`].
async fn until<F, Fut>(what: &str, mut condition: F)
where
    F: FnMut() -> Fut,
    Fut: Future<Output = bool>,
{
    let deadline = Instant::now() + LONG_WAIT;
    while !condition().await {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unix_now() -> u64 {
    u64::try_from(jiff::Timestamp::now().as_second()).unwrap()
}

// --- Admin API ---

/// RFC 4648 base32, as TOTP secrets are written.
fn base32(text: &str) -> Vec<u8> {
    let mut bits: u64 = 0;
    let mut count = 0;
    let mut bytes = Vec::new();
    for character in text.trim().trim_end_matches('=').chars() {
        let upper = character.to_ascii_uppercase();
        let value = match upper {
            'A'..='Z' => upper as u8 - b'A',
            '2'..='7' => upper as u8 - b'2' + 26,
            _ => panic!("the TOTP secret is not base32"),
        };
        bits = (bits << 5) | u64::from(value);
        count += 5;
        if count >= 8 {
            count -= 8;
            bytes.push((bits >> count) as u8);
            bits &= (1 << count) - 1;
        }
    }
    bytes
}

/// RFC 6238: SHA-1, six digits, 30-second steps.
fn totp(secret: &[u8], unix: u64) -> String {
    let mut mac = Hmac::<sha1::Sha1>::new_from_slice(secret).unwrap();
    mac.update(&(unix / 30).to_be_bytes());
    let digest = mac.finalize().into_bytes();
    let offset = usize::from(digest[digest.len() - 1] & 0x0f);
    let code = u32::from_be_bytes(digest[offset..offset + 4].try_into().unwrap()) & 0x7fff_ffff;
    format!("{:06}", code % 1_000_000)
}

/// Signed in to the admin API as an owner: the session cookie and the CSRF token.
struct Admin {
    http: reqwest::Client,
    api: String,
    cookie: String,
    csrf: String,
}

impl Admin {
    async fn sign_in(server: &str) -> Self {
        let http = http();
        let api = format!("{}/admin/api/v1", server.trim_end_matches('/'));
        let secret = base32(&env("CM_TEST_ADMIN_TOTP"));
        for _ in 0..3 {
            let body = json!({
                "username": env("CM_TEST_ADMIN_USERNAME"),
                "password": env("CM_TEST_ADMIN_PASSWORD"),
                "totp": totp(&secret, unix_now()),
            });
            let response = http
                .post(format!("{api}/auth/login"))
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(body.to_string())
                .send()
                .await
                .unwrap();
            let status = response.status();
            let cookie = response
                .headers()
                .get_all(reqwest::header::SET_COOKIE)
                .iter()
                .filter_map(|value| value.to_str().ok())
                .filter_map(|value| value.split(';').next())
                .find(|pair| pair.starts_with("cmb_admin="))
                .map(str::to_owned);
            let answer: Value = serde_json::from_slice(&response.bytes().await.unwrap()).unwrap();
            if status.is_success() {
                return Self {
                    http,
                    api,
                    cookie: cookie.expect("the sign-in sets the session cookie"),
                    csrf: answer["csrfToken"].as_str().unwrap().to_owned(),
                };
            }
            // A code works once; someone may have just used this one.
            assert_eq!(
                answer["error"]["code"], "totp_invalid",
                "admin sign-in: {status} {}",
                answer["error"]["code"]
            );
            let next_step = (unix_now() / 30 + 1) * 30;
            tokio::time::sleep(Duration::from_secs(next_step - unix_now() + 1)).await;
        }
        panic!("no TOTP code was accepted");
    }

    async fn call(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, &str)],
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut url = url::Url::parse(&format!("{}{path}", self.api)).unwrap();
        if !query.is_empty() {
            url.query_pairs_mut().extend_pairs(query);
        }
        let mut request = self
            .http
            .request(method.clone(), url)
            .header(reqwest::header::COOKIE, &self.cookie);
        if method != Method::GET {
            request = request.header("X-CSRF-Token", &self.csrf);
        }
        if let Some(body) = body {
            request = request
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(body.to_string());
        }
        let response = request.send().await.unwrap();
        let status = StatusCode::from_u16(response.status().as_u16()).unwrap();
        let bytes = response.bytes().await.unwrap();
        let value = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap()
        };
        (status, value)
    }

    async fn get(&self, path: &str, query: &[(&str, &str)]) -> Value {
        let (status, value) = self.call(Method::GET, path, query, None).await;
        assert!(status.is_success(), "GET {path}: {status} {value}");
        value
    }

    async fn send(&self, method: Method, path: &str, body: Option<Value>) -> Value {
        let (status, value) = self.call(method.clone(), path, &[], body).await;
        assert!(status.is_success(), "{method} {path}: {status} {value}");
        value
    }

    async fn mailbox(&self, id: &str) -> Value {
        self.get(&format!("/monitoring/mailboxes/{id}"), &[]).await
    }

    /// The mailbox's stored events, oldest first.
    async fn events(&self, mailbox: &str) -> Vec<Value> {
        let mut events = Vec::new();
        for page in 1.. {
            let page = page.to_string();
            let listed = self
                .get(
                    &format!("/monitoring/mailboxes/{mailbox}/events"),
                    &[
                        ("page", &page),
                        ("pageSize", "100"),
                        ("sort", "occurredAt:asc"),
                    ],
                )
                .await;
            let items = listed["items"].as_array().unwrap().clone();
            let is_last = items.len() < 100;
            events.extend(items);
            if is_last {
                break;
            }
        }
        events
    }
}

// --- The receiver ---

#[derive(Debug, Clone)]
struct Delivery {
    headers: HashMap<String, String>,
    body: Bytes,
    verified: bool,
}

#[derive(Default)]
struct ReceiverState {
    secret: Mutex<Option<String>>,
    deliveries: Mutex<Vec<Delivery>>,
}

/// An HTTP receiver that keeps every push and answers 401 to a bad signature, as
/// `docs/monitoring-events.md` asks receivers to.
struct Receiver {
    address: SocketAddr,
    state: Arc<ReceiverState>,
    task: tokio::task::JoinHandle<()>,
}

fn signature(secret: &str, timestamp: &str, body: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(timestamp.as_bytes());
    mac.update(b".");
    mac.update(body);
    format!("sha256={}", hex(&mac.finalize().into_bytes()))
}

async fn receive(state: &ReceiverState, request: Request<Incoming>) -> Response<Full<Bytes>> {
    let (parts, body) = request.into_parts();
    let body = body.collect().await.unwrap().to_bytes();
    let headers: HashMap<String, String> = parts
        .headers
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_owned(),
                value.to_str().unwrap_or_default().to_owned(),
            )
        })
        .collect();
    let header = |name: &str| headers.get(name).cloned().unwrap_or_default();
    let secret = state.secret.lock().unwrap().clone();
    let verified = secret.is_some_and(|secret| {
        signature(&secret, &header("x-cm-timestamp"), &body) == header("x-cm-signature")
    });
    state.deliveries.lock().unwrap().push(Delivery {
        headers,
        body,
        verified,
    });
    let status = if verified {
        StatusCode::NO_CONTENT
    } else {
        StatusCode::UNAUTHORIZED
    };
    Response::builder()
        .status(status)
        .body(Full::new(Bytes::new()))
        .unwrap()
}

impl Receiver {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let state = Arc::new(ReceiverState::default());
        let shared = Arc::clone(&state);
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let state = Arc::clone(&shared);
                tokio::spawn(async move {
                    let service = service_fn(move |request| {
                        let state = Arc::clone(&state);
                        async move { Ok::<_, std::convert::Infallible>(receive(&state, request).await) }
                    });
                    let _ = http1::Builder::new()
                        .serve_connection(TokioIo::new(stream), service)
                        .await;
                });
            }
        });
        Self {
            address,
            state,
            task,
        }
    }

    fn url(&self) -> String {
        format!("http://{}/events", self.address)
    }

    fn deliveries(&self) -> Vec<Delivery> {
        self.state.deliveries.lock().unwrap().clone()
    }

    /// Every event pushed, in the order received.
    fn events(&self) -> Vec<Value> {
        self.deliveries()
            .iter()
            .filter(|delivery| delivery.verified)
            .flat_map(|delivery| {
                let body: Value = serde_json::from_slice(&delivery.body).unwrap();
                body["events"].as_array().unwrap().clone()
            })
            .collect()
    }
}

// --- Daemons ---

/// Gives each account a fake hypervisor of its own: the guests of one fake hypervisor share
/// one disk, so one Claude sign-in.
struct PerAccount {
    by_account: Mutex<HashMap<String, Arc<FakeHypervisor>>>,
    fallback: Arc<FakeHypervisor>,
}

impl PerAccount {
    fn pick(&self, spec: &VmSpec) -> Arc<FakeHypervisor> {
        self.by_account
            .lock()
            .unwrap()
            .get(&spec.id)
            .cloned()
            .unwrap_or_else(|| Arc::clone(&self.fallback))
    }
}

#[async_trait]
impl Hypervisor for PerAccount {
    fn caps(&self) -> HypervisorCaps {
        self.fallback.caps()
    }

    async fn prepare(&self, spec: &VmSpec) -> Result<(), VmError> {
        self.pick(spec).prepare(spec).await
    }

    async fn launch(&self, spec: VmSpec) -> Result<LaunchedVm, VmError> {
        self.pick(&spec).launch(spec).await
    }
}

/// One computer: a daemon whose accounts, named in order, each have a Linux of their own.
struct Computer {
    daemon: TestDaemon,
    client: Client,
    linux: Vec<Arc<FakeHypervisor>>,
    ids: Vec<InstanceId>,
    _socks: MockSocks,
    _home: TempDir,
}

fn intervals() -> Intervals {
    Intervals {
        // The server allows 120 passes an hour per session.
        refresh: Duration::from_secs(120),
        monitoring: MonitoringIntervals {
            send: Duration::from_millis(250),
            heartbeat: Duration::from_secs(2),
            ..MonitoringIntervals::default()
        },
        ..Intervals::default()
    }
}

fn server_config() -> ServerConfig {
    let keys = std::fs::read_to_string(env("CM_TEST_SERVER_KEYS")).unwrap();
    ServerConfig::new(
        &env("CM_TEST_SERVER_URL"),
        SigningKeys::parse(&keys).unwrap(),
    )
    .unwrap()
    .with_intervals(intervals())
}

impl Computer {
    async fn start(names: &[&str]) -> Self {
        let linux: Vec<Arc<FakeHypervisor>> = names
            .iter()
            .map(|_| Arc::new(FakeHypervisor::default()))
            .collect();
        let routes = Arc::new(PerAccount {
            by_account: Mutex::new(HashMap::new()),
            fallback: Arc::clone(&linux[0]),
        });
        let socks = MockSocks::start().await;
        // The startup probe asks the first DNS resolver through the proxy.
        socks.reply("8.8.8.8", 53, SocksReply::Echo);
        let home = tempfile::Builder::new().prefix("home").tempdir().unwrap();
        let dir = TempDir::new().unwrap();
        let shortcuts = test_shortcuts(dir.path(), "/bin/zsh");
        let mac_home = home.path().to_owned();
        let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
        let (created, accounts) = std::sync::mpsc::channel();
        let runtime = RuntimeChoice::Hypervisor(Arc::clone(&routes) as _);
        let guests = linux.clone();
        let daemon = TestDaemon::launch_with(dir, move |paths, secrets, open_app| {
            fake_image(
                &paths.components_dir().join("linux"),
                &paths.downloads_dir(),
            );
            let mut store = Store::open(&paths.state_db()).unwrap();
            for (index, name) in names.iter().enumerate() {
                let seed = [0x40 + u8::try_from(index).unwrap(); 32];
                let account = store
                    .create_instance(NewInstanceRecord {
                        id: InstanceId::generate(),
                        name: InstanceName::parse(name).unwrap(),
                        color: None,
                        proxy_id: None,
                        environment: Environment {
                            timezone: Timezone::utc(),
                            locale: Locale::parse(Locale::DEFAULT).unwrap(),
                        },
                        resources: Resources::DEFAULT,
                        hardware: HardwareProfile::generate(HardwareArch::host(), seed, &[])
                            .unwrap(),
                        share_sessions: false,
                        sync_host_sessions: false,
                        claude_version: None,
                        disk_location: None,
                        has_claude: true,
                        has_codex: false,
                        created_at: jiff::Timestamp::now(),
                    })
                    .unwrap();
                own_choice(&mut store, &account);
                routes
                    .by_account
                    .lock()
                    .unwrap()
                    .insert(account.id.to_string(), Arc::clone(&guests[index]));
                created.send(account.id).unwrap();
            }
            Options {
                paths: paths.clone(),
                runtime,
                secrets,
                home: mac_home,
                timing: real_timing(),
                shortcuts,
                endpoints: Endpoints {
                    exit_ip: exit_ip_service(),
                    membership: Membership::Server(server_config()),
                    ..Endpoints::unchecked()
                },
                open_app,
            }
        })
        .await;
        let ids: Vec<InstanceId> = accounts.try_iter().collect();
        let client = daemon.client().await;
        client
            .call::<method::PrefsUpdate>(PreferencesPatch {
                idle_stop_minutes: Some(0),
                ..PreferencesPatch::default()
            })
            .await
            .unwrap();
        let address = socks.address();
        let proxy = client
            .call::<method::ProxyCreate>(NewProxy {
                name: "Proxy".into(),
                host: address.ip().to_string(),
                port: address.port(),
                credentials: None,
                link: None,
                front: None,
            })
            .await
            .unwrap()
            .id;
        for id in &ids {
            client
                .call::<method::InstanceUpdate>(UpdateInstance {
                    id: *id,
                    patch: InstancePatch {
                        proxy_id: Some(proxy),
                        ..InstancePatch::default()
                    },
                })
                .await
                .unwrap();
        }
        Self {
            daemon,
            client,
            linux,
            ids,
            _socks: socks,
            _home: home,
        }
    }

    fn device(&self) -> String {
        let path = self.daemon.paths.data_dir().join("auth").join("device-id");
        std::fs::read_to_string(path).unwrap().trim().to_owned()
    }

    /// Linux of the `index`th account is signed in to Claude as `email`.
    fn sign_in_to_claude(&self, index: usize, email: &str) {
        self.linux[index].os.lock().unwrap().signed_in_email = Some(email.to_owned());
    }

    fn write_hook_lines(&self, index: usize, lines: Vec<String>) {
        self.linux[index]
            .os
            .lock()
            .unwrap()
            .monitor_events
            .extend(lines);
    }

    async fn start_account(&self, name: &str) {
        self.client
            .call::<method::InstanceStart>(StartInstance {
                instance: name.into(),
                wait: true,
            })
            .await
            .unwrap();
    }

    async fn stop_account(&self, name: &str) {
        self.client
            .call::<method::InstanceStop>(StopInstance {
                instance: name.into(),
                force: false,
            })
            .await
            .unwrap();
    }

    async fn status(&self, name: &str) -> InstanceStatus {
        self.client
            .call::<method::InstanceGet>(InstanceTarget {
                instance: name.into(),
            })
            .await
            .unwrap()
            .status
    }

    async fn stop(self) {
        self.daemon.stop().await;
    }
}

/// The newest six-digit code Mailpit holds for `email`.
async fn code_for(email: &str) -> String {
    let http = http();
    let mailpit = env("CM_TEST_MAILPIT_URL");
    let mailpit = mailpit.trim_end_matches('/');
    let get = |url: url::Url| {
        let http = http.clone();
        async move {
            let bytes = http.get(url).send().await.unwrap().bytes().await.unwrap();
            serde_json::from_slice::<Value>(&bytes).unwrap()
        }
    };
    for _ in 0..100 {
        let mut search = url::Url::parse(&format!("{mailpit}/api/v1/search")).unwrap();
        search
            .query_pairs_mut()
            .append_pair("query", &format!("to:\"{email}\""))
            .append_pair("limit", "1");
        if let Some(id) = get(search).await["messages"][0]["ID"].as_str() {
            let message =
                get(url::Url::parse(&format!("{mailpit}/api/v1/message/{id}")).unwrap()).await;
            let text = message["Text"].as_str().unwrap_or_default().to_owned();
            if let Some(code) = text
                .split(|character: char| !character.is_ascii_digit())
                .find(|run| run.len() == 6)
            {
                return code.to_owned();
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("no code arrived for {email}");
}

/// Registers a new Claude Manager user, as the app does (Turnstile is off).
async fn sign_up(client: &Client, email: &str) -> AuthStatus {
    client
        .call::<method::AuthSendCode>(SendAuthCode {
            email: email.into(),
            purpose: AuthPurpose::Register,
            turnstile_token: String::new(),
        })
        .await
        .unwrap();
    let code = code_for(email).await;
    let status = client
        .call::<method::AuthRegister>(RegisterAccount {
            email: email.into(),
            code,
        })
        .await
        .unwrap();
    assert_eq!(status.state, AuthState::SignedIn, "{status:?}");
    status
}

/// A line as the hook writes it; `step` keeps the lines of one batch in order.
fn hook_line(session: &str, event: &str, kind: Option<&str>, step: i64) -> String {
    json!({
        "v": 1,
        "event": event,
        "session": session,
        "project": "my-app",
        "kind": kind,
        "at": jiff::Timestamp::now().as_millisecond() + step,
    })
    .to_string()
}

/// A line as `cm` writes it; `category` only on a `Refusal`.
fn cm_line(session: &str, event: &str, category: Option<Value>, step: i64) -> String {
    let mut line = json!({
        "v": 1,
        "src": "cm",
        "event": event,
        "session": session,
        "project": "my-app",
        "at": jiff::Timestamp::now().as_millisecond() + step,
    });
    if let Some(category) = category {
        line["category"] = category;
    }
    line.to_string()
}

/// `(type, activity or reason)` of the events about `account`.
fn story(events: &[Value], account: &str) -> Vec<(String, Option<String>)> {
    events
        .iter()
        .filter(|event| event["account"] == account)
        .map(|event| {
            let detail = event["activity"]
                .as_str()
                .or_else(|| event["reason"].as_str())
                .map(str::to_owned);
            (event["type"].as_str().unwrap().to_owned(), detail)
        })
        .collect()
}

fn step(kind: &str, detail: Option<&str>) -> (String, Option<String>) {
    (kind.to_owned(), detail.map(str::to_owned))
}

// --- The database ---

fn psql(query: &str) -> String {
    let mut command = std::process::Command::new("psql");
    command
        .args(["-X", "-At", "-v", "ON_ERROR_STOP=1", "-d"])
        .arg(env("CM_TEST_DATABASE_URL"))
        .args(["-c", query]);
    let output = cm_platform::std_child_output(&mut command).expect("psql runs");
    assert!(
        output.status.success(),
        "psql: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

/// The tables whose rows, as text, contain `needle` (any case), with how many.
fn tables_mentioning(needle: &str) -> Vec<String> {
    assert!(
        needle
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || "@.-".contains(character))
    );
    let query = format!(
        "SELECT table_name || '=' || (xpath('/row/c/text()', query_to_xml(format(
           'SELECT count(*) AS c FROM %I AS t WHERE t::text ILIKE %L', table_name, '%{needle}%'),
           false, true, '')))[1]::text
         FROM information_schema.tables
         WHERE table_schema = 'public' AND table_type = 'BASE TABLE' ORDER BY table_name"
    );
    psql(&query)
        .lines()
        .filter(|line| !line.ends_with("=0"))
        .map(str::to_owned)
        .collect()
}

// --- The test ---

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the local account server with local receivers allowed, Mailpit, an owner admin and psql"]
async fn a_seat_is_reported_through_the_real_server_to_its_receiver() {
    let server = env("CM_TEST_SERVER_URL");
    let admin = Admin::sign_in(&server).await;
    admin
        .send(
            Method::PATCH,
            "/settings",
            Some(json!({"turnstile": {"enabled": false}})),
        )
        .await;

    // A fresh mailbox for the seat, pushing to this test's receiver.
    let receiver = Receiver::start().await;
    let found = admin
        .get("/monitoring/mailboxes", &[("q", SEAT), ("pageSize", "100")])
        .await;
    for mailbox in found["items"].as_array().unwrap() {
        if mailbox["email"] == SEAT {
            let id = mailbox["id"].as_str().unwrap();
            admin
                .send(Method::DELETE, &format!("/monitoring/mailboxes/{id}"), None)
                .await;
        }
    }
    let receivers = admin
        .get("/monitoring/receivers", &[("pageSize", "100")])
        .await;
    for old in receivers["items"].as_array().unwrap() {
        if old["name"].as_str().unwrap().starts_with(RECEIVER_PREFIX) && old["mailboxes"] == 0 {
            let id = old["id"].as_str().unwrap();
            admin
                .send(Method::DELETE, &format!("/monitoring/receivers/{id}"), None)
                .await;
        }
    }
    let stamp = jiff::Timestamp::now().as_second();
    let created = admin
        .send(
            Method::POST,
            "/monitoring/receivers",
            Some(json!({"name": format!("{RECEIVER_PREFIX} {stamp}"), "url": receiver.url()})),
        )
        .await;
    *receiver.state.secret.lock().unwrap() = Some(created["secret"].as_str().unwrap().to_owned());
    let test = admin
        .send(
            Method::POST,
            &format!(
                "/monitoring/receivers/{}/test",
                created["receiver"]["id"].as_str().unwrap()
            ),
            None,
        )
        .await;
    assert_eq!(
        test["ok"], true,
        "the receiver answers the signed ping: {test}"
    );
    let mailbox = admin
        .send(
            Method::POST,
            "/monitoring/mailboxes",
            Some(json!({
                "email": SEAT,
                "note": RECEIVER_PREFIX,
                "receiverId": created["receiver"]["id"],
            })),
        )
        .await;
    let mailbox_id = mailbox["id"].as_str().unwrap().to_owned();

    // The first user's computer: "Seat" signed in to Claude as the seat, "Other" as an address
    // nobody listed.
    let first_email = format!("cm-monitoring-{stamp}-a@example.com");
    let first = Computer::start(&["Seat", "Other"]).await;
    let status = sign_up(&first.client, &first_email).await;
    let first_user = status.user.unwrap().id;
    println!("registered {first_email}");
    let (seat, other) = (first.ids[0].to_string(), first.ids[1].to_string());
    let first_device = first.device();
    first.sign_in_to_claude(0, SEAT);
    first.sign_in_to_claude(1, OTHER);
    first.start_account("Seat").await;
    first.start_account("Other").await;
    until("the seat to be monitored", || async {
        first.status("Seat").await.monitored
    })
    .await;
    let other_status = first.status("Other").await;
    assert_eq!(other_status.signed_in_as.as_deref(), Some(OTHER));
    assert!(!other_status.monitored, "only the seat is monitored");
    until("the hook in the seat's Linux", || async {
        first.linux[0].os.lock().unwrap().monitor_files.is_some()
    })
    .await;
    let session_lines = |session: &str| {
        vec![
            hook_line(session, "SessionStart", None, 0),
            hook_line(session, "UserPromptSubmit", None, 1),
            hook_line(session, "PreToolUse", Some("editing"), 2),
            hook_line(session, "PostToolUse", Some("editing"), 3),
            hook_line(session, "PreToolUse", Some("running"), 4),
            hook_line(session, "PermissionRequest", Some("permission"), 5),
            hook_line(session, "PostToolUse", Some("running"), 6),
            hook_line(session, "Stop", None, 7),
            hook_line(session, "SessionEnd", None, 8),
        ]
    };
    // What only `cm` writes: refusals by the safeguards and Claude Code's own switch of the model,
    // before the turn's Stop as the plugin writes them.
    let mut seat_lines = session_lines(SESSION);
    seat_lines.splice(
        7..7,
        [
            cm_line(SESSION, "Refusal", Some(json!("cyber")), 6),
            cm_line(SESSION, "AutoModelSwitch", None, 6),
            cm_line(SESSION, "Refusal", Some(Value::Null), 6),
        ],
    );
    first.write_hook_lines(0, seat_lines);
    // Nobody reads the other account's event file; it stays as written.
    first.write_hook_lines(1, session_lines(SECOND_SESSION));
    until("the seat's session to end on the server", || async {
        admin
            .events(&mailbox_id)
            .await
            .iter()
            .any(|event| event["type"] == "session.ended")
    })
    .await;
    first.stop_account("Seat").await;
    first.stop_account("Other").await;
    until("the seat's Linux to stop on the server", || async {
        admin
            .events(&mailbox_id)
            .await
            .iter()
            .any(|event| event["type"] == "vm.stopped")
    })
    .await;

    let stored = admin.events(&mailbox_id).await;
    assert_eq!(
        story(&stored, &seat),
        [
            step("vm.started", None),
            step("session.started", None),
            step("session.working", Some("thinking")),
            step("session.working", Some("editing")),
            step("session.working", Some("running")),
            step("session.waiting", Some("permission")),
            step("session.working", Some("running")),
            step("session.refused", None),
            step("session.refusal_suspected", None),
            step("session.refused", None),
            step("session.idle", None),
            step("session.ended", None),
            step("vm.stopped", None),
        ],
        "the seat's events as stored: {stored:#?}"
    );
    let categories: Vec<&Value> = stored
        .iter()
        .filter(|event| event["type"] == "session.refused")
        .map(|event| &event["category"])
        .collect();
    assert_eq!(categories, [&json!("cyber"), &Value::Null], "{stored:#?}");
    assert!(
        stored
            .iter()
            .filter(|event| event["session"].is_string())
            .all(|event| event["session"] == SESSION && event["project"] == "my-app")
    );
    assert!(
        stored
            .iter()
            .all(|event| event["account"] == seat.as_str() || event["account"].is_null()),
        "events come only from the seat's account"
    );
    assert!(
        stored
            .iter()
            .all(|event| event["device"] == first_device.as_str()),
        "and only from the first computer"
    );
    let online: Vec<&Value> = stored
        .iter()
        .filter(|event| event["type"] == "client.online")
        .collect();
    assert_eq!(online.len(), 1, "one client.online: {stored:#?}");
    let summary = admin.mailbox(&mailbox_id).await;
    assert_eq!(summary["online"], true, "{summary}");
    assert_eq!(summary["boundUser"]["id"], first_user.as_str(), "{summary}");
    assert_eq!(summary["boundUser"]["email"], first_email.as_str());
    assert_eq!(summary["lastDeviceId"], first_device.as_str());
    assert_eq!(summary["conflicts"], 0);
    assert_eq!(summary["vm"]["type"], "vm.stopped");
    assert_eq!(summary["session"]["type"], "session.ended");
    assert_eq!(summary["session"]["project"], "my-app");
    assert_eq!(summary["refusals"]["refused"], 2, "{summary}");
    assert_eq!(summary["refusals"]["suspected"], 1, "{summary}");
    {
        let os = first.linux[1].os.lock().unwrap();
        for operation in ["status", "install", "remove", "clear", "follow"] {
            assert_eq!(
                os.monitor_runs(operation),
                0,
                "{operation} in the other Linux"
            );
        }
        assert!(os.monitor_files.is_none(), "no hook in the other Linux");
        assert_eq!(os.monitor_events.len(), 9, "its lines were never read");
    }

    // A second user reporting the same seat: dropped, counted as a conflict.
    let second_email = format!("cm-monitoring-{stamp}-b@example.com");
    let second = Computer::start(&["Seat"]).await;
    let status = sign_up(&second.client, &second_email).await;
    let second_user = status.user.unwrap().id;
    println!("registered {second_email}");
    let second_seat = second.ids[0].to_string();
    let second_device = second.device();
    second.sign_in_to_claude(0, SEAT);
    second.start_account("Seat").await;
    until("the second computer's seat to be monitored", || async {
        second.status("Seat").await.monitored
    })
    .await;
    until("the hook in the second seat's Linux", || async {
        second.linux[0].os.lock().unwrap().monitor_files.is_some()
    })
    .await;
    second.write_hook_lines(
        0,
        vec![
            hook_line(SECOND_SESSION, "SessionStart", None, 0),
            hook_line(SECOND_SESSION, "UserPromptSubmit", None, 1),
        ],
    );
    // Its events go out within a quarter second, heartbeats every two: three conflicting
    // requests mean the events were among them.
    until("conflicting reports from the second user", || async {
        admin.mailbox(&mailbox_id).await["conflicts"]
            .as_i64()
            .unwrap()
            >= 3
    })
    .await;
    let summary = admin.mailbox(&mailbox_id).await;
    assert_eq!(summary["boundUser"]["id"], first_user.as_str(), "{summary}");
    assert_eq!(summary["lastConflictUser"]["id"], second_user.as_str());
    assert_eq!(
        summary["lastDeviceId"],
        first_device.as_str(),
        "its heartbeats don't count"
    );
    let stored = admin.events(&mailbox_id).await;
    assert!(
        stored
            .iter()
            .all(|event| event["account"] != second_seat.as_str()
                && event["device"] != second_device.as_str()),
        "nothing of the second user's is stored: {stored:#?}"
    );

    // Unbinding while the first user is gone: offline, then the second user's heartbeat binds.
    first.stop().await;
    let unbound = admin
        .send(
            Method::POST,
            &format!("/monitoring/mailboxes/{mailbox_id}/unbind"),
            None,
        )
        .await;
    assert!(unbound["boundUser"].is_null(), "{unbound}");
    assert_eq!(unbound["conflicts"], 0);
    assert_eq!(unbound["online"], false);
    until("the second user to bind the seat", || async {
        let summary = admin.mailbox(&mailbox_id).await;
        summary["boundUser"]["id"] == second_user.as_str() && summary["online"] == true
    })
    .await;
    second.write_hook_lines(
        0,
        vec![hook_line(SECOND_SESSION, "PreToolUse", Some("reading"), 2)],
    );
    until("the second user's events to be stored", || async {
        admin
            .events(&mailbox_id)
            .await
            .iter()
            .any(|event| event["account"] == second_seat.as_str())
    })
    .await;
    assert!(second.status("Seat").await.monitored);
    second.stop_account("Seat").await;
    until("the second seat's Linux to stop on the server", || async {
        story(&admin.events(&mailbox_id).await, &second_seat).contains(&step("vm.stopped", None))
    })
    .await;
    let stored = admin.events(&mailbox_id).await;
    let mut after_binding = story(&stored, &second_seat);
    // Linux stopping ends the session in the same millisecond: either order.
    after_binding[1..].sort();
    assert_eq!(
        after_binding,
        [
            step("session.working", Some("reading")),
            step("session.ended", None),
            step("vm.stopped", None),
        ],
        "only what came after the binding: {stored:#?}"
    );
    let clients: Vec<(String, String)> = stored
        .iter()
        .filter(|event| event["type"].as_str().unwrap().starts_with("client."))
        .map(|event| {
            (
                event["type"].as_str().unwrap().to_owned(),
                event["device"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        clients,
        [
            ("client.online".to_owned(), first_device.clone()),
            ("client.offline".to_owned(), first_device.clone()),
            ("client.online".to_owned(), second_device.clone()),
        ]
    );

    // The receiver got every stored event once, signed, oldest first.
    until("every event to be pushed", || async {
        admin.mailbox(&mailbox_id).await["pendingDeliveries"] == 0
            && receiver.events().len() >= stored.len()
    })
    .await;
    let deliveries = receiver.deliveries();
    for delivery in &deliveries {
        assert!(delivery.verified, "a push with a bad signature");
        let header = |name: &str| delivery.headers.get(name).map(String::as_str);
        assert_eq!(header("content-type"), Some("application/json"));
        assert_eq!(header("x-cm-event-version"), Some("1"));
        let sent: u64 = header("x-cm-timestamp").unwrap().parse().unwrap();
        assert!(unix_now().abs_diff(sent) < 300);
        let body: Value = serde_json::from_slice(&delivery.body).unwrap();
        assert_eq!(body["version"], 1);
        let events = body["events"].as_array().unwrap();
        assert!(events.len() <= 100);
        let times: Vec<&str> = events
            .iter()
            .map(|event| event["occurredAt"].as_str().unwrap())
            .collect();
        assert!(times.is_sorted(), "a batch is oldest first: {times:?}");
    }
    let pushed = receiver.events();
    let ids: Vec<&str> = pushed
        .iter()
        .map(|event| event["id"].as_str().unwrap())
        .collect();
    let unique: HashSet<&str> = ids.iter().copied().collect();
    assert_eq!(unique.len(), ids.len(), "every event is pushed once");
    let stored_ids: HashSet<&str> = stored
        .iter()
        .map(|event| event["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        unique, stored_ids,
        "the receiver has what the server stored"
    );
    let times: Vec<&str> = pushed
        .iter()
        .map(|event| event["occurredAt"].as_str().unwrap())
        .collect();
    assert!(times.is_sorted(), "pushed in order: {times:?}");
    for event in &pushed {
        assert_eq!(event["email"], SEAT);
        assert_eq!(event.as_object().unwrap().len(), 11, "{event}");
        if event["type"] != "session.refused" {
            assert!(event["category"].is_null(), "{event}");
        }
    }
    let pushed_categories: Vec<&Value> = pushed
        .iter()
        .filter(|event| event["type"] == "session.refused")
        .map(|event| &event["category"])
        .collect();
    assert_eq!(pushed_categories, [&json!("cyber"), &Value::Null]);
    println!(
        "receiver: {} pushes, {} events; sample: {}",
        deliveries.len(),
        pushed.len(),
        pushed
            .iter()
            .find(|event| event["type"] == "session.working")
            .unwrap()
    );

    // Nothing anywhere about the address nobody listed, nor about its account's work.
    let bodies: String = deliveries
        .iter()
        .map(|delivery| String::from_utf8_lossy(&delivery.body).into_owned())
        .collect();
    assert!(!bodies.contains(OTHER) && !bodies.contains(&other));
    let listed = admin
        .get(
            "/monitoring/mailboxes",
            &[("q", "other"), ("pageSize", "100")],
        )
        .await;
    assert_eq!(listed["total"], 0, "{listed}");
    let audit = admin
        .get("/audit", &[("action", "monitor."), ("pageSize", "100")])
        .await
        .to_string();
    assert!(!audit.contains(OTHER), "{audit}");
    let salt = psql("SELECT value #>> '{}' FROM settings WHERE key = 'monitor_salt'");
    let other_hash = {
        use sha2::Digest;
        hex(&Sha256::digest(format!("{salt}:{OTHER}").as_bytes()))
    };
    assert_eq!(tables_mentioning(OTHER), Vec::<String>::new(), "{OTHER}");
    assert_eq!(
        tables_mentioning(&other_hash),
        Vec::<String>::new(),
        "its hash"
    );
    let other_rows = psql(&format!(
        "SELECT (SELECT count(*) FROM monitor_events WHERE account_id = '{other}')
              + (SELECT count(*) FROM monitored_mailboxes WHERE email = '{OTHER}')"
    ));
    assert_eq!(other_rows, "0");
    println!(
        "server: {} events stored for {SEAT}, none about {OTHER}",
        stored.len()
    );

    second.stop().await;
    receiver.task.abort();
}
