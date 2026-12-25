#[path = "creator_assets.rs"]
mod assets;

use std::num::NonZeroU16;
use std::panic::AssertUnwindSafe;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_client::{Client, ConnectOptions};
use cm_daemon::{Endpoints, LogFeed, Options, RuntimeChoice, ShortcutOptions, Timing};
use cm_instance::ExitIpService;
use cm_instance::testing::{MockSocks, SocksReply};
use cm_model::{
    Environment, Host, InstanceId, InstanceName, Locale, Profile, Proxy, ProxyId, ProxyName,
    Resources, Timezone,
};
use cm_platform::{MemoryStore, Paths};
use cm_proto::{
    AddFolder, ClientKind, InstanceState, InstanceTarget, Program, SetupState, StartInstance,
    method,
};
use cm_store::{NewInstanceRecord, Region, RegionFollow, Store};
use futures::FutureExt;
use jiff::Timestamp;
use serde_json::{Value, json};
use tokio::io::AsyncReadExt;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use url::Url;

use super::support::{ARM_SHA, Config, Result, Stream, WAIT, save, sha};
use assets::{Seed, private};

const INSTALL: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../cm-instance/tests/fixtures/image_public_cli.py"
));

fn phase(root: &Path, report: &mut Value, value: &str) -> Result<()> {
    report["phase"] = value.into();
    save(&root.join("creator-receipt.json"), report)?;
    println!("image_fixture_phase={value}");
    Ok(())
}

struct OwnedDaemon {
    shutdown: CancellationToken,
    task: Option<JoinHandle<std::result::Result<(), cm_daemon::DaemonError>>>,
}

impl Drop for OwnedDaemon {
    fn drop(&mut self) {
        self.shutdown.cancel();
    }
}

impl OwnedDaemon {
    async fn start(seed: &Seed, paths: &Paths) -> Result<Self> {
        let home = seed.fixture_root.join("host-home");
        private(&home)?;
        let lock = cm_daemon::acquire_lock(paths)
            .map_err(|_| "private daemon lock failed")?
            .ok_or("another daemon owns the private fixture")?;
        let shutdown = CancellationToken::new();
        let exit_ip = ExitIpService {
            claude_url: Url::parse("http://198.51.100.200/trace")
                .map_err(|_| "invalid fixed trace URL")?,
            trace_url: Url::parse("http://trace.cm-image.invalid/trace")
                .map_err(|_| "invalid fixed trace URL")?,
            fallback_url: Url::parse("http://trace.cm-image.invalid/fallback")
                .map_err(|_| "invalid fixed trace URL")?,
            second_fallback_url: Url::parse("http://trace.cm-image.invalid/fallback2")
                .map_err(|_| "invalid fixed trace URL")?,
        };
        let geolocation = cm_instance::GeolocationService::with_endpoints(
            Url::parse("http://geo.cm-image.invalid/search")
                .map_err(|_| "invalid fixed metadata URL")?,
            Url::parse("http://geo.cm-image.invalid/ip/")
                .map_err(|_| "invalid fixed metadata URL")?,
        )
        .map_err(|_| "invalid fixed metadata endpoints")?
        .with_exit_ip_service(exit_ip.clone());
        if std::env::var_os("CM_VMHELPER").as_deref() != Some(seed.helper.as_os_str()) {
            return Err("creator requires its reviewed private helper override".into());
        }
        let task = tokio::spawn(cm_daemon::serve(
            Options {
                paths: paths.clone(),
                runtime: RuntimeChoice::Virtualization,
                secrets: Arc::new(MemoryStore::new()),
                home: home.clone(),
                timing: Timing {
                    stop_timeout: Duration::from_secs(30),
                    ..Timing::default()
                },
                shortcuts: ShortcutOptions {
                    home,
                    shell: Some("/bin/zsh".into()),
                    program: None,
                    ssh: None,
                },
                endpoints: Endpoints {
                    exit_ip,
                    geolocation,
                    ..Endpoints::unchecked()
                },
                open_app: Arc::new(|_, _| Ok(())),
            },
            lock,
            LogFeed::new(),
            shutdown.clone(),
        ));
        Ok(Self {
            shutdown,
            task: Some(task),
        })
    }

