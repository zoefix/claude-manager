//! Exporting the Linux disk without conversations: after Linux was forced off with its file
//! system still mounted, and after a clean stop. The forced-off export is booted to check its
//! files; the original disk must stay byte-for-byte the same throughout. In between, the copier's
//! replay runs in Linux against small damaged images, and last a root file system that recorded
//! an error must still be refused.

use std::fs::File;
use std::io::Read;
use std::os::unix::fs::{DirBuilderExt, FileExt};
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{Context, bail};
use base64::Engine;
use cm_instance::{ExportFound, InstanceRuntime, StopMode};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use crate::env::Env;
use crate::{guest, power};

const SESSION: &str = "7f1d8c52-3c1e-4f43-9d2f-2b8f5b7f0e11";
const COPIER: &str = include_str!("../../assets/cm-archive-copy.py");
const FAULTS: &str = include_str!("export_faults.py");

/// What the root file system's superblock says about how it was closed.
#[derive(Debug, PartialEq, Eq)]
struct RootState {
    needs_recovery: bool,
    orphan_present: bool,
    valid: bool,
}

pub async fn export(env: &mut Env) -> anyhow::Result<()> {
    power::create(env).await?;
    let runtime = env.runtime(0);
    let nonce = uuid::Uuid::new_v4().simple().to_string();
    power::boot(env, &runtime, "boot").await?;
    let written = guest::sh(&runtime, &fixture(&nonce)).await?;
    env.report.check(
        "fixture written, then Linux forced off",
        written.stdout.trim() == "written",
        format!("{}{}", written.stdout.trim(), written.stderr.trim()),
    );
    runtime.stop(StopMode::Force).await?;
    let disk = env.path(&format!("instances/{}/vm/disk.img", env.id));
    let forced = root_state(&disk)?;
    env.report.check(
        "forced off: the root file system was left mounted",
        forced.needs_recovery && forced.valid,
        format!("{forced:?}"),
    );
    let before = whole_hash(&disk)?;

    let exported = export_once(env, &runtime, "forced").await;
    let after = whole_hash(&disk)?;
    env.report.check(
        "the original disk is unchanged by the export",
        after == before && root_state(&disk)? == forced,
        format!("sha256 {before} -> {after}"),
    );
    let exported = exported?;
    let state = root_state(&exported)?;
    env.report.check(
        "the export's file system is closed cleanly",
        !state.needs_recovery && !state.orphan_present && state.valid,
        format!("{state:?}"),
    );
    check_boots(env, &runtime, &disk, &exported, &nonce).await?;

    // Linux replays its own journal on this boot; a clean stop then needs no replay.
    power::boot(env, &runtime, "boot the original again").await?;
    let faults = faults(env, &runtime).await;
    power::stop(env, &runtime).await?;
    faults?;
    let clean = root_state(&disk)?;
    env.report.check(
        "stopped cleanly: nothing left to replay",
        !clean.needs_recovery && !clean.orphan_present && clean.valid,
        format!("{clean:?}"),
    );
    let before = whole_hash(&disk)?;
    let exported = export_once(env, &runtime, "clean").await;
    env.report.check(
        "the original disk is unchanged by the second export",
        whole_hash(&disk)? == before,
        "sha256 compared",
    );
    exported?;
    refuses_recorded_errors(env, &runtime).await?;
    for name in ["forced", "clean", "errors"] {
        std::fs::remove_dir_all(env.path(&format!("export-{name}")))?;
    }
    Ok(())
}

/// A root file system that recorded an error is still refused, and named as damaged. This
/// leaves the throwaway account's disk marked.
async fn refuses_recorded_errors(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    power::boot(env, runtime, "boot to record a file system error").await?;
    let marked = guest::root(
        runtime,
        "echo cm-export-test > /sys/fs/ext4/$(basename $(findmnt -no SOURCE /))/trigger_fs_error \
         && sync && echo marked",
    )
    .await?;
    runtime.stop(StopMode::Force).await?;
    let state = root_state(&env.path(&format!("instances/{}/vm/disk.img", env.id)))?;
    let workspace = private_workspace(env, "errors")?;
    let result = runtime
        .export_disk_without_sessions(workspace, &CancellationToken::new(), None, &|_| true)
        .await;
    env.report.check(
        "an export of a Linux that recorded errors is refused as damaged",
        !state.valid
            && matches!(&result, Err(error) if cm_instance::export_found_damaged_disk(error)),
        format!(
            "{} {state:?}: {:?}",
            marked.stdout.trim(),
            result.map(|exported| exported.report)
        ),
    );
    Ok(())
}

fn private_workspace(env: &Env, name: &str) -> anyhow::Result<PathBuf> {
    let workspace = env.path(&format!("export-{name}"));
    if workspace.exists() {
        std::fs::remove_dir_all(&workspace)?;
    }
    std::fs::DirBuilder::new().mode(0o700).create(&workspace)?;
    Ok(workspace.canonicalize()?)
}

