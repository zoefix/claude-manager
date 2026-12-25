//! Fitting a backup into the configuration it is restored into. The caller holds the store
//! lock and has looked at the folders on disk beforehand.
//!
//! - Proxy servers and accounts replace those with the same id. A name that another one
//!   already has gets a number, such as `Work (2)`; one it already ends in is replaced, not
//!   repeated.
//! - An existing account keeps its slot. A new one keeps its slot from the backup unless
//!   another account has it; then it gets the next slot, as a newly created account would, so
//!   a slot is never handed out twice.
//! - An account gets Claude and Codex as the backup says, and one here also keeps what it has:
//!   taking either out is work in its Linux, which no restore does.
//! - Folders are matched by path, and the backup's accounts are added to their access. The
//!   accounts that see a folder already keep what they may do; the ones added only read it
//!   if the backup says so (see [`super::format::BackupFolder::read_only`]).

use std::collections::{HashMap, HashSet};

use cm_model::{
    Environment, Folder, FolderId, FolderIdentity, HardwareArch, HardwareProfile, Instance,
    InstanceId, InstanceName, MAX_FOLDERS, Proxy, ProxyId, ProxyName, Slot, ValidationError,
};
use cm_proto::{
    ApiError, RestoreReport, RestoredAccount, RestoredFolder, RestoredFolderState, RestoredProxy,
};
use cm_proxy_link::LinkSecret;
use cm_store::{FolderRecord, RestoreRecords};
use jiff::Timestamp;

use super::format::{BackupInstance, Payload, Settings};
use crate::errors::api;
use crate::free_name::free_name;
use crate::handlers::folders::too_many_folders;
use crate::proxy_route::{RouteError, fronts};

/// Recorded for a restored folder whose identity could not be taken. No folder has inode 0,
/// so this never matches what is on disk, and the folder stays unusable until it is shared
/// again, which checks the folder rules once more.
const UNKNOWN_IDENTITY: FolderIdentity = FolderIdentity {
    file_id: 0,
    birth_ns: 0,
};

/// What is at a backed-up folder's path on this Mac.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OnDisk {
    /// The folder is there, spelled as in the backup.
    Found(FolderIdentity),
    Missing,
    /// Something other than a folder is there, or the path now leads elsewhere.
    Changed,
    Inaccessible,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FolderScan {
    pub(super) on_disk: OnDisk,
    /// The folder rules allow sharing the path.
    pub(super) is_allowed: bool,
}

pub(super) struct Plan {
    pub(super) records: RestoreRecords,
    /// Every restored proxy's secret: its credentials (stored when present, removed when
    /// absent) or its node.
    pub(super) secrets: Vec<(ProxyId, LinkSecret)>,
    pub(super) report: RestoreReport,
}

/// Plans restoring `backup` over `current`. `scans` describes each backed-up folder's path.
pub(super) fn plan(
    current: &Settings,
    backup: &Payload,
    scans: &HashMap<String, FolderScan>,
    now: Timestamp,
) -> Result<Plan, ApiError> {
    let (proxies, proxy_report, secrets) = proxies(current, backup)?;
    check_routes(current, &proxies)?;
    let (instances, account_report, next_slot) = instances(current, backup)?;
    let (folders, folder_report) = folders(current, backup, scans, now)?;
    let new_rules = backup
        .port_forwards
        .iter()
        .filter(|rule| !current.port_forwards.iter().any(|old| old.id == rule.id))
        .count();
    if current.port_forwards.len() + new_rules > 64 {
        return Err(ApiError::invalid_request(
            "too many restored TCP forwarding rules",
        ));
    }
    if backup.port_forwards.iter().any(|rule| {
        current
            .port_forwards
            .iter()
            .any(|old| old.id == rule.id && old.instance != rule.instance)
    }) {
        return Err(ApiError::invalid_request(
            "TCP forwarding rule identity conflict",
        ));
    }
    let preferences = backup.preferences_over(&current.preferences).map_err(api)?;
    Ok(Plan {
        records: RestoreRecords {
            proxies,
            instances,
            folders,
            port_forwards: backup
                .port_forwards
                .iter()
                .map(|rule| rule.inactive())
                .collect(),
            next_slot,
            preferences,
            restored_at: now,
        },
        secrets,
        report: RestoreReport {
            accounts: account_report,
            proxies: proxy_report,
            folders: folder_report,
        },
    })
}

