//! Bug reports end to end against the in-process stand-in for the account server: the daemon
//! gathers logs, crash reports and the system check, masks what must not leave (the company's
//! proxy too, set through a listed mailbox seat on cm-instance's fake hypervisor), sends only
//! what was picked, resumes a broken upload where it stopped, and needs a sign-in to send. What
//! arrives at the server is unzipped and searched for every planted secret.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::BTreeMap;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use base64::Engine;
use cm_client::Client;
use cm_daemon::Endpoints;
use cm_daemon::auth::fake::{FakeAccountServer, FakeFeedback};
use cm_platform::SecretStore;
use cm_proto::{
    AddFeedbackImage, CodexSignInWay, ErrorCode, FeedbackDraft, FeedbackItemKind, FeedbackKind,
    FeedbackTarget, InstanceTarget, InstanceView, PrepareFeedback, StartInstance, StopInstance,
    SubmitFeedback, method,
};
use common::codex::Work;
use common::disks::{self, Disk};
use common::membership::{self, EMAIL};
use common::real::{RealDaemon, exit_ip_service};
use common::{TestDaemon, create_instance, eventually, fast_timing};

const HIDDEN_HOST: &str = "hidden-gw.feedback.test";
const HIDDEN_USER: &str = "corp-route-user";
const HIDDEN_PASSWORD: &str = "corp-route-pass-77";
const OTHER_EMAIL: &str = "colleague.name@corp-mail.test";
const TOKEN: &str = "sk-ant-api03-PlantedTokenValue123456";
const SHARE_LINK: &str =
    "vless://5f8c2a1e-aaaa-4bbb-8ccc-1234567890ab@node.example.net:443?pbk=PLANTEDKEY#Work";
const PUBLIC_IP: &str = "8.8.4.4";
const CARD: &str = "7K2M9-QXD4P-RT8VW-ZB3NE";
const PASSWORD_FIELD: &str = "planted-password-value";

/// Everything a test plants that must never reach the server.
const SECRETS: [&str; 10] = [
    HIDDEN_HOST,
    HIDDEN_USER,
    HIDDEN_PASSWORD,
    OTHER_EMAIL,
    "PlantedTokenValue",
    "PLANTEDKEY",
    "5f8c2a1e-aaaa",
    PUBLIC_IP,
    CARD,
    PASSWORD_FIELD,
];

/// The Linux login the company lists for monitoring.
const SEAT: &str = "seat@example.com";

async fn view(client: &Client, name: &str) -> InstanceView {
    client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: name.into(),
        })
        .await
        .unwrap()
}

/// A daemon whose account `Work` is company-managed, as it is now: its Linux signs in to a seat
/// the company lists, it gets a hidden copy of its proxy, and the company then sets its own
/// SOCKS5 proxy (applied while the account is stopped, so the address need not answer).
async fn company_account(server: &FakeAccountServer) -> (RealDaemon, Client, cm_model::InstanceId) {
    server.set_monitored_mailboxes(&[SEAT]);
    server.set_monitoring_refresh(1);
    server.set_mailbox_proxy_floor(cm_proto::VERSION);
    let endpoints = Endpoints {
        exit_ip: exit_ip_service(),
        ..membership::endpoints(server, membership::quick())
    };
    let (daemon, client, ids) = RealDaemon::with_ready_accounts_and(&["Work"], endpoints).await;
    membership::sign_in(&client, server, EMAIL).await;
    daemon.hypervisor.os.lock().unwrap().signed_in_email = Some(SEAT.to_owned());
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
    eventually(|| async {
        let work = view(&client, "Work").await;
        work.proxy_hidden && work.managed
    })
    .await;
    client
        .call::<method::InstanceStop>(StopInstance {
            instance: "Work".into(),
            force: false,
        })
        .await
        .unwrap();
    server.set_mailbox_proxy(
        SEAT,
        HIDDEN_HOST,
        41_000,
        Some((HIDDEN_USER, HIDDEN_PASSWORD)),
    );
    eventually(|| async { server.mailbox_proxy(SEAT).unwrap().applied == 1 }).await;
    let work = view(&client, "Work").await;
    assert!(work.proxy_hidden && work.managed);
    let stored = daemon
        .daemon
        .secrets
        .hidden_proxy(work.instance.proxy_id.unwrap())
        .unwrap()
        .unwrap();
    assert!(String::from_utf8_lossy(&stored).contains(HIDDEN_HOST));
    (daemon, client, ids[0])
}

