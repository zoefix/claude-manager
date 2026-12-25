//! Isolated, explicitly invoked Mac acceptance test for session-free disk export.

#![cfg(all(target_os = "macos", feature = "test-util"))]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::disallowed_methods)]

use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cm_instance::{
    DataPaths, Deps, ExitStatus, HostAccount, InstanceRuntime, InstanceSpec, ProxyConfig,
    Resources, SessionCommand, SessionEvent, SessionRequest, SessionSharing, StopMode,
};
use cm_vm::image::{ImageCache, ImageSource};
use cm_vm::qemu::QemuHypervisor;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

type Result<T> = std::result::Result<T, &'static str>;

/// `$CM_VMHELPER`, or the installed app's helper.
fn helper_path() -> std::path::PathBuf {
    std::env::var_os("CM_VMHELPER").map_or_else(
        || "/Applications/Claude Manager.app/Contents/MacOS/cm-vmhelper".into(),
        Into::into,
    )
}
const FIXTURE: &str = r#"
import json,os,pathlib,subprocess,sys
nonce,sid,custom_sid=sys.argv[1:]
home=pathlib.Path.home()
root=home/'cm-archive-fixture'
root.mkdir(mode=0o700)
app=root/'app.bin'
app.write_bytes(('CM_APP_'+nonce).encode())
app.chmod(0o640)
os.link(app,root/'app-hardlink.bin')
os.setxattr(app,'user.cm_archive',b'owned-acceptance-xattr')
with (root/'sparse.bin').open('wb') as output:
    output.write(b'begin')
    output.seek(8*1024*1024)
    output.write(b'end')
