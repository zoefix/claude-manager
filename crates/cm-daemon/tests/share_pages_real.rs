//! Share pages end to end against the real account server of the backend repository, running
//! locally (`cmb-server serve`: the API on 127.0.0.1:58080, pages on http://localhost:58081,
//! Mailpit on 58025, Cloudflare's always-passing Turnstile test keys). Registers a new user,
//! publishes with the built-in `cm-pages` tools (files read by the real reader program on this
//! computer in place of Linux), checks what a visitor gets at each step, manages the pages
//! with `sharePage.*` like the app, and leaves one demo page published for a person to look at.
//!
//! ```text
//! TMPDIR=/private/tmp/cmsp/ \
//!   cargo test -p cm-daemon --features fake --test share_pages_real -- --ignored --nocapture
//! ```
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::path::Path;
use std::time::Duration;

use cm_client::Client;
use cm_daemon::{
    Endpoints, Intervals, Membership, Options, RuntimeChoice, ServerConfig, SigningKeys,
};
use cm_proto::{
    AuthPurpose, AuthState, DeleteInstance, NewInstance, RegisterAccount, SendAuthCode,
    SetSharePageEnabled, SetSharePageExpiry, SharePageStatus, SharePageTarget, SignIn, method,
};
use common::{TestDaemon, create_proxy, fast_timing, test_shortcuts};
use serde_json::{Value, json};
use tempfile::TempDir;

const SERVER: &str = "http://127.0.0.1:58080";
const MAILPIT: &str = "http://127.0.0.1:58025";
const DEVELOPMENT_KEY: &str = "1427647942a6a4ea h1g4_sX4fmdxD27a-WLHpcNjoxVCYIrpVHodZBUWnuw";
const TURNSTILE: &str = "XXXX.DUMMY.TOKEN.XXXX";