fn planted_lines() -> String {
    format!(
        concat!(
            "2026-11-16T08:00:00Z  INFO cm_daemon: signed in as {email}\n",
            "2026-11-16T08:00:01Z  WARN cm_daemon: proxy {host}:41000 user {user} pass {pass} failed\n",
            "2026-11-16T08:00:02Z ERROR cm_daemon: seat {other} sent Authorization: Bearer {token}\n",
            "2026-11-16T08:00:03Z  INFO cm_daemon: link {link} exit {ip} card {card}\n",
            "2026-11-16T08:00:04Z  INFO cm_daemon: config password={password} code=proxy_unreachable\n",
        ),
        email = EMAIL,
        host = HIDDEN_HOST,
        user = HIDDEN_USER,
        pass = HIDDEN_PASSWORD,
        other = OTHER_EMAIL,
        token = TOKEN,
        link = SHARE_LINK,
        ip = PUBLIC_IP,
        card = CARD,
        password = PASSWORD_FIELD,
    )
}

/// Text that deflate can't shrink much, so the zip needs several chunks.
fn noise(lines: usize) -> String {
    let mut state = 0x2545_f491_4f6c_dd1du64;
    let mut text = String::new();
    for _ in 0..lines {
        for _ in 0..12 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            text.push_str(&format!("{state:016x}"));
        }
        text.push('\n');
    }
    text
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// Logs, an account's Linux console and a crash report, all with secrets in them.
fn plant(daemon: &TestDaemon, account: cm_model::InstanceId, home: &Path) {
    let logs = daemon.paths.log_dir();
    let today = jiff::Zoned::now().date();
    write(
        &logs.join(format!("daemon.{today}.log")),
        &format!("{}{}", planted_lines(), noise(25_000)),
    );
    write(&logs.join("gui.log"), &planted_lines());
    let instance = daemon.paths.instance_dir(account);
    write(&instance.join("vm/console.log"), &planted_lines());
    write(
        &instance.join("calls.log"),
        "rm -rf /home/claude/secret-project\n",
    );
    write(
        &home.join("Library/Logs/DiagnosticReports/cm-daemon-2026-11-16-101010.ips"),
        &format!(
            "{{\"procPath\":\"/Applications/Claude Manager.app/Contents/MacOS/cm-daemon\"}}\n{}",
            planted_lines()
        ),
    );
}

