use std::time::Duration;

use cm_guest::mounts::{DesiredMounts, MountOwner, ShareRoot};
use cm_guest::{GuestClient, LineCallback, Output, OutputStream, RunOpts};
use tokio_util::sync::CancellationToken;

use serde::Deserialize;

use super::diagnostic::at;
use super::files::Plan;
use super::refusal::Refusal;
use super::{ExportFound, ExportGate, ExportPhase, ExportProgress};
use crate::error::{InstanceError, Result};
use crate::runtime::Inner;

const START_LIMIT: Duration = Duration::from_secs(180);
// Two passes over the files, and for a Linux that was forced off a replay and an e2fsck pass too.
const COPY_LIMIT: Duration = Duration::from_secs(5400);
// Reading the sign-in may first replay the journal of a Linux that was forced off.
const IDENTIFY_LIMIT: Duration = Duration::from_secs(300);
const PROGRAM: &str = include_str!("../../assets/cm-archive-copy.py");

/// The copier's answer when asked only who is signed in.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Identified {
    schema: u32,
    complete: bool,
    #[serde(default)]
    account: serde_json::Map<String, serde_json::Value>,
    /// Claude Code's second place, where it is signed in.
    #[serde(default)]
    second: serde_json::Map<String, serde_json::Value>,
    /// Folders of `codex --worktree` with files in them.
    #[serde(default)]
    codex_worktrees: u32,
}

/// The copier's identify answer; `Err` when it is not a complete one.
fn identified(output: &[u8]) -> std::result::Result<Identified, ()> {
    let identified: Identified = serde_json::from_slice(output).map_err(|_| ())?;
    if identified.schema != 1 || !identified.complete {
        return Err(());
    }
    Ok(identified)
}

impl Identified {
    /// The Claude addresses (Claude Code's own place and the second one), read as the account's
    /// own reader reads one.
    fn signed_in_emails(self) -> [Option<String>; 2] {
        [self.account, self.second].map(|fields| {
            let fields = serde_json::Value::Object(fields).to_string();
            crate::account::parse(&fields).map(|account| account.email)
        })
    }
}

/// The copier with its settings on stdin; `identify` only reads who is signed in.
fn copier(home: &str, identify: bool) -> String {
    let config = if identify {
        serde_json::json!({"home": home, "identify": true})
    } else {
        serde_json::json!({"home": home})
    };
    format!(
        "python3 -c {} <<'CM_ARCHIVE_CONFIG'\n{}\nCM_ARCHIVE_CONFIG\n",
        cm_guest::quote(PROGRAM),
        config
    )
}

/// A progress line of the worker, `cm-progress <copy|check> <done> <total>` on its stderr.
/// The worker is not trusted, so anything else is ignored and the numbers are only shown.
fn progress_line(line: &str) -> Option<(ExportPhase, u64, u64)> {
    let mut fields = line.strip_prefix("cm-progress ")?.split(' ');
    let phase = match fields.next()? {
        "copy" => ExportPhase::Copy,
        "check" => ExportPhase::Check,
        _ => return None,
    };
    let done = fields.next()?.parse::<u64>().ok()?;
    let total = fields.next()?.parse::<u64>().ok()?;
    if fields.next().is_some() || total == 0 {
        return None;
    }
    Some((phase, done.min(total), total))
}

/// The error of a copier run that did not complete: its own refusal code when it gave one.
fn refused(step: &'static str, output: &Output, otherwise: &'static str) -> InstanceError {
    match Refusal::parse(&output.stdout).filter(|_| !output.truncated) {
        Some(refusal) => refusal.into_error(step),
        None => super::failed(otherwise),
    }
}

fn on_line(progress: ExportProgress) -> LineCallback {
    Box::new(move |stream, line| {
        if stream == OutputStream::Stderr
            && let Some((phase, done, total)) = progress_line(line)
        {
            progress(phase, done, total);
        }
    })
}