/// How names are compared, as the database does: only ASCII letters ignore case.
pub(super) fn name_key(name: &str) -> String {
    name.to_ascii_lowercase()
}

type ProxyPlan = (Vec<Proxy>, Vec<RestoredProxy>, Vec<(ProxyId, LinkSecret)>);

fn proxies(current: &Settings, backup: &Payload) -> Result<ProxyPlan, ApiError> {
    let restored: HashSet<ProxyId> = backup.proxies.iter().map(|proxy| proxy.id).collect();
    let existing: HashSet<ProxyId> = current.proxies.iter().map(|proxy| proxy.id).collect();
    let mut names = Names::new(
        current
            .proxies
            .iter()
            .filter(|proxy| !restored.contains(&proxy.id))
            .map(|proxy| proxy.name.as_str()),
    );
    let mut proxies = Vec::with_capacity(backup.proxies.len());
    let mut report = Vec::with_capacity(backup.proxies.len());
    let mut secrets = Vec::with_capacity(backup.proxies.len());
    for wanted in &backup.proxies {
        let (name, is_renamed) =
            names.claim(wanted.name.as_str(), ProxyName::MAX_CHARS, ProxyName::parse)?;
        let has_credentials = wanted.credentials.is_some();
        report.push(RestoredProxy {
            id: wanted.id,
            name: name.clone(),
            backup_name: is_renamed.then(|| wanted.name.clone()),
            has_credentials,
            is_new: !existing.contains(&wanted.id),
        });
        proxies.push(Proxy {
            id: wanted.id,
            name,
            host: wanted.host.clone(),
            port: wanted.port,
            has_credentials,
            protocol: wanted.protocol,
            // Kept even without a node: an older App leaves out a SOCKS5 server's front node,
            // and with nothing to tell, the server would be dialed directly.
            detail: wanted.detail.clone(),
            front_id: wanted.front,
            created_at: wanted.created_at,
            updated_at: wanted.updated_at,
        });
        let secret = match &wanted.core {
            Some(core) => {
                let spec = core.spec().map_err(api)?;
                // The node is what runs: the record shows what it says of itself.
                if let Some(restored) = proxies.last_mut() {
                    let summary = spec.summary();
                    restored.host = summary.host.clone();
                    restored.port = summary.port;
                    restored.detail = summary.detail.clone();
                }
                LinkSecret::Core(spec)
            }
            None => LinkSecret::Socks(wanted.credentials.clone()),
        };
        secrets.push((wanted.id, secret));
    }
    report.sort_by_key(|proxy| name_key(proxy.name.as_str()));
    Ok((proxies, report, secrets))
}

/// A proxy that is not in the backup may go through one that is, and that one through more
/// others than it does here. The backup's own routes never leave it and were checked when it
/// was read, so nothing goes round.
fn check_routes(current: &Settings, restored: &[Proxy]) -> Result<(), ApiError> {
    let ids: HashSet<ProxyId> = restored.iter().map(|proxy| proxy.id).collect();
    let kept = current
        .proxies
        .iter()
        .filter(|proxy| !ids.contains(&proxy.id));
    let all: Vec<Proxy> = restored.iter().chain(kept.clone()).cloned().collect();
    for proxy in kept {
        if let Err(error @ RouteError::TooMany) = fronts(proxy, &all) {
            return Err(error.api(proxy.name.as_str()));
        }
    }
    Ok(())
}

