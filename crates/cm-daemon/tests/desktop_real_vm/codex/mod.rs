//! OpenAI's Codex in an account's Linux from its installation to its removal, through a real
//! daemon and as a window of the app asks for it (docs/codex.md). Nobody signs in: conversations
//! are with a model that is offline (`model.py`), and what a sign-in shows is neither opened nor
//! printed, only looked for afterwards where it must not be. Manual and slow, so ignored; run in
//! this order by `scripts/macos/guest-chrome-e2e.sh codex`:
//!
//! - [`sets_up_beside_claude_code`] makes the account the next four go on with
//! - [`asks_to_sign_in_and_gives_up`]
//! - [`talks_until_the_service_rests`]
//! - [`asks_and_keeps_what_was_said`]
//! - [`goes_and_comes_back`]
//! - [`survives_a_proxy_that_goes_away`] with an account of its own
//! - [`leaves_an_account_without_it_alone`] with an account of its own;
//!   [`lists_an_account_of_a_served_daemon`], beside `serve`, makes the same with that daemon, and
//!   [`opens_pages_by_a_served_daemon`] opens pages like a sign-in's there
//! - [`begins_as_a_person_does`], beside `serve`, with a proxy's share link; then, with the account
//!   it made, [`hands_work_to_the_other_agent`], [`works_in_the_crew`],
//!   [`gives_claude_up_and_takes_it_back`] and at last [`goes_with_all_that_was_kept`]
//! - [`has_codex_alone_from_new_to_deleted`], beside `serve`, with a proxy's share link

mod account;
mod alone;
mod asks;
mod between;
mod both;
mod branches;
mod browser;
mod crew;
mod gone;
mod guest;
mod link;
mod model;
mod past;
mod picture;
mod plain;
mod proxy;
mod removal;
mod served;
mod setup;
mod sign_in;
mod talk;
mod talks;
mod terminal;
mod told;
mod traces;
mod without;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use cm_client::{Client, ConnectOptions};
use cm_model::ProxyId;
use cm_platform::MemoryStore;
use cm_proto::{
    AddFolder, ClientKind, CredentialsChange, DeleteInstance, FrontChange, NewInstance, NewProxy,
    ProxyPatch, ResourcesPatch, UpdateProxy, method,
};

use self::account::Account;
use crate::daemon::ChainDaemon;
use crate::home::{Home, Saved};
use crate::report::Report;
use crate::socks::DevSocks;

const ACCOUNT: &str = "Codex";
const STATE_FILE: &str = "codex-account.json";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "boots a real VM and downloads Codex; see the module docs"]
async fn sets_up_beside_claude_code() {
    let walk = Walk::begin("setup", "Codex beside Claude Code on a fresh account").await;
    let saved = walk.create(ACCOUNT, true).await;
    walk.save(&saved);
    let account = walk.watch(&saved).await;
    let guest = account.guest(walk.folder("setup"));
    let report = &walk.report;
    part(
        report,
        "set up",
        setup::beside_claude_code(&walk, &account, &guest),
    )
    .await;
    part(
        report,
        "signed out",
        setup::says_who_is_missing(&account, &guest),
    )
    .await;
    drop(account);
    walk.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "boots a real VM and asks OpenAI for a sign-in; see the module docs"]
async fn asks_to_sign_in_and_gives_up() {
    let walk = Walk::begin("sign-in", "both ways to sign in, begun and given up").await;
    let account = walk.take_up().await;
    let guest = account.guest(walk.folder("sign-in"));
    part(
        &walk.report,
        "sign in",
        sign_in::both_ways(&walk, &account, &guest),
    )
    .await;
    drop(account);
    walk.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "boots a real VM; see the module docs"]
async fn talks_until_the_service_rests() {
    let mut walk = Walk::begin("talk", "conversations with the offline model").await;
    talks::all(&mut walk).await;
    walk.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "boots a real VM; see the module docs"]
