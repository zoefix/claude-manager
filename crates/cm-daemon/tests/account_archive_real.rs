//! Explicitly invoked Mac acceptance of the real daemon account-archive API. Needs
//! `--features fake`, which lets the daemon run without a Claude Manager sign-in.

#![cfg(all(target_os = "macos", feature = "fake"))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::disallowed_methods)]

use std::fs::{self, File};
use std::io::Read;
use std::num::NonZeroU16;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cm_client::{Client, ConnectOptions, SessionEvent};
use cm_daemon::{Endpoints, LogFeed, Options, RuntimeChoice, ShortcutOptions, Timing};
use cm_instance::{
    DataPaths, Deps, DiskLocation, HostAccount, InstanceDir, InstanceRuntime, InstanceSpec,
    SessionCommand, SessionRequest, SessionSharing, StopMode,
};
use cm_model::{
    BackupPassword, Environment, Host, Instance, InstanceId, InstanceName, Locale, Profile, Proxy,
    ProxyId, ProxyName, Resources, Timezone,
};
use cm_platform::{MemoryStore, Paths};
use cm_proto::{
    AddFolder, ApiError, AttachParams, ClientKind, CreateAccountArchive, ExitStatus, InstanceState,
    InstanceTarget, OpenAccountArchive, Program, StartInstance, StopInstance, method,
};
use cm_store::{DiskLocationRecord, NewInstanceRecord, Region, RegionFollow, Store};
use cm_vm::image::{BaseImage, ImageCache, ImageSource};
use cm_vm::qemu::QemuHypervisor;
use jiff::Timestamp;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

type Result<T> = std::result::Result<T, String>;
/// `$CM_VMHELPER`, or the installed app's helper.
fn helper_path() -> std::path::PathBuf {
    std::env::var_os("CM_VMHELPER").map_or_else(
        || "/Applications/Claude Manager.app/Contents/MacOS/cm-vmhelper".into(),
        Into::into,
    )
}
const PASSWORD: &str = "owned archive acceptance password";

const FIXTURE: &str = r#"
import json,os,pathlib,sys
nonce,sid=sys.argv[1:]
home=pathlib.Path.home()
root=home/'cm-api-archive-fixture';root.mkdir(mode=0o700)
(root/'app.bin').write_bytes(('CM_API_APP_'+nonce).encode())
(root/'app.bin').chmod(0o640)
os.setxattr(root/'app.bin','user.cm_api_archive',b'owned-test-xattr')
os.link(root/'app.bin',root/'app-hardlink.bin')
claude=home/'.claude';claude.mkdir(mode=0o700,exist_ok=True)
project=claude/'projects'/'-cm-api-archive-fixture';project.mkdir(parents=True)
record={'type':'user','uuid':sid,'sessionId':sid,'cwd':str(root),'message':{'role':'user','content':'CM_API_HISTORY_'+nonce}}
(project/(sid+'.jsonl')).write_text(json.dumps(record)+'\n')
(project/sid).mkdir();(project/sid/'custom-title.json').write_text(json.dumps({'customTitle':'CM_API_TITLE_'+nonce}))
(claude/'history.jsonl').write_text(json.dumps({'sessionId':sid,'display':'CM_API_PROMPT_'+nonce,'project':str(root),'timestamp':1})+'\n')
(claude/'settings.json').write_text(json.dumps({'cmApiArchiveFixture':True}))
(claude/'.credentials.json').write_text(json.dumps({'cmApiArchiveFixture':True}));(claude/'.credentials.json').chmod(0o600)
custom=home/'cm-api-custom-config'/'projects'/'-cm-api-archive-fixture';custom.mkdir(parents=True)
record['message']['content']='CM_API_CUSTOM_HISTORY_'+nonce
(custom/(sid+'.jsonl')).write_text(json.dumps(record)+'\n')
ordinary=root/'projects'/'-cm-api-ordinary-app';ordinary.mkdir(parents=True)
(ordinary/(sid+'.jsonl')).write_text(json.dumps({'payload':'CM_API_APPDATA_'+nonce})+'\n')
tasks=root/'tasks'/sid;tasks.mkdir(parents=True)
(tasks/'task.json').write_text(json.dumps({'payload':'CM_API_TASK_'+nonce}))
os.sync()
print(json.dumps({'created':True,'uid':os.getuid(),'gid':os.getgid()}))
"#;

