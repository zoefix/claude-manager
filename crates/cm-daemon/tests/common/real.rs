//! A daemon whose accounts are real account runtimes on cm-instance's fake hypervisor: an
//! in-process SSH guest, a tiny installed base image, and a SOCKS5 proxy on 127.0.0.1. Nothing
//! runs a VM or leaves the Mac, and the user's own home folder is never used.

use std::sync::Arc;
use std::time::Duration;

use cm_client::Client;
use cm_daemon::{Endpoints, Options, RuntimeChoice, Timing};
use cm_instance::ExitIpService;
use cm_instance::testing::{FakeHypervisor, FakeVm, MockSocks, SocksReply, fake_image};
use cm_model::{
    Environment, HardwareArch, HardwareProfile, Instance, InstanceId, InstanceName, Locale,
    ProxyId, Resources, Timezone,
};
use cm_platform::Paths;
use cm_proto::method;
use cm_proto::{InstancePatch, NewProxy, PreferencesPatch, UpdateInstance};
use cm_store::{DiskLocationRecord, NewInstanceRecord, Region, RegionFollow, Store};
use tempfile::TempDir;
use url::Url;

use super::{TestDaemon, WAIT, test_shortcuts};

/// Where proxy checks look up the exit address; the mock proxy answers for it.
pub const TRACE_HOST: &str = "trace.cm-test.invalid";
/// Stands for Claude's own site, which a proxy gets the address of.
pub const CLAUDE_HOST: &str = "198.51.100.200";

pub struct RealDaemon {
    pub daemon: TestDaemon,
    pub hypervisor: Arc<FakeHypervisor>,
    /// The proxy every account uses. It accepts the startup probe.
    pub socks: MockSocks,
    /// Stands in for the Mac home: conversations shared "with the Mac" land here.
    pub home: TempDir,
}

pub fn real_timing() -> Timing {
    Timing {
        fake_step: Duration::from_millis(20),
        idle_unit: Duration::from_millis(100),
        stop_timeout: Duration::from_secs(5),
        backup_work_factor: 10,
        folder_recheck: Duration::from_millis(200),
        region: Default::default(),
    }
}

/// The account's time zone becomes its owner's choice, as `instance.create` makes one that names
/// it: the account starts without finding out where its proxy exits.
pub fn own_choice(store: &mut Store, account: &Instance) -> Instance {
    let region = Region {
        follow: RegionFollow::Own,
        ..Region::default()
    };
    store.update_with_region(account, &region).unwrap()
}

impl RealDaemon {
    pub async fn start() -> Self {
        Self::start_with(true).await
    }

    /// With `has_image`, the Linux base image is installed before the daemon starts.
    pub async fn start_with(has_image: bool) -> Self {
        Self::start_with_endpoints(
            has_image,
            Endpoints {
                exit_ip: exit_ip_service(),
                ..Endpoints::unchecked()
            },
        )
        .await
    }

    pub async fn start_with_endpoints(has_image: bool, endpoints: Endpoints) -> Self {
        Self::launch(has_image, endpoints, |_, _| {}).await
    }