fn instances(
    current: &Settings,
    backup: &Payload,
) -> Result<(Vec<Instance>, Vec<RestoredAccount>, Slot), ApiError> {
    let restored: HashSet<InstanceId> = backup
        .instances
        .iter()
        .map(|instance| instance.id)
        .collect();
    let existing: HashMap<InstanceId, &Instance> = current
        .instances
        .iter()
        .map(|instance| (instance.id, instance))
        .collect();
    let mut names = Names::new(
        current
            .instances
            .iter()
            .filter(|instance| !restored.contains(&instance.id))
            .map(|instance| instance.name.as_str()),
    );
    let mut owners: HashMap<Slot, InstanceId> = current
        .instances
        .iter()
        .map(|instance| (instance.slot, instance.id))
        .collect();
    // Every slot in use, here or in the backup, lies below this.
    let mut next = current.next_slot.max(backup.next_slot);
    let mut ordered: Vec<&BackupInstance> = backup.instances.iter().collect();
    ordered.sort_by_key(|instance| instance.slot);

    let mut instances = Vec::with_capacity(ordered.len());
    let mut report = Vec::with_capacity(ordered.len());
    let mut taken_presets: Vec<_> = current
        .instances
        .iter()
        .map(|instance| instance.hardware.preset.clone())
        .chain(backup.instances.iter().filter_map(|instance| {
            instance
                .hardware
                .as_ref()
                .filter(|hardware| hardware.arch == HardwareArch::host())
                .map(|hardware| hardware.preset.clone())
        }))
        .collect();
    let mut taken_macs: Vec<_> = current
        .instances
        .iter()
        .map(|instance| instance.hardware.nic.mac.clone())
        .chain(backup.instances.iter().filter_map(|instance| {
            instance
                .hardware
                .as_ref()
                .filter(|hardware| hardware.arch == HardwareArch::host())
                .map(|hardware| hardware.nic.mac.clone())
        }))
        .collect();
    for wanted in ordered {
        let previous = existing.get(&wanted.id);
        let slot = match previous {
            Some(instance) => instance.slot,
            None if owners.contains_key(&wanted.slot) => {
                let assigned = next;
                next = next
                    .next()
                    .ok_or_else(|| ApiError::internal("no slot numbers are left"))?;
                assigned
            }
            None => wanted.slot,
        };
        owners.insert(slot, wanted.id);
        let has_claude = wanted.has_claude || previous.is_some_and(|instance| instance.has_claude);
        let has_codex = wanted.has_codex || previous.is_some_and(|instance| instance.has_codex);
        let (name, is_renamed) = names.claim(
            wanted.name.as_str(),
            InstanceName::MAX_CHARS,
            InstanceName::kept,
        )?;
        report.push(RestoredAccount {
            id: wanted.id,
            name: name.clone(),
            slot,
            backup_name: is_renamed.then(|| wanted.name.clone()),
            backup_slot: (slot != wanted.slot).then_some(wanted.slot),
            has_claude,
            has_codex,
            is_new: previous.is_none(),
        });
        let hardware = restored_hardware(wanted, previous.copied(), &taken_presets, &taken_macs)?;
        taken_presets.push(hardware.preset.clone());
        taken_macs.push(hardware.nic.mac.clone());
        instances.push(Instance {
            id: wanted.id,
            slot,
            name,
            color: wanted.color,
            proxy_id: wanted.proxy_id,
            environment: Environment {
                timezone: wanted.timezone.clone(),
                locale: wanted.locale.clone(),
            },
            resources: wanted.resources,
            hardware,
            proxy_location_override: wanted.proxy_location_override.clone(),
            follow_proxy_region: wanted.follow_proxy_region,
            // Only the person's own is right already; any other has to be confirmed again.
            is_timezone_settled: wanted.follow_proxy_region == Some(false),
            share_sessions: wanted.share_sessions,
            sync_host_sessions: wanted.sync_host_sessions,
            // Backups leave it out: a restored account reaches the LAN only once turned on.
            lan_access: false,
            claude_options: cm_model::tidy_launch_options(wanted.claude_options.clone()),
            // One out of range, from an edited file, is restored as automatic.
            task_limit: wanted
                .task_limit
                .filter(|limit| cm_model::is_task_limit(*limit)),
            build_place: wanted.build_place,
            claude_version: wanted
                .claude_version
                .as_deref()
                .and_then(|text| cm_model::ClaudeVersion::read(text).ok()),
            engine: wanted.engine,
            has_claude,
            has_codex,
            avatar: None,
            // Not in backups: an account here keeps its disk, a new one gets it where every
            // new account does.
            disk_location: previous
                .map_or(current.preferences.new_account_disk_location, |instance| {
                    instance.disk_location
                }),
            sort_order: wanted.sort_order,
            created_at: wanted.created_at,
            updated_at: wanted.updated_at,
        });
    }
    Ok((instances, report, next))
}

fn restored_hardware(
    wanted: &BackupInstance,
    previous: Option<&Instance>,
    taken_presets: &[String],
    taken_macs: &[String],
) -> Result<HardwareProfile, ApiError> {
    if let Some(hardware) = &wanted.hardware
        && hardware.arch == HardwareArch::host()
    {
        return Ok(hardware.clone());
    }
    if let Some(instance) = previous
        && instance.hardware.arch == HardwareArch::host()
    {
        let mut hardware = instance.hardware.clone();
        if instance.resources.memory_mib != wanted.resources.memory_mib {
            super::super::handlers::hardware::fit_memory(
                &mut hardware,
                wanted.resources.memory_mib,
            )?;
        }
        return Ok(hardware);
    }
    super::super::handlers::hardware::generate(
        taken_presets,
        taken_macs,
        wanted.resources.memory_mib,
    )
}