claude=home/'.claude'
claude.mkdir(mode=0o700,exist_ok=True)
project=claude/'projects'/'-cm-archive-fixture'
project.mkdir(parents=True)
record={'type':'user','uuid':sid,'sessionId':sid,'cwd':str(root),'message':{'role':'user','content':'CM_HISTORY_'+nonce}}
(project/(sid+'.jsonl')).write_text(json.dumps(record)+'\n')
(project/sid).mkdir()
(project/sid/'custom-title.json').write_text(json.dumps({'customTitle':'CM_TITLE_'+nonce}))
(claude/'history.jsonl').write_text(json.dumps({'sessionId':sid,'display':'CM_PROMPT_'+nonce,'project':str(root),'timestamp':1})+'\n')
(claude/'debug').mkdir()
(claude/'debug'/'trace.log').write_text('CM_DEBUG_'+nonce)
custom=home/'cm-custom-config'/'projects'/'-cm-archive-fixture'
custom.mkdir(parents=True)
record['sessionId']=custom_sid
record['uuid']=custom_sid
record['message']['content']='CM_CUSTOM_'+nonce
(custom/(custom_sid+'.jsonl')).write_text(json.dumps(record)+'\n')
os.link(project/(sid+'.jsonl'),root/'history-alias.bin')
(claude/'settings.json').write_text(json.dumps({'cmArchiveFixture':True}))
(claude/'.credentials.json').write_text(json.dumps({'cmArchiveFixture':True}))
(claude/'.credentials.json').chmod(0o600)
subprocess.run(['sudo','mount','-o','remount,nodiscard','/'],check=True,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
subprocess.run(['sudo','systemctl','stop','fstrim.timer','fstrim.service'],check=True,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
deleted=home/'cm-deleted-fixture.bin'
with deleted.open('wb') as output:
    output.write((('CM_DELETED_'+nonce+'\n')*2048).encode())
    output.flush()
    os.fsync(output.fileno())
deleted.unlink()
os.sync()
info=app.stat()
print(json.dumps({'schema':1,'created':True,'uid':info.st_uid,'gid':info.st_gid,'mode':info.st_mode&0o777}))
"#;

const VERIFY: &str = r#"
import json,os,pathlib,sys
nonce,sid,custom_sid=sys.argv[1:]
home=pathlib.Path.home()
root=home/'cm-archive-fixture'
app=root/'app.bin'
info=app.stat()
checks={
 'appContent':app.read_bytes()==('CM_APP_'+nonce).encode(),
 'mode':info.st_mode&0o777==0o640,
 'hardlink':info.st_ino==(root/'app-hardlink.bin').stat().st_ino,
 'xattr':os.getxattr(app,'user.cm_archive')==b'owned-acceptance-xattr',
 'sparse':(root/'sparse.bin').stat().st_blocks*512<(root/'sparse.bin').stat().st_size//2,
 'credentials':json.loads((home/'.claude/.credentials.json').read_text())=={'cmArchiveFixture':True},
 'settings':json.loads((home/'.claude/settings.json').read_text())=={'cmArchiveFixture':True},
 'projectsAbsent':not (home/'.claude/projects').exists(),
 'historyAbsent':not (home/'.claude/history.jsonl').exists(),
 'debugAbsent':not (home/'.claude/debug').exists(),
 'customAbsent':not (home/'cm-custom-config/projects').exists(),
 'historyHardlinkAbsent':not (root/'history-alias.bin').exists(),
 'deletedAbsent':not (home/'cm-deleted-fixture.bin').exists(),
}
print(json.dumps({'schema':1,'checks':checks,'uid':info.st_uid,'gid':info.st_gid,'complete':all(checks.values())}))
"#;

fn private_dir(path: &Path) -> Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
        .map_err(|_| "private_directory_failed")
}

fn runtime(root: &Path, id: Uuid, proxy: ProxyConfig) -> Result<InstanceRuntime> {
    let host = HostAccount::current().map_err(|_| "host_account_failed")?;
    let cache = host
        .home
        .join("Library/Application Support/dev.zoe.claude-manager");
    let images = ImageCache::new(
        cache.join("components/linux"),
        cache.join("downloads"),
        ImageSource::default(),
    )
    .map_err(|_| "image_cache_unavailable")?;
    let image = images
        .current()
        .map_err(|_| "base_image_failed")?
        .ok_or("base_image_missing")?;
    Ok(InstanceRuntime::new(
        InstanceSpec {
            hardware: cm_model::HardwareProfile::default(),
            id,
            resources: Resources {
                cpus: 2,
                memory_mib: 2048,
                disk_bytes: image.disk_size.max(8 << 30),
            },
            locale: "C.UTF-8".into(),
            timezone: "Etc/UTC".into(),
            proxy: Some(proxy),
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
        },
        Deps {
            hypervisor: Arc::new(QemuHypervisor::with_helper(&helper_path()).unwrap()),
            images: Arc::new(images),
            paths: DataPaths {
                instances: root.join("instances"),
                conversations: root.join("conversations"),
                mac_conversations: root.join("owned-host-history"),
            },
            account: host,
            clock: None,
            packages: None,
        },
    ))
}

async fn guest(runtime: &InstanceRuntime, program: &str, args: &[String]) -> Result<Value> {
    let mut argv = vec!["python3".to_owned(), "-c".to_owned(), program.to_owned()];
    argv.extend_from_slice(args);
    let mut session = runtime
        .open_session(SessionRequest {
            cwd: "/".into(),
            command: SessionCommand::Exec(argv),
            pty: None,
            env: Vec::new(),
            is_task: false,
        })
        .await
        .map_err(|_| "guest_session_failed")?;
    let mut output = Vec::new();
    loop {
        match tokio::time::timeout(Duration::from_secs(180), session.recv())
            .await
            .map_err(|_| "guest_session_timeout")?
        {
            Some(SessionEvent::Stdout(bytes)) => {
                output.extend_from_slice(&bytes);
                if output.len() > 64 * 1024 {
                    return Err("guest_output_limit");
                }
            }
            Some(SessionEvent::Exit(ExitStatus::Code(0))) => {
                return serde_json::from_slice(&output).map_err(|_| "guest_result_invalid");
            }
            Some(SessionEvent::Exit(_)) | None => return Err("guest_command_failed"),
            _ => {}
        }
    }
}

fn phase(root: &Path, report: &mut Value, name: &str) -> Result<()> {
    report["phase"] = name.into();
    let bytes = serde_json::to_vec_pretty(report).map_err(|_| "report_encoding_failed")?;
    fs::write(root.join("receipt.json"), bytes).map_err(|_| "report_write_failed")?;
    println!("archive_export_phase={name}");
    Ok(())
}

fn whole_hash(path: &Path) -> Result<String> {
    let mut source = File::open(path).map_err(|_| "hash_source_unavailable")?;
    let mut hash = Sha256::new();
    let mut bytes = vec![0; 8 * 1024 * 1024];
    loop {
        let count = source.read(&mut bytes).map_err(|_| "hash_read_failed")?;
        if count == 0 {
            break;
        }
        hash.update(&bytes[..count]);
    }
    Ok(hash
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn raw_markers(path: &Path, needles: &[String]) -> Result<Vec<usize>> {
    let program = r#"
import json,os,sys
needles=[value.encode() for value in sys.argv[2:]]
counts=[0]*len(needles)
overlap=max(map(len,needles))-1
tail=b''
fd=os.open(sys.argv[1],os.O_RDONLY|os.O_NOFOLLOW)
with os.fdopen(fd,'rb') as source:
    while block:=source.read(8*1024*1024):
        data=tail+block
        for index,needle in enumerate(needles):
            counts[index]+=data.count(needle)-tail.count(needle)
        tail=data[-overlap:]
print(json.dumps(counts))
"#;
    let output = std::process::Command::new("/usr/bin/python3")
        .args(["-I", "-c", program])
        .arg(path)
        .args(needles)
        .output()
        .map_err(|_| "marker_scan_failed")?;
    if !output.status.success() {
        return Err("marker_scan_failed");
    }
    serde_json::from_slice(&output.stdout).map_err(|_| "marker_scan_invalid")
}

fn copy_account(source: &Path, target: &Path, clean: &Path) -> Result<()> {
    private_dir(target)?;
    for entry in fs::read_dir(source).map_err(|_| "account_copy_failed")? {
        let entry = entry.map_err(|_| "account_copy_failed")?;
        let from = entry.path();
        let to = target.join(entry.file_name());
        let metadata = fs::symlink_metadata(&from).map_err(|_| "account_copy_failed")?;
        if metadata.file_type().is_symlink() {
            return Err("account_copy_link_refused");
        }
        if metadata.is_dir() {
            copy_account(&from, &to, clean)?;
        } else if metadata.is_file() {
            if from.file_name().is_some_and(|name| name == "disk.img")
                && from
                    .parent()
                    .and_then(Path::file_name)
                    .is_some_and(|name| name == "vm")
            {
                let length = clean.metadata().map_err(|_| "clean_disk_missing")?.len();
                cm_vm::disk::create_instance_disk(clean, &to, length)
                    .map_err(|_| "clean_disk_clone_failed")?;
            } else {
                fs::copy(&from, &to).map_err(|_| "account_copy_failed")?;
                fs::set_permissions(
                    &to,
                    fs::Permissions::from_mode(metadata.permissions().mode()),
                )
                .map_err(|_| "account_copy_permissions_failed")?;
            }
        } else {
            return Err("account_copy_special_refused");
        }
    }
    Ok(())
}

async fn acceptance(root: &Path, report: &mut Value) -> Result<()> {
    let socks = cm_instance::testing::MockSocks::start().await;
    let id = Uuid::new_v4();
    let nonce = Uuid::new_v4().simple().to_string();
    let args = vec![
        nonce.clone(),
        Uuid::new_v4().to_string(),
        Uuid::new_v4().to_string(),
    ];
    let needles: Vec<_> = [
        "CM_HISTORY_",
        "CM_TITLE_",
        "CM_PROMPT_",
        "CM_DEBUG_",
        "CM_CUSTOM_",
        "CM_DELETED_",
    ]
    .into_iter()
    .map(|prefix| format!("{prefix}{nonce}"))
    .collect();
    let source_root = root.join("source");
    let target_root = root.join("restored");
    private_dir(&source_root)?;
    private_dir(&target_root)?;
    let source = runtime(&source_root, id, socks.proxy())?;
    phase(root, report, "source_create")?;
    source.create().await.map_err(|_| "source_create_failed")?;
    phase(root, report, "source_boot")?;
    source
        .ensure_ready()
        .await
        .map_err(|_| "source_boot_failed")?;
    report["fixture"] = guest(&source, FIXTURE, &args).await?;
    phase(root, report, "source_stop")?;
    source
        .stop(StopMode::Graceful)
        .await
        .map_err(|_| "source_stop_failed")?;
    let account = source_root.join("instances").join(id.to_string());
    let disk = account.join("vm/disk.img");
    phase(root, report, "source_hash_and_markers")?;
    let before = whole_hash(&disk)?;
    let counts = raw_markers(&disk, &needles)?;
    report["sourceMarkerCounts"] = json!(counts);
    if !counts.iter().all(|count| *count > 0) {
        return Err("source_marker_missing");
    }
    report["sourceSha256"] = before.clone().into();
    let workspace = root.join("export");
    private_dir(&workspace)?;
    phase(root, report, "isolated_export")?;
    let clean = source
        .export_disk_without_sessions(workspace, &CancellationToken::new(), None, &|_| true)
        .await
        .map_err(|_| {
            if let Ok(bytes) = fs::read(root.join("export/output/report.json"))
                && let Ok(value) = serde_json::from_slice::<Value>(&bytes)
            {
                report["copierFailure"] = value;
            }
            "isolated_export_failed"
        })?;
    report["copier"] = clean.report;
    report["claudeSignInRead"] = clean.claude_email.is_some().into();
    phase(root, report, "verify_source_and_output")?;
    let unchanged = whole_hash(&disk)? == before;
    report["sourceUnchanged"] = unchanged.into();
    if !unchanged {
        return Err("source_disk_changed");
    }
    let target_counts = raw_markers(&clean.path, &needles)?;
    report["outputMarkerCounts"] = json!(target_counts);
    if !target_counts.iter().all(|count| *count == 0) {
        return Err("output_contains_history");
    }
    let copied_account = target_root.join("instances").join(id.to_string());
    copy_account(&account, &copied_account, &clean.path)?;
    let target = runtime(&target_root, id, socks.proxy())?;
    phase(root, report, "restored_boot")?;
    target
        .ensure_ready()
        .await
        .map_err(|_| "restored_boot_failed")?;
    let restored = guest(&target, VERIFY, &args).await?;
    if restored["complete"] != true
        || restored["uid"] != report["fixture"]["uid"]
        || restored["gid"] != report["fixture"]["gid"]
    {
        report["restored"] = restored;
        return Err("restored_verification_failed");
    }
    report["restored"] = restored;
    target
        .stop(StopMode::Graceful)
        .await
        .map_err(|_| "restored_stop_failed")?;
    report["allOwnedVmsStopped"] = true.into();
    report["proxyConnectionsRefused"] = socks.connects().len().into();
    report["networkEgressAllowed"] = false.into();
    report["complete"] = true.into();
    phase(root, report, "complete")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "boots isolated Mac VMs and preserves owned acceptance artifacts"]
async fn real_export_preserves_environment_without_any_resume_history() {
    let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/account-export-no-resume-20261020/real");
    private_dir(&parent).unwrap();
    let root = tempfile::Builder::new()
        .prefix("archive-export-")
        .tempdir_in(&parent)
        .unwrap()
        .keep()
        .canonicalize()
        .unwrap();
    println!("archive_export_artifacts={}", root.display());
    let mut report = json!({"schema":1,"complete":false,"existingAccountsTouched":false});
    if let Err(code) = acceptance(&root, &mut report).await {
        report["failedPhase"] = report["phase"].clone();
        report["error"] = code.into();
        phase(&root, &mut report, "failed").unwrap();
        panic!("archive_export_real_failed:{code}");
    }
}
