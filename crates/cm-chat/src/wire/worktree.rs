//! What the bridge answers about the folder's repository and its worktrees
//! (`worktree/worktreeProtocol.ts`, from `guest/claude-gui/worktrees.py`).

use cm_chat_proto::Provider;
use serde::Serialize;
use serde_json::Value;

use super::values::{
    Object, array, branch, guest_path, is_true, number, object, one_of, plain, request_id,
    session_id, whole,
};

const MAX_ROWS: usize = 50;
const MAX_COUNT: u64 = 1_000_000;
const MAX_TIME_MS: f64 = 8.64e15;
const MAX_NAME_UNITS: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum WorktreeMessage {
    RepoInfo {
        request_id: String,
        #[serde(flatten)]
        repo: RepoInfo,
    },
    WorktreeList {
        request_id: String,
        is_partial: bool,
        worktrees: Vec<WorktreeRow>,
    },
    /// No worktree: the path is in none, or in the folder's own checkout.
    WorktreeStatus {
        request_id: String,
        path: String,
        worktree: Option<SessionWorktree>,
    },
    WorktreeRemoved {
        request_id: String,
        ok: bool,
        reason: RemoveReason,
        is_branch_deleted: bool,
    },
    WorktreeIgnored {
        request_id: String,
        ok: bool,
    },
    /// `ok`: no lock of the tab's own `claude` is left on the worktree.
    WorktreeReleased {
        request_id: String,
        ok: bool,
    },
    /// The command could not be run at all.
    WorktreeFailed {
        request_id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoInfo {
    pub state: RepoState,
    pub root: Option<String>,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub default_branch: Option<String>,
    pub is_ignored: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RepoState {
    Ready,
    NotRepository,
    NoCommits,
    NoGit,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeRow {
    pub path: String,
    pub name: String,
    pub branch: Option<String>,
    pub changes: Option<u64>,
    pub ahead: Option<u64>,
    pub last_active_at: Option<u64>,
    /// The last conversation there, if any; the bridge knows Claude's alone.
    pub session: Option<String>,
    /// Whom it is with.
    #[serde(skip_serializing_if = "Provider::is_claude")]
    pub provider: Provider,
    /// Whose own program made it, at a place of its own: the app shows it and leaves it alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keeper: Option<Provider>,
    pub is_busy: bool,
    pub is_locked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionWorktree {
    pub path: String,
    pub name: String,
    pub branch: Option<String>,
    pub is_managed: bool,
    pub changes: Option<u64>,
    pub insertions: Option<u64>,
    pub deletions: Option<u64>,
    pub ahead: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoveReason {
    #[serde(rename = "")]
    None,
    Gone,
    Busy,
    Locked,
    Dirty,
    Refused,
    Failed,
}

const REPO_STATES: &[(&str, RepoState)] = &[
    ("ready", RepoState::Ready),
    ("not_repository", RepoState::NotRepository),
    ("no_commits", RepoState::NoCommits),
    ("no_git", RepoState::NoGit),
];

/// Claude Code keeps none but those the app looks after too.
const KEEPERS: &[(&str, Provider)] = &[("codex", Provider::Codex)];

const REMOVE_REASONS: &[(&str, RemoveReason)] = &[
    ("", RemoveReason::None),
    ("gone", RemoveReason::Gone),
    ("busy", RemoveReason::Busy),
    ("locked", RemoveReason::Locked),
    ("dirty", RemoveReason::Dirty),
    ("refused", RemoveReason::Refused),
    ("failed", RemoveReason::Failed),
];

fn count(value: Option<&Value>) -> Option<u64> {
    whole(value, MAX_COUNT)
}

fn time(value: Option<&Value>) -> Option<u64> {
    let number = number(value).filter(|number| (0.0..=MAX_TIME_MS).contains(number))?;
    // Within 0..=8.64e15, so the cast is exact after the floor.
    Some(number.floor() as u64)
}

fn worktree_name(value: Option<&Value>) -> Option<String> {
    plain(value, MAX_NAME_UNITS)
}

/// `^[0-9a-f]{4,40}$`, either case.
fn is_head(text: &str) -> bool {
    (4..=40).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn parse_repo(raw: &Object) -> Option<RepoInfo> {
    let state = one_of(raw.get("state"), REPO_STATES)?;
    let root = guest_path(raw.get("root"));
    let head_raw = raw.get("head").filter(|head| !head.is_null());
    let head = head_raw
        .and_then(Value::as_str)
        .filter(|head| is_head(head));
    // A repository is told by its root; a head that is given has to be one.
    if (state == RepoState::Ready && root.is_none()) || (head_raw.is_some() && head.is_none()) {
        return None;
    }
    Some(RepoInfo {
        state,
        root,
        branch: branch(raw.get("branch")),
        head: head.map(str::to_owned),
        default_branch: branch(raw.get("defaultBranch")),
        is_ignored: raw.get("isIgnored").and_then(Value::as_bool),
    })
}

fn parse_row(raw: &Value) -> Option<WorktreeRow> {
    let raw = raw.as_object()?;
    let keeper = raw.get("keeper").filter(|keeper| !keeper.is_null());
    Some(WorktreeRow {
        path: guest_path(raw.get("path"))?,
        name: worktree_name(raw.get("name"))?,
        branch: branch(raw.get("branch")),
        changes: count(raw.get("changes")),
        ahead: count(raw.get("ahead")),
        last_active_at: time(raw.get("lastActiveAt")),
        session: session_id(raw.get("session")),
        provider: Provider::Claude,
        // One kept by who knows whom is not shown as the app's own, which can be removed.
        keeper: match keeper {
            Some(keeper) => Some(one_of(Some(keeper), KEEPERS)?),
            None => None,
        },
        is_busy: is_true(raw.get("isBusy")),
        is_locked: is_true(raw.get("isLocked")),
    })
}

fn parse_session_worktree(raw: &Object) -> Option<SessionWorktree> {
    Some(SessionWorktree {
        path: guest_path(raw.get("path"))?,
        name: worktree_name(raw.get("name"))?,
        branch: branch(raw.get("branch")),
        is_managed: is_true(raw.get("isManaged")),
        changes: count(raw.get("changes")),
        insertions: count(raw.get("insertions")),
        deletions: count(raw.get("deletions")),
        ahead: count(raw.get("ahead")),
    })
}

/// A worktree answer; `None` without a sound request id, or for a type it is not.
pub(crate) fn parse_worktree_message(raw: &Object) -> Option<WorktreeMessage> {
    let request_id = request_id(raw.get("requestId"))?;
    Some(match raw.get("type")?.as_str()? {
        "repo_info" => WorktreeMessage::RepoInfo {
            request_id,
            repo: parse_repo(raw)?,
        },
        "worktree_list" => {
            let rows = array(raw.get("worktrees"))?;
            WorktreeMessage::WorktreeList {
                request_id,
                is_partial: is_true(raw.get("isPartial")) || rows.len() > MAX_ROWS,
                worktrees: rows.iter().take(MAX_ROWS).filter_map(parse_row).collect(),
            }
        }
        "worktree_status" => {
            let path = guest_path(raw.get("path"))?;
            let worktree = match raw.get("worktree") {
                Some(Value::Null) => None,
                worktree => Some(parse_session_worktree(object(worktree)?)?),
            };
            WorktreeMessage::WorktreeStatus {
                request_id,
                path,
                worktree,
            }
        }
        "worktree_removed" => WorktreeMessage::WorktreeRemoved {
            request_id,
            ok: raw.get("ok")?.as_bool()?,
            reason: one_of(raw.get("reason"), REMOVE_REASONS)?,
            is_branch_deleted: is_true(raw.get("isBranchDeleted")),
        },
        "worktree_ignored" => WorktreeMessage::WorktreeIgnored {
            request_id,
            ok: is_true(raw.get("ok")),
        },
        "worktree_released" => WorktreeMessage::WorktreeReleased {
            request_id,
            ok: is_true(raw.get("ok")),
        },
        "worktree_failed" => WorktreeMessage::WorktreeFailed { request_id },
        _ => return None,
    })
}
