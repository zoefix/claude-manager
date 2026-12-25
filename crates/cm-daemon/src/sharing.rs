//! What each account's Linux sees of the Mac: its shared folders and its conversations.
//!
//! The configuration is turned into one target per account and handed to its runtime, which
//! applies it at once while Linux runs (and at the next start otherwise). Only folders that are
//! still the ones that were shared, and that the folder rules still allow, are passed on; a
//! folder inside another shared one is covered by it, so the folders never overlap. Every
//! account that sees a folder may change it, unless the folder is read-only for that account.
//! Folders that cannot be used for now are handed over once they can ([`recheck`]), and how long
//! they were out is kept for the log and Shared Folders ([`outages`]); an account about to work
//! on a collaboration task gets the task's folder by itself ([`tasks`]).

mod outages;
mod recheck;
mod tasks;

use std::path::PathBuf;
use std::time::Duration;

use cm_instance::FolderIdentity;
use cm_model::{FolderId, Instance, InstanceId};
use cm_platform::FolderRules;
use cm_proto::{ApiError, FolderCause, FolderState};
use cm_store::FolderRecord;

pub(crate) use self::outages::Outages;
pub(crate) use self::recheck::follow;
pub(crate) use self::tasks::{share_for_task, shareable};
use crate::daemon::Daemon;
use crate::folder_health::{self, folder_health};
use crate::handlers::folders::is_inside;
use crate::instance::InstanceHandle;
use crate::runtime::{SharingTarget, TargetFolder};

/// How long a change may take to reach running accounts before the request answers anyway.
const APPLY_LIMIT: Duration = Duration::from_secs(30);

/// A shared folder that some accounts may change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WritableFolder {
    pub(crate) folder: FolderId,
    /// Canonical path on the Mac.
    pub(crate) path: String,
    /// Never empty.
    pub(crate) writers: Vec<InstanceId>,
}

/// Every shared folder that some account may change, with those accounts: the Mac folders a
/// Linux VM can write to. Folders read-only for everyone are left out. A folder is listed
/// whether or not it is usable right now (missing or replaced folders reach no VM until they
/// are shared again), so the list errs on the side of including too much.
pub(crate) fn writable(records: &[FolderRecord]) -> Vec<WritableFolder> {
    records
        .iter()
        .filter_map(|record| {
            let writers: Vec<InstanceId> = record.writers().collect();
            (!writers.is_empty()).then(|| WritableFolder {
                folder: record.folder.id,
                path: record.folder.path.clone(),
                writers,
            })
        })
        .collect()
}

/// Hands every account its current target and waits (bounded) until they are applied, so a
/// session started right after a change sees it.
pub(crate) async fn sync(daemon: &Daemon) {
    let waits = hand_out(daemon).await;
    for (id, handle, generation) in waits {
        let Some(sharing) = handle.account().and_then(|account| account.sharing()) else {
            continue;
        };
        if !sharing.applied(generation, APPLY_LIMIT).await {
            tracing::warn!(instance = %id, "shared folders took too long to apply");
        }
    }
}

/// Works out every account's target from the settings as they are now and hands it over;
/// returns what to wait for. One at a time, so the last target handed over always comes from
/// the newest settings. The git guard has the same settings first, so Linux never writes a
/// folder the guard does not watch.
async fn hand_out(daemon: &Daemon) -> Vec<(InstanceId, InstanceHandle, u64)> {
    let _updating = daemon.sharing_updates.lock().await;
    let (instances, records) = match crate::guard::read_for_sharing(daemon).await {
        Ok(loaded) => loaded,
        Err(error) => {
            tracing::warn!(code = %error.code, "could not read the shared folders");
            return Vec::new();
        }
    };
    let rules = daemon.folder_rules();
    let usable = tokio::task::spawn_blocking(move || usable_folders(records, &rules)).await;
    let usable = match usable {
        Ok(usable) => usable,
        Err(error) => {
            tracing::warn!(error = %crate::errors::Chain(&error), "could not check the shared folders");
            return Vec::new();
        }
    };
    let conversation_sync = daemon.preferences.borrow().conversation_sync;
    let disk_roots = daemon.disk_locations.roots();
    let mut waits = Vec::new();
    for instance in &instances {
        let Some(handle) = daemon.instances.get(instance.id) else {
            continue;
        };
        let Some(sharing) = handle.account().and_then(|account| account.sharing()) else {
            continue;
        };
        let mut target = target(instance, &usable, conversation_sync);
        target.disk_roots.clone_from(&disk_roots);
        let generation = sharing.set(target);
        waits.push((instance.id, handle.clone(), generation));
    }
    waits
}

