//! SQLite storage for user configuration.
//!
//! The API is synchronous; the daemon owns one [`Store`] behind a mutex and calls it from
//! blocking tasks. Runtime state never lands here.

mod approval_rules_test_build;
mod claude_models;
mod claude_records;
mod codex;
mod codex_threads;
mod company;
mod conversation_index;
mod conversation_labels;
mod convert;
mod copy_checks;
mod crew;
mod crew_answers;
mod crew_approvals;
mod crew_asks;
mod crew_board;
mod crew_board_reads;
mod crew_board_rows;
mod crew_board_test_builds;
mod crew_goals;
mod crew_messages;
mod crew_ops;
mod crew_results;
mod crew_sessions;
mod crew_tasks;
mod crew_watches;
mod disk_leftovers;
mod disk_locations;
mod disk_moves;
mod engines;
mod error;
mod folders;
mod hardware;
mod host_agents;
mod instances;
mod managed;
mod mcp;
mod notices_put_away;
#[cfg(test)]
mod old_teams_tests;
mod open;
mod plugin_grants;
mod port_forwards;
mod preferences;
mod proxies;
mod region;
mod remote;
mod remote_quota_alerts;
mod remote_removals;
mod reset;
mod restore;
mod ssh_access;
mod ssh_servers;
mod team;
mod team_checks;
mod team_notifications;
mod team_orders;
mod team_quota;
mod teams;
mod teams_dispatch;
mod teams_goals;
mod teams_integration;
mod teams_lineups;
mod teams_matrix;
mod teams_outcomes;
mod teams_work;
mod test_builds;
mod vm_mcp;
mod workspaces;

pub use codex::{CodexAccountRecord, CodexSeen};
pub use codex_threads::{CodexThreadRecord, CodexThreadsChange};
pub use company::CompanyRevision;
pub use conversation_index::{ConversationLinkRecord, MAX_CONVERSATION_LINKS};
pub use conversation_labels::{ConversationLabelRecord, MAX_CONVERSATION_LABELS};
pub use copy_checks::{CopyCheckRecord, CopyRestrictionsRecord};
pub use crew::{CrewHandbookRecord, CrewMemberRecord, CrewProjectRecord};
pub use crew_approvals::{
    CrewRuleRecord, CrewScriptRecord, CrewTaskAllowedRecord, KEPT_CREW_GOAL_ALLOWED,
    KEPT_CREW_SCRIPTS, KEPT_CREW_SETTLED_RULES, KEPT_CREW_TASK_ALLOWED,
};
pub use crew_asks::{CrewAskRecord, CrewDecisionFilter, KEPT_CREW_ASKS};
pub use crew_board::{
    CrewBoardHour, CrewDeliveryRecord, CrewMemberPosts, CrewPostRecord, CrewSaidBefore,
    CrewThreadChange, CrewThreadRecord, KEPT_CREW_POSTS,
};
pub use crew_goals::{CrewGoalRecord, CrewLineupRecord, CrewWorkerStateRecord};
pub use crew_messages::{
    CrewConversion, CrewConvertedTask, CrewImageRecord, CrewMessageRecord, CrewNewsRecord,
};
pub use crew_ops::{CrewPathKind, MAX_CREW_TASK_PATHS};
pub use crew_results::{CrewClosedTally, CrewFlowRecord, CrewResult};
pub use crew_sessions::ClosedCrewSession;
pub use crew_tasks::{
    CrewHistoryRecord, CrewOldWorktreeRecord, CrewTaskFilter, CrewTaskRecord, MAX_CREW_HISTORY,
};
pub use crew_watches::CrewWatchRecord;
pub use disk_leftovers::DiskLeftoverRecord;
pub use disk_locations::DiskLocationRecord;
pub use disk_moves::{DiskMoveRecord, DiskMoveStep};
pub use engines::EngineOfferRecord;
pub use error::StoreError;
pub use folders::{FolderRecord, FolderTaskShare, TaskChange, TaskShare};
pub use host_agents::HostAgentRecord;
pub use instances::NewInstanceRecord;
pub use managed::{
    HIDDEN_PROXY_HOST, HIDDEN_PROXY_PORT, ManagedAccountRecord, hidden_proxy_address,
};
pub use mcp::{McpDisabled, McpEnabled, McpServerRecord};
pub use open::backup_path;
pub use plugin_grants::{MAX_PLUGIN_GRANTS, PLUGIN_GRANT_DAYS, PluginGrantRow};
pub use port_forwards::PortForwardRecord;
pub use region::{Region, RegionFollow};
pub use remote::{MAX_REMOTE_AUDIT, REMOTE_AUDIT_DAYS, RemoteAuditRecord, RemotePhoneRecord};
pub use remote_quota_alerts::QuotaAlertRecord;
pub use remote_removals::{MAX_REMOTE_REMOVALS, RemoteRemovalRecord};
pub use reset::Erased;
pub use restore::{RestoreRecords, StagedRestore};
pub use ssh_access::SshAccessRecord;
pub use ssh_servers::{SshAuthRecord, SshRouteRecord, SshServerRecord};
pub use team::{MAX_TEAM_HISTORY, TeamJobRecord, TeamSettingsRecord};
pub use team_checks::{TeamProjectRecord, TeamReviewPolicyRecord};
pub use team_notifications::TeamNotificationRecord;
pub use team_quota::{MAX_QUOTA_KIND_BYTES, TeamQuotaRecord};
pub use teams::{
    PRESET_AVATARS, TeamCheckRecord, TeamDispatchRecord, TeamMemberRecord, TeamMemoryRecord,
    TeamRecord, TeamRoleRecord, TeamWorkerRecord,
};
pub use teams_dispatch::{TeamJobDispatchRecord, TeamSuggestionRecord, TeamWorkerProfileRecord};
pub use teams_goals::TeamGoalRecord;
pub use teams_integration::{
    DEFAULT_CHECK_DEF, TeamCheckDefRecord, TeamIntegrationRecord, TeamJobLinksRecord,
    TeamMergeItemRecord,
};
pub use teams_lineups::TeamPauseRecord;
pub use teams_matrix::{TeamGoalMatrixRecord, TeamMatrixCellRecord, TeamMatrixResultRecord};
pub use teams_outcomes::TeamOutcomeRecord;
pub use teams_work::{TeamActivityRecord, TeamHandoffRecord};
pub use vm_mcp::VmMcpCatalog;
pub use workspaces::WorkspaceRecord;

/// A profile for store fixtures; tests never care which machine it names.
#[cfg(test)]
pub(crate) fn fixture_hardware() -> cm_model::HardwareProfile {
    cm_model::HardwareProfile::generate(cm_model::HardwareArch::host(), [0x11; 32], &[])
        .expect("the catalog builds a profile")
}

/// An open configuration database.
#[derive(Debug)]
pub struct Store {
    conn: rusqlite::Connection,
}