    /// A daemon with one account, `name`, behind a hidden proxy whose secret is `secret`
    /// (`{"host", "port", "username"?, "password"?}`), as an imported copy leaves it.
    pub async fn start_with_hidden_proxy(name: &str, secret: &str) -> (Self, Instance) {
        let name = name.to_owned();
        let secret = secret.to_owned();
        let (created, accounts) = std::sync::mpsc::channel();
        let endpoints = Endpoints {
            exit_ip: exit_ip_service(),
            ..Endpoints::unchecked()
        };
        let daemon = Self::launch(true, endpoints, move |paths, secrets| {
            let mut store = Store::open(&paths.state_db()).unwrap();
            let (host, port) = cm_store::hidden_proxy_address();
            let id = cm_model::ProxyId::generate();
            store
                .create_proxy(&cm_model::Proxy {
                    id,
                    name: cm_model::ProxyName::parse(&format!("managed-{}", id.as_uuid().simple()))
                        .unwrap(),
                    host,
                    port,
                    has_credentials: secret.contains("username"),
                    protocol: cm_model::ProxyProtocol::Socks5,
                    detail: None,
                    front_id: None,
                    created_at: jiff::Timestamp::now(),
                    updated_at: jiff::Timestamp::now(),
                })
                .unwrap();
            let account = store
                .create_instance(NewInstanceRecord {
                    id: InstanceId::generate(),
                    name: InstanceName::parse(&name).unwrap(),
                    color: None,
                    proxy_id: Some(id),
                    environment: Environment {
                        timezone: Timezone::utc(),
                        locale: Locale::parse(Locale::DEFAULT).unwrap(),
                    },
                    resources: Resources::DEFAULT,
                    hardware: HardwareProfile::generate(HardwareArch::host(), [0x40; 32], &[])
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
            let account = own_choice(&mut store, &account);
            let records = cm_store::RestoreRecords {
                proxies: Vec::new(),
                instances: Vec::new(),
                folders: Vec::new(),
                port_forwards: Vec::new(),
                next_slot: store.next_slot().unwrap(),
                preferences: store.load_preferences().unwrap(),
                restored_at: jiff::Timestamp::now(),
            };
            let mut staged = store.stage_restore(&records).unwrap();
            staged.hide_proxy(id).unwrap();
            staged.commit().unwrap();
            secrets.set_hidden_proxy(id, secret.as_bytes()).unwrap();
            created.send(account).unwrap();
        })
        .await;
        let account = accounts.try_recv().unwrap();
        (daemon, account)
    }

    /// A daemon that already has accounts named `names`, from slot 1 on, without a proxy.
    ///
    /// Their machine profile is of the kind accounts had before each got a disk identity of
    /// its own. An account made through `instance.create` gets the newer kind, whose first
    /// start launches one more VM, the disk initializer's, before the account's.
    pub async fn start_with_accounts(names: &[&str]) -> (Self, Vec<Instance>) {
        let endpoints = Endpoints {
            exit_ip: exit_ip_service(),
            ..Endpoints::unchecked()
        };
        Self::start_with_accounts_and(names, endpoints).await
    }

    /// [`Self::start_with_accounts`] with other endpoints, such as an account server.
    pub async fn start_with_accounts_and(
        names: &[&str],
        endpoints: Endpoints,
    ) -> (Self, Vec<Instance>) {
        Self::start_with_disks_in(None, names, endpoints).await
    }

    /// [`Self::start_with_accounts_and`], with the accounts' disks in `location`, where those of
    /// new accounts go too.
    pub async fn start_with_disks_in(
        location: Option<DiskLocationRecord>,
        names: &[&str],
        endpoints: Endpoints,
    ) -> (Self, Vec<Instance>) {
        let accounts = names.iter().map(|name| ((*name).to_owned(), false));
        Self::start_with_kinds_in(location, accounts.collect(), endpoints).await
    }

    /// One account, `name`, that has Codex beside Claude, with the mock proxy and a client.
    pub async fn with_ready_codex_account(name: &str) -> (Self, Client, InstanceId) {
        let endpoints = Endpoints {
            exit_ip: exit_ip_service(),
            ..Endpoints::unchecked()
        };
        let accounts = vec![(name.to_owned(), true)];
        let (daemon, accounts) = Self::start_with_kinds_in(None, accounts, endpoints).await;
        let (client, ids) = daemon.made_ready(accounts).await;
        (daemon, client, ids[0])
    }

    /// `accounts` are names, each with whether it has Codex beside Claude.
    async fn start_with_kinds_in(
        location: Option<DiskLocationRecord>,
        accounts: Vec<(String, bool)>,
        endpoints: Endpoints,
    ) -> (Self, Vec<Instance>) {
        let kinds = accounts;
        let (created, accounts) = std::sync::mpsc::channel();
        let daemon = Self::launch(true, endpoints, move |paths, _| {
            let mut store = Store::open(&paths.state_db()).unwrap();
            let disk_location = location.as_ref().map(|location| location.id);
            if let Some(location) = &location {
                store.add_disk_location(location).unwrap();
                let mut preferences = store.load_preferences().unwrap();
                preferences.new_account_disk_location = disk_location;
                store.save_preferences(&preferences).unwrap();
            }
            for (index, (name, has_codex)) in kinds.iter().enumerate() {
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
                        disk_location,
                        has_claude: true,
                        has_codex: *has_codex,
                        created_at: jiff::Timestamp::now(),
                    })
                    .unwrap();
                created.send(own_choice(&mut store, &account)).unwrap();
            }
        })
        .await;
        (daemon, accounts.try_iter().collect())
    }

