//! The daemon in this process with the real runtime: QEMU through `$CM_VMHELPER`, unchecked
//! membership, secrets in memory, and stand-ins for the Mac home and the terminal commands.

use std::sync::Arc;
use std::time::Duration;

use cm_client::{Client, ConnectOptions};
use cm_daemon::{
    DaemonError, Endpoints, LogFeed, Options, RuntimeChoice, Timing, acquire_lock, serve,
};
use cm_model::Profile;
use cm_platform::{MemoryStore, Paths, SecretStore};
use cm_proto::{ClientKind, PreferencesPatch, method};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::common::{AppRequests, chain, test_shortcuts};
use crate::home::Home;

const START_LIMIT: Duration = Duration::from_secs(60);
/// Stopping a real VM; the daemon forces it after its own stop timeout.
const STOP_LIMIT: Duration = Duration::from_secs(120);

pub struct ChainDaemon {
    pub paths: Paths,
    shutdown: CancellationToken,
    task: Option<JoinHandle<Result<(), DaemonError>>>,
}

impl ChainDaemon {
    pub async fn launch(home: &Home, secrets: Arc<MemoryStore>) -> Self {
        let paths = Paths::with_root(Profile::Dev, home.root.clone());
        let lock = match acquire_lock(&paths) {
            Ok(Some(lock)) => lock,
            Ok(None) => panic!("another daemon runs on {}", home.root.display()),
            Err(error) => panic!("cannot take the daemon lock: {}", chain(&error)),
        };
        let options = Options {
            paths: paths.clone(),
            runtime: RuntimeChoice::Virtualization,
            secrets: secrets as Arc<dyn SecretStore>,
            home: home.aux.join("mac-home"),
            timing: Timing::default(),
            shortcuts: test_shortcuts(&home.aux.join("shortcuts"), "/bin/zsh"),
            endpoints: Endpoints::unchecked(),
            open_app: AppRequests::default().opener(),
        };
        let shutdown = CancellationToken::new();
        let task = tokio::spawn(serve(options, lock, LogFeed::new(), shutdown.clone()));
        let mut daemon = Self {
            paths,
            shutdown,
            task: Some(task),
        };
        daemon.until_listening().await;
        daemon
    }

    async fn until_listening(&mut self) {
        let deadline = tokio::time::Instant::now() + START_LIMIT;
        loop {
            if tokio::net::UnixStream::connect(self.paths.socket())
                .await
                .is_ok()
            {
                return;
            }
            if self.task.as_ref().is_some_and(JoinHandle::is_finished) {
                let ended = self.task.take().unwrap().await.unwrap();
                panic!("the daemon stopped while starting: {ended:?}");
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "the daemon did not listen in time"
            );
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    pub fn options(&self) -> ConnectOptions {
        ConnectOptions::existing(ClientKind::Cli, self.paths.socket())
    }

    /// A client, with idle stopping off so the account stays up between steps, and the app's
    /// first-run welcome done so it opens on the overview.
    pub async fn client(&self) -> Client {
        let client = Client::connect(&self.options()).await.unwrap();
        client
            .call::<method::PrefsUpdate>(PreferencesPatch {
                idle_stop_minutes: Some(0),
                onboarding_done: Some(true),
                ..PreferencesPatch::default()
            })
            .await
            .unwrap();
        client
    }

    /// Waits until the daemon ends by itself, as it does when a person quits the app and stops
    /// everything with it.
    pub async fn until_ended(&self) {
        while !self.task.as_ref().is_none_or(JoinHandle::is_finished) {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }

    /// Stops the daemon as a signal would, which stops the account's VM first.
    pub async fn stop(mut self) -> Result<(), String> {
        self.shutdown.cancel();
        let Some(task) = self.task.take() else {
            return Ok(());
        };
        match tokio::time::timeout(STOP_LIMIT, task).await {
            Ok(Ok(Ok(()))) => Ok(()),
            Ok(Ok(Err(error))) => Err(chain(&error)),
            Ok(Err(error)) => Err(error.to_string()),
            Err(_) => Err("the daemon did not stop in time".to_owned()),
        }
    }
}