/// The shared folders an account's conversation view is made of, as it would be now whether
/// or not its Linux runs: its usable folders, outermost only, each as Linux and this computer
/// name it.
pub(crate) async fn conversation_rules(
    daemon: &Daemon,
    instance: &Instance,
) -> Result<cm_conversations::Rules, ApiError> {
    let id = instance.id;
    let records = daemon.store.call(|store| store.list_folders()).await?;
    let records: Vec<FolderRecord> = records
        .into_iter()
        .filter(|record| record.instances.contains(&id))
        .collect();
    let rules = daemon.folder_rules();
    let instance = instance.clone();
    tokio::task::spawn_blocking(move || {
        let usable = usable_folders(records, &rules);
        let folders = target(&instance, &usable, false)
            .folders
            .iter()
            .filter_map(|folder| cm_instance::conversation_folder(&folder.path))
            .collect();
        cm_conversations::Rules::new(folders)
    })
    .await
    .map_err(|error| crate::errors::internal("checking the shared folders stopped", &error))
}

/// Folders as shared, still in place, and still allowed. Blocking.
fn usable_folders(records: Vec<FolderRecord>, rules: &FolderRules) -> Vec<FolderRecord> {
    records
        .into_iter()
        .filter(|record| unusable(record, rules).is_none())
        .collect()
}

/// Why a shared folder cannot reach Linux now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Unusable {
    /// `forbidden` (the rules no longer allow it), `missing`, `changed` or `inaccessible`.
    pub(crate) why: &'static str,
    pub(crate) cause: Option<FolderCause>,
    /// The system's name for the error, such as `EPERM`.
    pub(crate) errno: Option<String>,
}

impl Unusable {
    /// `cause` as the log and errors name it.
    pub(crate) fn reason(&self) -> Option<&'static str> {
        self.cause.map(folder_health::reason)
    }
}

/// Why a shared folder cannot reach Linux now, if it cannot: the rules no longer allow it, or it
/// is not there as it was shared. Blocking.
fn unusable(record: &FolderRecord, rules: &FolderRules) -> Option<Unusable> {
    if rules.check(&record.folder.path).is_err() {
        return Some(Unusable {
            why: "forbidden",
            cause: None,
            errno: None,
        });
    }
    let health = folder_health(&record.folder);
    let why = match health.state {
        FolderState::Ok => return None,
        FolderState::Missing => "missing",
        FolderState::Changed => "changed",
        FolderState::Inaccessible => "inaccessible",
    };
    Some(Unusable {
        why,
        cause: health.cause,
        errno: health.os_error.map(|error| error.code),
    })
}

