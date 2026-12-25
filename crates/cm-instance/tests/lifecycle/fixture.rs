//! A runtime wired to the fake hypervisor, a tiny fake base image and
//! private folders under the target directory.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cm_instance::testing::{FakeHypervisor, FakeVm, fake_image};
use cm_instance::{
    DataPaths, Deps, HostAccount, InstanceEvent, InstanceRuntime, InstanceSpec, InstanceState,
    ProxyConfig, Resources, SessionCommand, SessionEvent, SessionHandle, SessionRequest,
    SessionSharing,
};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::broadcast;
use uuid::Uuid;

pub const WAIT: Duration = Duration::from_secs(20);

pub struct Fixture {
    pub runtime: InstanceRuntime,
    pub hypervisor: Arc<FakeHypervisor>,
    pub events: broadcast::Receiver<InstanceEvent>,
    pub root: PathBuf,
    _dir: Option<TempDir>,
}

impl Fixture {
    pub fn new() -> Self {
        Self::with(|_| {})
    }

    /// Folders live under the target directory, so nothing of the user's is touched.
    pub fn with(configure: impl FnOnce(&mut InstanceSpec)) -> Self {
        Self::build(configure, false)
    }

    /// With stand-ins for the Debian packages that ship with the app.
    pub fn with_bundled_packages() -> Self {
        Self::build(|_| {}, true)
    }

    fn build(configure: impl FnOnce(&mut InstanceSpec), has_packages: bool) -> Self {
        let dir = tempfile::Builder::new()
            .prefix("lifecycle-")
            .tempdir_in(env!("CARGO_TARGET_TMPDIR"))
            .unwrap();
        // The folder rules need a real, canonical home.
        let root = std::fs::canonicalize(dir.path()).unwrap();
        std::fs::create_dir(root.join("home")).unwrap();
        Self {
            _dir: Some(dir),
            ..Self::on(&root, configure, has_packages)
        }
    }

    /// Another daemon's, on the data folder of one that is there.
    pub fn on(root: &Path, configure: impl FnOnce(&mut InstanceSpec), has_packages: bool) -> Self {
        let root = root.to_owned();
        let home = root.join("home");
        let images = Arc::new(fake_image(
            &root.join("components/linux"),
            &root.join("downloads"),
        ));
        let hypervisor = Arc::new(FakeHypervisor::default());
        let mut spec = InstanceSpec {
            hardware: cm_model::HardwareProfile::default(),
            id: Uuid::new_v4(),
            resources: Resources {
                cpus: 2,
                memory_mib: 2048,
                disk_bytes: 4 << 20,
            },
            locale: "C.UTF-8".into(),
            timezone: "UTC".into(),
            // Refuses every connection; tests that need a working proxy start one.
            proxy: Some(proxy_at(refusing_socks())),
            lan_access: false,
            build_place: Default::default(),
            has_claude: true,
            has_codex: false,
            claude_version: None,
            guest_browser: false,
            projects: Vec::new(),
            session_sharing: SessionSharing::Off,
            idle_minutes: 0,
            protected_paths: Vec::new(),
            disk_roots: Vec::new(),
            disk_location: None,
        };
        configure(&mut spec);
        let deps = Deps {
            hypervisor: Arc::clone(&hypervisor) as _,
            images,
            paths: DataPaths {
                instances: root.join("instances"),
                conversations: root.join("conversations"),
                mac_conversations: root.join("mac-home/.claude/projects"),
            },
            account: HostAccount {
                name: "tester".into(),
                uid: 501,
                gid: 20,
                home,
            },
            clock: None,
            packages: has_packages.then(|| {
                let packages = root.join("linux-packages");
                std::fs::create_dir(&packages).unwrap();
                cm_instance::testing::offline_packages(&packages)
            }),
        };
        let runtime = InstanceRuntime::new(spec, deps);
        let events = runtime.events();
        Self {
            runtime,
            hypervisor,
            events,
            root,
            _dir: None,
        }
    }

    pub async fn created(self) -> Self {
        self.runtime.create().await.unwrap();
        self
    }

    pub async fn ready(self) -> Self {
        let fixture = self.created().await;
        fixture.runtime.ensure_ready().await.unwrap();
        fixture
    }

    pub async fn wait_for(&self, predicate: impl Fn(&InstanceState) -> bool) -> InstanceState {
        self.wait_for_within(WAIT, predicate).await
    }

    pub async fn wait_for_within(
        &self,
        limit: Duration,
        predicate: impl Fn(&InstanceState) -> bool,
    ) -> InstanceState {
        let mut state = self.runtime.state();
        let reached = tokio::time::timeout(limit, state.wait_for(predicate))
            .await
            .expect("the state was reached in time")
            .expect("the runtime is alive");
        reached.clone()
    }

