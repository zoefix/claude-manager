//! The local branches a goal may start from (`crew.branches`, `docs/crew.md`〈git〉).

use serde::{Deserialize, Serialize};

/// Most branches one `crew.branches` answer holds.
pub const MAX_CREW_BRANCHES: usize = 1000;

/// `crew.branches`: one of the project's folders, its first when absent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewBranchesQuery {
    pub project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub folder: Option<String>,
}

/// The folder's repository as git's own files on this computer say; empty when they cannot be
/// read that way. Claude Manager's own branches (`cm/…`) are left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrewBranches {
    /// The branch the folder is on; absent when it is on none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub current: Option<String>,
    /// Local branches by name, at most [`MAX_CREW_BRANCHES`].
    pub branches: Vec<String>,
}