    async fn stop(mut self) -> Result<()> {
        self.shutdown.cancel();
        let mut task = self.task.take().ok_or("private daemon task is missing")?;
        match tokio::time::timeout(Duration::from_secs(90), &mut task).await {
            Ok(result) => result
                .map_err(|_| "private daemon task failed")?
                .map_err(|_| "private daemon shutdown failed".into()),
            Err(_) => {
                task.abort();
                let _ = task.await;
                Err("private daemon exceeded its shutdown deadline".into())
            }
        }
    }
}

fn account(paths: &Paths, socks: &MockSocks, nonce: &str) -> Result<InstanceId> {
    let now = Timestamp::now();
    let mut store = Store::open(&paths.state_db()).map_err(|_| "private store cannot be opened")?;
    let proxy = Proxy {
        id: ProxyId::generate(),
        name: ProxyName::parse("Owned refusing image proxy").map_err(|_| "invalid fixture name")?,
        host: Host::parse("127.0.0.1").map_err(|_| "invalid fixture proxy")?,
        port: NonZeroU16::new(socks.address().port()).ok_or("invalid fixture port")?,
        has_credentials: false,
        protocol: cm_model::ProxyProtocol::Socks5,
        detail: None,
        front_id: None,
        created_at: now,
        updated_at: now,
    };
    store
        .create_proxy(&proxy)
        .map_err(|_| "private proxy cannot be created")?;
    let mut preferences = store
        .load_preferences()
        .map_err(|_| "private preferences failed")?;
    preferences.idle_stop_minutes = 0;
    store
        .save_preferences(&preferences)
        .map_err(|_| "private preferences cannot be saved")?;
    let instance = store
        .create_instance(NewInstanceRecord {
            id: InstanceId::generate(),
            name: InstanceName::parse(&format!("Owned image fixture {}", &nonce[..8]))
                .map_err(|_| "invalid fixture name")?,
            color: None,
            proxy_id: Some(proxy.id),
            environment: Environment {
                timezone: Timezone::utc(),
                locale: Locale::parse(Locale::DEFAULT).map_err(|_| "invalid fixture locale")?,
            },
            resources: Resources {
                cpus: 2,
                memory_mib: 2048,
                disk_gib: 16,
            },
            hardware: cm_model::HardwareProfile::default(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            disk_location: None,
            has_claude: true,
            has_codex: false,
            created_at: now,
        })
        .map_err(|_| "private account cannot be created")?;
    // Its proxy refuses everything, so where that exits could never be found out.
    let own_choice = Region {
        follow: RegionFollow::Own,
        ..Region::default()
    };
    store
        .update_with_region(&instance, &own_choice)
        .map_err(|_| "private account cannot keep its time zone")?;
    Ok(instance.id)
}

async fn client(paths: &Paths) -> Result<Client> {
    let options = ConnectOptions::existing(ClientKind::Cli, paths.socket());
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        if let Ok(client) = Client::connect(&options).await {
            let system = client
                .call::<method::SystemStatus>(())
                .await
                .map_err(|error| error.code.to_string())?;
            if system.pid != std::process::id()
                || system.profile != Profile::Dev
                || system.runtime != cm_proto::RuntimeKind::Real
                || super::support::canonical(Path::new(&system.data_dir))?
                    != super::support::canonical(paths.data_dir())?
            {
                return Err(
                    "refusing a daemon outside this creator process and private data root".into(),
                );
            }
            return Ok(client);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("private daemon did not start".into());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

async fn install_cli(config: &Config, source: &Path) -> Result<Value> {
    let mut stream = Stream::open(
        config,
        Program::Shell {
            argv: Some(vec![
                "python3".into(),
                "-B".into(),
                "-c".into(),
                INSTALL.into(),
            ]),
        },
        false,
    )
    .await?;
    let deadline = tokio::time::Instant::now() + WAIT;
    while !stream.ready {
        if stream.next(deadline).await?.is_none() {
            return Err("public CLI bootstrap session ended early".into());
        }
    }
    stream
        .input(
            format!(
                "{{\"nonce\":\"{}\",\"size\":328459544,\"sha256\":\"{ARM_SHA}\"}}\n",
                config.nonce
            )
            .as_bytes(),
        )
        .await?;
    let mut file = tokio::fs::File::open(source)
        .await
        .map_err(|_| "public CLI source cannot be opened")?;
    let transfer = async {
        let mut buffer = vec![0; 64 * 1024];
        loop {
            let count = file
                .read(&mut buffer)
                .await
                .map_err(|_| "public CLI source cannot be read")?;
            if count == 0 {
                break;
            }
            stream
                .control
                .send_input(Bytes::copy_from_slice(&buffer[..count]))
                .await
                .map_err(|error| error.code.to_string())?;
        }
        stream
            .control
            .eof()
            .await
            .map_err(|error| error.code.to_string())?;
        stream.finish().await?;
        serde_json::from_slice(&stream.output)
            .map_err(|_| "public CLI bootstrap returned invalid metadata".into())
    };
    tokio::time::timeout(Duration::from_secs(180), transfer)
        .await
        .map_err(|_| "public CLI transfer timed out")?
}

async fn finish_provision(config: &Config) -> Result<()> {
    let mut version = Stream::open(
        config,
        Program::Claude {
            args: vec!["--bare".into(), "--version".into()],
        },
        false,
    )
    .await?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(180);
    while version.next(deadline).await?.is_some() {}
    if version.exited != Some(cm_proto::ExitStatus::Code(0))
        || !String::from_utf8_lossy(&version.output).contains("2.1.316")
    {
        return Err("normal provisioning did not verify the pinned CLI".into());
    }
    Ok(())
}

async fn idle_ready(client: &Client, instance: InstanceId) -> Result<()> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let view = client
            .call::<method::InstanceGet>(InstanceTarget {
                instance: instance.to_string(),
            })
            .await
            .map_err(|error| error.code.to_string())?;
        if view.status.state == InstanceState::Running
            && view.status.setup == Some(SetupState::Done)
            && view.status.sessions == 0
        {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("private VM did not reach provisioned idle-ready state".into());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

pub async fn run() -> Result<()> {
    run_with(None).await
}

pub(super) async fn run_with(expected: Option<super::cli::Clipboard>) -> Result<()> {
    let mut seed = assets::read_seed()?;
    if expected.is_some() {
        super::cli::check_program(
            seed.host_cli
                .as_deref()
                .ok_or("host CLI path is required")?,
            seed.host_cli_sha256
                .as_deref()
                .ok_or("host CLI hash is required")?,
        )?;
    }
    let checking = seed.clone();
    let verified = tokio::task::spawn_blocking(move || assets::verify_assets(&checking))
        .await
        .map_err(|_| "asset verification worker failed")??;
    private(&seed.fixture_root)?;
    assets::copy_helper(&mut seed)?;
    let paths = Paths::with_root(Profile::Dev, seed.fixture_root.join("data"));
    paths
        .create_all()
        .map_err(|_| "private data paths cannot be created")?;
    let mut report = json!({"passed": false, "runtimePlatform": "macos-vz-linux-arm64", "verifiedAssets": verified,
        "freshPrivateVmOnly": true, "hostSystemChanges": false, "externalModel": false,
        "publicBootstrapSourceSha256": sha(INSTALL.as_bytes())});
    let setup = async {
        phase(&seed.fixture_root, &mut report, "clone_public_base")?;
        let copying = seed.clone();
        let destination = paths.clone();
        report["base"] = tokio::task::spawn_blocking(move || assets::clone_base(&copying, &destination))
            .await.map_err(|_| "base clone worker failed")??;
        let project = seed.fixture_root.join("project"); private(&project)?;
        save(&seed.fixture_root.join("fixture.json"), &json!({"nonce": seed.nonce, "scope": "isolated-cm-image-real-vm"}))?;
        let socks = MockSocks::start().await;
        socks.reply("8.8.8.8", 53, SocksReply::Echo);
        socks.reply("trace.cm-image.invalid", 80, SocksReply::Http("ip=198.18.0.1\nloc=ZZ\n".into()));
        socks.reply("geo.cm-image.invalid", 80, SocksReply::Http(r#"{"success":true,"ip":"198.18.0.1","latitude":0,"longitude":0,"country":"Fixture","country_code":"ZZ","timezone":{"id":"Etc/UTC"}}"#.into()));
        let instance = account(&paths, &socks, &seed.nonce)?;
        let mut config = Config { fixture_root: seed.fixture_root.clone(), nonce: seed.nonce.clone(), daemon_data_dir: paths.data_dir().to_owned(),
            instance, project, cli_path: String::new(), cli_sha256: ARM_SHA.into(), runtime_platform: "macos-vz-linux-arm64".into() };
        let daemon = OwnedDaemon::start(&seed, &paths).await?;
        let test = AssertUnwindSafe(async {
            phase(&seed.fixture_root, &mut report, "start_private_vm")?;
            let client = client(&paths).await?;
            client.call::<method::FolderAdd>(AddFolder { path: config.project.to_string_lossy().into_owned(), instances: vec![instance.to_string()], replace: false }).await.map_err(|error| error.code.to_string())?;
            client.call::<method::InstanceStart>(StartInstance { instance: instance.to_string(), wait: true }).await.map_err(|error| error.code.to_string())?;
            phase(&seed.fixture_root, &mut report, "install_public_cli")?;
            report["publicCliBootstrap"] = install_cli(&config, &seed.public_cli).await?;
            config.cli_path = report["publicCliBootstrap"]["binary"].as_str().ok_or("public CLI path is missing")?.into();
            phase(&seed.fixture_root, &mut report, "normal_provision")?;
            if let Err(error) = finish_provision(&config).await {
                if let Ok(view) = client.call::<method::InstanceGet>(InstanceTarget {
                    instance: instance.to_string(),
                }).await {
                    report["failedSetup"] = serde_json::to_value(view.status.setup)
                        .map_err(|_| "private setup diagnostic could not be encoded")?;
                }
                return Err(error);
            }
            idle_ready(&client, instance).await?;
            report["normalProvisionDone"] = true.into();
            assets::write_connection(&config)?;
            println!("image_fixture_private_vm_ready=true");
            phase(&seed.fixture_root, &mut report, "real_image_acceptance")?;
            if let Some(expected) = &expected {
                super::cli::run(config,
                    seed.host_cli.as_deref().ok_or("host CLI path is required")?,
                    seed.host_cli_sha256.as_deref().ok_or("host CLI hash is required")?,
                    expected).await
            } else {
                super::acceptance(config).await
            }
        }).catch_unwind().await.unwrap_or_else(|_| Err("private VM acceptance panicked".into()));
        if test.is_err() { report["failedPhase"] = report["phase"].clone(); }
        let _ = phase(&seed.fixture_root, &mut report, "stop_owned_vm");
        let stopped = daemon.stop().await;
        report["ownedDaemonAndVmStopped"] = stopped.is_ok().into();
        report["proxyConnects"] = json!(socks.connects().iter().map(|connection| json!({"host": connection.host, "port": connection.port})).collect::<Vec<_>>());
        test?;
        stopped
    }.await;
    report["passed"] = setup.is_ok().into();
    if let Err(error) = &setup {
        report["failure"] = error.clone().into();
    }
    save(&seed.fixture_root.join("creator-receipt.json"), &report)?;
    setup
}