fn png() -> String {
    let picture = image::RgbaImage::from_pixel(64, 40, image::Rgba([200, 30, 30, 255]));
    let mut bytes = Vec::new();
    picture
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .unwrap();
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn unzip(report: &FakeFeedback) -> Vec<(String, Vec<u8>)> {
    let mut zip = zip::ZipArchive::new(Cursor::new(report.received.clone())).unwrap();
    (0..zip.len())
        .map(|index| {
            let mut entry = zip.by_index(index).unwrap();
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            (entry.name().unwrap().into_owned(), bytes)
        })
        .collect()
}

fn names(draft: &FeedbackDraft) -> Vec<String> {
    draft.items.iter().map(|item| item.name.clone()).collect()
}

async fn prepare(client: &Client) -> FeedbackDraft {
    client
        .call::<method::FeedbackPrepare>(PrepareFeedback {
            summary: format!("Claude Manager 0.1.31\nreported by {OTHER_EMAIL}\n"),
        })
        .await
        .unwrap()
}

fn submission(draft: &FeedbackDraft, items: Vec<String>, images: Vec<String>) -> SubmitFeedback {
    SubmitFeedback {
        draft: draft.id.clone(),
        kind: FeedbackKind::Bug,
        title: "The browser closes on its own".into(),
        description: "Steps:\n1. Open the account browser\n2. Wait".into(),
        instance: None,
        items,
        images,
        include_crash_dumps: false,
    }
}

/// The text of everything the draft could send, by name.
fn copies(draft: &FeedbackDraft) -> BTreeMap<String, String> {
    names(draft)
        .into_iter()
        .map(|name| {
            let copy = std::fs::read_to_string(Path::new(&draft.folder).join(&name)).unwrap();
            (name, copy)
        })
        .collect()
}

fn cache_drafts(daemon: &TestDaemon) -> PathBuf {
    daemon.paths.cache_dir().join("feedback")
}

#[tokio::test]
async fn reports_carry_cleaned_diagnostics_and_resume_after_a_failure() {
    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    let (real, client, account) = company_account(&server).await;
    let daemon = &real.daemon;
    let home = daemon.home();
    plant(daemon, account, &home);

    let draft = prepare(&client).await;
    let listed = names(&draft);
    let today = jiff::Zoned::now().date();
    for expected in [
        "diagnostics.txt".to_owned(),
        "system.json".to_owned(),
        "doctor.json".to_owned(),
        format!("logs/daemon/daemon.{today}.log"),
        "logs/app/gui.log".to_owned(),
        "accounts/claude1/linux/console.log".to_owned(),
        "crash/reports/cm-daemon-2026-11-16-101010.ips".to_owned(),
    ] {
        assert!(
            listed.contains(&expected),
            "{expected} missing from {listed:?}"
        );
    }
    assert!(
        !listed.iter().any(|name| name.contains("calls")),
        "{listed:?}"
    );
    let log = draft
        .items
        .iter()
        .find(|item| item.kind == FeedbackItemKind::DaemonLog)
        .unwrap();
    assert!(log.redactions >= 9, "{log:?}");
    assert!(draft.limits.max_bundle_bytes > 0);

    let image = client
        .call::<method::FeedbackAddImage>(AddFeedbackImage {
            draft: draft.id.clone(),
            data: Some(png()),
            path: None,
        })
        .await
        .unwrap();
    assert!(image.thumbnail.starts_with("data:image/png;base64,"));

    // The second chunk fails; trying again continues instead of starting over.
    let mut first = submission(&draft, listed, vec![image.id.clone()]);
    first.instance = Some(account);
    server.fail_feedback_chunk_after(1);
    let failed = client
        .call::<method::FeedbackSubmit>(first.clone())
        .await
        .unwrap_err();
    assert_eq!(failed.code, ErrorCode::Internal);
    let receipt = client.call::<method::FeedbackSubmit>(first).await.unwrap();
    assert_eq!(receipt.reference.len(), 8);

    let requests = server.requests();
    let creates = requests
        .iter()
        .filter(|request| request.method == "POST" && request.path == "/v1/feedback")
        .count();
    assert_eq!(
        creates, 1,
        "a retry reuses the report the server already has"
    );
    let offsets: Vec<String> = requests
        .iter()
        .filter(|request| request.method == "PUT" && request.path.ends_with("/content"))
        .filter_map(|request| request.query.clone())
        .collect();
    assert_eq!(
        offsets.iter().filter(|query| *query == "offset=0").count(),
        1,
        "{offsets:?}"
    );
    assert_eq!(
        offsets[1], offsets[2],
        "the failed chunk is sent again: {offsets:?}"
    );
    assert!(offsets.len() >= 4, "{offsets:?}");

    let reports = server.feedback();
    assert_eq!(reports.len(), 1);
    let report = &reports[0];
    assert_eq!(report.status, "new");
    assert_eq!(report.reference, receipt.reference);
    assert_eq!(report.kind, "bug");
    assert_eq!(report.account.as_ref().unwrap().1, "Work");
    assert_eq!(report.platform.as_deref(), Some("macos"));
    assert_eq!(report.system["os"], cm_platform::os_version());
    let entries = unzip(report);
    let entry_names: Vec<&str> = entries.iter().map(|(name, _)| name.as_str()).collect();
    assert!(entry_names.contains(&"manifest.json"));
    assert!(entry_names.contains(&"images/01.png"));
    for (name, bytes) in &entries {
        let text = String::from_utf8_lossy(bytes);
        for secret in SECRETS {
            assert!(
                !text.contains(secret),
                "{secret} reached the server in {name}"
            );
        }
    }
    let gui = &entries
        .iter()
        .find(|(name, _)| name == "logs/app/gui.log")
        .unwrap()
        .1;
    let gui = String::from_utf8_lossy(gui);
    assert!(gui.contains(EMAIL), "the person's own email stays");
    assert!(gui.contains("code=proxy_unreachable"), "{gui}");
    let manifest: serde_json::Value = serde_json::from_slice(
        &entries
            .iter()
            .find(|(name, _)| name == "manifest.json")
            .unwrap()
            .1,
    )
    .unwrap();
    assert_eq!(manifest["kind"], "bug");
    assert!(manifest["redactions"]["hiddenProxy"].as_u64().unwrap() >= 3);

    // Sent drafts leave nothing behind.
    let leftovers: Vec<_> = std::fs::read_dir(cache_drafts(daemon)).unwrap().collect();
    assert!(leftovers.is_empty());
    let gone = client
        .call::<method::FeedbackSubmit>(submission(&draft, vec![], vec![]))
        .await
        .unwrap_err();
    assert_eq!(gone.code, ErrorCode::NotFound);
    real.stop().await;
}

#[tokio::test]
async fn suggestions_may_carry_nothing() {
    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    let daemon = membership::daemon(&server, fast_timing()).await;
    let client = daemon.client().await;
    membership::sign_in(&client, &server, EMAIL).await;
    let account = create_instance(&client, "Work", None).await.instance.id;
    plant(&daemon, account, &daemon.home());

    let draft = prepare(&client).await;
    let mut suggestion = submission(&draft, vec![], vec![]);
    suggestion.kind = FeedbackKind::Suggestion;
    suggestion.title = "  Let me sort accounts by name  ".into();
    client
        .call::<method::FeedbackSubmit>(suggestion)
        .await
        .unwrap();
    let reports = server.feedback();
    let sent = &reports[0];
    assert_eq!(sent.kind, "suggestion");
    assert_eq!(sent.title, "Let me sort accounts by name");
    assert_eq!(sent.status, "new");
    assert!(sent.bundle.is_none() && sent.received.is_empty());
    daemon.stop().await;
}

#[tokio::test]
async fn sending_needs_a_sign_in_and_discarding_forgets_the_draft() {
    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    let daemon = membership::daemon(&server, fast_timing()).await;
    let client = daemon.client().await;

    let draft = prepare(&client).await;
    let refused = client
        .call::<method::FeedbackSubmit>(submission(&draft, vec!["system.json".into()], vec![]))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::AuthRequired);
    let bad_title = client
        .call::<method::FeedbackSubmit>(SubmitFeedback {
            title: "   ".into(),
            ..submission(&draft, vec![], vec![])
        })
        .await
        .unwrap_err();
    assert_eq!(bad_title.code, ErrorCode::InvalidRequest);
    let not_a_picture = client
        .call::<method::FeedbackAddImage>(AddFeedbackImage {
            draft: draft.id.clone(),
            data: Some(base64::engine::general_purpose::STANDARD.encode(b"<svg/>")),
            path: None,
        })
        .await
        .unwrap_err();
    assert_eq!(not_a_picture.code, ErrorCode::InvalidRequest);

    assert!(cache_drafts(&daemon).join(&draft.id).exists());
    client
        .call::<method::FeedbackDiscard>(FeedbackTarget {
            draft: draft.id.clone(),
        })
        .await
        .unwrap();
    assert!(!cache_drafts(&daemon).join(&draft.id).exists());
    assert!(server.feedback().is_empty());
    daemon.stop().await;
}

