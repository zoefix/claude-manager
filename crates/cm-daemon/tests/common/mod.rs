//! An in-process daemon with the simulated runtime and a temporary data folder. Project folders
//! for sessions are made in Cargo's target folder (`CARGO_TARGET_TMPDIR`), normally inside the
//! checkout.
#![allow(dead_code, clippy::unwrap_used)]

use std::cell::Cell;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cm_client::{Client, ConnectOptions, EventStream};
use cm_daemon::{
    AppOpener, DaemonError, Endpoints, LogFeed, Options, RuntimeChoice, ShortcutOptions, Timing,
    acquire_lock, serve,
};
use cm_model::{InstanceId, Profile, ProxyId};
use cm_platform::{AppLaunch, MemoryStore, Paths};
use cm_proto::method;
use cm_proto::{
    AddFolder, ClientKind, Event, InstanceState, InstanceView, NewInstance, NewProxy,
    ResourcesPatch,
};
use tempfile::TempDir;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

/// How long a test waits for what the daemon does at once. Not longer: the daemon looks again by
/// itself, mostly every 15 seconds or more, and would then make up for a notification it lost.
pub const WAIT: Duration = Duration::from_secs(10);
/// The most [`patience`] gives.
const LONGEST_WAIT: Duration = Duration::from_secs(60);
/// For a test's own daemon to be up and its lock to come free, which no look makes up for. A busy
/// computer may take over half a minute to load a test program that was just built.
const START_WAIT: Duration = Duration::from_secs(120);

thread_local! {
    /// How long the last daemon this test started took to be up: how slow the computer is now.
    static START_TOOK: Cell<Duration> = const { Cell::new(Duration::ZERO) };
}

/// [`WAIT`], and up to a minute only when the computer is so busy that this test's daemon took
/// several seconds to be up: it usually takes about one.
pub fn patience() -> Duration {
    (START_TOOK.get() * 5).clamp(WAIT, LONGEST_WAIT)
}

pub mod backup;
pub mod codex;
pub mod codex_chats;
pub mod disks;
pub mod images;
pub mod login;
pub mod membership;
pub mod real;
pub mod secrets;
pub mod ssh;
pub mod ssh_fixture;

pub struct TestDaemon {
    pub dir: TempDir,
    pub paths: Paths,
    /// Where the daemon keeps proxy credentials.
    pub secrets: Arc<MemoryStore>,
    /// The apps the daemon asked to open; nothing is really opened.
    pub apps: AppRequests,
    shutdown: CancellationToken,
    task: Option<JoinHandle<Result<(), DaemonError>>>,
}

/// Fast simulated steps, and backups that take milliseconds rather than seconds to encrypt.
pub fn fast_timing() -> Timing {
    Timing {
        fake_step: Duration::from_millis(20),
        idle_unit: Duration::from_secs(60),
        stop_timeout: Duration::from_secs(3),
        backup_work_factor: 10,
        folder_recheck: Duration::from_secs(5),
        region: Default::default(),
    }
}

fn fake_options(
    paths: &Paths,
    secrets: Arc<dyn cm_platform::SecretStore>,
    timing: Timing,
    shortcuts: ShortcutOptions,
    open_app: AppOpener,
) -> Options {
    Options {
        paths: paths.clone(),
        runtime: RuntimeChoice::Fake,
        secrets,
        home: std::env::home_dir().unwrap(),
        timing,
        shortcuts,
        endpoints: Endpoints::unchecked(),
        open_app,
    }
}

impl TestDaemon {
    pub async fn start() -> Self {
        Self::start_in(TempDir::new().unwrap(), fast_timing()).await
    }

    pub async fn start_with_timing(timing: Timing) -> Self {
        Self::start_in(TempDir::new().unwrap(), timing).await
    }

    /// Starts a daemon on an existing data folder, for example one prepared by a test.
    pub async fn start_in(dir: TempDir, timing: Timing) -> Self {
        let shortcuts = test_shortcuts(dir.path(), "/bin/zsh");
        Self::launch(dir, timing, shortcuts).await
    }

    /// Starts a daemon whose terminal commands are checked with `shell`.
    pub async fn start_with_shell(shell: &str) -> Self {
        let dir = TempDir::new().unwrap();
        let shortcuts = test_shortcuts(dir.path(), shell);
        Self::launch(dir, fast_timing(), shortcuts).await
    }