async fn asks_and_keeps_what_was_said() {
    let walk = Walk::begin(
        "past",
        "questions, a plan, a picture, and closed conversations",
    )
    .await;
    let account = walk.take_up().await;
    let guest = account.guest(walk.folder("past"));
    let report = &walk.report;
    let ready = talks::begin(&account, &guest.folder).await;
    if report.check(
        "the offline model answers",
        ready.is_ok(),
        format!("{ready:?}"),
    ) {
        part(
            report,
            "asked while it plans",
            asks::while_planning(&account, &guest, &walk.home.root),
        )
        .await;
        part(
            report,
            "asked in passing",
            asks::in_passing(&account, &guest.folder),
        )
        .await;
        part(
            report,
            "a picture",
            picture::seen_twice(&account, &guest.folder),
        )
        .await;
        part(
            report,
            "told in its settings",
            told::heeds_its_instructions(&account, &guest),
        )
        .await;
        part(
            report,
            "branched off, and gone back",
            branches::opened_at_once(&account, &guest.folder),
        )
        .await;
        closed_ones(&walk, &account, &guest).await;
    }
    drop(account);
    walk.end().await;
}

async fn closed_ones(walk: &Walk, account: &Account, guest: &guest::Guest) {
    let report = &walk.report;
    let had = past::have(account, guest).await;
    let mut past = match had {
        Ok(past) => past,
        Err(why) => {
            report.check("three conversations", false, why);
            return;
        }
    };
    part(report, "taken up again", past.taken_up(account, guest)).await;
    part(report, "renamed", past.renamed(account, guest)).await;
    part(
        report,
        "while it is stopped",
        past.read_while_stopped(account),
    )
    .await;
    part(report, "started again", past.goes_on_after(account, guest)).await;
    let kept = walk.kept_of(account);
    part(report, "deleted", past.deleted(account, guest, &kept)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "boots a real VM and downloads Codex; see the module docs"]
async fn goes_and_comes_back() {
    let walk = Walk::begin(
        "removal",
        "Codex taken out, put back and taken out for good",
    )
    .await;
    let account = walk.take_up().await;
    let guest = account.guest(walk.folder("removal"));
    let report = &walk.report;
    part(
        report,
        "keep the records",
        removal::keeping(&account, &guest),
    )
    .await;
    part(
        report,
        "delete the records",
        removal::deleting(&account, &guest, &walk.kept_of(&account)),
    )
    .await;
    part(
        report,
        "while it is stopped",
        removal::stopped(&account, &guest),
    )
    .await;
    drop(account);
    walk.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "boots a real VM and downloads Codex; see the module docs"]
async fn survives_a_proxy_that_goes_away() {
    let walk = Walk::begin("proxy", "the proxy goes away while Codex downloads").await;
    let saved = walk.create("Offline", true).await;
    let account = walk.watch(&saved).await;
    let guest = account.guest(walk.folder("proxy"));
    part(
        &walk.report,
        "the proxy goes away",
        proxy::cut(&walk, &account, &guest),
    )
    .await;
    drop(account);
    walk.delete("Offline").await;
    walk.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "boots a real VM and downloads Claude Code; see the module docs"]
async fn leaves_an_account_without_it_alone() {
    let walk = Walk::begin("plain", "an account without Codex").await;
    let saved = walk.create(plain::ACCOUNT, false).await;
    // `serve` goes on with it.
    walk.home.save(&saved);
    let account = walk.watch(&saved).await;
    part(
        &walk.report,
        "what it has",
        plain::list(&account, &walk.home.share()),
    )
    .await;
    drop(account);
    walk.end().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a daemon that serves an account; see the module docs"]
async fn lists_an_account_of_a_served_daemon() {
    plain::on_a_served_daemon().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a daemon that serves an account; see the module docs"]
async fn opens_pages_by_a_served_daemon() {
    browser::on_a_served_daemon().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a daemon that serves, and CM_CHAIN_LINK; see the module docs"]
async fn begins_as_a_person_does() {
    link::begin().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a daemon that serves the account of a person's first steps; see the module docs"]
async fn hands_work_to_the_other_agent() {
    both::on_a_served_daemon().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a daemon that serves the account of a person's first steps; see the module docs"]
async fn works_in_the_crew() {
    crew::on_a_served_daemon().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a daemon that serves the account of a person's first steps; see the module docs"]
async fn gives_claude_up_and_takes_it_back() {
    without::on_a_served_daemon().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a daemon that serves, and CM_CHAIN_LINK; see the module docs"]
async fn has_codex_alone_from_new_to_deleted() {
    alone::from_new_to_deleted().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs a daemon that serves the account of a person's first steps; see the module docs"]
async fn goes_with_all_that_was_kept() {
    gone::on_a_served_daemon().await;
}

/// One run: the daemon in this process with its proxy, its log and its report.
struct Walk {
    home: Home,
    report: Arc<Report>,
    socks: Arc<DevSocks>,
    /// Kept while the daemon starts again, as the keychain would.
    secrets: Arc<MemoryStore>,
    daemon: Option<ChainDaemon>,
    log: PathBuf,
}

impl Walk {
    async fn begin(name: &str, title: &str) -> Self {
        let home = Home::from_env();
        let report = Report::create(&home.aux.join(format!("codex-{name}.txt")), title);
        let log = home.aux.join(format!("daemon-codex-{name}.log"));
        crate::logging(&log);
        let socks = crate::prepare(&home, &report).await;
        let mut walk = Self {
            home,
            report: Arc::new(report),
            socks,
            secrets: Arc::new(MemoryStore::new()),
            daemon: None,
            log,
        };
        walk.launch().await;
        walk
    }

    async fn launch(&mut self) {
        let daemon = ChainDaemon::launch(&self.home, Arc::clone(&self.secrets)).await;
        self.daemon = Some(daemon);
    }

    fn daemon(&self) -> &ChainDaemon {
        self.daemon.as_ref().expect("the daemon runs")
    }

    /// Stops the daemon, and Linux with it, and starts it again on the same data.
    async fn restart_daemon(&mut self) {
        self.stop_daemon().await;
        self.launch().await;
        self.report.line("the daemon started again");
    }

    async fn stop_daemon(&mut self) {
        let Some(daemon) = self.daemon.take() else {
            return;
        };
        let stopped = daemon.stop().await;
        self.report.check(
            "the daemon stops with its account",
            stopped.is_ok(),
            format!("{stopped:?}"),
        );
    }

    async fn end(mut self) {
        self.stop_daemon().await;
        crate::finish(&self.report, &self.socks, &self.log).await;
    }

    /// A folder of the shared one, for what a part leaves there.
    fn folder(&self, name: &str) -> PathBuf {
        let folder = self.home.share().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        folder.canonicalize().unwrap()
    }

    /// A client whose preferences keep an idle account running.
    async fn client(&self) -> Client {
        self.daemon().client().await
    }

    async fn watch(&self, saved: &Saved) -> Account {
        drop(self.client().await);
        let options = ConnectOptions::existing(ClientKind::Gui, self.daemon().paths.socket());
        Account::watch(options, saved.account, &self.report).await
    }

    /// The account `sets_up_beside_claude_code` made, behind this run's proxy.
    async fn take_up(&self) -> Account {
        let text = std::fs::read(self.home.aux.join(STATE_FILE))
            .expect("run sets_up_beside_claude_code first; it makes the account");
        let saved: Saved = serde_json::from_slice(&text).unwrap();
        let update = UpdateProxy {
            id: saved.proxy,
            patch: ProxyPatch {
                port: Some(self.socks.port),
                ..ProxyPatch::default()
            },
            credentials: CredentialsChange::Set(self.socks.credentials()),
            front: FrontChange::Keep,
        };
        let client = self.client().await;
        client.call::<method::ProxyUpdate>(update).await.unwrap();
        let line = format!("the account is {} ({})", saved.command, saved.account);
        self.report.line(line);
        self.watch(&saved).await
    }

    fn save(&self, saved: &Saved) {
        let text = serde_json::to_vec_pretty(saved).unwrap();
        std::fs::write(self.home.aux.join(STATE_FILE), text).unwrap();
    }

    /// A new account behind this run's proxy, in place of the one of that name.
    async fn create(&self, name: &str, has_codex: bool) -> Saved {
        self.delete(name).await;
        let client = self.client().await;
        let proxy = NewProxy {
            name: format!("{name} dev proxy"),
            host: "127.0.0.1".into(),
            port: self.socks.port,
            credentials: Some(self.socks.credentials()),
            link: None,
            front: None,
        };
        let proxy = client.call::<method::ProxyCreate>(proxy).await.unwrap().id;
        let share = self.home.share();
        new_account(&client, name, proxy, has_codex, &share, &self.report).await
    }

    async fn delete(&self, name: &str) {
        delete_account(&self.client().await, name, true, &self.report).await;
    }

    /// What this computer keeps of the account's conversations with Codex.
    fn kept_of(&self, account: &Account) -> PathBuf {
        let place = self.daemon().paths.instance_dir(account.id);
        place.join("codex-conversations")
    }

    /// In KiB, what the account takes on this Mac.
    fn disk_of(&self, account: &Account) -> u64 {
        disk_used(&self.daemon().paths.instance_dir(account.id))
    }
}

/// Deletes the account of that name, where there is one.
async fn delete_account(client: &Client, name: &str, delete_proxy: bool, report: &Report) {
    let views = client.call::<method::InstanceList>(()).await.unwrap();
    for view in views {
        if view.instance.name.as_str() != name {
            continue;
        }
        let delete = DeleteInstance {
            id: view.instance.id,
            confirm: view.instance.command(),
            delete_proxy,
        };
        let deleted = client.call::<method::InstanceDelete>(delete).await;
        let line = format!("deleted the account {name}: {:?}", deleted.map(|()| "ok"));
        report.line(line);
    }
}

/// A new account with Claude, and Codex if told so, which sees the folder `share`.
async fn new_account(
    client: &Client,
    name: &str,
    proxy: ProxyId,
    has_codex: bool,
    share: &Path,
    report: &Report,
) -> Saved {
    let new = NewInstance {
        name: name.into(),
        proxy_id: Some(proxy),
        color: None,
        timezone: Some("UTC".into()),
        locale: None,
        follow_proxy_region: None,
        resources: ResourcesPatch::default(),
        share_sessions: false,
        sync_host_sessions: false,
        claude_version: None,
        has_claude: true,
        has_codex,
    };
    let created = client.call::<method::InstanceCreate>(new).await.unwrap();
    let saved = Saved {
        account: created.instance.id,
        command: created.instance.command(),
        proxy,
    };
    let share = AddFolder {
        path: share.to_str().unwrap().into(),
        instances: vec![saved.account.to_string()],
        replace: false,
    };
    client.call::<method::FolderAdd>(share).await.unwrap();
    report.line(format!(
        "new account {} ({}), {} MiB, {} CPUs",
        saved.command,
        saved.account,
        created.instance.resources.memory_mib,
        created.instance.resources.cpus
    ));
    saved
}

/// One part of a walk: what stops it is a failed check, and the next part goes on.
async fn part(report: &Report, name: &str, work: impl Future<Output = Result<(), String>>) {
    report.line(format!("== {name}"));
    if let Err(why) = work.await {
        report.check(name, false, why);
    }
}

fn disk_used(place: &Path) -> u64 {
    let output = cm_platform::std_child_output(
        std::process::Command::new("/usr/bin/du")
            .arg("-sk")
            .arg(place),
    );
    let said = output.map(|output| String::from_utf8_lossy(&output.stdout).into_owned());
    let first = said.ok().and_then(|said| {
        let size = said.split_whitespace().next()?;
        size.parse().ok()
    });
    first.unwrap_or(0)
}

fn seconds(duration: std::time::Duration) -> String {
    format!("{:.1} s", duration.as_secs_f64())
}