    /// [`Self::start_with_accounts`], each account given the mock proxy so that it can start,
    /// and a client. Returns the accounts' ids in the order of `names`.
    pub async fn with_ready_accounts(names: &[&str]) -> (Self, Client, Vec<InstanceId>) {
        let endpoints = Endpoints {
            exit_ip: exit_ip_service(),
            ..Endpoints::unchecked()
        };
        Self::with_ready_accounts_and(names, endpoints).await
    }

    /// [`Self::with_ready_accounts`] with other endpoints, such as an account server.
    pub async fn with_ready_accounts_and(
        names: &[&str],
        endpoints: Endpoints,
    ) -> (Self, Client, Vec<InstanceId>) {
        let (daemon, accounts) = Self::start_with_accounts_and(names, endpoints).await;
        let (client, ids) = daemon.made_ready(accounts).await;
        (daemon, client, ids)
    }

    /// Gives `accounts` the mock proxy so that they can start; their ids in the same order.
    pub async fn made_ready(&self, accounts: Vec<Instance>) -> (Client, Vec<InstanceId>) {
        let client = self.client().await;
        let proxy = self.proxy(&client, "Proxy").await;
        let mut ids = Vec::with_capacity(accounts.len());
        for account in accounts {
            client
                .call::<method::InstanceUpdate>(UpdateInstance {
                    id: account.id,
                    patch: InstancePatch {
                        proxy_id: Some(proxy),
                        ..InstancePatch::default()
                    },
                })
                .await
                .unwrap();
            ids.push(account.id);
        }
        (client, ids)
    }

    /// One account, `name`, held to `claude_version`, with the mock proxy and a client. Its
    /// machine profile is the fixture one, which starts without the disk initializer.
    pub async fn with_ready_fixture_account(
        name: &str,
        claude_version: Option<cm_model::ClaudeVersion>,
    ) -> (Self, Client, InstanceId) {
        let name = name.to_owned();
        let (created, accounts) = std::sync::mpsc::channel();
        let endpoints = Endpoints {
            exit_ip: exit_ip_service(),
            ..Endpoints::unchecked()
        };
        let daemon = Self::launch(true, endpoints, move |paths, _| {
            let mut store = Store::open(&paths.state_db()).unwrap();
            let account = store
                .create_instance(NewInstanceRecord {
                    id: InstanceId::generate(),
                    name: InstanceName::parse(&name).unwrap(),
                    color: None,
                    proxy_id: None,
                    environment: Environment {
                        timezone: Timezone::utc(),
                        locale: Locale::parse(Locale::DEFAULT).unwrap(),
                    },
                    resources: Resources::DEFAULT,
                    hardware: HardwareProfile::default(),
                    share_sessions: false,
                    sync_host_sessions: false,
                    claude_version,
                    disk_location: None,
                    has_claude: true,
                    has_codex: false,
                    created_at: jiff::Timestamp::now(),
                })
                .unwrap();
            own_choice(&mut store, &account);
            created.send(account.id).unwrap();
        })
        .await;
        let id = accounts.try_recv().unwrap();
        let client = daemon.client().await;
        let proxy = daemon.proxy(&client, "Proxy").await;
        client
            .call::<method::InstanceUpdate>(UpdateInstance {
                id,
                patch: InstancePatch {
                    proxy_id: Some(proxy),
                    ..InstancePatch::default()
                },
            })
            .await
            .unwrap();
        (daemon, client, id)
    }

    async fn launch(
        has_image: bool,
        endpoints: Endpoints,
        prepare: impl FnOnce(&Paths, &dyn cm_platform::SecretStore) + Send + 'static,
    ) -> Self {
        let hypervisor = Arc::new(FakeHypervisor::default());
        let socks = MockSocks::start().await;
        // The startup probe asks the first DNS resolver through the proxy.
        socks.reply("8.8.8.8", 53, SocksReply::Echo);
        let home = tempfile::Builder::new().prefix("home").tempdir().unwrap();
        let dir = TempDir::new().unwrap();
        let shortcuts = test_shortcuts(dir.path(), "/bin/zsh");
        let runtime = RuntimeChoice::Hypervisor(Arc::clone(&hypervisor) as _);
        let mac_home = home.path().to_owned();
        let daemon = TestDaemon::launch_with(dir, move |paths, secrets, open_app| {
            if has_image {
                fake_image(
                    &paths.components_dir().join("linux"),
                    &paths.downloads_dir(),
                );
            }
            prepare(paths, secrets.as_ref());
            Options {
                paths: paths.clone(),
                runtime,
                secrets,
                home: mac_home,
                timing: real_timing(),
                shortcuts,
                endpoints,
                open_app,
            }
        })
        .await;
        Self {
            daemon,
            hypervisor,
            socks,
            home,
        }
    }

