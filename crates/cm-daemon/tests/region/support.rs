//! A daemon whose services only the mock proxies answer for, and what these tests ask of it.

use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use cm_client::{Client, EventStream, Session, SessionEvent, attach};
use cm_daemon::{Endpoints, Options, RegionTiming, RuntimeChoice, Timing};
use cm_model::{Environment, Instance, InstanceId, ProxyId};
use cm_proto::{
    ApiError, AttachParams, BootPhase, Event, InstancePatch, InstanceState, InstanceStatus,
    InstanceTarget, InstanceView, NewInstance, NewProxy, Program, ResourcesPatch, StartInstance,
    StopInstance, TerminalEnv, UpdateInstance, method,
};
use cm_store::Store;
use tempfile::TempDir;
use tokio::time::timeout;

use crate::common::real::exit_ip_service;
use crate::common::{TestDaemon, WAIT, eventually, fast_timing, test_shortcuts};
use crate::exits::location_service;

/// Long enough that nothing in a test waits for its end.
pub const NEVER: Duration = Duration::from_secs(600);

/// Only what a test does makes the daemon ask again, but for failures.
pub fn patient() -> RegionTiming {
    RegionTiming {
        start_limit: NEVER,
        word_limit: NEVER,
        interval: NEVER,
        retries: [Duration::from_millis(50); 5],
        fresh: Duration::from_millis(50),
        claude_interval: NEVER,
    }
}

/// Asks again and again, whatever the answers were.
pub fn restless() -> RegionTiming {
    RegionTiming {
        interval: Duration::from_millis(200),
        ..patient()
    }
}

pub async fn launch(region: RegionTiming) -> TestDaemon {
    launch_with(TempDir::new().unwrap(), region, |_| {}).await
}

/// `prepare` may fill the database before the daemon opens it.
pub async fn launch_with(
    dir: TempDir,
    region: RegionTiming,
    prepare: impl FnOnce(&mut Store),
) -> TestDaemon {
    let timing = Timing {
        region,
        ..fast_timing()
    };
    launch_at(dir, timing, prepare).await
}

pub async fn launch_at(
    dir: TempDir,
    timing: Timing,
    prepare: impl FnOnce(&mut Store),
) -> TestDaemon {
    let shortcuts = test_shortcuts(dir.path(), "/bin/zsh");
    TestDaemon::launch_with(dir, move |paths, secrets, open_app| {
        prepare(&mut Store::open(&paths.state_db()).unwrap());
        Options {
            paths: paths.clone(),
            runtime: RuntimeChoice::Fake,
            secrets,
            home: std::env::home_dir().unwrap(),
            timing,
            shortcuts,
            endpoints: Endpoints {
                exit_ip: exit_ip_service(),
                geolocation: location_service(),
                ..Endpoints::unchecked()
            },
            open_app,
        }
    })
    .await
}

pub async fn proxy(client: &Client, name: &str, address: SocketAddr) -> ProxyId {
    client
        .call::<method::ProxyCreate>(NewProxy {
            name: name.into(),
            host: address.ip().to_string(),
            port: address.port(),
            credentials: None,
            link: None,
            front: None,
        })
        .await
        .unwrap()
        .id
}

pub fn new_account(name: &str, proxy: Option<ProxyId>) -> NewInstance {
    NewInstance {
        name: name.into(),
        proxy_id: proxy,
        color: None,
        timezone: None,
        locale: None,
        follow_proxy_region: None,
        resources: ResourcesPatch::default(),
        share_sessions: false,
        sync_host_sessions: false,
        claude_version: None,
        has_claude: true,
        has_codex: false,
    }
}

/// An account whose time zone and language follow `proxy`.
pub async fn follower(client: &Client, name: &str, proxy: ProxyId) -> Instance {
    let account = client
        .call::<method::InstanceCreate>(new_account(name, Some(proxy)))
        .await
        .unwrap()
        .instance;
    assert_eq!(account.follow_proxy_region, Some(true));
    account
}

/// The same, up already.
pub async fn running_follower(client: &Client, name: &str, proxy: ProxyId) -> Instance {
    let id = follower(client, name, proxy).await.id;
    start(client, id).await.unwrap();
    view(client, id).await.instance
}

pub async fn view(client: &Client, id: InstanceId) -> InstanceView {
    client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: id.to_string(),
        })
        .await
        .unwrap()
}

/// Starts the account and waits until it is up or failed.
pub async fn start(client: &Client, id: InstanceId) -> Result<InstanceStatus, ApiError> {
    timeout(
        WAIT,
        client.call::<method::InstanceStart>(StartInstance {
            instance: id.to_string(),
            wait: true,
        }),
    )
    .await
    .expect("the start ends in time")
}

/// Starts the account, which then waits for its time zone.
pub async fn begin(client: &Client, id: InstanceId) {
    let status = client
        .call::<method::InstanceStart>(StartInstance {
            instance: id.to_string(),
            wait: false,
        })
        .await
        .unwrap();
    assert_eq!(status.state, held_back());
}

