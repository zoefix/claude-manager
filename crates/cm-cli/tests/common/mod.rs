//! An in-process daemon with the simulated runtime, and helpers to run the `cm` binary
//! against it.
//!
//! The binary never starts a daemon of its own here (`CM_DAEMON_BIN` points nowhere). Project
//! folders live in the system's temporary folder rather than the checkout: a Claude Manager that
//! runs meanwhile and shares the checkout guards what is in it too.
#![cfg(unix)]
#![allow(dead_code, clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use assert_cmd::Command;
use cm_client::{Client, ConnectOptions};
use cm_daemon::{
    Endpoints, LogFeed, Options, RuntimeChoice, ShortcutOptions, Timing, acquire_lock, serve,
};
use cm_model::{LanguagePreference, Profile};
use cm_platform::{MemoryStore, Paths};
use cm_proto::method;
use cm_proto::{AddFolder, ClientKind, NewInstance, NewProxy, PreferencesPatch, ResourcesPatch};
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

pub mod pty;

/// For the daemon to be up, which a busy computer takes its time over.
const START_WAIT: Duration = Duration::from_secs(30);

pub struct TestDaemon {
    pub dir: TempDir,
    pub paths: Paths,
    shutdown: CancellationToken,
    task: tokio::task::JoinHandle<Result<(), cm_daemon::DaemonError>>,
}

impl TestDaemon {
    pub async fn start(fake_step: Duration) -> Self {
        Self::start_with_shell(fake_step, "/bin/zsh").await
    }

    /// The terminal commands live in a temporary home folder, link to the `cm` under test, and
    /// are checked with `shell`; the user's own shell files are never touched.
    pub async fn start_with_shell(fake_step: Duration, shell: &str) -> Self {
        Self::launch_with(fake_step, shell, Endpoints::unchecked()).await
    }

    /// A daemon that checks membership with the account server `endpoints` name.
    pub async fn with_endpoints(fake_step: Duration, endpoints: Endpoints) -> Self {
        Self::launch_with(fake_step, "/bin/zsh", endpoints).await
    }

    async fn launch_with(fake_step: Duration, shell: &str, endpoints: Endpoints) -> Self {
        let dir = TempDir::new().unwrap();
        let home = dir.path().join("home");
        std::fs::create_dir(&home).unwrap();
        let paths = Paths::with_root(Profile::Dev, dir.path().join("data"));
        let lock = acquire_lock(&paths).unwrap().unwrap();
        let options = Options {
            paths: paths.clone(),
            runtime: RuntimeChoice::Fake,
            secrets: Arc::new(MemoryStore::new()),
            home: std::env::home_dir().unwrap(),
            timing: Timing {
                fake_step,
                idle_unit: Duration::from_secs(60),
                stop_timeout: Duration::from_secs(3),
                // Milliseconds rather than seconds per backup.
                backup_work_factor: 10,
                folder_recheck: Duration::from_secs(5),
                region: Default::default(),
            },
            shortcuts: ShortcutOptions {
                home,
                shell: Some(PathBuf::from(shell)),
                program: Some(cm_binary()),
                // The system's ssh reads the real user's SSH settings, whatever the home.
                ssh: Some(PathBuf::from("/nonexistent/ssh")),
            },
            endpoints,
            // Nothing in a test opens an app on the Mac.
            open_app: Arc::new(|_, _| Ok(())),
        };
        let shutdown = CancellationToken::new();
        let task = tokio::spawn(serve(options, lock, LogFeed::new(), shutdown.clone()));
        let deadline = tokio::time::Instant::now() + START_WAIT;
        while tokio::net::UnixStream::connect(paths.socket())
            .await
            .is_err()
        {
            assert!(
                tokio::time::Instant::now() < deadline,
                "the daemon starts in time"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        Self {
            dir,
            paths,
            shutdown,
            task,
        }
    }

    pub async fn client(&self) -> Client {
        Client::connect(&ConnectOptions::existing(
            ClientKind::Cli,
            self.paths.socket(),
        ))
        .await
        .unwrap()
    }

    /// An English-speaking setup with one account, `Test` (claude1), and a shared project.
    pub async fn with_account(fake_step: Duration) -> (Self, TempDir) {
        Self::set_up_account(Self::start(fake_step).await, false).await
    }

    /// The same, with Codex in the account beside Claude.
    pub async fn with_codex(fake_step: Duration) -> (Self, TempDir) {
        Self::set_up_account(Self::start(fake_step).await, true).await
    }

    async fn set_up_account(daemon: Self, has_codex: bool) -> (Self, TempDir) {
        let client = daemon.client().await;
        client
            .call::<method::PrefsUpdate>(PreferencesPatch {
                language: Some(LanguagePreference::En),
                ..PreferencesPatch::default()
            })
            .await
            .unwrap();
        client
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
        let project = project_dir();
        daemon.add_account("Test", has_codex, project.path()).await;
        (daemon, project)
    }

    /// Another account, behind the same proxy, which `folder` is shared with too.
    pub async fn add_account(&self, name: &str, has_codex: bool, folder: &Path) {
        let client = self.client().await;
        let proxies = client.call::<method::ProxyList>(()).await.unwrap();
        client
            .call::<method::InstanceCreate>(NewInstance {
                name: name.into(),
                proxy_id: Some(proxies[0].id),
                color: None,
                timezone: Some("UTC".into()),
                locale: None,
                follow_proxy_region: None,
                resources: ResourcesPatch::default(),
                share_sessions: true,
                sync_host_sessions: false,
                claude_version: None,
                has_claude: true,
                has_codex,
            })
            .await
            .unwrap();
        client
            .call::<method::FolderAdd>(AddFolder {
                path: folder.to_str().unwrap().into(),
                instances: vec![name.into()],
                replace: false,
            })
            .await
            .unwrap();
    }

    /// The temporary home folder of the terminal commands.
    pub fn home(&self) -> PathBuf {
        self.dir.path().join("home")
    }

    pub async fn stop(self) {
        self.shutdown.cancel();
        self.task.await.unwrap().unwrap();
    }

    /// Environment that points `cm` at this daemon, and at the temporary home folder (the
    /// user database's home is used otherwise, whatever `HOME` says).
    pub fn env(&self) -> Vec<(String, String)> {
        vec![
            (
                "CM_HOME".into(),
                self.paths.data_dir().display().to_string(),
            ),
            ("CM_USER_HOME".into(), self.home().display().to_string()),
            ("CM_PROFILE".into(), "dev".into()),
            ("CM_DAEMON_BIN".into(), "/nonexistent/cm-daemon".into()),
            ("NO_COLOR".into(), "1".into()),
        ]
    }

    /// `cm` with the daemon's environment, run in `cwd`.
    pub fn cm(&self, cwd: &Path) -> Command {
        let mut command = Command::new(cm_binary());
        command.current_dir(cwd).envs(self.env());
        command
    }
}

pub fn cm_binary() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_cm"))
}

pub fn project_dir() -> TempDir {
    tempfile::Builder::new()
        .prefix("project")
        .tempdir()
        .unwrap()
}

/// Runs a blocking command without stalling the daemon that shares this process.
pub async fn output(mut command: Command) -> std::process::Output {
    tokio::task::spawn_blocking(move || command.output().unwrap())
        .await
        .unwrap()
}
