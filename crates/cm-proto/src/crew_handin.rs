//! Handing finished work to the project's own merge queue (`docs/crew.md`), and the crew's
//! worktrees.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// Longest command a project may set, in characters.
pub const MAX_CREW_COMMAND_CHARS: usize = 1000;
/// Most spare worktrees a project keeps ready.
pub const MAX_CREW_SPARE_WORKTREES: u32 = 3;
/// Longest reason of a rejection, in characters.
pub const MAX_CREW_HAND_IN_REASON_CHARS: usize = 1000;
/// Most rejections of one task that go back to its member by themselves; the next goes to the
/// pilot.
pub const MAX_CREW_HAND_IN_RETURNS: u32 = 3;
/// Most worktrees one `crew.worktrees` answer holds.
pub const MAX_CREW_WORKTREES: usize = 500;

/// The commands the person set for handing work in. They run on this computer as the person,
/// with the task given only in environment variables.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewHandInCommands {
    /// Hands a finished task in. Empty in `crew.updateProject`: no hand-in, merge locally.
    pub command: String,
    /// Prints how a hand-in stands, as JSON; absent: the person or the lead marks it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub status: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewHandInState {
    /// The hand-in command runs.
    Sending,
    Queued,
    Verifying,
    Merged,
    Rejected,
    Withdrawn,
}

/// A task's latest hand-in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewHandIn {
    pub state: CrewHandInState,
    /// The project's own id of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub id: Option<String>,
    /// `queued`: its place, when the status command says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub position: Option<u32>,
    /// `rejected`: why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub reason: Option<String>,
    /// The commit handed in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub commit: Option<String>,
    /// `merged`: the commit the project says it became.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub merged_commit: Option<String>,
    /// No status command: the person or the lead marks it merged or rejected.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub by_hand: bool,
    /// Tasks that depend on it no longer wait for it (「不用等」).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_released: bool,
    pub at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub checked_at: Option<Timestamp>,
    /// How many rejections of the task went back to its member by themselves; carried from one
    /// hand-in to the next.
    #[serde(default, skip_serializing_if = "is_zero")]
    #[cfg_attr(feature = "ts", ts(as = "Option<u32>", optional))]
    pub returned: u32,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde passes a reference"
)]
fn is_zero(count: &u32) -> bool {
    *count == 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewHandInStep {
    Withdraw,
    MarkMerged,
    MarkRejected,
    DontWait,
    /// Runs the status command now; at most once in 10 seconds (`too_soon`).
    Check,
}

/// `crew.handIn`: what the person does about a task's hand-in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChangeCrewHandIn {
    pub task: String,
    pub step: CrewHandInStep,
    /// With `mark_rejected`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub reason: Option<String>,
    /// With `mark_merged`: the commit it became, when it is another one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub commit: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewWorktreeState {
    /// Its task is under way.
    Active,
    /// Its task is done and not merged yet.
    Done,
    /// Handed in and not confirmed.
    HandIn,
    /// Closed with its worktree kept.
    Kept,
    /// Merged; it may be removed.
    Merged,
    /// Made ahead for a task to come.
    Spare,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewWorktreeEntry {
    /// On this computer.
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub task: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub goal: Option<String>,
    /// Its task's title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub title: Option<String>,
    pub state: CrewWorktreeState,
    /// Its work is on the goal's branch.
    pub is_merged: bool,
    /// Its size on disk, once measured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional, type = "number"))]
    pub bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub changed_at: Option<Timestamp>,
}

/// `crew.worktrees`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewWorktrees {
    pub project: String,
    pub items: Vec<CrewWorktreeEntry>,
    /// Sizes are still being measured: ask again shortly.
    pub is_measuring: bool,
}

/// `crew.clearClosedWorktrees`: what clearing the worktrees of a project's closed tasks came to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewClearedWorktrees {
    pub removed: u32,
    /// Those that stay, at most [`MAX_CREW_WORKTREES`].
    pub kept: Vec<CrewKeptWorktree>,
    /// How many stay in all.
    pub kept_total: u32,
    /// The project's worktrees now.
    pub worktrees: CrewWorktrees,
}

/// A closed task's worktree that stays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewKeptWorktree {
    pub path: String,
    pub task: String,
    pub title: String,
    pub why: CrewWorktreeStays,
    /// With `other`: what Claude Manager or git said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum CrewWorktreeStays {
    /// Kept when its task was closed.
    Kept,
    /// The project keeps the worktrees of merged tasks.
    KeepsMerged,
    /// It has changes that are not committed.
    Uncommitted,
    /// Its branch has commits the goal's branch lacks.
    Unmerged,
    /// Another task works there, or its task is open again.
    InUse,
    Other,
}

/// `crew.removeWorktree`: the person removes one by hand.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RemoveCrewWorktree {
    pub project: String,
    pub path: String,
    /// The person confirmed removing work that is not merged.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub unmerged: bool,
}
