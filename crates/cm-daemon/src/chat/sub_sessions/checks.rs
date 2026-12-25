//! Whether a start may go ahead, checked as its card comes and again on Start: the parent is
//! still open, the folder is the parent's or one shared with the account, the account's caps
//! (`model::caps`) and its 「同時進行的任務」 leave room, it does not nest too deep, and a worktree
//! has a repository to come from. The caps count every sub-session still open on automatic, and
//! only those that have not ended when the person set a number, which also counts 協作's work
//! (`Census`). One with another agent needs that agent to be there, signed in and not near its
//! limits.

use std::path::Path;
use std::time::Duration;

use cm_chat::wire::{BridgeCommand, BridgeMessage, RepoState, WorktreeMessage};
use cm_chat_proto::SubSessionRefusal;
use tokio::time::Instant;

use super::agents::{Agents, takes_new_worktree};
use super::family;
use super::model::{MAX_DEPTH, START_WINDOW, StartRequest, caps};
use super::refusal::{Counts, Refused};
use crate::chat::service::{ChatService, Live};

/// An answer of the parent's plugin slower than this goes without what it would have told.
pub(super) const ASK_WAIT: Duration = Duration::from_secs(5);

/// What the account's sub-sessions stand at, for the caps.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Census {
    /// The account's 「同時進行的任務」; none while automatic.
    pub(super) limit: Option<u32>,
    /// The conversation's sub-sessions still open, each whether it still runs.
    pub(super) children: Vec<bool>,
    /// The account's sub-sessions still open however they nest, each whether it still runs.
    pub(super) account: Vec<bool>,
    /// What holds a place in the limit now: sub-sessions that run and 協作's work.
    pub(super) load: usize,
    /// How deep the conversation nests, itself counted.
    pub(super) depth: usize,
}

impl Census {
    /// How many of `open` count: those that run when the person set a number, else all.
    fn counted(&self, open: &[bool]) -> usize {
        if self.limit.is_some() {
            open.iter().filter(|is_running| **is_running).count()
        } else {
            open.len()
        }
    }

    /// Why a start cannot go ahead for the caps, or none.
    pub(super) fn problem(&self) -> Option<SubSessionRefusal> {
        let caps = caps(self.limit);
        if self.counted(&self.children) >= caps.children {
            return Some(SubSessionRefusal::Limit);
        }
        if self.counted(&self.account) >= caps.account {
            return Some(SubSessionRefusal::Account);
        }
        if let Some(limit) = self.limit
            && self.load >= usize::try_from(limit).unwrap_or(usize::MAX)
        {
            return Some(SubSessionRefusal::Busy);
        }
        (self.depth + 1 > MAX_DEPTH).then_some(SubSessionRefusal::Depth)
    }

    /// The numbers Claude is told with a refusal.
    pub(super) fn counts(&self) -> Counts {
        Counts {
            limit: self.limit,
            children: self.counted(&self.children),
            account: self.counted(&self.account),
            load: self.load,
        }
    }
}

/// The census of `live`'s account now.
pub(super) async fn census_of(service: &ChatService, live: &Live) -> Census {
    let load = service
        .surroundings
        .archive
        .task_load(live.host.instance)
        .await;
    Census {
        limit: load.limit,
        children: family::children(service, live)
            .iter()
            .map(|(_, status)| status.ended.is_none())
            .collect(),
        account: family::of_account_sub_sessions(service, live)
            .iter()
            .map(|status| status.ended.is_none())
            .collect(),
        load: load.load,
        depth: family::depth_of(service, live),
    }
}

/// Notes a start asked for in the account at `now`; false, noting nothing, when `max` or more
/// were asked for within [`START_WINDOW`].
pub(super) fn may_ask(asked: &mut Vec<Instant>, max: usize, now: Instant) -> bool {
    asked.retain(|at| now.saturating_duration_since(*at) < START_WINDOW);
    if asked.len() >= max {
        return false;
    }
    asked.push(now);
    true
}

/// Why a start cannot go ahead now; else the folder it would work in, as this computer names
/// it.
pub(super) async fn check(
    service: &ChatService,
    live: &Live,
    request: &StartRequest,
) -> Result<String, Refused> {
    if live.runner.status().borrow().ended.is_some() {
        return Err(SubSessionRefusal::Closed.into());
    }
    if let Some(refused) = refused_agent(service, live, request).await {
        return Err(refused);
    }
    let folder = folder_for(service, live, request)
        .await
        .ok_or(SubSessionRefusal::Folder)?;
    if let Some(problem) = census_of(service, live).await.problem() {
        return Err(problem.into());
    }
    if request.is_worktree
        && (request.folder.is_none() || plain(&folder) == plain(&live.host.cwd))
        && repo_state(live)
            .await
            .is_some_and(|state| state != RepoState::Ready)
    {
        return Err(SubSessionRefusal::Repo.into());
    }
    Ok(folder)
}