/// Files to find again in the copy, conversations it must leave out, and a deleted file still
/// held open, which leaves an orphan for the next mount to clean up.
fn fixture(nonce: &str) -> String {
    format!(
        r#"set -e
mkdir -p ~/cm-export ~/.claude/projects/-cm-export
printf %s {nonce} > ~/cm-export/marker
printf '{{"type":"user","sessionId":"{SESSION}","message":"CM_EXPORT_HISTORY"}}\n' > ~/.claude/projects/-cm-export/{SESSION}.jsonl
printf '{{"sessionId":"{SESSION}","display":"x","project":"/cm-export","timestamp":1}}\n' > ~/.claude/history.jsonl
mkdir -p -m 700 ~/.claude-desktop/projects.kept-0a1b2c3d/-cm-export
ln -s "$HOME/.claude/projects" ~/.claude-desktop/projects
ln -s "$HOME/.claude/history.jsonl" ~/.claude-desktop/history.jsonl
ln -s "$HOME/.claude/tasks" ~/.claude-desktop/tasks
cp ~/.claude/projects/-cm-export/{SESSION}.jsonl ~/.claude-desktop/projects.kept-0a1b2c3d/-cm-export/
printf '{{"oauthAccount":{{"emailAddress":"desk@example.com"}}}}' > ~/.claude-desktop/.claude.json
printf '{{"made":"up"}}' > ~/.claude-desktop/.credentials.json
head -c 1048576 /dev/urandom > ~/cm-export/held
setsid -f sh -c 'exec 3<"$HOME/cm-export/held"; rm "$HOME/cm-export/held"; exec sleep 3600' </dev/null >/dev/null 2>&1
for _ in 1 2 3 4 5 6 7 8 9 10; do [ -e ~/cm-export/held ] || break; sleep 0.2; done
[ ! -e ~/cm-export/held ]
sync
echo written
"#
    )
}

/// The copier's replay against small images in Linux itself, damaged ones among them.
async fn faults(env: &mut Env, runtime: &InstanceRuntime) -> anyhow::Result<()> {
    let encode = |text: &str| base64::engine::general_purpose::STANDARD.encode(text);
    let ran = guest::root(
        runtime,
        &format!(
            "echo {} | base64 -d > /run/cm-export-faults.py && python3 -I /run/cm-export-faults.py {}; \
             status=$?; rm -f /run/cm-export-faults.py; exit $status",
            encode(FAULTS),
            encode(COPIER)
        ),
    )
    .await?;
    let results: Value = serde_json::from_str(ran.stdout.trim())
        .with_context(|| format!("fault check output: {}{}", ran.stdout, ran.stderr))?;
    let tidy = |case: &Value| case["cleanedUp"] == true && case["sourceUnchanged"] == true;
    for (name, case, files, replayed) in [
        (
            "a file system closed cleanly is read as it is",
            "clean",
            json!(["a", "a/victim", "b", "b/marker"]),
            false,
        ),
        (
            "one left mounted is read replayed, with its last files",
            "leftMounted",
            json!(["a", "a/victim", "b", "b/late", "b/marker"]),
            true,
        ),
    ] {
        let case = &results[case];
        env.report.check(
            name,
            case["files"] == files && case["replayed"] == replayed && tidy(case),
            case.to_string(),
        );
    }
    // `views`: how many replay views were made before the refusal, when that matters.
    for (name, case, code, views) in [
        (
            "one left mounted and damaged is refused as damaged",
            "leftMountedDamaged",
            "source_filesystem_damaged",
            None,
        ),
        (
            "without e2fsck, reading the files still refuses the same damage",
            "leftMountedDamagedUnchecked",
            "filesystem_read_failed",
            Some(1),
        ),
        (
            "one left mounted with recorded errors is refused as damaged",
            "leftMountedWithErrors",
            "source_filesystem_errors",
            None,
        ),
        (
            "stored mount options are refused before any replay",
            "leftMountedWithMountOptions",
            "unsupported_ext4_mount_options",
            Some(0),
        ),
        (
            "a journal on another device is refused before any replay",
            "leftMountedWithOutsideJournal",
            "unsupported_ext4_journal",
            Some(0),
        ),
        (
            "too little room for the replay is refused before it starts, not as damage",
            "leftMountedNoRoomBefore",
            "source_recovery_no_room",
            Some(0),
        ),
        (
            "room running out during the replay is refused, not as damage",
            "leftMountedNoRoomDuring",
            "source_recovery_no_room",
            Some(1),
        ),
        (
            "a directory that can't be read is refused, not skipped",
            "unreadableDirectory",
            "filesystem_read_failed",
            None,
        ),
    ] {
        let case = &results[case];
        env.report.check(
            name,
            case["refused"] == code
                && views.is_none_or(|views: u64| case["views"] == views)
                && tidy(case),
            case.to_string(),
        );
    }
    env.report.check(
        "no replay view or its store is left behind",
        results["noDeviceLeft"] == true && results["noStoreLeft"] == true,
        format!(
            "devices: {}, stores: {}",
            results["noDeviceLeft"], results["noStoreLeft"]
        ),
    );
    Ok(())
}

