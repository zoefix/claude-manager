//! `system.json`: versions, this computer's system, and how each account is doing. Everything
//! here is masked again with the logs, so the sign-in a Linux account uses never leaves.

use std::collections::HashMap;
use std::path::PathBuf;

use cm_instance::{DiskLocation, InstanceDir};
use cm_model::{DiskLocationId, Instance};
use cm_proto::AuthState;
use serde::Serialize;
use serde_json::{Value, json};

use super::collect;
use crate::account_files;
use crate::daemon::Daemon;
use crate::views;

/// What is said of the disk an account's Linux is on. Where it is stays out: a person named that.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Disk {
    place: DiskPlace,
    /// It can't be reached, such as while it is not connected, or the account's files are gone.
    missing: bool,
    /// It can be unplugged; `None` when that can't be told.
    external: Option<bool>,
    file_system: Option<String>,
    /// The account's folder there, with the logs beside its disk, while that can be read.
    #[serde(skip)]
    pub(super) folder: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
enum DiskPlace {
    DataFolder,
    Elsewhere,
}

/// The disks of `instances`, in the same order.
pub(super) async fn disks(daemon: &Daemon, instances: &[Instance]) -> Vec<Disk> {
    // Each place once, however many accounts are there.
    let places: HashMap<Option<DiskLocationId>, Option<DiskLocation>> = instances
        .iter()
        .map(|instance| (instance.disk_location, daemon.disk_locations.of(instance)))
        .collect();
    let looks = places
        .into_iter()
        .map(|(id, place)| async move { (id, look(daemon, place).await) });
    let found: HashMap<Option<DiskLocationId>, Disk> =
        futures::future::join_all(looks).await.into_iter().collect();
    let accounts = instances.iter().map(|instance| {
        let disk = found[&instance.disk_location].clone();
        account_disk(daemon.disk_locations.dir(instance), disk)
    });
    futures::future::join_all(accounts).await
}

/// `None` is the data folder.
async fn look(daemon: &Daemon, place: Option<DiskLocation>) -> Disk {
    let (place, folder, missing) = match place {
        Some(place) => {
            let missing = account_files::check_place(&place).await.is_err();
            (DiskPlace::Elsewhere, place.root, missing)
        }
        None => {
            let data = daemon.paths.data_dir().to_owned();
            (DiskPlace::DataFolder, data, false)
        }
    };
    let facts = if missing {
        None
    } else {
        account_files::within_limit(move || cm_platform::disk_facts(&folder))
            .await
            .and_then(Result::ok)
    };
    Disk {
        place,
        missing,
        external: facts.as_ref().map(|facts| facts.is_external),
        file_system: facts.map(|facts| facts.file_system),
        folder: None,
    }
}

/// The disk of the account at `dir`, in the place that `disk` tells of.
async fn account_disk(dir: InstanceDir, disk: Disk) -> Disk {
    let vm = dir.vm();
    if disk.missing || dir.location().is_none() {
        let folder = (!disk.missing).then_some(vm);
        return Disk { folder, ..disk };
    }
    // Another disk may still hang here, which must not hold up the report.
    let folder = account_files::within_limit(move || {
        collect::read_ahead(&vm);
        vm
    })
    .await;
    let missing = folder.is_none() || account_files::check_account(&dir).await.is_err();
    Disk {
        missing,
        folder,
        ..disk
    }
}