    /// With the daemon's secret store wrapped by `wrap`, for tests that make it fail.
    pub async fn start_with_secrets(
        wrap: impl FnOnce(Arc<dyn cm_platform::SecretStore>) -> Arc<dyn cm_platform::SecretStore>
        + Send
        + 'static,
    ) -> Self {
        let hypervisor = Arc::new(FakeHypervisor::default());
        let socks = MockSocks::start().await;
        socks.reply("8.8.8.8", 53, SocksReply::Echo);
        let home = tempfile::Builder::new().prefix("home").tempdir().unwrap();
        let dir = TempDir::new().unwrap();
        let shortcuts = test_shortcuts(dir.path(), "/bin/zsh");
        let runtime = RuntimeChoice::Hypervisor(Arc::clone(&hypervisor) as _);
        let mac_home = home.path().to_owned();
        let daemon = TestDaemon::launch_with(dir, move |paths, secrets, open_app| {
            fake_image(
                &paths.components_dir().join("linux"),
                &paths.downloads_dir(),
            );
            Options {
                paths: paths.clone(),
                runtime,
                secrets: wrap(secrets),
                home: mac_home,
                timing: real_timing(),
                shortcuts,
                endpoints: Endpoints {
                    exit_ip: exit_ip_service(),
                    ..Endpoints::unchecked()
                },
                open_app,
            }
        })
        .await;
        Self {
            daemon,
            hypervisor,
            socks,
            home,
        }
    }

    pub async fn client(&self) -> Client {
        let client = self.daemon.client().await;
        client
            .call::<method::PrefsUpdate>(PreferencesPatch {
                idle_stop_minutes: Some(0),
                ..PreferencesPatch::default()
            })
            .await
            .unwrap();
        client
    }

    /// A proxy pointing at the mock proxy.
    pub async fn proxy(&self, client: &Client, name: &str) -> ProxyId {
        let address = self.socks.address();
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

    pub fn last_vm(&self) -> Arc<FakeVm> {
        self.hypervisor.last_vm()
    }

    /// Stops the daemon and starts it again on the same data, secrets, hypervisor and mock
    /// proxy, talking to `endpoints`.
    pub async fn restart(self, endpoints: Endpoints) -> Self {
        self.restart_after(endpoints, |_| {}).await
    }

    /// The same, after `change` was made to the data folder while no daemon runs.
    pub async fn restart_after(self, endpoints: Endpoints, change: impl FnOnce(&Paths)) -> Self {
        let Self {
            daemon,
            hypervisor,
            socks,
            home,
        } = self;
        let secrets = Arc::clone(&daemon.secrets);
        let dir = daemon.stop().await;
        let shortcuts = test_shortcuts(dir.path(), "/bin/zsh");
        let runtime = RuntimeChoice::Hypervisor(Arc::clone(&hypervisor) as _);
        let mac_home = home.path().to_owned();
        let daemon =
            TestDaemon::launch_with_secrets(dir, secrets, move |paths, secrets, open_app| {
                change(paths);
                Options {
                    paths: paths.clone(),
                    runtime,
                    secrets,
                    home: mac_home,
                    timing: real_timing(),
                    shortcuts,
                    endpoints,
                    open_app,
                }
            })
            .await;
        Self {
            daemon,
            hypervisor,
            socks,
            home,
        }
    }

    pub async fn stop(self) {
        self.daemon.stop().await;
    }
}

pub fn exit_ip_service() -> ExitIpService {
    ExitIpService {
        claude_url: Url::parse(&format!("http://{CLAUDE_HOST}/cdn-cgi/trace")).unwrap(),
        trace_url: Url::parse(&format!("http://{TRACE_HOST}/cdn-cgi/trace")).unwrap(),
        fallback_url: Url::parse("http://ip.cm-test.invalid/").unwrap(),
        second_fallback_url: Url::parse("http://ip2.cm-test.invalid/").unwrap(),
    }
}

/// Waits until `condition` holds for the fake VM, failing the test after a while.
pub async fn until(condition: impl Fn() -> bool) {
    let deadline = tokio::time::Instant::now() + WAIT;
    while !condition() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "condition not met in time"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