#[tokio::test]
async fn a_report_has_the_logs_beside_a_disk_elsewhere_but_not_where_it_is() {
    const CONSOLE: &str = "accounts/claude1/linux/console.log";
    const HELPER: &str = "accounts/claude1/linux/helper.log";
    let disk = Disk::new();
    let (daemon, client, work) = disks::with_work_on(&disk).await;
    let place = disk.folder().to_str().unwrap();
    let chosen = disk.mounted.to_str().unwrap();
    let line = format!("opening {place}/{work}/disk.img on {chosen}\n");
    write(&disk.account(work).join("console.log"), &line);
    write(&disk.account(work).join("helper.log"), &line);
    let logs = daemon.daemon.paths.log_dir();
    write(&logs.join("gui.log"), &line);
    let nothing_tells_where = |copies: &BTreeMap<String, String>| {
        for (name, copy) in copies {
            assert!(!copy.contains(chosen), "{name}: {copy}");
        }
    };
    let told_of_the_disk = |copies: &BTreeMap<String, String>| {
        let system: serde_json::Value = serde_json::from_str(&copies["system.json"]).unwrap();
        system["accounts"][0]["disk"].clone()
    };

    let connected = copies(&prepare(&client).await);
    for name in [CONSOLE, HELPER, "logs/app/gui.log"] {
        let copy = &connected[name];
        let kept = format!("/Claude Manager Linux (dev)/{work}/disk.img on ");
        assert!(copy.contains(&kept), "{name}: {copy}");
    }
    nothing_tells_where(&connected);
    let told = told_of_the_disk(&connected);
    assert_eq!(told["place"], "elsewhere");
    assert_eq!(told["missing"], false);
    assert!(told["fileSystem"].is_string(), "{told}");

    disk.disconnect();
    disks::start(&client).await.unwrap_err();
    let away = copies(&prepare(&client).await);
    assert!(!away.contains_key(CONSOLE) && !away.contains_key(HELPER));
    assert!(away["doctor.json"].contains("Claude Manager Linux (dev)"));
    nothing_tells_where(&away);
    let told = told_of_the_disk(&away);
    assert_eq!(told["place"], "elsewhere");
    assert_eq!(told["missing"], true);
    daemon.stop().await;
}

/// Whose Codex it is stays on this computer, and so does what would let somebody else in.
#[tokio::test]
async fn a_report_says_that_codex_is_signed_in_and_not_who_it_is() {
    const WHO: &str = "codex.person@corp-mail.test";
    let work = Work::signed_in(WHO).await;
    work.await_person(CodexSignInWay::DeviceCode).await;
    let copies = copies(&prepare(&work.window).await);
    let system: serde_json::Value = serde_json::from_str(&copies["system.json"]).unwrap();
    let codex = &system["accounts"][0]["status"]["codex"];
    let signed_in = serde_json::json!({ "kind": "signedIn", "isKey": false });
    assert_eq!(codex["signIn"], signed_in);
    assert_eq!(codex["setup"]["kind"], "ready");
    for (name, copy) in &copies {
        for secret in [WHO, "SECR-CODE", "auth.openai.com"] {
            assert!(!copy.contains(secret), "{name}: {copy}");
        }
    }
    work.daemon.stop().await;
}