pub async fn stop(client: &Client, id: InstanceId) -> InstanceStatus {
    client
        .call::<method::InstanceStop>(StopInstance {
            instance: id.to_string(),
            force: false,
        })
        .await
        .unwrap()
}

pub fn held_back() -> InstanceState {
    InstanceState::Starting {
        phase: BootPhase::CheckingProxy,
    }
}

pub async fn update(client: &Client, id: InstanceId, patch: InstancePatch) -> Instance {
    client
        .call::<method::InstanceUpdate>(UpdateInstance { id, patch })
        .await
        .unwrap()
        .instance
}

pub async fn choose_timezone(client: &Client, id: InstanceId, timezone: &str) -> Instance {
    let patch = InstancePatch {
        timezone: Some(timezone.into()),
        ..InstancePatch::default()
    };
    update(client, id, patch).await
}

pub async fn rename(client: &Client, id: InstanceId, name: &str) -> Instance {
    let patch = InstancePatch {
        name: Some(name.into()),
        ..InstancePatch::default()
    };
    update(client, id, patch).await
}

pub async fn say_follows(client: &Client, id: InstanceId, follows: bool) -> Instance {
    let patch = InstancePatch {
        follow_proxy_region: Some(follows),
        ..InstancePatch::default()
    };
    update(client, id, patch).await
}

pub async fn until_running(client: &Client, id: InstanceId) -> Instance {
    eventually(|| async { view(client, id).await.status.state == InstanceState::Running }).await;
    view(client, id).await.instance
}

/// Waits until the account has `wanted`, looking into the database, so that nobody needs to be
/// connected to the daemon.
pub async fn until_saved(daemon: &TestDaemon, id: InstanceId, wanted: Environment) {
    let store = Store::open(&daemon.paths.state_db()).unwrap();
    let saved = || store.instance(id).unwrap().unwrap();
    let deadline = tokio::time::Instant::now() + WAIT;
    while saved().environment != wanted {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the account has {:?}, not {wanted:?}",
            saved().environment
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(saved().is_timezone_settled);
}

/// A shell that says the account's time zone and language. It starts the account if needed.
pub async fn shell(daemon: &TestDaemon, id: InstanceId, project: &Path) -> Session {
    let argv = ["sh", "-c", "echo $TZ $LANG"];
    attach(
        &daemon.options(),
        AttachParams {
            instance: id.to_string(),
            program: Program::Shell {
                argv: Some(argv.map(str::to_owned).into()),
            },
            cwd: project.to_str().unwrap().into(),
            tty: None,
            env: TerminalEnv::default(),
            origin: "test".into(),
            clipboard: false,
            sub_session: false,
        },
    )
    .await
    .unwrap()
}

/// Everything the session prints until it ends.
pub async fn output(session: &mut Session) -> String {
    let mut printed = Vec::new();
    timeout(WAIT, async {
        while let Some(event) = session.next_event().await {
            match event {
                SessionEvent::Stdout(bytes) => printed.extend_from_slice(&bytes),
                SessionEvent::Failed(error) => panic!("the session failed: {error:?}"),
                _ => {}
            }
        }
    })
    .await
    .expect("the session ends in time");
    String::from_utf8(printed).unwrap()
}

/// One account as the events tell it: its states, each with the time zone and language the
/// account had by then.
pub struct Story {
    events: EventStream,
    id: InstanceId,
    environment: Environment,
}

pub type Scene = (InstanceState, Environment);

impl Story {
    /// Takes the client's events.
    pub async fn of(client: &Client, account: &Instance) -> Self {
        Self {
            events: client.subscribe(None).await.unwrap(),
            id: account.id,
            environment: account.environment.clone(),
        }
    }

    /// What happens until the account is up or failed, that included.
    pub async fn of_the_start(&mut self) -> Vec<Scene> {
        let mut scenes = Vec::new();
        timeout(WAIT, async {
            loop {
                let event = self.events.next_event().await;
                match event.expect("the event stream stays open") {
                    Event::Snapshot(snapshot) => {
                        let mut accounts = snapshot.instances.into_iter();
                        if let Some(found) = accounts.find(|view| view.instance.id == self.id) {
                            self.environment = found.instance.environment;
                        }
                    }
                    Event::InstanceChanged(changed) if changed.instance.id == self.id => {
                        self.environment = changed.instance.environment;
                    }
                    Event::InstanceStatus(changed) if changed.instance == self.id => {
                        let state = changed.status.state;
                        let is_over =
                            matches!(state, InstanceState::Running | InstanceState::Failed { .. });
                        scenes.push((state, self.environment.clone()));
                        if is_over {
                            return;
                        }
                    }
                    _ => {}
                }
            }
        })
        .await
        .expect("the start ends in time");
        scenes
    }
}

/// Whether the account was let up: its Linux starts, or runs.
pub fn is_let_up((state, _): &Scene) -> bool {
    match state {
        InstanceState::Starting { phase } => !matches!(
            phase,
            BootPhase::WaitingForDownload | BootPhase::CheckingProxy
        ),
        state => *state == InstanceState::Running,
    }
}