/// Why none can be with the agent it asks for now. The conversation's own agent runs, so nothing
/// but a worktree it cannot have speaks against that one.
async fn refused_agent(
    service: &ChatService,
    live: &Live,
    request: &StartRequest,
) -> Option<Refused> {
    let (instance, own) = (live.host.instance, live.host.provider);
    let provider = request.agent.unwrap_or(own);
    let no_worktree = (request.is_worktree && !takes_new_worktree(provider))
        .then(|| Refused::of_agent(provider, SubSessionRefusal::NoWorktree));
    if provider == own {
        return no_worktree;
    }
    let archive = &*service.surroundings.archive;
    let agents = Agents::of(archive, instance, own).await;
    let agents = agents.with_limits(archive, instance);
    let Some(agent) = agents.all.iter().find(|agent| agent.provider == provider) else {
        let refusal = SubSessionRefusal::ProviderMissing;
        return Some(Refused::of_agent(provider, refusal));
    };
    match agent.problem {
        Some(problem) => Some(Refused {
            resets_at: agent.resets_at,
            ..Refused::of_agent(provider, problem)
        }),
        None => no_worktree,
    }
}

/// Where a sub-session works, as this computer names it: a folder Claude names, or else where
/// the parent works now (a worktree it moved into), not where its host opened. Either must be
/// within the parent's folder or a folder shared with the account; none when it may not.
pub(super) async fn folder_for(
    service: &ChatService,
    live: &Live,
    request: &StartRequest,
) -> Option<String> {
    let cwd = live.host.cwd.clone();
    let guest = match &request.folder {
        Some(folder) => Some(folder.clone()),
        None => live
            .runner
            .desktop()
            .await
            .ok()
            .and_then(|desktop| desktop.session_cwd),
    };
    let Some(guest) = guest else {
        return Some(cwd);
    };
    let folder = host_path(&guest, &cwd);
    if is_within(&folder, &cwd) {
        return Some(folder);
    }
    service
        .surroundings
        .archive
        .start_folder(live.host.instance, &folder)
        .await
        .ok()
}

/// A Linux folder as this computer names it, with no separator at its end but a root's own:
/// unchanged on the Mac, `/mnt/cm-host/c/…` → `C:\…` when the parent's folder is a Windows
/// path, with `\\?\` before it or not. One that would climb stays as it is.
fn host_path(guest: &str, cwd: &str) -> String {
    let guest = match guest.trim_end_matches(['/', '\\']) {
        "" => "/",
        trimmed => trimmed,
    };
    let is_windows =
        matches!(plain(cwd).as_bytes(), [drive, b':', ..] if drive.is_ascii_alphabetic());
    if is_windows && let Some(path) = cm_model::windows_host_path(guest) {
        return path;
    }
    guest.to_owned()
}

/// Whether `path` is `folder` or inside it, with `\\?\` before either or not.
fn is_within(path: &str, folder: &str) -> bool {
    let (path, folder) = (plain(path), plain(folder));
    let folder = folder.trim_end_matches(['/', '\\']);
    path == folder
        || path
            .strip_prefix(folder)
            .is_some_and(|rest| rest.starts_with(['/', '\\']))
}

/// `path` without the `\\?\` that Windows puts before a drive path it resolves, as the
/// parent's folder has it.
fn plain(path: &str) -> String {
    cm_platform::without_verbatim_prefix(Path::new(path))
        .to_string_lossy()
        .into_owned()
}

/// Whether the parent's folder has a git repository with a commit, as its plugin says; none
/// when it could not say in time.
async fn repo_state(live: &Live) -> Option<RepoState> {
    let mut answers = live
        .runner
        .ask(Box::new(|request_id| BridgeCommand::RepoInfo {
            request_id,
        }))
        .await
        .ok()?;
    let answer = tokio::time::timeout(ASK_WAIT, answers.recv())
        .await
        .ok()??;
    match answer {
        BridgeMessage::Worktree(WorktreeMessage::RepoInfo { repo, .. }) => Some(repo.state),
        _ => None,
    }
}

#[cfg(test)]
#[path = "checks_tests.rs"]
mod tests;