async fn daemon() -> TestDaemon {
    let dir = TempDir::new().unwrap();
    let shortcuts = test_shortcuts(dir.path(), "/bin/zsh");
    let home = shortcuts.home.clone();
    let config = ServerConfig::new(SERVER, SigningKeys::parse(DEVELOPMENT_KEY).unwrap())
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

async fn get_json(http: &reqwest::Client, url: impl reqwest::IntoUrl) -> Value {
    let bytes = http.get(url).send().await.unwrap().bytes().await.unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

async fn latest_message(http: &reqwest::Client, email: &str) -> Option<String> {
    let mut search = url::Url::parse(&format!("{MAILPIT}/api/v1/search")).unwrap();
    search
        .query_pairs_mut()
        .append_pair("query", &format!("to:\"{email}\""))
        .append_pair("limit", "1");
    get_json(http, search).await["messages"][0]["ID"]
        .as_str()
        .map(str::to_owned)
}

/// The code in the newest message to `email` other than `seen`.
async fn code_for(email: &str, seen: Option<&str>) -> String {
    let http = reqwest::Client::new();
    for _ in 0..100 {
        if let Some(id) = latest_message(&http, email)
            .await
            .filter(|id| Some(id.as_str()) != seen)
        {
            let message = get_json(&http, format!("{MAILPIT}/api/v1/message/{id}")).await;
            let text = message["Text"].as_str().unwrap_or_default();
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

fn write_demo(root: &Path) {
    write(root, "demo/index.html", DEMO_HTML);
    write(root, "demo/css/style.css", DEMO_CSS);
    write(root, "demo/js/app.js", DEMO_JS);
    write(root, "demo/js/data.js", DEMO_DATA_JS);
    write(root, "demo/img/mark.svg", DEMO_SVG);
    write(root, "demo/data.json", r#"{"note": "data.json"}"#);
}

fn write(root: &Path, path: &str, text: &str) {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(file, text).unwrap();
}

/// Calls a `cm-pages` tool as `account`'s Claude: `(isError, the JSON it answered)`.
async fn tool(
    daemon: &TestDaemon,
    account: cm_model::InstanceId,
    cwd: &Path,
    name: &str,
    arguments: Value,
) -> (bool, Value) {
    let answer = cm_daemon::testing::share_pages_tool(
        daemon.paths.data_dir(),
        account,
        cwd.to_str().unwrap(),
        name,
        arguments,
    )
    .await
    .expect("the daemon is running");
    let text = answer["content"][0]["text"].as_str().unwrap();
    let parsed = serde_json::from_str(text).unwrap_or_else(|_| json!({ "text": text }));
    (answer["isError"].as_bool().unwrap_or(false), parsed)
}

fn visitor() -> reqwest::Client {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap()
}

/// The status, headers and body a visitor gets at `url`.
async fn visit(url: &str) -> (u16, reqwest::header::HeaderMap, String) {
    let response = visitor().get(url).send().await.unwrap();
    let status = response.status().as_u16();
    let headers = response.headers().clone();
    (status, headers, response.text().await.unwrap())
}

const DEMO_HTML: &str = r#"<!doctype html>
<html lang="zh-Hant">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>分享頁示範</title>
<link rel="stylesheet" href="css/style.css">
</head>
<body>
<main>
  <p class="eyebrow">Claude Manager 分享頁</p>
  <h1>第三季營收概覽</h1>
  <p class="lead">這一頁由帳號裡的 Claude 發布。圖表由頁面自己的腳本畫出，資料來自同一頁的檔案。</p>
  <section class="card"><div id="chart" aria-label="每月營收長條圖"></div></section>
  <section class="card checks">
    <h2>沙箱檢查</h2>
    <ul id="checks"></ul>
  </section>
  <img class="logo" src="img/mark.svg" alt="" width="40" height="40">
</main>
<script type="module" src="js/app.js"></script>
</body>
</html>
"#;

const DEMO_CSS: &str = r#":root { color-scheme: light dark; --ink: #1d1d1f; --muted: #6e6e73; --card: #fff; --bg: #f5f5f7; --accent: #ff2d55; }
@media (prefers-color-scheme: dark) { :root { --ink: #f5f5f7; --muted: #a1a1a6; --card: #1c1c1e; --bg: #000; } }
* { box-sizing: border-box; }
body { margin: 0; background: var(--bg); color: var(--ink); font: 16px/1.6 -apple-system, BlinkMacSystemFont, "PingFang TC", "Noto Sans TC", sans-serif; }
main { max-width: 760px; margin: 0 auto; padding: 56px 20px 80px; }
.eyebrow { color: var(--accent); font-weight: 600; letter-spacing: .02em; margin: 0 0 8px; }
h1 { font-size: 34px; line-height: 1.2; margin: 0 0 12px; }
.lead { color: var(--muted); margin: 0 0 28px; }
.card { background: var(--card); border-radius: 18px; padding: 24px; margin-bottom: 18px; box-shadow: 0 1px 2px rgb(0 0 0 / .06), 0 8px 24px rgb(0 0 0 / .05); }
#chart { display: flex; align-items: flex-end; gap: 14px; height: 200px; }
.bar { flex: 1; border-radius: 10px 10px 4px 4px; background: linear-gradient(180deg, #ff6482, var(--accent)); position: relative; transform-origin: bottom; animation: rise .7s cubic-bezier(.2,.8,.2,1) both; }
.bar span { position: absolute; bottom: -26px; left: 0; right: 0; text-align: center; font-size: 13px; color: var(--muted); }
.bar b { position: absolute; top: -24px; left: 0; right: 0; text-align: center; font-size: 13px; }
@keyframes rise { from { transform: scaleY(0); } }
@media (prefers-reduced-motion: reduce) { .bar { animation: none; } }
.checks h2 { font-size: 17px; margin: 0 0 10px; }
.checks ul { list-style: none; padding: 0; margin: 0; }
.checks li { padding: 6px 0; border-top: 1px solid rgb(128 128 128 / .15); }
.checks li:first-child { border-top: 0; }
.logo { display: block; margin: 28px auto 0; opacity: .8; }
"#;

const DEMO_JS: &str = r#"import { months } from "./data.js";
const chart = document.getElementById("chart");
const top = Math.max(...months.map((month) => month.value));
for (const month of months) {
  const bar = document.createElement("div");
  bar.className = "bar";
  bar.style.height = `${Math.round((month.value / top) * 100)}%`;
  bar.innerHTML = `<b>${month.value}</b><span>${month.label}</span>`;
  chart.append(bar);
}
const checks = document.getElementById("checks");
const report = (label, isSafe) => {
  const item = document.createElement("li");
  item.textContent = `${isSafe ? "✅" : "⚠️"} ${label}`;
  checks.append(item);
};
report(`頁面來源是不透明的（${self.origin}）`, self.origin === "null");
try { document.cookie; report("可以讀取 Cookie", false); } catch { report("讀不到任何 Cookie", true); }
try { localStorage.length; report("可以使用 localStorage", false); } catch { report("用不了 localStorage", true); }
fetch("https://example.com/").then(() => report("可以連到外部網站", false), () => report("連不到外部網站", true));
fetch("data.json").then((answer) => answer.json()).then((data) => report(`讀得到自己的資料檔（${data.note}）`, true), () => report("讀不到自己的資料檔", false));
"#;

const DEMO_DATA_JS: &str = r#"export const months = [
  { label: "7 月", value: 128 },
  { label: "8 月", value: 164 },
  { label: "9 月", value: 213 },
];
"#;

const DEMO_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 40"><rect width="40" height="40" rx="10" fill="#ff2d55"/><path d="M14 21a6 6 0 0 1 0-8.5l3-3a6 6 0 0 1 8.5 8.5l-1.5 1.5M26 19a6 6 0 0 1 0 8.5l-3 3a6 6 0 0 1-8.5-8.5l1.5-1.5" stroke="#fff" stroke-width="2.6" fill="none" stroke-linecap="round"/></svg>"##;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the local account server with share pages and Mailpit"]
async fn claude_publishes_and_the_person_manages_pages_on_the_local_server() {
    let email = format!(
        "cm-pages-test-{}@example.com",
        jiff::Timestamp::now().as_second()
    );
    println!("registering {email}");
    let daemon = daemon().await;
    let client = daemon.client().await;
    client
        .call::<method::AuthSendCode>(SendAuthCode {
            email: email.clone(),
            purpose: AuthPurpose::Register,
            turnstile_token: TURNSTILE.into(),
        })
        .await
        .unwrap();
    let status = client
        .call::<method::AuthRegister>(RegisterAccount {
            email: email.clone(),
            code: code_for(&email, None).await,
        })
        .await
        .unwrap();
    assert_eq!(status.state, AuthState::SignedIn, "{status:?}");
    let account = create_account(&client).await;

    let work = TempDir::new().unwrap();
    let work = work.path().canonicalize().unwrap();
    write_demo(&work);
    write(&work, "demo/.DS_Store", "skipped");
    write(&work, "project/index.html", "<h1>project</h1>");
    write(&work, "project/build.sh", "#!/bin/sh\necho hi\n");

    // A folder with a script in it is refused before anything is sent.
    let (is_error, refused) = tool(
        &daemon,
        account,
        &work,
        "publish_page",
        json!({"title": "Project", "path": "project"}),
    )
    .await;
    assert!(is_error, "{refused}");
    assert!(refused.to_string().contains("build.sh"), "{refused}");

    // The demo folder, relative to the session's folder.
    let (is_error, demo) = tool(
        &daemon,
        account,
        &work,
        "publish_page",
        json!({"title": "第三季營收概覽", "path": "demo"}),
    )
    .await;
    assert!(!is_error, "{demo}");
    let url = demo["url"].as_str().unwrap().to_owned();
    assert!(url.starts_with("http://localhost:58081/"), "{url}");
    assert_eq!(demo["files"], 6, "{demo}");
    assert!(demo["expires_at"].is_null(), "{demo}");

    let (status, headers, _) = visit(&url).await;
    assert_eq!(status, 308);
    assert_eq!(
        headers["location"],
        format!("{}/", url.trim_start_matches("http://localhost:58081"))
    );
    let (status, headers, body) = visit(&format!("{url}/")).await;
    assert_eq!(status, 200);
    assert!(body.contains("第三季營收概覽"));
    let policy = headers["content-security-policy"].to_str().unwrap();
    assert!(policy.starts_with("sandbox allow-scripts"), "{policy}");
    assert!(!policy.contains("allow-same-origin"), "{policy}");
    assert!(!policy.contains("allow-forms"), "{policy}");
    assert!(headers.get("set-cookie").is_none());
    let (status, headers, _) = visit(&format!("{url}/js/app.js")).await;
    assert_eq!(status, 200);
    assert!(
        headers["content-type"]
            .to_str()
            .unwrap()
            .starts_with("text/javascript")
    );
    let (status, _, _) = visit(&format!("{url}/.DS_Store")).await;
    assert_eq!(status, 404);

    // An inline page that expires in a day.
    let (is_error, note) = tool(
        &daemon,
        account,
        &work,
        "publish_page",
        json!({"title": "臨時筆記", "html": "<!doctype html><meta charset=utf-8><h1>臨時筆記</h1>", "expires_in_hours": 24}),
    )
    .await;
    assert!(!is_error, "{note}");
    assert!(note["expires_at"].is_string(), "{note}");
    let note_url = note["url"].as_str().unwrap().to_owned();

    let (_, listed) = tool(&daemon, account, &work, "list_pages", json!({})).await;
    assert_eq!(listed["pages"].as_array().unwrap().len(), 2, "{listed}");

    // Claude turns the note off: visitors get the note that it was turned off.
    let (is_error, off) = tool(
        &daemon,
        account,
        &work,
        "set_page_enabled",
        json!({"page": note_url, "enabled": false}),
    )
    .await;
    assert!(!is_error, "{off}");
    let (status, _, body) = visit(&format!("{note_url}/")).await;
    assert_eq!(status, 410);
    assert!(!body.contains("臨時筆記"));

    // The app sees both, turns the note back on and makes it permanent, then deletes it.
    let pages = client.call::<method::SharePageList>(()).await.unwrap();
    assert_eq!(pages.pages.len(), 2);
    assert!(pages.usage.bytes > 0 && pages.usage.quota_bytes == 50 * 1024 * 1024);
    let id = note["id"].as_str().unwrap().to_owned();
    let page = client
        .call::<method::SharePageSetEnabled>(SetSharePageEnabled {
            id: id.clone(),
            enabled: true,
        })
        .await
        .unwrap();
    assert_eq!(page.status, SharePageStatus::Active);
    let (status, _, _) = visit(&format!("{note_url}/")).await;
    assert_eq!(status, 200);
    let page = client
        .call::<method::SharePageSetExpiry>(SetSharePageExpiry {
            id: id.clone(),
            expires_at: None,
        })
        .await
        .unwrap();
    assert!(page.expires_at.is_none());
    client
        .call::<method::SharePageDelete>(SharePageTarget { id })
        .await
        .unwrap();
    let (status, _, _) = visit(&format!("{note_url}/")).await;
    assert_eq!(status, 404);

    // Claude renames the demo; it stays published for a person to look at.
    let (is_error, renamed) = tool(
        &daemon,
        account,
        &work,
        "update_page",
        json!({"page": url, "title": "第三季營收概覽（示範）"}),
    )
    .await;
    assert!(!is_error, "{renamed}");
    println!("left published: {url}/ for {email}");
}

/// For a person checking the app by hand: signs in as `CM_TEST_EMAIL` (the user they signed in
/// with in the app), lets a Claude publish the demo page as that user, and signs this daemon
/// out again; the page shows up in the app's 分享連結 list.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs the local account server with share pages, Mailpit and CM_TEST_EMAIL"]
async fn publishes_a_demo_page_for_an_existing_user() {
    let email = std::env::var("CM_TEST_EMAIL").expect("set CM_TEST_EMAIL");
    let title = std::env::var("CM_TEST_TITLE").unwrap_or_else(|_| "第三季營收概覽".to_owned());
    let daemon = daemon().await;
    let client = daemon.client().await;
    let seen = latest_message(&reqwest::Client::new(), &email).await;
    client
        .call::<method::AuthSendCode>(SendAuthCode {
            email: email.clone(),
            purpose: AuthPurpose::Login,
            turnstile_token: TURNSTILE.into(),
        })
        .await
        .unwrap();
    let status = client
        .call::<method::AuthLogin>(SignIn {
            email: email.clone(),
            code: code_for(&email, seen.as_deref()).await,
        })
        .await
        .unwrap();
    assert_eq!(status.state, AuthState::SignedIn, "{status:?}");
    let account = create_account(&client).await;
    let work = TempDir::new().unwrap();
    let work = work.path().canonicalize().unwrap();
    write_demo(&work);
    let (is_error, page) = tool(
        &daemon,
        account,
        &work,
        "publish_page",
        json!({"title": title, "path": "demo"}),
    )
    .await;
    assert!(!is_error, "{page}");
    println!("published: {}/", page["url"].as_str().unwrap());
    println!(
        "Claude was told: {}",
        page["message"].as_str().unwrap_or_default()
    );
    let view = client
        .call::<method::InstanceGet>(cm_proto::InstanceTarget {
            instance: account.to_string(),
        })
        .await
        .unwrap();
    client
        .call::<method::InstanceDelete>(DeleteInstance {
            id: account,
            confirm: view.instance.command(),
            delete_proxy: true,
        })
        .await
        .unwrap();
    client.call::<method::AuthLogout>(()).await.unwrap();
}

async fn create_account(client: &Client) -> cm_model::InstanceId {
    let proxy = create_proxy(client, "Proxy").await;
    client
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
        .unwrap()
        .instance
        .id
}