/// Leaves out the folders that hold accounts' disks, which [`hand_out`] adds.
fn target(instance: &Instance, usable: &[FolderRecord], conversation_sync: bool) -> SharingTarget {
    let mut records: Vec<&FolderRecord> = usable
        .iter()
        .filter(|record| record.instances.contains(&instance.id))
        .collect();
    records.sort_unstable_by(|first, second| first.folder.path.cmp(&second.folder.path));
    records.dedup_by(|first, second| first.folder.path == second.folder.path);
    // Folders shared before overlaps were refused: only the outer one reaches Linux, read-only
    // unless this account may change it.
    let outermost: Vec<TargetFolder> = records
        .iter()
        .filter(|record| {
            !records
                .iter()
                .any(|other| is_inside(&record.folder.path, &other.folder.path))
        })
        .map(|record| TargetFolder {
            path: PathBuf::from(&record.folder.path),
            identity: FolderIdentity {
                file_id: record.folder.identity.file_id,
                birth_ns: record.folder.identity.birth_ns,
            },
            read_only: !record.can_write(instance.id),
        })
        .collect();
    SharingTarget {
        folders: outermost,
        sharing: if conversation_sync && instance.syncs_conversations() {
            cm_instance::SessionSharing::Conversations(instance.id.as_uuid())
        } else {
            cm_instance::SessionSharing::Off
        },
        disk_roots: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use cm_instance::SessionSharing;
    use cm_model::{
        Color, Environment, Folder, FolderId, FolderIdentity, InstanceId, InstanceName, Locale,
        Resources, Slot, Timezone,
    };
    use jiff::Timestamp;

    use super::*;

    fn instance(sync_host_sessions: bool) -> Instance {
        Instance {
            id: InstanceId::generate(),
            slot: Slot::FIRST,
            name: InstanceName::parse("Work").unwrap(),
            color: Color::Blue,
            proxy_id: None,
            environment: Environment {
                timezone: Timezone::utc(),
                locale: Locale::parse("en_US.UTF-8").unwrap(),
            },
            resources: Resources::DEFAULT,
            hardware: cm_model::HardwareProfile::default(),
            proxy_location_override: None,
            follow_proxy_region: Some(false),
            is_timezone_settled: true,
            share_sessions: false,
            sync_host_sessions,
            lan_access: false,
            claude_options: Vec::new(),
            task_limit: None,
            build_place: Default::default(),
            engine: Default::default(),
            has_claude: true,
            has_codex: false,
            claude_version: None,
            avatar: None,
            disk_location: None,
            sort_order: 0,
            created_at: Timestamp::UNIX_EPOCH,
            updated_at: Timestamp::UNIX_EPOCH,
        }
    }

    fn record(path: &str, instances: &[InstanceId], read_only: &[InstanceId]) -> FolderRecord {
        FolderRecord {
            folder: Folder {
                id: FolderId::generate(),
                path: path.into(),
                identity: FolderIdentity {
                    file_id: 1,
                    birth_ns: 1,
                },
                created_at: Timestamp::UNIX_EPOCH,
            },
            instances: instances.to_vec(),
            read_only: read_only.to_vec(),
        }
    }

    fn folders(target: &SharingTarget) -> Vec<(PathBuf, bool)> {
        target
            .folders
            .iter()
            .map(|folder| (folder.path.clone(), folder.read_only))
            .collect()
    }

    #[test]
    fn accounts_get_their_outermost_folders_and_conversation_mode() {
        let work = instance(true);
        let other = instance(false);
        let usable = [
            record("/Users/me/app", &[work.id], &[]),
            // Left over from older versions: nested inside a folder the account has.
            record("/Users/me/app/sub", &[work.id, other.id], &[work.id]),
            record("/Users/me/app2", &[work.id], &[]),
            record("/Users/me/notes", &[other.id], &[]),
        ];
        let found = target(&work, &usable, false);
        assert_eq!(
            folders(&found),
            [
                (PathBuf::from("/Users/me/app"), false),
                (PathBuf::from("/Users/me/app2"), false)
            ]
        );
        assert_eq!(
            found.folders[0].identity,
            cm_instance::FolderIdentity {
                file_id: 1,
                birth_ns: 1
            }
        );
        assert_eq!(
            found.sharing,
            SessionSharing::Off,
            "conversation sync is off for everyone"
        );
        assert_eq!(
            target(&work, &usable, true).sharing,
            SessionSharing::Conversations(work.id.as_uuid())
        );
        let found = target(&other, &usable, true);
        assert_eq!(
            folders(&found),
            [
                (PathBuf::from("/Users/me/app/sub"), false),
                (PathBuf::from("/Users/me/notes"), false)
            ]
        );
        assert_eq!(
            found.sharing,
            SessionSharing::Off,
            "this account's own switch is off"
        );
    }

    #[test]
    fn every_account_may_change_a_folder_unless_it_only_reads_it() {
        let (one, two, three) = (instance(false), instance(false), instance(false));
        let shared = [
            record("/Users/me/app", &[one.id, two.id], &[]),
            record("/Users/me/docs", &[one.id, two.id], &[one.id]),
            record("/Users/me/papers", &[one.id, two.id], &[one.id, two.id]),
        ];
        let app = |account: &Instance| folders(&target(account, &shared, false));
        assert_eq!(
            app(&one),
            [
                (PathBuf::from("/Users/me/app"), false),
                (PathBuf::from("/Users/me/docs"), true),
                (PathBuf::from("/Users/me/papers"), true)
            ]
        );
        assert_eq!(
            app(&two),
            [
                (PathBuf::from("/Users/me/app"), false),
                (PathBuf::from("/Users/me/docs"), false),
                (PathBuf::from("/Users/me/papers"), true)
            ]
        );
        assert!(app(&three).is_empty());
    }

    #[test]
    fn writable_folders_name_every_account_that_may_change_them() {
        let (one, two) = (InstanceId::generate(), InstanceId::generate());
        let records = [
            record("/Users/me/app", &[one, two], &[]),
            record("/Users/me/docs", &[one, two], &[one]),
            record("/Users/me/papers", &[one, two], &[one, two]),
            record("/Users/me/empty", &[], &[]),
        ];
        let mut both = vec![one, two];
        both.sort();
        assert_eq!(
            writable(&records),
            [
                WritableFolder {
                    folder: records[0].folder.id,
                    path: "/Users/me/app".into(),
                    writers: both,
                },
                WritableFolder {
                    folder: records[1].folder.id,
                    path: "/Users/me/docs".into(),
                    writers: vec![two],
                }
            ]
        );
    }
}