fn folders(
    current: &Settings,
    backup: &Payload,
    scans: &HashMap<String, FolderScan>,
    now: Timestamp,
) -> Result<(Vec<FolderRecord>, Vec<RestoredFolder>), ApiError> {
    let existing: HashMap<&str, &FolderRecord> = current
        .folders
        .iter()
        .map(|record| (record.folder.path.as_str(), record))
        .collect();
    let mut shared = current.folders.len();
    let mut records = Vec::with_capacity(backup.folders.len());
    let mut report = Vec::with_capacity(backup.folders.len());
    for wanted in &backup.folders {
        // A folder nobody looked at is treated as one that can't be checked.
        let scan = scans.get(&wanted.path).copied().unwrap_or(FolderScan {
            on_disk: OnDisk::Inaccessible,
            is_allowed: false,
        });
        let (folder, state) = match existing.get(wanted.path.as_str()) {
            Some(record) => (record.folder.clone(), shared_state(scan.on_disk, record)),
            None => {
                shared += 1;
                let (identity, state) = new_state(scan);
                let folder = Folder {
                    id: FolderId::generate(),
                    path: wanted.path.clone(),
                    identity,
                    created_at: now,
                };
                (folder, state)
            }
        };
        report.push(RestoredFolder {
            path: wanted.path.clone(),
            state,
        });
        records.push(FolderRecord {
            folder,
            instances: wanted.accounts.clone(),
            read_only: wanted.read_only(),
        });
    }
    if shared > MAX_FOLDERS {
        return Err(too_many_folders());
    }
    Ok((records, report))
}

/// A folder shared already keeps its identity; this says whether it still matches.
fn shared_state(on_disk: OnDisk, record: &FolderRecord) -> RestoredFolderState {
    match on_disk {
        OnDisk::Found(identity) if identity == record.folder.identity => RestoredFolderState::Ok,
        OnDisk::Found(_) | OnDisk::Changed => RestoredFolderState::Changed,
        OnDisk::Missing => RestoredFolderState::Missing,
        OnDisk::Inaccessible => RestoredFolderState::Inaccessible,
    }
}

/// A new folder takes the identity of what is on disk, when it may be shared at all.
fn new_state(scan: FolderScan) -> (FolderIdentity, RestoredFolderState) {
    if !scan.is_allowed {
        return (UNKNOWN_IDENTITY, RestoredFolderState::Forbidden);
    }
    match scan.on_disk {
        OnDisk::Found(identity) => (identity, RestoredFolderState::Ok),
        OnDisk::Missing => (UNKNOWN_IDENTITY, RestoredFolderState::Missing),
        OnDisk::Changed => (UNKNOWN_IDENTITY, RestoredFolderState::Changed),
        OnDisk::Inaccessible => (UNKNOWN_IDENTITY, RestoredFolderState::Inaccessible),
    }
}

/// Names in use.
struct Names(HashSet<String>);