const VERIFY: &str = r#"
import json,os,pathlib,sys
nonce,sid=sys.argv[1:]
home=pathlib.Path.home();root=home/'cm-api-archive-fixture';app=root/'app.bin'
project=home/'.claude/projects/-cm-api-archive-fixture'
checks={
 'appContent':app.read_bytes()==('CM_API_APP_'+nonce).encode(),
 'appMode':app.stat().st_mode&0o777==0o640,
 'appHardlink':app.stat().st_ino==(root/'app-hardlink.bin').stat().st_ino,
 'appXattr':os.getxattr(app,'user.cm_api_archive')==b'owned-test-xattr',
 'settings':json.loads((home/'.claude/settings.json').read_text())=={'cmApiArchiveFixture':True},
 'credentials':json.loads((home/'.claude/.credentials.json').read_text())=={'cmApiArchiveFixture':True},
 'sessionAbsent':not (project/(sid+'.jsonl')).exists(),
 'titleAbsent':not (project/sid/'custom-title.json').exists(),
 'historyAbsent':not (home/'.claude/history.jsonl').exists(),
 'customSessionAbsent':not (home/'cm-api-custom-config/projects/-cm-api-archive-fixture'/(sid+'.jsonl')).exists(),
 'ordinaryAppJsonl':json.loads((root/'projects/-cm-api-ordinary-app'/(sid+'.jsonl')).read_text())=={'payload':'CM_API_APPDATA_'+nonce},
 'ordinaryAppTasks':json.loads((root/'tasks'/sid/'task.json').read_text())=={'payload':'CM_API_TASK_'+nonce},
}
print(json.dumps({'checks':checks,'complete':all(checks.values()),'uid':os.getuid(),'gid':os.getgid()}))
"#;

fn failed(code: &str) -> String {
    code.to_owned()
}

fn api_code(error: ApiError) -> String {
    serde_json::to_value(error.code)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_else(|| failed("unknown_api_error"))
}

fn private(path: &Path) -> Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .map_err(|_| failed("private_directory_failed"))
}