    pub fn state(&self) -> InstanceState {
        self.runtime.state().borrow().clone()
    }

    /// The first VM, after its Linux had the time to show its host key more than once.
    pub async fn first_vm_after_some_tries(&self) -> Arc<FakeVm> {
        let launched = async {
            while self.hypervisor.launches() == 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(WAIT, launched)
            .await
            .expect("a VM was launched in time");
        tokio::time::sleep(Duration::from_secs(1)).await;
        self.hypervisor.last_vm()
    }

    /// The Linux user's home, as the account record keeps it.
    pub fn guest_home(&self) -> String {
        let record: serde_json::Value = serde_json::from_slice(
            &std::fs::read(self.instance_dir().join("instance.json")).unwrap(),
        )
        .unwrap();
        record["guest_user"]["home"].as_str().unwrap().to_owned()
    }

    pub fn instance_dir(&self) -> PathBuf {
        self.root
            .join("instances")
            .join(self.runtime.id().to_string())
    }

    /// Everything published so far.
    pub fn drain_events(&mut self) -> Vec<InstanceEvent> {
        let mut events = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            events.push(event);
        }
        events
    }

    pub async fn session(&self, command: SessionCommand, is_terminal: bool) -> SessionHandle {
        self.runtime
            .open_session(SessionRequest {
                cwd: "/home/tester/project".into(),
                command,
                pty: is_terminal.then(|| cm_instance::Pty {
                    term: "xterm-256color".into(),
                    cols: 80,
                    rows: 24,
                }),
                env: Vec::new(),
                is_task: false,
            })
            .await
            .unwrap()
    }

    /// A session at work on a task until it exits (`SessionRequest::is_task`), as a headless
    /// Claude Code run is.
    pub async fn task(&self, command: SessionCommand) -> SessionHandle {
        self.runtime
            .open_session(SessionRequest {
                cwd: "/home/tester/project".into(),
                command,
                pty: None,
                env: Vec::new(),
                is_task: true,
            })
            .await
            .unwrap()
    }
}

/// A project as the daemon would pass it: canonical path and identity.
pub fn project(path: &std::path::Path, read_only: bool) -> cm_instance::Project {
    cm_instance::Project {
        path: path.to_owned(),
        read_only,
        identity: cm_instance::FolderIdentity::of(path).unwrap(),
    }
}

/// Output, login links and the exit status of a whole session.
pub async fn collect(
    mut session: SessionHandle,
) -> (Vec<u8>, Vec<url::Url>, cm_instance::ExitStatus) {
    let (mut output, mut urls) = (Vec::new(), Vec::new());
    loop {
        match tokio::time::timeout(WAIT, session.recv()).await.unwrap() {
            Some(SessionEvent::Stdout(bytes) | SessionEvent::Stderr(bytes)) => {
                output.extend_from_slice(&bytes)
            }
            Some(SessionEvent::OpenUrl(url)) => urls.push(url),
            Some(SessionEvent::Clipboard(write)) => output.extend_from_slice(&write.raw),
            Some(SessionEvent::Exit(status)) => return (output, urls, status),
            Some(SessionEvent::Eof) => {}
            None => panic!("session ended without an exit status"),
        }
    }
}

/// Proxy settings for a SOCKS5 proxy on 127.0.0.1 without credentials.
pub fn proxy_at(address: SocketAddr) -> ProxyConfig {
    ProxyConfig {
        host: address.ip().to_string(),
        port: address.port(),
        auth: None,
    }
}

/// A port of this test process on 127.0.0.1 that closes every connection at once, so nothing
/// outside the test can receive what is sent to the proxy.
pub fn refusing_socks() -> SocketAddr {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let listener = tokio::net::TcpListener::from_std(listener).unwrap();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            drop(stream);
        }
    });
    address
}

/// A SOCKS5 proxy on 127.0.0.1 that accepts every CONNECT and then idles.
pub async fn accepting_socks() -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut greeting = [0u8; 2];
                stream.read_exact(&mut greeting).await?;
                let mut methods = vec![0u8; usize::from(greeting[1])];
                stream.read_exact(&mut methods).await?;
                stream.write_all(&[5, 0]).await?;
                let mut request = [0u8; 10];
                stream.read_exact(&mut request).await?;
                stream.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
                let mut sink = Vec::new();
                stream.read_to_end(&mut sink).await?;
                Ok::<_, std::io::Error>(())
            });
        }
    });
    address
}
