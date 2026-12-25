//! From its creation to a conversation, and once more after a stop, an account that has Codex
//! alone goes without a step of Claude's: no Claude Code is installed, nothing of its files is
//! read or written, and no site of Anthropic's is asked. Its real runtime runs on cm-instance's
//! stand-in for Linux, which keeps every script and command it is given, behind a proxy that
//! keeps every site it is asked for.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::BTreeMap;
use std::path::Path;

use cm_client::{Client, ConnectOptions, start_held};
use cm_daemon::testing;
use cm_instance::testing::SocksReply;
use cm_model::{InstanceId, Provider};
use cm_proto::{
    AttachParams, ChatHostRole, ChatHostSlot, ChatRecord, ClientKind, NewChatHost, Program,
    ProxyTarget, RecheckProxy, SetupState, TerminalEnv, method,
};
use common::codex::{Create, hear, start, status, stop, target, until_installed, view, window};
use common::real::{CLAUDE_HOST, RealDaemon, TRACE_HOST};
use common::{eventually, project_dir, share};
use serde_json::json;

/// Claude Code's and Claude Desktop's files, and every domain of Anthropic's.
const CLAUDES: [&str; 9] = [
    ".claude",
    "bin/claude",
    "share/claude",
    ".config/Claude",
    "claude-code",
    "claude-desktop",
    "claude.ai",
    "claude.com",
    "anthropic",
];

/// Our own helpers as they are put in place, the same for every account.
const HELPERS: [&str; 2] = ["CM_ASSET_END_OF_FILE", "# cm-builds: install\n"];

/// Setup is through, and Codex is there.
async fn until_set_up(window: &Client, id: InstanceId) {
    eventually(|| async { status(window, id).await.setup == Some(SetupState::Done) }).await;
    until_installed(window, id).await;
}

/// A conversation with the account's Codex opens in `folder`.
async fn talk(daemon: &RealDaemon, window: &Client, id: InstanceId, folder: &Path) {
    let cwd = folder.to_str().unwrap().to_owned();
    let new = NewChatHost {
        instance: id.to_string(),
        cwd: cwd.clone(),
        record: ChatRecord(json!({ "v": 1, "tab": "t1" })),
        provider: Some(Provider::Codex),
    };
    let host = window.call::<method::ChatHostCreate>(new).await.unwrap().id;
    let data = daemon.daemon.paths.data_dir();
    testing::codex_ready(data, id).await.unwrap().unwrap();
    let relay = AttachParams {
        instance: id.to_string(),
        program: Program::Shell {
            // A relay is heard by the line.
            argv: Some(["echo", "hello\n"].map(str::to_owned).into()),
        },
        cwd,
        tty: None,
        env: TerminalEnv::default(),
        origin: "test".into(),
        clipboard: false,
        sub_session: false,
    };
    let slot = ChatHostSlot {
        id: host,
        role: ChatHostRole::Bridge,
    };
    let options = ConnectOptions::existing(ClientKind::Gui, daemon.daemon.paths.socket());
    let mut relay = start_held(&options, relay, slot).await.unwrap();
    hear(&mut relay, "hello").await;
}