async fn export_once(
    env: &mut Env,
    runtime: &InstanceRuntime,
    name: &str,
) -> anyhow::Result<PathBuf> {
    let workspace = private_workspace(env, name)?;
    let asked = std::sync::Mutex::new(Vec::new());
    let started = Instant::now();
    let result = runtime
        .export_disk_without_sessions(
            workspace.clone(),
            &CancellationToken::new(),
            None,
            &|found| {
                if let ExportFound::ClaudeSignIn(email) = found {
                    asked
                        .lock()
                        .expect("not poisoned")
                        .push(email.map(str::to_owned));
                }
                true
            },
        )
        .await;
    let asked = asked.into_inner().expect("not poisoned");
    env.report.check(
        &format!("both places' accounts are asked about before the {name} export"),
        asked == [None, Some("desk@example.com".to_owned())],
        format!("{asked:?}"),
    );
    let seconds = started.elapsed().as_secs_f64();
    match result {
        Ok(exported) => {
            let replayed = exported.report["journalReplayed"] == true;
            env.report.check(
                &format!("export after a {name} stop"),
                replayed == (name == "forced"),
                format!(
                    "{seconds:.1}s, journal replayed: {replayed}, report {}",
                    exported.report
                ),
            );
            Ok(exported.path)
        }
        Err(error) => {
            env.report.check(
                &format!("export after a {name} stop"),
                false,
                format!("{seconds:.1}s: {error:#}"),
            );
            bail!("the {name} export failed")
        }
    }
}

/// Boots the export in place of the account's disk and reads the fixture back.
async fn check_boots(
    env: &mut Env,
    runtime: &InstanceRuntime,
    disk: &Path,
    exported: &Path,
    nonce: &str,
) -> anyhow::Result<()> {
    let original = disk.with_file_name("disk.forced.img");
    std::fs::rename(disk, &original)?;
    std::fs::rename(exported, disk)?;
    let result = async {
        power::boot(env, runtime, "boot the export").await?;
        let ran = guest::sh(
            runtime,
            &format!(
                r#"test "$(cat ~/cm-export/marker)" = {nonce} && echo marker
test ! -e ~/.claude/projects/-cm-export/{SESSION}.jsonl && echo conversation-left-out
test ! -e ~/.claude/history.jsonl && echo history-left-out
test ! -e ~/cm-export/held && echo orphan-gone
grep -q desk@example.com ~/.claude-desktop/.claude.json && test -f ~/.claude-desktop/.credentials.json && echo second-sign-in
test ! -e ~/.claude-desktop/projects.kept-0a1b2c3d && test ! -e ~/.claude-desktop/projects/-cm-export/{SESSION}.jsonl && echo second-conversations-left-out"#
            ),
        )
        .await?;
        let found: Vec<&str> = ran.stdout.lines().collect();
        env.report.check(
            "the export boots with its files and without conversations",
            found
                == [
                    "marker",
                    "conversation-left-out",
                    "history-left-out",
                    "orphan-gone",
                    "second-sign-in",
                    "second-conversations-left-out",
                ],
            format!("{found:?}"),
        );
        power::stop(env, runtime).await
    }
    .await;
    std::fs::remove_file(disk)?;
    std::fs::rename(&original, disk)?;
    result
}

fn root_state(path: &Path) -> anyhow::Result<RootState> {
    let file = File::open(path)?;
    let mut header = [0; 92];
    file.read_exact_at(&mut header, 512)?;
    if &header[..8] != b"EFI PART" {
        bail!("no GPT on {}", path.display());
    }
    let field = |bytes: &[u8], at: usize, width: usize| {
        bytes[at..at + width]
            .iter()
            .rev()
            .fold(0_u64, |value, byte| value << 8 | u64::from(*byte))
    };
    let (entries, count, size) = (
        field(&header, 72, 8),
        field(&header, 80, 4),
        field(&header, 84, 4),
    );
    let mut table = vec![0; usize::try_from(count * size)?];
    file.read_exact_at(&mut table, entries * 512)?;
    for entry in table.chunks(usize::try_from(size)?) {
        let first = field(entry, 32, 8);
        if entry[..16].iter().all(|byte| *byte == 0) || first == 0 {
            continue;
        }
        let mut block = [0; 1024];
        file.read_exact_at(&mut block, first * 512 + 1024)?;
        if field(&block, 0x38, 2) != 0xef53 {
            continue;
        }
        let incompatible = field(&block, 0x60, 4);
        let read_only = field(&block, 0x64, 4);
        return Ok(RootState {
            needs_recovery: incompatible & 0x4 != 0,
            orphan_present: read_only & 0x1_0000 != 0,
            valid: field(&block, 0x3a, 2) == 1,
        });
    }
    bail!("no ext4 partition on {}", path.display())
}

fn whole_hash(path: &Path) -> anyhow::Result<String> {
    let mut file = File::open(path).with_context(|| format!("hashing {}", path.display()))?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 8 << 20];
    loop {
        let count = file.read(&mut buffer)?;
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
