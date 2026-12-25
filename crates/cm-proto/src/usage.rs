//! What a running account's Linux costs this computer right now (`instance.usage`). The app asks
//! every few seconds while the account's page is on screen; nothing is sampled otherwise.

use serde::{Deserialize, Serialize};

/// Which account to read, and whether Linux's own view is wanted too.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UsageQuery {
    /// UUID, slot, `claudeN`, or name.
    pub instance: String,
    /// Also report what Linux says about itself (the details are open). Linux is asked at most
    /// every [`LINUX_USAGE_PERIOD_SECS`] seconds; in between the last answer is repeated.
    #[serde(default)]
    pub linux: bool,
}

/// Linux is asked about itself no more often than this.
pub const LINUX_USAGE_PERIOD_SECS: u64 = 10;

/// One reading. Rates cover the time since the previous `instance.usage` for the same account;
/// the first reading after a pause measures a short moment instead. A figure that could not be
/// read (the account is not running, or the system refused) is `null`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct InstanceUsage {
    /// Processor time Linux's processes on this computer used, in cores: 1.0 is one core kept
    /// busy. What Activity Monitor or Task Manager shows for them, divided by 100.
    pub cpu_cores: Option<f64>,
    /// Processors the account's Linux was given.
    pub cpus: u32,
    /// Memory Linux's processes hold on this computer, in bytes: the figure Activity Monitor
    /// (physical footprint) or Task Manager (private working set) shows for them.
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub memory: Option<u64>,
    /// Memory the account's Linux was given, in bytes.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub memory_limit: u64,
    /// Bytes per second Linux read from its disk.
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub disk_read: Option<u64>,
    /// Bytes per second Linux wrote to its disk.
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub disk_write: Option<u64>,
    /// Space the account's Linux disk takes on this computer, in bytes (blocks it does not share
    /// with the base image). Re-measured about once a minute.
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub disk_used: Option<u64>,
    /// The size of the Linux disk, in bytes.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub disk_size: u64,
    /// What Linux says about itself; only when asked for, and `null` until it first answers.
    pub linux: Option<LinuxUsage>,
}

/// Linux's own view of its processors and memory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct LinuxUsage {
    /// Share of Linux's processors that were busy since its previous answer, from 0 to 1;
    /// `null` on its first answer.
    pub cpu_busy: Option<f64>,
    /// Memory Linux sees, in bytes.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub memory_total: u64,
    /// Memory its programs hold: what it could not free at once (total minus available).
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub memory_used: u64,
    /// Files Linux keeps cached in memory; it gives them up when programs need the room.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub memory_cached: u64,
}

/// What this computer has for agents' runs and accounts' Linux right now (`host.usage`): the
/// lineup's "this computer" reading. Cheap enough to ask every 2 seconds while it is on screen;
/// nothing is sampled otherwise.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HostUsage {
    /// This computer's memory, in bytes.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub memory_total: u64,
    /// What it can hand out now without compressing or paging anything out, in bytes.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub memory_available: u64,
    /// What the scheduler keeps for the computer and the person: no run starts that would eat
    /// into it (`docs/delegation.md`〈這台電腦的記憶體〉), in bytes.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub memory_reserve: u64,
    /// Share of all processors that were busy since the previous `host.usage`, 0–100; the first
    /// reading after a pause measures a short moment instead. Absent when it cannot be read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub cpu_percent: Option<f64>,
    /// Runs of agents on this computer going on now.
    pub agents_running: u32,
    /// Waiting tasks held because this computer's memory is short (`host_memory_low`).
    pub tasks_waiting_for_memory: u32,
    pub observed_at: jiff::Timestamp,
}