/// The language the person uses the app in, such as `zh-TW`.
pub(super) fn language(daemon: &Daemon) -> String {
    let preference = daemon.preferences.borrow().language;
    let language = preference.resolve(cm_platform::system_locale().as_deref());
    serde_json::to_value(language)
        .ok()
        .and_then(|value| value.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// `disks` are those of `instances`.
pub(super) fn describe(daemon: &Daemon, instances: &[Instance], disks: &[Disk], os: &str) -> Value {
    let status = views::system_status(daemon);
    let auth = daemon.auth.status();
    let accounts: Vec<Value> = instances
        .iter()
        .zip(disks)
        .map(|(instance, disk)| {
            let mut state = daemon
                .instances
                .get(instance.id)
                .map(|handle| {
                    let mut status = handle.status();
                    if let Some(codex) = &mut status.codex {
                        crate::codex::make_nameless(codex);
                    }
                    serde_json::to_value(status).unwrap_or(Value::Null)
                })
                .unwrap_or(Value::Null);
            if let Some(object) = state.as_object_mut() {
                let signed_in = object
                    .remove("signedInAs")
                    .is_some_and(|value| !value.is_null());
                object.insert("claudeSignedIn".into(), Value::Bool(signed_in));
            }
            json!({
                "id": instance.id,
                "slot": instance.slot.get(),
                "hasProxy": instance.proxy_id.is_some(),
                "disk": disk,
                "status": state,
            })
        })
        .collect();
    json!({
        "app": {
            "version": cm_proto::VERSION,
            "protocol": cm_proto::PROTOCOL_VERSION,
            "profile": status.profile,
            "runtime": status.runtime,
            "platform": crate::auth::device::platform(),
            "os": os,
            "arch": std::env::consts::ARCH,
            "language": language(daemon),
        },
        "daemon": {
            "pid": status.pid,
            "startedAt": status.started_at,
            "recoveredFromCrash": status.recovered_from_crash,
            "sessions": status.sessions,
        },
        "signIn": {
            "state": auth.state,
            "offlineSince": auth.offline_since,
            "isSignedIn": auth.state != AuthState::SignedOut,
        },
        "accounts": accounts,
    })
}

/// How the setup program's last update ended, from `installer\update-status.txt` beside the
/// programs: its attempt, version, result, the stage it stopped at and whether files changed.
pub(super) async fn windows_setup() -> Option<Value> {
    #[cfg(windows)]
    {
        tokio::task::spawn_blocking(read_setup_status)
            .await
            .ok()
            .flatten()
    }
    #[cfg(not(windows))]
    None
}

#[cfg(windows)]
fn read_setup_status() -> Option<Value> {
    use std::io::Read;
    let program = cm_platform::without_verbatim_prefix(&std::env::current_exe().ok()?);
    let path = program
        .parent()?
        .join("installer")
        .join("update-status.txt");
    let mut text = String::new();
    std::fs::File::open(path)
        .ok()?
        .take(4096)
        .read_to_string(&mut text)
        .ok()?;
    Some(setup_status(&text))
}

/// The record's known fields; a detail that is a path keeps only its last name.
#[cfg(any(windows, test))]
fn setup_status(text: &str) -> Value {
    let mut status = serde_json::Map::new();
    for (key, value) in text.lines().filter_map(|line| line.split_once('=')) {
        if !matches!(
            key,
            "attempt" | "version" | "result" | "stage" | "changed" | "detail"
        ) {
            continue;
        }
        let value = value.trim();
        let value = if key == "detail" {
            value.rsplit(['\\', '/']).next().unwrap_or_default()
        } else {
            value
        };
        status.insert(key.into(), Value::String(value.chars().take(200).collect()));
    }
    Value::Object(status)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on_an_external_disk() -> Disk {
        Disk {
            place: DiskPlace::Elsewhere,
            missing: false,
            external: Some(true),
            file_system: Some("APFS".into()),
            folder: None,
        }
    }

    #[test]
    fn a_disk_says_what_it_is_on_and_not_where() {
        let there = Disk {
            folder: Some("/Volumes/Jane/Claude Manager Linux/account".into()),
            ..on_an_external_disk()
        };
        assert_eq!(
            json!(there),
            json!({"place": "elsewhere", "missing": false, "external": true,
                "fileSystem": "APFS"})
        );
        let unknown = Disk {
            place: DiskPlace::DataFolder,
            external: None,
            file_system: None,
            ..there
        };
        assert_eq!(
            json!(unknown),
            json!({"place": "dataFolder", "missing": false, "external": null,
                "fileSystem": null})
        );
    }

    #[tokio::test]
    async fn an_account_whose_files_are_gone_still_has_its_logs() {
        let root = tempfile::tempdir().unwrap();
        let mounted = root.path().canonicalize().unwrap();
        let location = cm_instance::testing::disk_location(&mounted);
        let id = uuid::Uuid::new_v4();
        let dir = InstanceDir::new(&mounted.join("instances"), id).at(Some(location));
        let vm = dir.vm();
        std::fs::create_dir(&vm).unwrap();

        let new = account_disk(dir.clone(), on_an_external_disk()).await;
        assert!(!new.missing, "Linux was not made yet");
        assert_eq!(new.folder.as_deref(), Some(vm.as_path()));

        std::fs::create_dir_all(dir.root()).unwrap();
        std::fs::write(dir.record(), "{}").unwrap();
        let gone = account_disk(dir.clone(), on_an_external_disk()).await;
        assert!(gone.missing);
        assert_eq!(gone.folder.as_deref(), Some(vm.as_path()));

        let away = Disk {
            missing: true,
            ..on_an_external_disk()
        };
        let away = account_disk(dir, away).await;
        assert!(away.missing);
        assert_eq!(away.folder, None);
    }

    #[test]
    fn the_setup_record_keeps_its_fields_and_no_folders() {
        let status = setup_status(
            "attempt=20261118130347\r\nversion=0.1.33\r\nresult=failed\r\nstage=runtime\r\nchanged=1\r\ndetail=C:\\Users\\someone\\Apps\\Claude Manager\\installer\\runtime-install.log\r\nother=x\r\n",
        );
        assert_eq!(
            status,
            json!({"attempt": "20261118130347", "version": "0.1.33", "result": "failed",
                "stage": "runtime", "changed": "1", "detail": "runtime-install.log"})
        );
    }
}