/// An account that has these is made, starts, is talked with, stops and starts again. Other
/// sites see its proxy exit in Japan, and Claude's in Germany.
async fn use_one(daemon: &RealDaemon, providers: &[Provider]) -> InstanceId {
    // This one keeps accounts from stopping by themselves.
    daemon.client().await;
    let window = window(&daemon.daemon).await;
    for (site, country) in [(TRACE_HOST, "JP"), (CLAUDE_HOST, "DE")] {
        let trace = format!("fl=1\nip=203.0.113.7\nloc={country}\n");
        daemon.socks.reply(site, 80, SocksReply::Http(trace));
    }
    let proxy = daemon.proxy(&window, "Proxy").await;
    // The window looks where the proxy exits for those picked in it, before there is any account.
    let picked = RecheckProxy {
        id: proxy,
        providers: Some(providers.to_vec()),
    };
    window.call::<method::ProxyRecheck>(picked).await.unwrap();
    let new = json!({
        "name": "Work", "proxyId": proxy, "followProxyRegion": true,
        "hasClaude": providers.contains(&Provider::Claude),
        "hasCodex": providers.contains(&Provider::Codex),
    });
    let id = window.call::<Create>(new).await.unwrap().instance.id;
    let folder = project_dir();
    share(&window, folder.path(), id).await;
    start(&window, id).await;
    until_set_up(&window, id).await;
    talk(daemon, &window, id, folder.path()).await;

    // What the app asks by itself of an account it shows, whatever comes of it here.
    let _ = window.call::<method::ConversationsIndex>(target(id)).await;
    let _ = window.call::<method::InstanceQuotaGet>(target(id)).await;
    let _ = window.call::<method::CodexRefresh>(target(id)).await;
    let again = RecheckProxy {
        id: proxy,
        providers: None,
    };
    window.call::<method::ProxyRecheck>(again).await.unwrap();
    let through = ProxyTarget { id: proxy };
    window.call::<method::ProxyTest>(through).await.unwrap();

    stop(&window, id).await;
    start(&window, id).await;
    until_set_up(&window, id).await;
    id
}

/// What of Claude's was touched so far: its names in what Linux was given, each with one of the
/// texts that have it, and its sites among those the proxy was asked for.
fn touched(daemon: &RealDaemon) -> BTreeMap<String, String> {
    let mut touched = BTreeMap::new();
    let os = daemon.hypervisor.os.lock().unwrap();
    // A script given as an argument is among the commands as well.
    let asked = os
        .scripts
        .iter()
        .chain(&os.commands)
        .filter(|asked| !HELPERS.iter().any(|helper| asked.contains(helper)));
    for asked in asked {
        for name in CLAUDES.iter().filter(|name| asked.contains(**name)) {
            touched.insert((*name).to_owned(), asked.clone());
        }
    }
    for to in daemon.socks.connects() {
        if to.host == CLAUDE_HOST || CLAUDES.iter().any(|name| to.host.contains(name)) {
            touched.insert(to.host, "the proxy was asked for it".into());
        }
    }
    touched
}

#[tokio::test]
async fn codex_alone_is_used_without_touching_anything_of_claudes() {
    let daemon = RealDaemon::start().await;
    let id = use_one(&daemon, &[Provider::Codex]).await;
    assert_eq!(touched(&daemon), BTreeMap::new());
    {
        let os = daemon.hypervisor.os.lock().unwrap();
        assert_eq!(os.installer_runs(), 0);
        assert!((os.provisioned, os.provisioned_without_claude) == (false, true));
    }
    let window = window(&daemon.daemon).await;
    let environment = view(&window, id).await.instance.environment;
    assert_eq!(environment.timezone.as_str(), "Asia/Tokyo");
    let asked_for = |site: &str| {
        let connects = daemon.socks.connects();
        connects.iter().any(|to| to.host == site)
    };
    assert!(asked_for(TRACE_HOST));

    // Nor does this computer get a folder of Claude's for it.
    let home = std::fs::read_dir(daemon.home.path()).unwrap();
    let names = home.map(|entry| entry.unwrap().file_name().into_string().unwrap());
    let claudes: Vec<_> = names.filter(|name| name.contains("claude")).collect();
    assert_eq!(claudes, Vec::<String>::new());
    daemon.stop().await;
}

/// So that the test above would notice.
#[tokio::test]
async fn the_same_with_claude_touches_its_files_and_its_sites() {
    let daemon = RealDaemon::start().await;
    let id = use_one(&daemon, &Provider::ALL).await;
    let touched = touched(&daemon);
    for expected in [".claude", "claude.ai", CLAUDE_HOST] {
        assert!(touched.contains_key(expected), "{expected}");
    }
    {
        let os = daemon.hypervisor.os.lock().unwrap();
        assert_eq!(os.installer_runs(), 1);
        assert!(os.provisioned);
    }
    let window = window(&daemon.daemon).await;
    let environment = view(&window, id).await.instance.environment;
    assert_eq!(environment.timezone.as_str(), "Europe/Berlin");
    daemon.stop().await;
}