    /// Starts a daemon whose in-memory secrets fail as `faults` says.
    pub async fn start_with_faults(faults: secrets::Faults) -> Self {
        let dir = TempDir::new().unwrap();
        let shortcuts = test_shortcuts(dir.path(), "/bin/zsh");
        Self::launch_with(dir, |paths, secrets, open_app| {
            fake_options(
                paths,
                faults.wrap(secrets),
                fast_timing(),
                shortcuts,
                open_app,
            )
        })
        .await
    }

    pub async fn launch(dir: TempDir, timing: Timing, shortcuts: ShortcutOptions) -> Self {
        Self::launch_with(dir, |paths, secrets, open_app| {
            fake_options(paths, secrets, timing, shortcuts, open_app)
        })
        .await
    }

    /// Starts a daemon with the options `options` makes for its data folder, which exists by
    /// then, its in-memory secrets, and an app opener that only records.
    pub async fn launch_with(
        dir: TempDir,
        options: impl FnOnce(&Paths, Arc<dyn cm_platform::SecretStore>, AppOpener) -> Options,
    ) -> Self {
        Self::launch_with_secrets(dir, Arc::new(MemoryStore::new()), options).await
    }

    /// The same, keeping secrets in `secrets`, which may outlive the daemon (a keychain does).
    pub async fn launch_with_secrets(
        dir: TempDir,
        secrets: Arc<MemoryStore>,
        options: impl FnOnce(&Paths, Arc<dyn cm_platform::SecretStore>, AppOpener) -> Options,
    ) -> Self {
        let paths = Paths::with_root(Profile::Dev, dir.path().join("data"));
        let lock = take_lock(&paths).await;
        let apps = AppRequests::default();
        let options = options(
            &paths,
            Arc::clone(&secrets) as Arc<dyn cm_platform::SecretStore>,
            apps.opener(),
        );
        let shutdown = CancellationToken::new();
        let task = tokio::spawn(serve(options, lock, LogFeed::new(), shutdown.clone()));
        let mut daemon = Self {
            dir,
            paths,
            secrets,
            apps,
            shutdown,
            task: Some(task),
        };
        let started = tokio::time::Instant::now();
        while tokio::net::UnixStream::connect(daemon.paths.socket())
            .await
            .is_err()
        {
            if daemon.task.as_ref().is_some_and(JoinHandle::is_finished) {
                daemon.wait().await;
                panic!("the daemon ended before it was up");
            }
            assert!(
                started.elapsed() < START_WAIT,
                "the daemon is not up in time"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        START_TOOK.set(started.elapsed());
        daemon
    }

    /// The temporary home folder that holds the terminal commands and shell startup files.
    pub fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }

    pub fn options(&self) -> ConnectOptions {
        ConnectOptions::existing(ClientKind::Cli, self.paths.socket())
    }

    pub async fn client(&self) -> Client {
        Client::connect(&self.options()).await.unwrap()
    }

    /// Stops the daemon the way a signal would and waits for it to finish.
    pub async fn stop(mut self) -> TempDir {
        self.shutdown.cancel();
        self.wait().await;
        self.dir
    }

    /// Waits for a shutdown that something else requested.
    pub async fn wait(&mut self) {
        if let Some(task) = self.task.take() {
            tokio::time::timeout(patience(), task)
                .await
                .expect("the daemon stops in time")
                .unwrap()
                .unwrap();
        }
    }
}

/// Takes the daemon lock for `paths`, as `cm-daemon run` does, and says why when it can't.
///
/// The lock is an flock(2) on an open file. Tests run in threads of one process, and a child
/// that another test forks gets a copy of every open descriptor, the lock's included, until it
/// execs; until then the lock stays held after this test's previous daemon released it. A
/// daemon restarted on the same folder therefore waits a little for the lock to come free.
pub async fn take_lock(paths: &Paths) -> cm_platform::SingleInstanceLock {
    let deadline = tokio::time::Instant::now() + START_WAIT;
    loop {
        match acquire_lock(paths) {
            Ok(Some(lock)) => return lock,
            Ok(None) => assert!(
                tokio::time::Instant::now() < deadline,
                "the daemon lock in {} stayed held",
                paths.run_dir().display()
            ),
            Err(error) => panic!("could not take the daemon lock: {}", chain(&error)),
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// An error and its causes on one line.
pub fn chain(error: &(dyn std::error::Error + 'static)) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

/// Records the apps the daemon asks to open, so tests never open one on the Mac.
#[derive(Clone, Default)]
pub struct AppRequests(Arc<Mutex<Vec<(String, AppLaunch)>>>);

impl AppRequests {
    pub fn opener(&self) -> AppOpener {
        let requests = Arc::clone(&self.0);
        Arc::new(move |bundle_id: &str, launch: AppLaunch| {
            requests
                .lock()
                .unwrap()
                .push((bundle_id.to_owned(), launch));
            Ok(())
        })
    }

    /// The bundle ids, in order.
    pub fn requested(&self) -> Vec<String> {
        let requests = self.0.lock().unwrap();
        requests.iter().map(|(id, _)| id.clone()).collect()
    }

    /// How each was to come up.
    pub fn launches(&self) -> Vec<AppLaunch> {
        let requests = self.0.lock().unwrap();
        requests.iter().map(|(_, launch)| *launch).collect()
    }
}

/// A temporary home folder and stand-ins for `cm` and `ssh` in `<root>/app`, so tests never
/// touch the user's own shell files, command folders or SSH settings.
pub fn test_shortcuts(root: &Path, shell: &str) -> ShortcutOptions {
    let home = root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let program = root.join("app").join("cm");
    install_fake_program(&program);
    let ssh = ssh::program(root);
    ssh::install_fake_ssh(&ssh, &home);
    ShortcutOptions {
        home,
        shell: Some(PathBuf::from(shell)),
        program: Some(program),
        ssh: Some(ssh),
    }
}

/// A script that says which name it was started under.
pub fn install_fake_program(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, "#!/bin/sh\necho \"fake cm $(basename \"$0\") $*\"\n").unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Polls `condition` until it holds, failing the test when that takes more than [`patience`].
pub async fn eventually<F, Fut>(mut condition: F)
where
    F: FnMut() -> Fut,
    Fut: Future<Output = bool>,
{
    let limit = patience();
    let deadline = tokio::time::Instant::now() + limit;
    while !condition().await {
        assert!(
            tokio::time::Instant::now() < deadline,
            "condition not met in time ({limit:?})"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// The next event that `matches`, skipping others.
pub async fn next_event(events: &mut EventStream, matches: impl Fn(&Event) -> bool) -> Event {
    tokio::time::timeout(patience(), async {
        loop {
            let event = events
                .next_event()
                .await
                .expect("the event stream stays open");
            if matches(&event) {
                return event;
            }
        }
    })
    .await
    .expect("the expected event arrives")
}

pub async fn create_proxy(client: &Client, name: &str) -> ProxyId {
    let proxy = client
        .call::<method::ProxyCreate>(NewProxy {
            name: name.into(),
            host: "127.0.0.1".into(),
            port: 1080,
            credentials: None,
            link: None,
            front: None,
        })
        .await
        .unwrap();
    proxy.id
}

pub async fn create_instance(client: &Client, name: &str, proxy: Option<ProxyId>) -> InstanceView {
    client
        .call::<method::InstanceCreate>(NewInstance {
            name: name.into(),
            proxy_id: proxy,
            color: None,
            timezone: Some("Asia/Taipei".into()),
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
        .unwrap()
}

/// An account with a proxy, ready to start.
pub async fn ready_instance(client: &Client, name: &str) -> InstanceView {
    let proxy = create_proxy(client, &format!("{name} proxy")).await;
    create_instance(client, name, Some(proxy)).await
}

/// A project folder that the folder rules accept.
pub fn project_dir() -> TempDir {
    tempfile::Builder::new()
        .prefix("project")
        .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
        .unwrap()
}

pub async fn share(client: &Client, path: &Path, instance: InstanceId) {
    client
        .call::<method::FolderAdd>(AddFolder {
            path: path.to_str().unwrap().into(),
            instances: vec![instance.to_string()],
            replace: false,
        })
        .await
        .unwrap();
}

pub fn canonical(path: &Path) -> PathBuf {
    PathBuf::from(cm_platform::inspect_folder(path).unwrap().path)
}

pub fn is_state(event: &Event, instance: InstanceId, wanted: fn(&InstanceState) -> bool) -> bool {
    matches!(event, Event::InstanceStatus(change) if change.instance == instance && wanted(&change.status.state))
}