/// Reads who is signed in and what a copy leaves out, asks `gate`, and only then copies; the
/// copier's proof and the address it read.
pub(super) async fn copy(
    inner: &Inner,
    plan: &Plan,
    cancel: &CancellationToken,
    progress: Option<ExportProgress>,
    gate: ExportGate<'_>,
) -> Result<(Vec<u8>, Option<String>)> {
    if cancel.is_cancelled() {
        return Err(super::failed("export cancelled"));
    }
    at(
        "prepare-hypervisor",
        inner.hypervisor.prepare(&plan.spec).await,
    )?;
    let vm = at(
        "launch-worker",
        inner.hypervisor.launch(plan.spec.clone()).await,
    )?;
    // Keeping these private transports alive without a gateway permits no network egress.
    let result = async {
        at("start-worker", vm.control.start().await)?;
        let client = tokio::time::timeout(START_LIMIT, async {
            loop {
                if let Ok(stream) = vm.guest.connect(22).await
                    && let Ok(client) = GuestClient::connect(stream, &plan.auth).await
                {
                    break client;
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        })
        .await
        .map_err(|_| InstanceError::Timeout {
            operation: "starting the isolated export worker",
            timeout: START_LIMIT,
        })?;
        vm.shares.admit_guest();
        let layout = vm.shares.guest_mounts();
        at(
            "mount-shares",
            cm_guest::mounts::apply(
                &client,
                &DesiredMounts {
                    root: ShareRoot {
                        fs_type: layout.fs_type,
                        source: layout.source,
                        path: layout.root,
                    },
                    owner: MountOwner {
                        user: plan.user.name.clone(),
                        uid: plan.user.uid,
                        home: plan.user.home.clone(),
                    },
                    binds: Vec::new(),
                    sessions_key: None,
                    session_files: Vec::new(),
                },
            )
            .await,
        )?;
        let answer = at(
            "identify-sign-in",
            client
                .run(
                    &copier(&plan.original_home, true),
                    RunOpts {
                        sudo: true,
                        timeout: IDENTIFY_LIMIT,
                        max_output: 16 * 1024,
                        on_line: None,
                    },
                )
                .await,
        )?;
        if !answer.status.is_success() || answer.truncated {
            return Err(refused(
                "identify-sign-in",
                &answer,
                "the isolated worker could not read the sign-in",
            ));
        }
        let identified =
            identified(&answer.stdout).map_err(|()| super::failed("invalid sign-in answer"))?;
        let worktrees = identified.codex_worktrees;
        let [email, second] = identified.signed_in_emails();
        let may_copy = |email: Option<&str>| gate(ExportFound::ClaudeSignIn(email));
        if !may_copy(email.as_deref()) || second.is_some_and(|second| !may_copy(Some(&second))) {
            tracing::info!("the account's Claude sign-in may not be copied; nothing was copied");
            return Err(InstanceError::CopyRestricted);
        }
        if worktrees > 0 && !gate(ExportFound::CodexWorktrees(worktrees)) {
            tracing::info!(worktrees, "Codex has worktrees here; nothing was copied");
            return Err(InstanceError::CodexWorktreesLeftOut(worktrees));
        }
        let output = at(
            "run-copier",
            client
                .run(
                    &copier(&plan.original_home, false),
                    RunOpts {
                        sudo: true,
                        timeout: COPY_LIMIT,
                        max_output: 64 * 1024,
                        on_line: progress.map(on_line),
                    },
                )
                .await,
        )?;
        if !output.status.is_success() || output.truncated {
            return Err(refused(
                "run-copier",
                &output,
                "the isolated disk copy did not complete",
            ));
        }
        Ok((output.stdout, email))
    };
    let result = tokio::select! {
        value = result => value,
        () = cancel.cancelled() => Err(super::failed("export cancelled")),
    };
    // Always reap the private worker before its disks or shares can be removed.
    vm.control.force_stop().await?;
    result
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::process::Command;

    use super::*;

    #[test]
    fn reads_the_address_from_a_complete_identify_answer_only() {
        let answer = |value: serde_json::Value| {
            identified(value.to_string().as_bytes()).map(Identified::signed_in_emails)
        };
        assert_eq!(
            answer(serde_json::json!({"schema": 1, "complete": true,
                "account": {"emailAddress": " Seat@Example.com "}})),
            Ok([Some("Seat@Example.com".into()), None])
        );
        assert_eq!(
            answer(
                serde_json::json!({"schema": 1, "complete": true, "account": {},
                "second": {"emailAddress": "desk@example.com"}})
            ),
            Ok([None, Some("desk@example.com".into())])
        );
        for nobody in [
            serde_json::json!({"schema": 1, "complete": true, "account": {}}),
            serde_json::json!({"schema": 1, "complete": true}),
            serde_json::json!({"schema": 1, "complete": true,
                "account": {"emailAddress": "not an address"}}),
        ] {
            assert_eq!(answer(nobody.clone()), Ok([None, None]), "{nobody}");
        }
        for broken in [
            serde_json::json!({"schema": 1, "complete": false, "error": "root_required"}),
            serde_json::json!({"schema": 2, "complete": true, "account": {}}),
            serde_json::json!(["schema"]),
        ] {
            assert_eq!(answer(broken.clone()), Err(()), "{broken}");
        }
        assert!(identified(b"not json").is_err());
    }

    #[test]
    fn reads_how_many_worktrees_a_copy_leaves_out() {
        let answer = |value: serde_json::Value| {
            identified(value.to_string().as_bytes()).map(|answer| answer.codex_worktrees)
        };
        let of =
            |count| serde_json::json!({"schema": 1, "complete": true, "codexWorktrees": count});
        assert_eq!(answer(of(3)), Ok(3));
        assert_eq!(answer(of(0)), Ok(0));
        assert_eq!(
            answer(serde_json::json!({"schema": 1, "complete": true})),
            Ok(0)
        );
        assert_eq!(answer(of(-1)), Err(()));
    }

    #[test]
    fn asks_the_copier_to_identify_or_to_copy() {
        let identify = copier("/home/user", true);
        assert!(identify.contains(r#"{"home":"/home/user","identify":true}"#));
        let copy = copier("/home/user", false);
        assert!(copy.contains("\n{\"home\":\"/home/user\"}\nCM_ARCHIVE_CONFIG\n"));
    }

    /// Calls a function of the copier with `arguments` (JSON) and prints its JSON result.
    fn copier_function(name: &str, arguments: &serde_json::Value) -> serde_json::Value {
        let program = format!(
            "import importlib.util, json, sys\n\
             spec = importlib.util.spec_from_file_location('copier', sys.argv[1])\n\
             copier = importlib.util.module_from_spec(spec)\n\
             spec.loader.exec_module(copier)\n\
             try:\n    result = copier.{name}(*json.loads(sys.argv[2]))\n\
             except copier.Refused as error:\n    result = {{'refused': str(error)}}\n\
             print(json.dumps(result))\n"
        );
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/cm-archive-copy.py");
        let output = cm_platform::std_child_output(
            Command::new("python3")
                .arg("-I")
                .arg("-c")
                .arg(program)
                .arg(path)
                .arg(arguments.to_string()),
        )
        .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    }

    #[test]
    fn the_copier_reads_only_the_address_and_follows_no_link() {
        let root = tempfile::tempdir().unwrap();
        let home = root.path().join("home/user");
        std::fs::create_dir_all(&home).unwrap();
        let read = || {
            copier_function(
                "claude_account",
                &serde_json::json!([root.path(), "/home/user"]),
            )
        };
        assert_eq!(read(), serde_json::json!({}), "no file: nobody");
        std::fs::write(
            home.join(".claude.json"),
            serde_json::json!({"projects": {}, "oauthAccount": {
                "emailAddress": "seat@example.com", "accountUuid": "x", "planDisplayName": "Team"}})
            .to_string(),
        )
        .unwrap();
        assert_eq!(
            read(),
            serde_json::json!({"emailAddress": "seat@example.com"})
        );
        for odd in [
            "[]".to_owned(),
            "{".to_owned(),
            serde_json::json!({"oauthAccount": "seat@example.com"}).to_string(),
            serde_json::json!({"oauthAccount": {"emailAddress": 7}}).to_string(),
            serde_json::json!({"oauthAccount": {"emailAddress": "a".repeat(255)}}).to_string(),
        ] {
            std::fs::write(home.join(".claude.json"), &odd).unwrap();
            assert_eq!(read(), serde_json::json!({}), "{odd}");
        }

        let elsewhere = root.path().join("elsewhere.json");
        std::fs::write(
            &elsewhere,
            serde_json::json!({"oauthAccount": {"emailAddress": "seat@example.com"}}).to_string(),
        )
        .unwrap();
        std::fs::remove_file(home.join(".claude.json")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, home.join(".claude.json")).unwrap();
        assert_eq!(read(), serde_json::json!({}), "a linked file");
        std::fs::remove_file(home.join(".claude.json")).unwrap();
        std::fs::rename(root.path().join("home"), root.path().join("real")).unwrap();
        std::os::unix::fs::symlink(root.path().join("real"), root.path().join("home")).unwrap();
        std::fs::write(
            root.path().join("real/user/.claude.json"),
            serde_json::json!({"oauthAccount": {"emailAddress": "seat@example.com"}}).to_string(),
        )
        .unwrap();
        assert_eq!(read(), serde_json::json!({}), "a linked folder");
    }

    #[test]
    fn the_copier_takes_identify_only_as_true() {
        let parse = |config: serde_json::Value| {
            copier_function("parameters", &serde_json::json!([config.to_string()]))
        };
        assert_eq!(
            parse(serde_json::json!({"home": "/home/user"})),
            serde_json::json!(["/home/user", false])
        );
        assert_eq!(
            parse(serde_json::json!({"home": "/home/user", "identify": true})),
            serde_json::json!(["/home/user", true])
        );
        for refused in [
            serde_json::json!({"home": "/home/user", "identify": false}),
            serde_json::json!({"home": "/home/user", "identify": 1}),
            serde_json::json!({"home": "/home/user", "other": true}),
        ] {
            assert_eq!(
                parse(refused.clone()),
                serde_json::json!({"refused": "invalid_request"}),
                "{refused}"
            );
        }
    }

    #[test]
    fn the_copier_replays_only_a_file_system_left_mounted() {
        let replays = |state: &str, features: &str| {
            copier_function(
                "needs_replay",
                &serde_json::json!([{"Filesystem state": state, "Filesystem features": features}]),
            )
        };
        let supported = "has_journal ext_attr resize_inode dir_index orphan_file filetype \
                         extent 64bit flex_bg metadata_csum_seed sparse_super large_file \
                         huge_file dir_nlink extra_isize metadata_csum";
        assert_eq!(replays("clean", supported), false, "closed cleanly");
        for left in [
            "needs_recovery orphan_present",
            "needs_recovery",
            "orphan_present",
        ] {
            assert_eq!(
                replays("clean", &format!("{supported} {left}")),
                true,
                "left mounted: {left}"
            );
        }
        let unclean = format!("{supported} needs_recovery");
        for (state, features) in [
            ("clean with errors", unclean.clone()),
            ("not clean", unclean.clone()),
            ("not clean with errors", unclean.clone()),
            ("", unclean.clone()),
            ("clean", format!("{unclean} encrypt")),
            ("clean", unclean.replace("has_journal ", "")),
        ] {
            assert_eq!(
                replays(state, &features),
                false,
                "left for the checks to refuse: {state} / {features}"
            );
        }
    }

    #[test]
    fn the_copier_replays_only_an_internal_journal_of_known_size() {
        let size = |fields: serde_json::Value| {
            copier_function("journal_bytes", &serde_json::json!([fields]))
        };
        let internal =
            |total: &str| serde_json::json!({"Journal inode": "8", "Total journal size": total});
        assert_eq!(size(internal("8M")), 8 << 20);
        assert_eq!(size(internal("512k")), 512 << 10);
        let refused = serde_json::json!({"refused": "unsupported_ext4_journal"});
        for odd in [
            internal("8G"),
            internal("8"),
            internal(""),
            serde_json::json!({"Journal inode": "0", "Total journal size": "8M"}),
            serde_json::json!({"Journal inode": "8", "Total journal size": "8M",
                "Journal device": "0x0801"}),
            serde_json::json!({"Journal inode": "8", "Total journal size": "8M",
                "Journal UUID": "0a1b"}),
            serde_json::json!({"Total journal size": "8M"}),
        ] {
            assert_eq!(size(odd.clone()), refused, "{odd}");
        }
    }

    #[test]
    fn the_copier_tells_recorded_errors_from_a_state_left_unclean() {
        let check = |state: &str| {
            copier_function(
                "require_clean",
                &serde_json::json!([{"Filesystem state": state}]),
            )
        };
        assert_eq!(check("clean"), serde_json::Value::Null);
        for state in ["clean with errors", "not clean with errors"] {
            assert_eq!(
                check(state),
                serde_json::json!({"refused": "source_filesystem_errors"}),
                "{state}"
            );
        }
        for state in ["not clean", ""] {
            assert_eq!(
                check(state),
                serde_json::json!({"refused": "source_filesystem_not_clean"}),
                "{state}"
            );
        }
    }

    #[test]
    fn reads_only_well_formed_progress_lines() {
        assert_eq!(
            progress_line("cm-progress copy 10 40"),
            Some((ExportPhase::Copy, 10, 40))
        );
        assert_eq!(
            progress_line("cm-progress check 90 40"),
            Some((ExportPhase::Check, 40, 40))
        );
        for line in [
            "cm-progress copy 10",
            "cm-progress copy 10 0",
            "cm-progress copy -1 4",
            "cm-progress copy 1 4 5",
            "cm-progress erase 1 4",
            "progress copy 1 4",
            "cm-progress copy 1 18446744073709551616",
        ] {
            assert_eq!(progress_line(line), None, "{line}");
        }
    }
}
