//! A project's worktrees as a phone sees and handles them (`remote.md`, 第二期契約): listed,
//! looked at and removed as the computer's app does it, by the bridge of a conversation that
//! runs in the project (`worktrees.py`), so that what is busy, locked or holds work is told
//! the same way. A worktree goes by an id made of its path, never the path itself; with nothing
//! running in the account's projects there is no bridge to ask, and a phone hears that the
//! conversation it needs is not there.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use cm_chat::wire::{RemoveReason, WorktreeMessage, WorktreeRow};
use cm_chat_proto::{InstanceId, Timestamp};
use cm_remote::api::{
    ApiError, ApiResponse, BusyReason, ListWorktrees, Method, Missing, NewWorktree, OpenPlace,
    RemoveWorktree, WorktreeBase, WorktreeEntry, WorktreeList, WorktreeMerge, WorktreeRemoval,
    WorktreeStatus, WorktreeStatusQuery, limits,
};
use sha2::{Digest, Sha256};

use super::chats::{BridgeMessage, ChatQuestion, Chats, WorktreeLaunch};
use super::deferred::audited;
use super::errors::to_phone;
use super::gate::{self, Action};
use super::session::{Session, allowed_now};
use super::work::Job;
use crate::remote::service::Answer;

/// Folders of live conversations asked, at most, to find a worktree by its id.
const MAX_FOLDERS_ASKED: usize = 8;