/// An account's 5-hour and weekly usage windows as Claude Code last reported them while the
/// account worked (`instance.quota`); a window not read since it last reset is `null`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct InstanceQuota {
    pub five_hour: Option<QuotaWindow>,
    /// The weekly window of every model; windows of one model are left out.
    pub weekly: Option<QuotaWindow>,
    /// When the newest of these readings was taken.
    pub read_at: Option<jiff::Timestamp>,
    /// What OpenAI last said of the account Codex is signed in with, apart from the above, which
    /// are Claude's alone; only where the account has Codex and it was read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub codex: Option<crate::codex::CodexQuota>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct QuotaWindow {
    /// Share used, 0–100; a reached limit reads as 100.
    pub percent: u8,
    /// When the window starts afresh, if the reading said.
    pub resets_at: Option<jiff::Timestamp>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn instance_quota_is_camel_case_with_nulls_for_what_was_not_read() {
        let reset = jiff::Timestamp::from_second(1_800_000_000).unwrap();
        let quota = InstanceQuota {
            five_hour: Some(QuotaWindow {
                percent: 42,
                resets_at: Some(reset),
            }),
            weekly: None,
            read_at: None,
            codex: None,
        };
        let value = serde_json::to_value(&quota).unwrap();
        assert_eq!(
            value,
            json!({
                "fiveHour": {"percent": 42, "resetsAt": "2027-01-15T08:00:00Z"},
                "weekly": null,
                "readAt": null,
            })
        );
        assert_eq!(
            serde_json::from_value::<InstanceQuota>(value).unwrap(),
            quota
        );
    }

    /// Without Codex's the quota reads as it did before there was any
    /// (`instance_quota_is_camel_case_with_nulls_for_what_was_not_read`).
    #[test]
    fn codexs_quota_goes_beside_claudes() {
        let quota = InstanceQuota {
            five_hour: None,
            weekly: None,
            read_at: None,
            codex: Some(crate::codex::CodexQuota {
                windows: Vec::new(),
                is_reached: true,
                is_workspace_limit: false,
                plan: None,
                read_at: None,
            }),
        };
        let value = serde_json::to_value(&quota).unwrap();
        assert_eq!(
            value,
            json!({
                "fiveHour": null, "weekly": null, "readAt": null,
                "codex": {"windows": [], "isReached": true},
            })
        );
        assert_eq!(
            serde_json::from_value::<InstanceQuota>(value).unwrap(),
            quota
        );
    }

    #[test]
    fn host_usage_is_camel_case_and_leaves_an_unread_processor_out() {
        let usage = HostUsage {
            memory_total: 16 << 30,
            memory_available: 6 << 30,
            memory_reserve: 1_717_986_918,
            cpu_percent: None,
            agents_running: 2,
            tasks_waiting_for_memory: 1,
            observed_at: jiff::Timestamp::from_second(1_800_000_000).unwrap(),
        };
        let value = serde_json::to_value(&usage).unwrap();
        assert_eq!(value["memoryTotal"], 16_u64 << 30);
        assert_eq!(value["tasksWaitingForMemory"], 1);
        assert!(value.get("cpuPercent").is_none());
        let back: HostUsage = serde_json::from_value(value).unwrap();
        assert_eq!(back, usage);
    }

    #[test]
    fn query_defaults_to_no_linux_view_and_refuses_unknown_fields() {
        let query: UsageQuery = serde_json::from_value(json!({"instance": "claude1"})).unwrap();
        assert!(!query.linux);
        assert!(
            serde_json::from_value::<UsageQuery>(json!({"instance": "a", "every": 1})).is_err()
        );
    }

    #[test]
    fn readings_are_camel_case_with_nulls_for_what_was_not_read() {
        let usage = InstanceUsage {
            cpu_cores: Some(0.5),
            cpus: 4,
            memory: Some(1 << 30),
            memory_limit: 4 << 30,
            disk_read: None,
            disk_write: Some(2048),
            disk_used: Some(3 << 30),
            disk_size: 32 << 30,
            linux: Some(LinuxUsage {
                cpu_busy: None,
                memory_total: 4 << 30,
                memory_used: 1 << 29,
                memory_cached: 1 << 28,
            }),
        };
        assert_eq!(
            serde_json::to_value(&usage).unwrap(),
            json!({
                "cpuCores": 0.5,
                "cpus": 4,
                "memory": 1u64 << 30,
                "memoryLimit": 4u64 << 30,
                "diskRead": null,
                "diskWrite": 2048,
                "diskUsed": 3u64 << 30,
                "diskSize": 32u64 << 30,
                "linux": {
                    "cpuBusy": null,
                    "memoryTotal": 4u64 << 30,
                    "memoryUsed": 1u64 << 29,
                    "memoryCached": 1u64 << 28,
                },
            })
        );
    }
}