impl Names {
    fn new<'a>(names: impl Iterator<Item = &'a str>) -> Self {
        Self(names.map(name_key).collect())
    }

    /// A free name as [`free_name`] picks it. Returns the name and whether it differs from
    /// `wanted`; the name counts as used from then on.
    fn claim<T>(
        &mut self,
        wanted: &str,
        max_chars: usize,
        parse: fn(&str) -> Result<T, ValidationError>,
    ) -> Result<(T, bool), ApiError> {
        let name = free_name(wanted, max_chars, |name| self.0.contains(&name_key(name)))
            .ok_or_else(|| ApiError::internal("no free name was found"))?;
        self.0.insert(name_key(&name));
        let is_renamed = name != wanted;
        Ok((parse(&name).map_err(api)?, is_renamed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claim(names: &mut Names, wanted: &str) -> (String, bool) {
        let (name, is_renamed) = names
            .claim(wanted, InstanceName::MAX_CHARS, InstanceName::parse)
            .unwrap();
        (name.as_str().to_owned(), is_renamed)
    }

    fn empty_settings() -> Settings {
        let mut current = super::super::fixtures::settings();
        current.instances.clear();
        current
    }

    fn another_architecture() -> HardwareArch {
        match HardwareArch::host() {
            HardwareArch::Aarch64 => HardwareArch::X86_64,
            HardwareArch::X86_64 => HardwareArch::Aarch64,
        }
    }

    #[test]
    fn restoring_hardware_keeps_the_entire_saved_identity() {
        let mut current = super::super::fixtures::settings();
        let mut backup = super::super::fixtures::payload();
        let saved =
            HardwareProfile::generate_new(HardwareArch::host(), [0x76; 32], &[], 4096).unwrap();
        assert!(saved.presentation.is_some());
        backup.instances[0].id = current.instances[0].id;
        backup.instances[0].hardware = Some(saved.clone());
        current.instances[0].resources.memory_mib = 8192;

        let (restored, _, _) = instances(&current, &backup).unwrap();
        assert_eq!(restored[0].hardware, saved);
        current.instances = restored;
        let (again, _, _) = instances(&current, &backup).unwrap();
        assert_eq!(again[0].hardware, saved);

        let (fresh, _, _) = instances(&empty_settings(), &backup).unwrap();
        assert_eq!(fresh[0].hardware, saved);
    }

    #[test]
    fn a_restore_leaves_disks_where_they_are_and_puts_new_ones_where_new_accounts_go() {
        let mut current = super::super::fixtures::settings();
        let backup = super::super::fixtures::payload();
        let (here, for_new) = (
            cm_model::DiskLocationId::generate(),
            current.preferences.new_account_disk_location,
        );
        assert!(for_new.is_some());
        current.instances[0].id = backup.instances[0].id;
        for place in [Some(here), None] {
            current.instances[0].disk_location = place;
            let (restored, _, _) = instances(&current, &backup).unwrap();
            assert_eq!(restored[0].disk_location, place);
        }
        current.instances.clear();
        let (restored, _, _) = instances(&current, &backup).unwrap();
        assert_eq!(restored[0].disk_location, for_new);
    }

    #[test]
    fn older_backups_keep_an_unchanged_existing_hardware_profile() {
        let current = super::super::fixtures::settings();
        let mut backup = super::super::fixtures::payload();
        backup.instances[0].id = current.instances[0].id;
        backup.instances[0].hardware = None;

        let (restored, _, _) = instances(&current, &backup).unwrap();

        assert_eq!(restored[0].hardware, current.instances[0].hardware);
    }

    #[test]
    fn older_backups_generate_profiles_around_saved_and_existing_machines() {
        let mut current = super::super::fixtures::settings();
        let mut backup = super::super::fixtures::payload();
        backup.instances[0].hardware = None;
        let mut saved = current.instances[0].clone();
        saved.id = InstanceId::generate();
        saved.slot = Slot::new(3).unwrap();
        saved.name = InstanceName::parse("Saved machine").unwrap();
        saved.hardware = HardwareProfile::generate_for(
            HardwareArch::host(),
            [0x76; 32],
            std::slice::from_ref(&current.instances[0].hardware.preset),
            saved.resources.memory_mib,
        )
        .unwrap();
        let saved_hardware = saved.hardware.clone();
        backup.instances.push(saved.into());
        backup.next_slot = Slot::new(4).unwrap();

        let (restored, _, _) = instances(&current, &backup).unwrap();

        assert_ne!(
            restored[0].hardware.preset,
            current.instances[0].hardware.preset
        );
        assert_ne!(restored[0].hardware.preset, saved_hardware.preset);
        assert_ne!(
            restored[0].hardware.nic.mac,
            current.instances[0].hardware.nic.mac
        );
        assert_ne!(restored[0].hardware.nic.mac, saved_hardware.nic.mac);
        assert_eq!(restored[1].hardware, saved_hardware);

        current.instances.extend(restored.clone());
        let (again, _, _) = instances(&current, &backup).unwrap();
        assert_eq!(again[0].hardware, restored[0].hardware);
    }

    #[test]
    fn a_profile_from_another_architecture_is_replaced_once_for_this_host() {
        let mut current = empty_settings();
        let mut backup = super::super::fixtures::payload();
        let foreign =
            HardwareProfile::generate_for(another_architecture(), [0x76; 32], &[], 4096).unwrap();
        backup.instances[0].hardware = Some(foreign.clone());

        let (restored, _, _) = instances(&current, &backup).unwrap();

        assert_eq!(restored[0].hardware.arch, HardwareArch::host());
        assert_ne!(restored[0].hardware.system.uuid, foreign.system.uuid);
        current.instances = restored.clone();
        let (again, _, _) = instances(&current, &backup).unwrap();
        assert_eq!(again[0].hardware, restored[0].hardware);
    }

    #[test]
    fn restoring_a_changed_memory_allocation_keeps_the_machine_identity() {
        let current = super::super::fixtures::settings();
        let mut backup = super::super::fixtures::payload();
        backup.instances[0].id = current.instances[0].id;
        backup.instances[0].resources.memory_mib = 8192;
        backup.instances[0].hardware = None;

        let (instances, _, _) = instances(&current, &backup).unwrap();
        let restored = &instances[0];
        assert_eq!(
            restored.hardware.system,
            current.instances[0].hardware.system
        );
        assert_eq!(restored.hardware.nic, current.instances[0].hardware.nic);
        assert_eq!(restored.resources.memory_mib, 8192);
        assert!(restored.hardware.memory_summary.contains("8 GB"));
        if !restored.hardware.memory.is_empty() {
            assert_eq!(
                restored
                    .hardware
                    .memory
                    .iter()
                    .map(|module| module.size_mib)
                    .sum::<u32>(),
                8192
            );
        }
    }

    #[test]
    fn taken_names_get_the_first_free_number() {
        let mut names = Names::new(["Work", "work (2)"].into_iter());
        assert_eq!(claim(&mut names, "WORK"), ("WORK (3)".to_owned(), true));
        assert_eq!(claim(&mut names, "Work"), ("Work (4)".to_owned(), true));
        assert_eq!(claim(&mut names, "Home"), ("Home".to_owned(), false));
        assert_eq!(claim(&mut names, "home"), ("home (2)".to_owned(), true));
        // Only ASCII letters ignore case, as in the database.
        assert_eq!(claim(&mut names, "Été"), ("Été".to_owned(), false));
        assert_eq!(claim(&mut names, "été"), ("été".to_owned(), false));
    }

    #[test]
    fn numbered_names_are_renumbered_instead_of_stacked() {
        let mut names = Names::new(["Work", "work (2)"].into_iter());
        assert_eq!(claim(&mut names, "Work (2)"), ("Work (3)".to_owned(), true));
        assert_eq!(
            claim(&mut names, "Work (7)"),
            ("Work (7)".to_owned(), false)
        );
    }

    #[test]
    fn numbered_names_stay_within_the_length_limit() {
        let long = "y".repeat(InstanceName::MAX_CHARS);
        let spaced = format!("{} tail", "x".repeat(InstanceName::MAX_CHARS - 5));
        let mut names = Names::new([long.as_str(), spaced.as_str()].into_iter());
        let (name, is_renamed) = claim(&mut names, &long);
        assert!(is_renamed);
        assert_eq!(name, format!("{} (2)", "y".repeat(36)));
        assert_eq!(name.chars().count(), InstanceName::MAX_CHARS);
        // A cut that ends in a space doesn't leave two spaces before the number.
        let (name, _) = claim(&mut names, &spaced);
        assert_eq!(name, format!("{} (2)", "x".repeat(35)));
    }

    #[test]
    fn folder_states_follow_what_is_on_disk() {
        let identity = FolderIdentity {
            file_id: 7,
            birth_ns: 9,
        };
        let found = |is_allowed| FolderScan {
            on_disk: OnDisk::Found(identity),
            is_allowed,
        };
        assert_eq!(new_state(found(true)), (identity, RestoredFolderState::Ok));
        assert_eq!(
            new_state(found(false)),
            (UNKNOWN_IDENTITY, RestoredFolderState::Forbidden)
        );
        let missing = FolderScan {
            on_disk: OnDisk::Missing,
            is_allowed: true,
        };
        assert_eq!(
            new_state(missing),
            (UNKNOWN_IDENTITY, RestoredFolderState::Missing)
        );

        let record = FolderRecord {
            folder: Folder {
                id: FolderId::generate(),
                path: "/Users/a/project".to_owned(),
                identity,
                created_at: Timestamp::UNIX_EPOCH,
            },
            instances: Vec::new(),
            read_only: Vec::new(),
        };
        assert_eq!(
            shared_state(OnDisk::Found(identity), &record),
            RestoredFolderState::Ok
        );
        assert_eq!(
            shared_state(OnDisk::Found(UNKNOWN_IDENTITY), &record),
            RestoredFolderState::Changed
        );
        assert_eq!(
            shared_state(OnDisk::Inaccessible, &record),
            RestoredFolderState::Inaccessible
        );
    }
}