fn whole_hash(path: &Path) -> Result<String> {
    let mut source = File::open(path).map_err(|_| failed("hash_open_failed"))?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 8 * 1024 * 1024];
    loop {
        let count = source
            .read(&mut buffer)
            .map_err(|_| failed("hash_read_failed"))?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    Ok(hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn markers(path: &Path, nonce: &str) -> Result<Vec<usize>> {
    let script = r#"
import json,os,sys
needles=[(prefix+sys.argv[2]).encode() for prefix in ['CM_API_HISTORY_','CM_API_TITLE_','CM_API_PROMPT_','CM_API_CUSTOM_HISTORY_']]
counts=[0]*len(needles);tail=b'';overlap=max(map(len,needles))-1
with os.fdopen(os.open(sys.argv[1],os.O_RDONLY|os.O_NOFOLLOW),'rb') as source:
 while block:=source.read(8*1024*1024):
  data=tail+block
  for index,needle in enumerate(needles):counts[index]+=data.count(needle)-tail.count(needle)
  tail=data[-overlap:]
print(json.dumps(counts))
"#;
    let output = std::process::Command::new("/usr/bin/python3")
        .args(["-I", "-c", script])
        .arg(path)
        .arg(nonce)
        .output()
        .map_err(|_| failed("marker_scan_failed"))?;
    if !output.status.success() {
        return Err(failed("marker_scan_failed"));
    }
    serde_json::from_slice(&output.stdout).map_err(|_| failed("marker_result_invalid"))
}

fn phase(artifacts: &Path, report: &mut Value, name: &str) -> Result<()> {
    report["phase"] = name.into();
    fs::write(
        artifacts.join("receipt.json"),
        serde_json::to_vec_pretty(report).map_err(|_| failed("receipt_encode_failed"))?,
    )
    .map_err(|_| failed("receipt_write_failed"))?;
    println!("daemon_archive_phase_{name}=true");
    Ok(())
}

fn installed_image() -> Result<BaseImage> {
    let host = HostAccount::current().map_err(|_| failed("host_account_failed"))?;
    let data = host
        .home
        .join("Library/Application Support/dev.zoe.claude-manager");
    ImageCache::new(
        data.join("components/linux"),
        data.join("downloads"),
        ImageSource::default(),
    )
    .map_err(|_| failed("installed_image_cache_failed"))?
    .current()
    .map_err(|_| failed("installed_image_invalid"))?
    .ok_or_else(|| failed("installed_image_missing"))
}

fn clone_image(paths: &Paths, image: &BaseImage, expected_hash: &str) -> Result<()> {
    paths
        .create_all()
        .map_err(|_| failed("paths_create_failed"))?;
    let directory = paths.components_dir().join("linux").join(&image.version);
    private(&directory)?;
    let metadata = image.disk.parent().unwrap().join("image.json");
    let info: Value = serde_json::from_slice(
        &fs::read(&metadata).map_err(|_| failed("base_metadata_read_failed"))?,
    )
    .map_err(|_| failed("base_metadata_invalid"))?;
    if info["raw_checksum_verified"] != true {
        return Err(failed("base_checksum_not_verified"));
    }
    cm_vm::disk::create_instance_disk(&image.disk, &directory.join("disk.raw"), image.disk_size)
        .map_err(|_| failed("base_clone_failed"))?;
    if whole_hash(&directory.join("disk.raw"))? != expected_hash {
        return Err(failed("base_clone_hash_mismatch"));
    }
    fs::copy(metadata, directory.join("image.json"))
        .map_err(|_| failed("base_metadata_copy_failed"))?;
    fs::write(paths.components_dir().join("linux/current"), &image.version)
        .map_err(|_| failed("base_current_write_failed"))?;
    Ok(())
}

/// `place` is the folder for its Linux disk, `None` the data folder.
fn source_account(
    paths: &Paths,
    socks: &cm_instance::testing::MockSocks,
    place: Option<&DiskLocation>,
) -> Result<Instance> {
    let now = Timestamp::now();
    let proxy = Proxy {
        id: ProxyId::generate(),
        name: ProxyName::parse("Owned refusing proxy").map_err(|_| failed("proxy_name_invalid"))?,
        host: Host::parse("127.0.0.1").map_err(|_| failed("proxy_host_invalid"))?,
        port: NonZeroU16::new(socks.address().port())
            .ok_or_else(|| failed("proxy_port_invalid"))?,
        has_credentials: false,
        protocol: cm_model::ProxyProtocol::Socks5,
        detail: None,
        front_id: None,
        created_at: now,
        updated_at: now,
    };
    let mut store = Store::open(&paths.state_db()).map_err(|_| failed("source_store_failed"))?;
    store
        .create_proxy(&proxy)
        .map_err(|_| failed("source_proxy_failed"))?;
    let mut preferences = store
        .load_preferences()
        .map_err(|_| failed("source_prefs_failed"))?;
    preferences.idle_stop_minutes = 0;
    store
        .save_preferences(&preferences)
        .map_err(|_| failed("source_prefs_failed"))?;
    if let Some(place) = place {
        store
            .add_disk_location(&DiskLocationRecord {
                id: place.id.into(),
                path: place.root.to_string_lossy().into_owned(),
                created_at: now,
            })
            .map_err(|_| failed("source_disk_location_failed"))?;
    }
    let account = store
        .create_instance(NewInstanceRecord {
            id: InstanceId::generate(),
            name: InstanceName::parse("Owned archive API fixture")
                .map_err(|_| failed("source_name_invalid"))?,
            color: None,
            proxy_id: Some(proxy.id),
            environment: Environment {
                timezone: Timezone::utc(),
                locale: Locale::parse(Locale::DEFAULT)
                    .map_err(|_| failed("source_locale_invalid"))?,
            },
            resources: Resources {
                cpus: 2,
                memory_mib: 2048,
                disk_gib: 16,
            },
            hardware: cm_model::HardwareProfile::default(),
            share_sessions: true,
            sync_host_sessions: true,
            claude_version: None,
            disk_location: place.map(|place| place.id.into()),
            has_claude: true,
            has_codex: false,
            created_at: now,
        })
        .map_err(|_| failed("source_account_create_failed"))?;
    // Its proxy refuses everything, so where that exits could never be found out.
    let own_choice = Region {
        follow: RegionFollow::Own,
        ..Region::default()
    };
    store
        .update_with_region(&account, &own_choice)
        .map_err(|_| failed("source_account_region_failed"))
}

fn fixture_runtime(
    paths: &Paths,
    instance: &Instance,
    socks: &cm_instance::testing::MockSocks,
    place: Option<&DiskLocation>,
) -> Result<InstanceRuntime> {
    fixture_runtime_with_helper(paths, instance, socks, place, &helper_path())
}

fn fixture_runtime_with_helper(
    paths: &Paths,
    instance: &Instance,
    socks: &cm_instance::testing::MockSocks,
    place: Option<&DiskLocation>,
    helper: &Path,
) -> Result<InstanceRuntime> {
    let images = ImageCache::new(
        paths.components_dir().join("linux"),
        paths.downloads_dir(),
        ImageSource::default(),
    )
    .map_err(|_| failed("fixture_image_cache_failed"))?;
    Ok(InstanceRuntime::new(
        InstanceSpec {
            hardware: cm_model::HardwareProfile::default(),
            id: instance.id.as_uuid(),
            resources: cm_instance::Resources {
                cpus: 2,
                memory_mib: 2048,
                disk_bytes: 16 << 30,
            },
            locale: Locale::DEFAULT.into(),
            timezone: "Etc/UTC".into(),
            proxy: Some(socks.proxy()),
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
            disk_roots: place.iter().map(|place| place.root.clone()).collect(),
            disk_location: place.cloned(),
        },
        Deps {
            hypervisor: Arc::new(
                QemuHypervisor::with_helper(helper).map_err(|_| failed("fixture_helper_failed"))?,
            ),
            images: Arc::new(images),
            paths: DataPaths {
                instances: paths.instances_dir(),
                conversations: paths.conversations_dir(),
                mac_conversations: paths.data_dir().join("owned-home/.claude/projects"),
            },
            account: HostAccount::current().map_err(|_| failed("fixture_host_failed"))?,
            clock: None,
            packages: None,
        },
    ))
}

async fn create_fixture(runtime: &InstanceRuntime, args: &[String]) -> Result<Value> {
    runtime
        .create()
        .await
        .map_err(|_| failed("fixture_create_failed"))?;
    runtime
        .ensure_ready()
        .await
        .map_err(|_| failed("fixture_boot_failed"))?;
    let command = vec!["python3".into(), "-I".into(), "-c".into(), FIXTURE.into()]
        .into_iter()
        .chain(args.iter().cloned())
        .collect();
    let result = async {
        let mut session = runtime
            .open_session(SessionRequest {
                cwd: "/".into(),
                command: SessionCommand::Exec(command),
                pty: None,
                env: Vec::new(),
                is_task: false,
            })
            .await
            .map_err(|_| failed("fixture_session_failed"))?;
        let mut output = Vec::new();
        loop {
            match tokio::time::timeout(Duration::from_secs(180), session.recv())
                .await
                .map_err(|_| failed("fixture_session_timeout"))?
            {
                Some(cm_instance::SessionEvent::Stdout(bytes)) => output.extend_from_slice(&bytes),
                Some(cm_instance::SessionEvent::Exit(cm_instance::ExitStatus::Code(0))) => {
                    return serde_json::from_slice(&output)
                        .map_err(|_| failed("fixture_result_invalid"));
                }
                Some(cm_instance::SessionEvent::Exit(_)) | None => {
                    return Err(failed("fixture_command_failed"));
                }
                _ => {}
            }
            if output.len() > 65536 {
                return Err(failed("fixture_output_limit"));
            }
        }
    }
    .await;
    runtime
        .stop(StopMode::Graceful)
        .await
        .map_err(|_| failed("fixture_stop_failed"))?;
    result
}

struct OwnedDaemon {
    paths: Paths,
    shutdown: CancellationToken,
    task: JoinHandle<std::result::Result<(), cm_daemon::DaemonError>>,
}

impl OwnedDaemon {
    async fn start(paths: Paths) -> Result<Self> {
        let home = paths.data_dir().join("owned-home");
        private(&home)?;
        let lock = cm_daemon::acquire_lock(&paths)
            .map_err(|_| failed("daemon_lock_failed"))?
            .ok_or_else(|| failed("daemon_already_running"))?;
        let shutdown = CancellationToken::new();
        let task = tokio::spawn(cm_daemon::serve(
            Options {
                paths: paths.clone(),
                runtime: RuntimeChoice::Hypervisor(Arc::new(
                    QemuHypervisor::with_helper(&helper_path()).unwrap(),
                )),
                secrets: Arc::new(MemoryStore::new()),
                home: home.clone(),
                timing: Timing {
                    backup_work_factor: 4,
                    stop_timeout: Duration::from_secs(30),
                    ..Timing::default()
                },
                shortcuts: ShortcutOptions {
                    home,
                    shell: Some("/bin/zsh".into()),
                    program: None,
                    ssh: None,
                },
                endpoints: Endpoints::unchecked(),
                open_app: Arc::new(|_, _| Ok(())),
            },
            lock,
            LogFeed::new(),
            shutdown.clone(),
        ));
        let daemon = Self {
            paths,
            shutdown,
            task,
        };
        for _ in 0..300 {
            if tokio::net::UnixStream::connect(daemon.paths.socket())
                .await
                .is_ok()
            {
                return Ok(daemon);
            }
            if daemon.task.is_finished() {
                return Err(failed("daemon_start_failed"));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        daemon.shutdown.cancel();
        Err(failed("daemon_start_timeout"))
    }

    fn connection(&self) -> ConnectOptions {
        ConnectOptions::existing(ClientKind::Cli, self.paths.socket())
    }

    async fn stop(self) -> Result<()> {
        self.shutdown.cancel();
        tokio::time::timeout(Duration::from_secs(90), self.task)
            .await
            .map_err(|_| failed("daemon_stop_timeout"))?
            .map_err(|_| failed("daemon_task_failed"))?
            .map_err(|_| failed("daemon_stop_failed"))
    }
}

async fn verify_guest(
    daemon: &OwnedDaemon,
    id: InstanceId,
    project: &Path,
    args: &[String],
) -> Result<Value> {
    let command = vec!["python3".into(), "-I".into(), "-c".into(), VERIFY.into()]
        .into_iter()
        .chain(args.iter().cloned())
        .collect();
    let mut session = cm_client::attach(
        &daemon.connection(),
        AttachParams {
            instance: id.to_string(),
            program: Program::Shell {
                argv: Some(command),
            },
            cwd: project.to_string_lossy().into_owned(),
            tty: None,
            env: Default::default(),
            origin: "owned archive API acceptance".into(),
            clipboard: false,
            sub_session: false,
        },
    )
    .await
    .map_err(api_code)?;
    let mut output = Vec::new();
    loop {
        match tokio::time::timeout(Duration::from_secs(180), session.next_event())
            .await
            .map_err(|_| failed("verify_session_timeout"))?
        {
            Some(SessionEvent::Stdout(bytes)) => output.extend_from_slice(&bytes),
            Some(SessionEvent::Exit(ExitStatus::Code(0))) => {
                return serde_json::from_slice(&output)
                    .map_err(|_| failed("verify_result_invalid"));
            }
            Some(SessionEvent::Failed(error)) => return Err(api_code(error)),
            Some(SessionEvent::Exit(_)) | None => return Err(failed("verify_command_failed")),
            _ => {}
        }
        if output.len() > 65536 {
            return Err(failed("verify_output_limit"));
        }
    }
}

async fn acceptance(
    artifacts: &Path,
    root: &Path,
    place: Option<&DiskLocation>,
    report: &mut Value,
) -> Result<()> {
    let socks = cm_instance::testing::MockSocks::start().await;
    let source = Paths::with_root(Profile::Dev, root.join("s"));
    let target = Paths::with_root(Profile::Dev, root.join("t"));
    let image = installed_image()?;
    phase(artifacts, report, "base_clone")?;
    let image_hash = whole_hash(&image.disk)?;
    clone_image(&source, &image, &image_hash)?;
    clone_image(&target, &image, &image_hash)?;
    report["baseClonesVerified"] = true.into();
    let instance = source_account(&source, &socks, place)?;
    report["ownedAccountId"] = instance.id.to_string().into();
    let nonce = Uuid::new_v4().simple().to_string();
    let args = vec![nonce.clone(), Uuid::new_v4().to_string()];
    phase(artifacts, report, "source_fixture")?;
    report["sourceFixture"] =
        create_fixture(&fixture_runtime(&source, &instance, &socks, place)?, &args).await?;
    let disk = InstanceDir::new(&source.instances_dir(), instance.id.as_uuid())
        .at(place.cloned())
        .disk();
    if place.is_some() && source.instance_dir(instance.id).join("vm").exists() {
        return Err(failed("source_disk_in_data_folder"));
    }
    phase(artifacts, report, "source_hash")?;
    let original = whole_hash(&disk)?;
    report["sourceWholeSha256Before"] = original.clone().into();
    let original_markers = markers(&disk, &nonce)?;
    if !original_markers.iter().all(|count| *count > 0) {
        return Err(failed("source_history_marker_missing"));
    }
    report["sourceMarkerCounts"] = json!(original_markers);
    let keys = ["client_ed25519", "host_ed25519.pub"]
        .map(|name| whole_hash(&source.instance_dir(instance.id).join("keys").join(name)))
        .into_iter()
        .collect::<Result<Vec<_>>>()?;
    let archive = root.join("account.cmaccount");
    let source_daemon = OwnedDaemon::start(source.clone()).await?;
    let source_result = async {
        let client = Client::connect(&source_daemon.connection())
            .await
            .map_err(api_code)?;
        let before = client
            .call::<method::InstanceGet>(InstanceTarget {
                instance: instance.id.to_string(),
            })
            .await
            .map_err(api_code)?;
        let system = client
            .call::<method::SystemStatus>(())
            .await
            .map_err(api_code)?;
        report["daemonRuntimeIsReal"] = (system.runtime == cm_proto::RuntimeKind::Real).into();
        if before.status.state != InstanceState::Stopped
            || before.status.sessions != 0
            || !before.instance.share_sessions
            || !before.instance.sync_host_sessions
        {
            return Err(failed("source_api_precondition_failed"));
        }
        phase(artifacts, report, "archive_create_api")?;
        let created = client
            .call::<method::AccountArchiveCreate>(CreateAccountArchive {
                instance_id: instance.id,
                path: archive.to_string_lossy().into_owned(),
                password: BackupPassword::from(PASSWORD.to_owned()),
                overwrite: false,
                without_browser: false,
                without_codex_worktrees: false,
                operation: None,
            })
            .await
            .map_err(|error| {
                report["exportRuntimeUnavailable"] =
                    (error.message == "account runtime is unavailable").into();
                report["exportCleanerRefused"] = (error.message
                    == "the Linux disk could not be exported without conversation history")
                    .into();
                api_code(error)
            })?;
        if created.summary.schema != 3
            || created.summary.conversation_scope != "excluded"
            || !created.summary.includes_linux
        {
            return Err(failed("created_scope_invalid"));
        }
        phase(artifacts, report, "archive_inspect_api")?;
        let inspected = client
            .call::<method::AccountArchiveInspect>(OpenAccountArchive {
                path: archive.to_string_lossy().into_owned(),
                password: BackupPassword::from(PASSWORD.to_owned()),
                operation: None,
            })
            .await
            .map_err(api_code)?;
        if inspected != created.summary {
            return Err(failed("inspect_summary_changed"));
        }
        report["apiCreated"] = true.into();
        report["apiInspected"] = true.into();
        report["archiveSchema"] = 3.into();
        report["historyExcluded"] = true.into();
        Ok(())
    }
    .await;
    source_daemon.stop().await?;
    if let Err(code) = source_result {
        let diagnostic = artifacts.join("direct-diagnostic");
        private(&diagnostic)?;
        let runtime = fixture_runtime(&source, &instance, &socks, place)?;
        match runtime
            .export_disk_without_sessions(
                diagnostic.clone(),
                &CancellationToken::new(),
                None,
                &|_| true,
            )
            .await
        {
            Ok(_) => report["directDiagnosticSucceeded"] = true.into(),
            Err(error) => {
                report["directDiagnosticSucceeded"] = false.into();
                report["directDiagnosticError"] = match error {
                    cm_instance::InstanceError::GuestCommand { detail, .. } => json!({
                        "kind":"guest_command",
                        "workspaceNonCanonical":detail=="export workspace must be a private canonical directory",
                        "incompleteProof":detail=="incomplete disk exclusion proof",
                        "sourceChanged":detail=="source disk changed during export",
                    }),
                    cm_instance::InstanceError::Io { source, .. } => {
                        json!({"kind":"io","rawOsError":source.raw_os_error()})
                    }
                    cm_instance::InstanceError::Vm(_) => json!({"kind":"vm"}),
                    cm_instance::InstanceError::NoBaseImage => json!({"kind":"no_base_image"}),
                    cm_instance::InstanceError::Busy(_) => json!({"kind":"busy"}),
                    _ => json!({"kind":"other"}),
                };
            }
        }
        if let Ok(bytes) = fs::read(diagnostic.join("output/report.json"))
            && let Ok(value) = serde_json::from_slice::<Value>(&bytes)
        {
            let mut checks = serde_json::Map::new();
            for key in [
                "schema",
                "complete",
                "sourceReadOnly",
                "historyExcluded",
                "freshFilesystems",
                "partitionIdentityPreserved",
            ] {
                if value
                    .get(key)
                    .is_some_and(|value| value.is_boolean() || value.is_number())
                {
                    checks.insert(key.into(), value[key].clone());
                }
            }
            report["directDiagnosticCopier"] = checks.into();
        }
        report["sourceDiskWholeSha256Unchanged"] = (whole_hash(&disk)? == original).into();
        return Err(code);
    }
    report["sourceDiskWholeSha256Unchanged"] = (whole_hash(&disk)? == original).into();
    if report["sourceDiskWholeSha256Unchanged"] != true {
        return Err(failed("source_disk_changed"));
    }
    let destination = OwnedDaemon::start(target.clone()).await?;
    let destination_result = async {
        let client = Client::connect(&destination.connection())
            .await
            .map_err(api_code)?;
        phase(artifacts, report, "archive_import_api")?;
        let imported = client
            .call::<method::AccountArchiveImport>(OpenAccountArchive {
                path: archive.to_string_lossy().into_owned(),
                password: BackupPassword::from(PASSWORD.to_owned()),
                operation: None,
            })
            .await
            .map_err(api_code)?;
        if imported.id != instance.id {
            return Err(failed("import_identity_changed"));
        }
        let imported_view = client
            .call::<method::InstanceGet>(InstanceTarget {
                instance: imported.id.to_string(),
            })
            .await
            .map_err(api_code)?;
        if !imported_view.instance.share_sessions
            || !imported_view.instance.sync_host_sessions
            || imported_view.instance.resources != instance.resources
            || imported_view.instance.environment != instance.environment
            || imported_view.instance.color != instance.color
            || imported_view.instance.name != instance.name
        {
            return Err(failed("import_settings_changed"));
        }
        let proxies = client
            .call::<method::ProxyList>(())
            .await
            .map_err(api_code)?;
        if proxies.len() != 1
            || proxies[0].host != Host::parse("127.0.0.1").unwrap()
            || proxies[0].port.get() != socks.address().port()
            || proxies[0].has_credentials
            || imported_view.instance.proxy_id != Some(proxies[0].id)
        {
            return Err(failed("import_proxy_settings_changed"));
        }
        report["proxySettingsPreserved"] = true.into();
        report["sharingAndSyncFlagsPreserved"] = true.into();
        report["settingsPreserved"] = true.into();
        for (index, name) in ["client_ed25519", "host_ed25519.pub"].iter().enumerate() {
            if whole_hash(&target.instance_dir(instance.id).join("keys").join(name))? != keys[index]
            {
                return Err(failed("ssh_key_changed"));
            }
        }
        report["sshKeysPreserved"] = true.into();
        let imported_markers = markers(
            &target.instance_dir(instance.id).join("vm/disk.img"),
            &nonce,
        )?;
        report["importedMarkerCounts"] = json!(imported_markers);
        if !imported_markers.iter().all(|count| *count == 0) {
            return Err(failed("imported_disk_contains_history"));
        }
        let project = artifacts.join("project");
        private(&project)?;
        client
            .call::<method::FolderAdd>(AddFolder {
                path: project.to_string_lossy().into_owned(),
                instances: vec![instance.id.to_string()],
                replace: false,
            })
            .await
            .map_err(api_code)?;
        phase(artifacts, report, "imported_boot_api")?;
        client
            .call::<method::InstanceStart>(StartInstance {
                instance: instance.id.to_string(),
                wait: true,
            })
            .await
            .map_err(api_code)?;
        let restored = verify_guest(&destination, instance.id, &project, &args).await?;
        if restored["complete"] != true
            || restored["uid"] != report["sourceFixture"]["uid"]
            || restored["gid"] != report["sourceFixture"]["gid"]
        {
            report["restored"] = restored;
            return Err(failed("restored_guest_verification_failed"));
        }
        report["restored"] = restored;
        report["apiImported"] = true.into();
        report["apiBooted"] = true.into();
        client
            .call::<method::InstanceStop>(StopInstance {
                instance: instance.id.to_string(),
                force: false,
            })
            .await
            .map_err(api_code)?;
        Ok(())
    }
    .await;
    destination.stop().await?;
    destination_result?;
    report["sourceMarkerCountsAfter"] = json!(markers(&disk, &nonce)?);
    let after = whole_hash(&disk)?;
    report["sourceWholeSha256After"] = after.clone().into();
    report["sourceDiskWholeSha256Unchanged"] = (after == original).into();
    if report["sourceDiskWholeSha256Unchanged"] != true
        || report["sourceMarkerCountsAfter"] != report["sourceMarkerCounts"]
    {
        return Err(failed("source_history_changed"));
    }
    report["proxyConnectionsRefused"] = socks.connects().len().into();
    report["allOwnedVmsStopped"] = true.into();
    report["complete"] = true.into();
    phase(artifacts, report, "complete")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "boots owned VMs and runs full encrypted daemon archive API"]
async fn real_daemon_archive_excludes_resume_and_preserves_environment() {
    accept(false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "boots owned VMs and runs full encrypted daemon archive API"]
async fn real_daemon_archive_takes_the_disk_from_another_folder() {
    accept(true).await;
}

/// Copies an account whose disk is in the data folder or in a folder of its own, and boots the
/// import.
async fn accept(is_disk_elsewhere: bool) {
    let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/account-export-no-resume-20261020/daemon-real");
    private(&parent).unwrap();
    let artifacts = tempfile::Builder::new()
        .prefix("api-")
        .tempdir_in(&parent)
        .unwrap()
        .keep()
        .canonicalize()
        .unwrap();
    let root = tempfile::Builder::new()
        .prefix("cm-ar-")
        .tempdir_in("/private/tmp")
        .unwrap()
        .keep()
        .canonicalize()
        .unwrap();
    let mut report = json!({"schema":1,"complete":false,"shortRoot":root,"artifacts":artifacts,"existingAccountsTouched":false,"nativeClaudeResumeUiCovered":false,"networkEgressAllowed":false,"runtime":"QemuHypervisor","diskElsewhere":is_disk_elsewhere});
    let place = is_disk_elsewhere.then(|| {
        let parent = root.join("d");
        private(&parent).unwrap();
        cm_instance::testing::disk_location(&parent)
    });
    if let Err(code) = acceptance(&artifacts, &root, place.as_ref(), &mut report).await {
        report["failedPhase"] = report["phase"].clone();
        report["errorCode"] = code.clone().into();
        phase(&artifacts, &mut report, "failed").unwrap();
        panic!("daemon_archive_real_failed:{code}");
    }
}

async fn retry_owned_source(artifacts: &Path, report: &mut Value) -> Result<()> {
    let receipt_path = std::env::var_os("CM_API_ARCHIVE_RETRY_RECEIPT")
        .map(PathBuf::from)
        .ok_or_else(|| failed("retry_receipt_required"))?;
    let parent = artifacts
        .parent()
        .ok_or_else(|| failed("retry_parent_missing"))?;
    let receipt_path = receipt_path
        .canonicalize()
        .map_err(|_| failed("retry_receipt_missing"))?;
    if !receipt_path.starts_with(parent)
        || receipt_path
            .file_name()
            .is_none_or(|name| name != "receipt.json")
    {
        return Err(failed("retry_receipt_outside_owned_evidence"));
    }
    let previous: Value = serde_json::from_slice(
        &fs::read(&receipt_path).map_err(|_| failed("retry_receipt_read_failed"))?,
    )
    .map_err(|_| failed("retry_receipt_invalid"))?;
    if previous["existingAccountsTouched"] != false
        || previous["runtime"] != "QemuHypervisor"
        || previous["failedPhase"] != "archive_create_api"
        || previous["errorCode"] != "account_archive_unsupported"
    {
        return Err(failed("retry_scope_not_owned_failed_api"));
    }
    let root = previous["shortRoot"]
        .as_str()
        .map(PathBuf::from)
        .ok_or_else(|| failed("retry_root_missing"))?;
    if root
        .canonicalize()
        .map_err(|_| failed("retry_root_unavailable"))?
        != root
        || root.parent() != Some(Path::new("/private/tmp"))
        || root
            .file_name()
            .and_then(|name| name.to_str())
            .is_none_or(|name| !name.starts_with("cm-ar-"))
    {
        return Err(failed("retry_root_not_owned_fixture"));
    }
    let id: InstanceId = previous["ownedAccountId"]
        .as_str()
        .ok_or_else(|| failed("retry_id_missing"))?
        .parse()
        .map_err(|_| failed("retry_id_invalid"))?;
    let paths = Paths::with_root(Profile::Dev, root.join("s"));
    let store = Store::open(&paths.state_db()).map_err(|_| failed("retry_store_failed"))?;
    let instance = store
        .instance(id)
        .map_err(|_| failed("retry_account_failed"))?
        .ok_or_else(|| failed("retry_account_missing"))?;
    drop(store);
    let disk = paths.instance_dir(id).join("vm/disk.img");
    phase(artifacts, report, "retry_source_hash")?;
    let original = whole_hash(&disk)?;
    report["sourceWholeSha256Before"] = original.clone().into();
    let socks = cm_instance::testing::MockSocks::start().await;
    let runtime = fixture_runtime(&paths, &instance, &socks, None)?;
    let workspace = artifacts.join("direct-export");
    private(&workspace)?;
    phase(artifacts, report, "retry_direct_export")?;
    let direct = runtime
        .export_disk_without_sessions(workspace, &CancellationToken::new(), None, &|_| true)
        .await
        .map_err(|_| failed("retry_direct_export_failed"))?;
    report["directExportSucceeded"] = true.into();
    for key in [
        "complete",
        "sourceReadOnly",
        "historyExcluded",
        "freshFilesystems",
        "partitionIdentityPreserved",
    ] {
        if direct.report[key] != true {
            return Err(failed("retry_direct_proof_failed"));
        }
    }
    report["directProofVerified"] = true.into();
    let daemon = OwnedDaemon::start(paths.clone()).await?;
    let result = async {
        let client = Client::connect(&daemon.connection())
            .await
            .map_err(api_code)?;
        let before = client
            .call::<method::InstanceGet>(InstanceTarget {
                instance: id.to_string(),
            })
            .await
            .map_err(api_code)?;
        if before.status.state != InstanceState::Stopped || before.status.sessions != 0 {
            return Err(failed("retry_source_not_stopped"));
        }
        report["sourceApiNeverBooted"] = true.into();
        let archive = root.join(format!("retry-{}.cmaccount", Uuid::new_v4().simple()));
        phase(artifacts, report, "retry_archive_create_api")?;
        let created = client
            .call::<method::AccountArchiveCreate>(CreateAccountArchive {
                instance_id: id,
                path: archive.to_string_lossy().into_owned(),
                password: BackupPassword::from(PASSWORD.to_owned()),
                overwrite: false,
                without_browser: false,
                without_codex_worktrees: false,
                operation: None,
            })
            .await
            .map_err(|error| {
                report["exportRuntimeUnavailable"] =
                    (error.message == "account runtime is unavailable").into();
                report["exportCleanerRefused"] = (error.message
                    == "the Linux disk could not be exported without conversation history")
                    .into();
                api_code(error)
            })?;
        let inspected = client
            .call::<method::AccountArchiveInspect>(OpenAccountArchive {
                path: archive.to_string_lossy().into_owned(),
                password: BackupPassword::from(PASSWORD.to_owned()),
                operation: None,
            })
            .await
            .map_err(api_code)?;
        if created.summary != inspected
            || inspected.schema != 3
            || inspected.conversation_scope != "excluded"
        {
            return Err(failed("retry_inspect_scope_invalid"));
        }
        report["sameSourceApiExportPassed"] = true.into();
        report["sameSourceApiInspectPassed"] = true.into();
        Ok(())
    }
    .await;
    daemon.stop().await?;
    result?;
    let after = whole_hash(&disk)?;
    report["sourceWholeSha256After"] = after.clone().into();
    report["sourceDiskWholeSha256Unchanged"] = (after == original).into();
    if report["sourceDiskWholeSha256Unchanged"] != true {
        return Err(failed("retry_source_changed"));
    }
    report["shortRoot"] = root.to_string_lossy().into_owned().into();
    report["allOwnedVmsStopped"] = true.into();
    report["initialFailureCauseReconstructed"] = false.into();
    report["complete"] = true.into();
    phase(artifacts, report, "complete")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires a receipt explicitly naming an owned failed API fixture"]
async fn retry_preserved_real_daemon_source_without_booting_it() {
    let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/account-export-no-resume-20261020/daemon-real");
    private(&parent).unwrap();
    let artifacts = tempfile::Builder::new()
        .prefix("retry-")
        .tempdir_in(&parent)
        .unwrap()
        .keep()
        .canonicalize()
        .unwrap();
    let mut report = json!({"schema":1,"complete":false,"existingAccountsTouched":false,"networkEgressAllowed":false});
    if let Err(code) = retry_owned_source(&artifacts, &mut report).await {
        report["failedPhase"] = report["phase"].clone();
        report["errorCode"] = code.clone().into();
        phase(&artifacts, &mut report, "failed").unwrap();
        panic!("daemon_archive_retry_failed:{code}");
    }
}