/// The id a worktree goes by: it says nothing of its path.
pub(super) fn worktree_id(path: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(b"cm worktree v1\0");
    hash.update(path.as_bytes());
    hash.finalize()[..16]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Folders looked through, at most, for the repository a folder is in.
const MAX_DEPTH: usize = 64;

/// How a phone's new conversation in `folder` starts in `worktree`, as the computer's switch
/// starts one: refused where the folder is in no git repository, which Claude Code's
/// `--worktree` needs, rather than failing once it runs; a name of a worktree the repository
/// holds already opens that one. Only looked at on this computer, never run.
pub(super) async fn launch_in(
    folder: &str,
    worktree: NewWorktree,
) -> Result<WorktreeLaunch, ApiError> {
    let folder = PathBuf::from(folder);
    let name = worktree.name.clone();
    let found = tokio::task::spawn_blocking(move || {
        let root = repository_of(&folder)?;
        let is_existing = name
            .as_deref()
            .is_some_and(|name| is_folder(&root.join(".claude").join("worktrees").join(name)));
        Some(is_existing)
    })
    .await
    .map_err(|_| ApiError::Internal)?;
    let is_existing = found.ok_or(ApiError::Unsupported {
        what: "worktree".to_owned(),
    })?;
    let from_head = match worktree.base {
        Some(WorktreeBase::Head) => Some(true),
        Some(WorktreeBase::Fresh) => Some(false),
        Some(WorktreeBase::Unknown) | None => None,
    };
    Ok(crate::chat::phone_worktree(
        worktree.name,
        is_existing,
        from_head,
    ))
}

/// The folder of the repository `folder` is in: the nearest that holds `.git`.
fn repository_of(folder: &Path) -> Option<PathBuf> {
    folder
        .ancestors()
        .take(MAX_DEPTH)
        .find(|place| place.join(".git").symlink_metadata().is_ok())
        .map(Path::to_path_buf)
}

fn is_folder(path: &Path) -> bool {
    path.symlink_metadata()
        .is_ok_and(|metadata| metadata.is_dir())
}

fn no_conversation() -> ApiError {
    ApiError::NotFound {
        what: Missing::Conversation,
    }
}

fn no_worktree() -> ApiError {
    ApiError::NotFound {
        what: Missing::Worktree,
    }
}

/// Without those an agent keeps for itself: a phone would offer to remove them.
fn worktree_list(
    answer: Option<Result<BridgeMessage, cm_proto::ApiError>>,
) -> Result<(Vec<WorktreeRow>, bool), ApiError> {
    match answer.ok_or_else(no_conversation)? {
        Ok(BridgeMessage::Worktree(WorktreeMessage::WorktreeList {
            mut worktrees,
            is_partial,
            ..
        })) => {
            worktrees.retain(|row| row.keeper.is_none());
            Ok((worktrees, is_partial))
        }
        Ok(_) => Err(ApiError::Internal),
        Err(error) => Err(to_phone(&error)),
    }
}

/// The worktree `id` names among those of the account's projects that something runs in: the
/// folder whose bridge lists it, and its row. One a conversation's row names by its worktree's
/// name is found by that name.
async fn find(
    chats: &Arc<dyn Chats>,
    account: InstanceId,
    id: &str,
) -> Result<(String, WorktreeRow), ApiError> {
    let folders = chats.live_folders(account);
    if folders.is_empty() {
        return Err(no_conversation());
    }
    for folder in folders.into_iter().take(MAX_FOLDERS_ASKED) {
        let question = ChatQuestion::ListWorktrees { detail: false };
        let Ok((rows, _)) = worktree_list(chats.ask_in_folder(account, &folder, question).await)
        else {
            continue;
        };
        if let Some(row) = rows
            .into_iter()
            .find(|row| worktree_id(&row.path) == id || row.name == id)
        {
            return Ok((folder, row));
        }
    }
    Err(no_worktree())
}

/// How the worktree at `path` stands, as its bridge counts it.
async fn status_of(
    chats: &Arc<dyn Chats>,
    account: InstanceId,
    folder: &str,
    row: &WorktreeRow,
) -> Result<WorktreeStatus, ApiError> {
    let question = ChatQuestion::WorktreeStatus {
        path: row.path.clone(),
        detail: true,
    };
    let answer = chats
        .ask_in_folder(account, folder, question)
        .await
        .ok_or_else(no_conversation)?
        .map_err(|error| to_phone(&error))?;
    let BridgeMessage::Worktree(WorktreeMessage::WorktreeStatus {
        worktree: Some(found),
        ..
    }) = answer
    else {
        return Err(no_worktree());
    };
    let count = |value: Option<u64>| u32::try_from(value.unwrap_or(0)).unwrap_or(u32::MAX);
    let merge = match (found.changes, found.ahead) {
        (Some(0), Some(0)) => WorktreeMerge::Merged,
        (Some(changes), _) if changes > 0 => WorktreeMerge::Unmerged,
        (_, Some(ahead)) if ahead > 0 => WorktreeMerge::Unmerged,
        _ => WorktreeMerge::Unknown,
    };
    Ok(WorktreeStatus {
        id: worktree_id(&row.path),
        name: row.name.clone(),
        branch: found.branch.or_else(|| row.branch.clone()),
        changed_files: count(found.changes),
        added: count(found.insertions),
        removed: count(found.deletions),
        ahead: count(found.ahead),
        merge,
        is_in_use: row.is_busy,
    })
}

fn changed_at(row: &WorktreeRow) -> Option<Timestamp> {
    let millis = i64::try_from(row.last_active_at?).ok()?;
    Timestamp::from_millisecond(millis).ok()
}

/// What a removal the bridge refused comes to for a phone.
fn refusal(
    reason: RemoveReason,
    status: Option<&WorktreeStatus>,
) -> Result<WorktreeRemoval, ApiError> {
    match reason {
        // Work came, or was there: the person says once more that it goes too.
        RemoveReason::Dirty => Ok(WorktreeRemoval::Unmerged {
            ahead: status.map_or(0, |status| status.ahead),
            changed_files: status.map_or(0, |status| status.changed_files),
        }),
        RemoveReason::Busy => Err(ApiError::ChatOpen {
            place: OpenPlace::Linux,
            account: None,
        }),
        RemoveReason::Locked => Err(ApiError::Busy {
            reason: BusyReason::Unknown,
        }),
        RemoveReason::Refused | RemoveReason::Gone => Err(no_worktree()),
        RemoveReason::None | RemoveReason::Failed => Err(ApiError::Internal),
    }
}

impl Session {
    /// `worktree.list`: the project's worktrees, the newest first, by the bridge of a
    /// conversation that runs in it.
    pub(super) fn serve_list_worktrees(
        &mut self,
        list: ListWorktrees,
    ) -> Result<ApiResponse, ApiError> {
        self.check_account(list.account)?;
        let chats = Arc::clone(&self.shared.chats);
        let feeds = Arc::clone(&self.shared.lists);
        let key = self.list_key(list.account, true);
        let allowed = Arc::clone(&self.allowed);
        self.later(Job::Free(Box::pin(async move {
            gate::still_allowed(&allowed_now(&allowed), Method::ListWorktrees)?;
            let built = feeds
                .holding(key, |built| built.project(&list.project).is_some())
                .await
                .map_err(|error| to_phone(&error))?;
            let path =
                built
                    .project_paths
                    .get(&list.project)
                    .cloned()
                    .ok_or(ApiError::NotFound {
                        what: Missing::Project,
                    })?;
            let question = ChatQuestion::ListWorktrees { detail: false };
            let (rows, is_partial) =
                worktree_list(chats.ask_in_folder(list.account, &path, question).await)?;
            let mut worktrees: Vec<WorktreeEntry> = rows
                .iter()
                .map(|row| WorktreeEntry {
                    id: worktree_id(&row.path),
                    name: row.name.clone(),
                    branch: row.branch.clone(),
                    conversations: u32::try_from(
                        built
                            .rows
                            .iter()
                            .filter(|chat| {
                                chat.project == list.project
                                    && chat.worktree.as_deref() == Some(row.name.as_str())
                            })
                            .count(),
                    )
                    .unwrap_or(u32::MAX),
                    is_in_use: row.is_busy,
                    changed_at: changed_at(row),
                })
                .collect();
            worktrees.sort_by_key(|entry| std::cmp::Reverse(entry.changed_at));
            let is_partial = is_partial || worktrees.len() > limits::MAX_WORKTREES;
            worktrees.truncate(limits::MAX_WORKTREES);
            Ok(Answer::ready(ApiResponse::ListWorktrees(WorktreeList {
                worktrees,
                is_partial,
            })))
        })))
    }

    /// `worktree.status`: how one worktree stands now, as the computer's app shows it under a
    /// conversation's branch.
    pub(super) fn serve_worktree_status(
        &mut self,
        query: WorktreeStatusQuery,
    ) -> Result<ApiResponse, ApiError> {
        self.check_account(query.account)?;
        let chats = Arc::clone(&self.shared.chats);
        let allowed = Arc::clone(&self.allowed);
        self.later(Job::Free(Box::pin(async move {
            gate::still_allowed(&allowed_now(&allowed), Method::WorktreeStatus)?;
            let (folder, row) = find(&chats, query.account, &query.worktree).await?;
            let status = status_of(&chats, query.account, &folder, &row).await?;
            Ok(Answer::ready(ApiResponse::WorktreeStatus(status)))
        })))
    }

    /// `worktree.remove`: a worktree nobody is in goes, with its branch, once the person
    /// confirmed; one that holds work nowhere else only once they confirmed that too.
    pub(super) fn serve_remove_worktree(
        &mut self,
        remove: RemoveWorktree,
    ) -> Result<ApiResponse, ApiError> {
        self.check_account(remove.account)?;
        let chats = Arc::clone(&self.shared.chats);
        let shared = Arc::clone(&self.shared);
        let allowed = Arc::clone(&self.allowed);
        let (keep, phone) = (self.keep.clone(), self.phone);
        let key = (phone, remove.account, remove.key.clone());
        let work = async move {
            let account = remove.account;
            let done = async {
                gate::still_allowed(&allowed_now(&allowed), Method::RemoveWorktree)?;
                let (folder, row) = find(&chats, account, &remove.worktree).await?;
                if row.is_busy {
                    return Err(ApiError::ChatOpen {
                        place: OpenPlace::Linux,
                        account: None,
                    });
                }
                let status = status_of(&chats, account, &folder, &row).await.ok();
                let holds_work = status
                    .as_ref()
                    .is_some_and(|status| status.merge == WorktreeMerge::Unmerged);
                if holds_work && !remove.unmerged {
                    return refusal(RemoveReason::Dirty, status.as_ref());
                }
                gate::still_allowed(&allowed_now(&allowed), Method::RemoveWorktree)?;
                let question = ChatQuestion::WorktreeRemove {
                    path: row.path.clone(),
                    force: remove.unmerged,
                    wait: false,
                };
                let answer = chats
                    .ask_in_folder(account, &folder, question)
                    .await
                    .ok_or_else(no_conversation)?
                    .map_err(|error| to_phone(&error))?;
                match answer {
                    BridgeMessage::Worktree(WorktreeMessage::WorktreeRemoved {
                        ok: true, ..
                    }) => Ok(WorktreeRemoval::Removed),
                    BridgeMessage::Worktree(WorktreeMessage::WorktreeRemoved {
                        reason, ..
                    }) => refusal(reason, status.as_ref()),
                    _ => Err(ApiError::Internal),
                }
            }
            .await;
            audited(&keep, phone, Action::Worktree, Some(account), None, done).await
        };
        self.later(Job::Free(Box::pin(async move {
            let removal = shared.answers.removed.answer(key, work).await?;
            Ok(Answer::ready(ApiResponse::RemoveWorktree(removal)))
        })))
    }
}

#[cfg(test)]
#[path = "worktrees_tests.rs"]
mod tests;
