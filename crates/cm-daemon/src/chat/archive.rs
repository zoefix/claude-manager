//! Where the records of conversations are, for the list's `recent` and for reading a
//! conversation's past (stage2.md, 列表與歷史). An account's records are read on this computer
//! while its conversation view is mounted, or would be at its next start; otherwise they are
//! only in its Linux: the list says so, and one is read there (`linux_record.rs`), never from a
//! copy an earlier view left here, which ends where that view did.
//!
//! On this computer the folders are the account's own and the library's project folders its
//! view shows, a library folder only when the conversations sampled in it started inside the
//! shared folder it would belong to, as the conversation list decides (`conversations/index`;
//! the same rules, read here for the chat service). Listed for every account, a library folder
//! several of them see is read once, and what is in it says which accounts see it
//! (`owners.rs`).
//!
//! A conversation with Codex has no such record: the list has those the account's Codex listed
//! last, from the database.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, Weak};
use std::time::Duration;

use async_trait::async_trait;
use cm_chat_proto::SubSessionRefusal;
use cm_conversations::history::{Ask, FarError, HistoryError, LinuxOnly, ListSource, Storage};
use cm_conversations::{HEAD_SCAN, Judge, Registered, Rules, Verdict};
use cm_model::Provider;
use cm_proto::chat::{ChatListEntry, ChatRef, InstanceId};
use cm_proto::{ApiError, ClaudeEngine, ErrorCode, InstanceState, InstanceTarget, TeamMemberRef};
use cm_store::CodexThreadRecord;
use tokio::sync::broadcast;

use super::owners::{Sharing, share_out, sharers};
pub(crate) use super::record_lookup::RecordPlace;
use super::record_lookup::{Records, here, records_in};
use super::refusals::unknown_chat;
use super::session_owner::{self, Taker};
use super::sub_sessions::{NearLimit, codex_problem};
use crate::codex::{CodexAccounts, kept};
use crate::daemon::Daemon;

const MAX_FOLDERS: usize = 10_000;
/// Records sampled to tell whether a library folder belongs to a shared folder.
const SAMPLED: usize = 3;
const LIST_BUDGET: Duration = Duration::from_secs(5);
/// How long an account's Linux may take to say what it has open.
const OPEN_WAIT: Duration = Duration::from_millis(1500);
/// How long looking for a conversation in an account's records may take: one of its shared
/// folders may be on a disk that does not answer.
const SEEN_WAIT: Duration = Duration::from_millis(1500);

/// A page of recent conversations.
#[derive(Debug, Default)]
pub(crate) struct RecentPage {
    pub(crate) recent: Vec<ChatListEntry>,
    pub(crate) cursor: Option<String>,
    /// The accounts that see each listed conversation of a folder several accounts read, by
    /// session; listed under one of them, which the service decides.
    pub(crate) shared: HashMap<String, Sharing>,
}

/// Where a conversation's record is.
pub(crate) enum Location {
    Here(Storage),
    /// Only in the account's Linux, if there: what asks it.
    Linux(Ask),
    Nowhere,
}

/// Where the past of a conversation with Codex is.
pub(crate) struct CodexSource {
    /// Whom the official history is asked of.
    pub(crate) accounts: Arc<dyn CodexAccounts>,
    /// The account's own folder, with what the daemon kept of it (`crate::codex::kept`).
    pub(crate) folder: PathBuf,
    /// As the account's Codex listed it last.
    pub(crate) listed: Option<CodexThreadRecord>,
}

/// What Claude's own work at once may be in an account, and what holds a place in it now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct TaskLoad {
    /// The account's 「同時進行的任務」; none while it is automatic.
    pub(crate) limit: Option<u32>,
    /// Sub-sessions and 協作's work running in it.
    pub(crate) load: usize,
}

#[async_trait]
pub(crate) trait Archive: Send + Sync {
    /// What Claude's own work at once may be in `instance`, and what runs of it now.
    async fn task_load(&self, _instance: cm_model::InstanceId) -> TaskLoad {
        TaskLoad::default()
    }
    /// Keeps that `session` is a sub-session of `parent`, started with `title`.
    async fn link(
        &self,
        _instance: cm_model::InstanceId,
        _session: &str,
        _parent: &str,
        _title: &str,
    ) {
    }
    /// The conversation `session` was started from, as the account keeps its links.
    async fn parent_of(&self, _instance: cm_model::InstanceId, _session: &str) -> Option<String> {
        None
    }
    /// The conversation that went by `former` goes by `session` from now on: the title and the
    /// pin the person gave it go along.
    async fn carry_label(&self, _instance: cm_model::InstanceId, _former: &str, _session: &str) {}
    async fn recent(
        &self,
        instance: Option<InstanceId>,
        cursor: Option<&str>,
        limit: Option<u32>,
    ) -> Result<RecentPage, ApiError>;
    async fn locate(&self, chat: &ChatRef) -> Result<Location, ApiError>;
    /// Whether `instance`'s records are only in its Linux, as that has them now; none while it
    /// does not say.
    fn is_in_linux(&self, _instance: cm_model::InstanceId) -> Option<bool> {
        None
    }
    /// Refuses while `instance`'s Linux could not start: its disk is on its way to another
    /// place, or can't be reached.
    async fn check_ready(&self, _instance: cm_model::InstanceId) -> Result<(), ApiError> {
        Ok(())
    }
    /// Whom `instance` has, Claude first: a new conversation is with the first unless it names
    /// another.
    async fn providers(&self, _instance: cm_model::InstanceId) -> Vec<Provider> {
        vec![Provider::Claude]
    }
    /// Why no conversation can start with `provider`, which `instance` has, as last seen; none
    /// where one can, or nobody looked yet.
    fn agent_problem(
        &self,
        _instance: cm_model::InstanceId,
        _provider: Provider,
    ) -> Option<SubSessionRefusal> {
        None
    }
    /// Whether `instance`'s `provider` has nearly used up its limits, for Claude those of the
    /// sign-in that `engine` works with, the account's own choice for none.
    fn near_limit(
        &self,
        _instance: cm_model::InstanceId,
        _provider: Provider,
        _engine: Option<ClaudeEngine>,
    ) -> Option<NearLimit> {
        None
    }
    /// Every account for which [`Self::agent_problem`] may say something else from now on. Of
    /// Claude's own sign-in nobody is told: a conversation that asks looks.
    fn agent_changes(&self) -> Option<broadcast::Receiver<cm_model::InstanceId>> {
        None
    }
    /// Whether `session` is one of `instance`'s conversations with Codex: one that it opened or
    /// made here lately, as last listed, or as kept.
    async fn is_codex_thread(&self, _instance: cm_model::InstanceId, _session: &str) -> bool {
        false
    }
    /// All of `instance`'s conversations with Codex, as last listed: archived ones too, the last
    /// spoken in first.
    async fn codex_threads(
        &self,
        _instance: cm_model::InstanceId,
    ) -> Result<Vec<CodexThreadRecord>, ApiError> {
        Ok(Vec::new())
    }
    /// Where the past of `session`, a conversation with `instance`'s Codex, is read.
    async fn codex_source(
        &self,
        _instance: cm_model::InstanceId,
        _session: &str,
    ) -> Result<CodexSource, ApiError> {
        Err(unknown_chat())
    }
    /// Where a conversation of `instance`'s may start for `folder`: a folder shared with it, as
    /// `chatHost.create` checks; the canonical path.
    async fn start_folder(
        &self,
        instance: cm_model::InstanceId,
        folder: &str,
    ) -> Result<String, ApiError>;
    /// The accounts whose records on this computer hold `session`, oldest first, with whatever
    /// tells them apart (`owners.rs`); none when it is in no record here.
    async fn sharing(&self, session: &str) -> Result<Sharing, ApiError>;
    /// Whether `instance`'s records on this computer hold `session`, so that its Claude Code can
    /// write on in it.
    async fn sees(
        &self,
        _instance: cm_model::InstanceId,
        _session: &str,
    ) -> Result<bool, ApiError> {
        Ok(true)
    }
    /// Where `instance`'s record of `session` says it ran, as this computer names it; none
    /// when the account has no such record here, or it says nothing of a folder.
    async fn record_place(
        &self,
        instance: cm_model::InstanceId,
        session: &str,
    ) -> Result<Option<RecordPlace>, ApiError>;
    /// Whether a Claude Code in `instance`'s Linux has `session` open, as its registrations
    /// say; false while its Linux is stopped, an error when it could not say in time.
    async fn is_open_in(
        &self,
        instance: cm_model::InstanceId,
        session: &str,
    ) -> Result<bool, ApiError>;
    /// As [`is_open_in`](Self::is_open_in), of the Claude Code that Claude Desktop runs alone.
    async fn is_open_in_desktop(
        &self,
        _instance: cm_model::InstanceId,
        _session: &str,
    ) -> Result<bool, ApiError> {
        Ok(false)
    }
    /// The accounts whose Claude Desktop runs: it takes up any conversation they see.
    fn with_claude_desktop(&self) -> Vec<cm_model::InstanceId> {
        Vec::new()
    }
    /// Those of `takers`, whose Linux runs, that run as the Claude sign-in `session`'s record
    /// names (`session_owner`); none when it names nobody.
    async fn signed_in_as_owner(
        &self,
        _session: &str,
        _takers: &[Taker],
    ) -> Vec<cm_model::InstanceId> {
        Vec::new()
    }
}

/// The daemon's accounts and their records.
#[derive(Default)]
pub(crate) struct DaemonArchive {
    daemon: OnceLock<Weak<Daemon>>,
}

impl DaemonArchive {
    pub(crate) fn bind(&self, daemon: Weak<Daemon>) {
        let _ = self.daemon.set(daemon);
    }

    pub(crate) fn has_account(&self, id: cm_model::InstanceId) -> bool {
        self.daemon()
            .is_ok_and(|daemon| daemon.instances.get(id).is_some())
    }

    fn daemon(&self) -> Result<Arc<Daemon>, ApiError> {
        self.daemon
            .get()
            .and_then(Weak::upgrade)
            .ok_or_else(|| ApiError::internal("the daemon is stopping"))
    }

    /// The Claude Codes in `instance`'s Linux that have `session` open, as they register
    /// themselves; none while its Linux is stopped.
    async fn open_there(
        &self,
        instance: cm_model::InstanceId,
        session: &str,
    ) -> Result<Vec<Registered>, ApiError> {
        let daemon = self.daemon()?;
        let account = daemon.instances.get(instance).and_then(|handle| {
            let is_running =
                handle.with_status(|status| matches!(status.state, InstanceState::Running));
            is_running.then(|| handle.account().cloned()).flatten()
        });
        let Some(account) = account else {
            return Ok(Vec::new());
        };
        let mut open = tokio::time::timeout(OPEN_WAIT, account.checked_open_conversations())
            .await
            .map_err(|_| ApiError::internal("the account's Linux did not say in time"))??;
        open.retain(|open| open.session.eq_ignore_ascii_case(session));
        Ok(open)
    }
}

pub(super) fn model_id(instance: InstanceId) -> cm_model::InstanceId {
    cm_model::InstanceId::from(instance.as_uuid())
}

/// One account's records, and whether its Linux runs.
async fn source(daemon: &Daemon, id: cm_model::InstanceId) -> Result<(ListSource, bool), ApiError> {
    let (mut list, is_running, is_here) = here(daemon, id).await?;
    if !is_here {
        let target = InstanceTarget {
            instance: id.to_string(),
        };
        // Not one of the app's windows: what they and the phones' lists were told stays theirs.
        let index = crate::conversations::index_besides_windows(daemon, target).await?;
        list.linux_only = index
            .conversations
            .into_iter()
            .filter(|found| found.provider.is_claude())
            .map(|found| LinuxOnly {
                title: found.title.or(found.prompt).unwrap_or_default(),
                session: found.session,
                project: found.project,
                worktree: found.worktree,
                updated_at: found.updated_at,
                is_headless: found.is_headless,
            })
            .collect();
    }
    Ok((list, is_running))
}

/// The account's conversations with Codex, each where `rules` list its folder.
async fn with_codex(
    daemon: &Daemon,
    id: cm_model::InstanceId,
    rules: &Rules,
) -> Result<Vec<LinuxOnly>, ApiError> {
    let threads = daemon
        .store
        .call(move |store| store.codex_threads(id))
        .await?;
    let listed = threads.into_iter().filter(|thread| !thread.is_archived);
    Ok(listed.map(|thread| placed(thread, rules)).collect())
}

/// One of them, as its Codex listed it last; an archived one too.
async fn codex_thread(
    daemon: &Daemon,
    id: cm_model::InstanceId,
    session: &str,
) -> Result<Option<CodexThreadRecord>, ApiError> {
    let thread = session.to_owned();
    daemon
        .store
        .call(move |store| store.codex_thread(id, &thread))
        .await
}

fn place_of(thread: &CodexThreadRecord, rules: &Rules) -> RecordPlace {
    let place = rules.place(&thread.cwd);
    RecordPlace {
        cwd: place.cwd,
        project: place.project,
        worktree: place.worktree,
    }
}

fn placed(thread: CodexThreadRecord, rules: &Rules) -> LinuxOnly {
    let place = rules.place(&thread.cwd);
    LinuxOnly {
        title: thread.title.or(thread.preview).unwrap_or_default(),
        session: thread.thread,
        project: place.project,
        worktree: place.worktree,
        updated_at: thread.updated_at,
        is_headless: thread.is_headless,
    }
}

fn subfolders(root: &Path) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    entries
        .take(MAX_FOLDERS)
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| Some((entry.file_name().into_string().ok()?, entry.path())))
        .collect()
}

/// The account's own project folders, and the library's its view shows. Blocking.
pub(super) fn folders(library: &Path, private: &Path, rules: &Rules) -> Vec<PathBuf> {
    let own = subfolders(private);
    let judge = Judge::new(rules);
    let mut found = Vec::new();
    for (name, path) in subfolders(library) {
        let Some((shown, folder)) = rules.shown_name(&name) else {
            continue;
        };
        let has_own = || own.iter().any(|(name, _)| *name == shown);
        if verdict(&path, &judge, folder).is_some_and(|verdict| verdict.is_shown(has_own)) {
            found.push(path);
        }
    }
    own.into_iter().map(|(_, path)| path).chain(found).collect()
}

/// `None` for a folder that cannot be read.
fn verdict(project: &Path, judge: &Judge<'_>, folder: usize) -> Option<Verdict> {
    let cwds: Vec<String> = std::fs::read_dir(project)
        .ok()?
        .take(MAX_FOLDERS)
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.ends_with(".jsonl"))
        })
        .take(SAMPLED)
        .filter_map(|entry| {
            let file = cm_platform::open_without_links(&entry.path()).ok()?;
            cm_conversations::transcript_cwd(file, HEAD_SCAN)
        })
        .collect();
    Some(judge.verdict(folder, cwds.iter().map(String::as_str)))
}

/// Whether this computer's records are still to be mounted in `id`'s Linux, just started: what
/// its own disk has till then may be an old copy.
async fn is_yet_to_join(daemon: &Daemon, id: cm_model::InstanceId) -> Result<bool, ApiError> {
    let instance = crate::resolve::instance(daemon, &id.to_string()).await?;
    let is_wanted = daemon.preferences.borrow().conversation_sync && instance.syncs_conversations();
    let mount = daemon
        .instances
        .get(id)
        .and_then(|handle| handle.account()?.conversation_mount());
    Ok(is_wanted && matches!(mount, Some(cm_instance::ConversationMount::Pending)))
}

fn not_together_yet() -> ApiError {
    ApiError::new(
        ErrorCode::GuestUnreachable,
        "the account's conversations are not all together with this computer's yet",
    )
}

pub(crate) fn from_history(error: &HistoryError) -> ApiError {
    match error {
        HistoryError::BadCursor | HistoryError::BadLimit | HistoryError::BadOffset => {
            ApiError::invalid_request(error.to_string())
        }
        HistoryError::NoItem | HistoryError::NoImage => ApiError::not_found("item", "?"),
        // The item is there; the whole of its text is in no record read here.
        HistoryError::NoText => {
            ApiError::not_found("text", "?").with_param("reason", "notInRecord")
        }
        HistoryError::BadSession | HistoryError::Far(FarError::NoRecord) => unknown_chat(),
        HistoryError::Far(FarError::NotRunning) => {
            ApiError::new(ErrorCode::InstanceNotRunning, error.to_string())
        }
        HistoryError::Far(FarError::NoAnswer | FarError::BadAnswer) => {
            ApiError::new(ErrorCode::GuestUnreachable, error.to_string())
        }
        _ => ApiError::internal(error.to_string()),
    }
}

#[async_trait]
impl Archive for DaemonArchive {
    async fn task_load(&self, instance: cm_model::InstanceId) -> TaskLoad {
        let Ok(daemon) = self.daemon() else {
            return TaskLoad::default();
        };
        let limit = crate::resolve::instance(&daemon, &instance.to_string())
            .await
            .ok()
            .and_then(|instance| instance.task_limit);
        TaskLoad {
            limit,
            load: daemon.team.sub_session_count(instance) + daemon.crew.working_in(instance),
        }
    }

    async fn link(&self, instance: cm_model::InstanceId, session: &str, parent: &str, title: &str) {
        let Ok(daemon) = self.daemon() else {
            return;
        };
        let params = cm_proto::LinkConversation {
            instance: instance.to_string(),
            session: session.to_owned(),
            parent: Some(parent.to_owned()),
            title: Some(title.to_owned()),
        };
        if let Err(error) = crate::conversations::link(&daemon, params).await {
            tracing::warn!(code = ?error.code, "a sub-session could not be linked to its conversation");
        }
    }

    async fn carry_label(&self, instance: cm_model::InstanceId, former: &str, session: &str) {
        let Ok(daemon) = self.daemon() else {
            return;
        };
        let carried = crate::conversations::carry_label(&daemon, instance, former, session);
        if let Err(error) = carried.await {
            tracing::warn!(%instance, code = %error.code, "a conversation got its id without the title or the pin it had");
        }
    }

    async fn parent_of(&self, instance: cm_model::InstanceId, session: &str) -> Option<String> {
        let daemon = self.daemon().ok()?;
        let links = daemon
            .store
            .call(move |store| store.conversation_links(instance))
            .await
            .ok()?;
        links
            .into_iter()
            .find(|link| link.session == session)
            .map(|link| link.parent)
    }

    async fn recent(
        &self,
        instance: Option<InstanceId>,
        cursor: Option<&str>,
        limit: Option<u32>,
    ) -> Result<RecentPage, ApiError> {
        let daemon = self.daemon()?;
        let ids: Vec<cm_model::InstanceId> = match instance {
            Some(instance) => vec![model_id(instance)],
            None => daemon
                .instances
                .all_with_ids()
                .into_iter()
                .map(|(id, _)| id)
                .collect(),
        };
        let is_every_account = instance.is_none();
        let mut sources = Vec::new();
        let mut up = Vec::new();
        let mut links = Vec::new();
        let mut codexs = HashSet::new();
        for id in &ids {
            let id = *id;
            let (mut listed, is_running) = source(&daemon, id).await?;
            let with_codex = with_codex(&daemon, id, &listed.rules).await?;
            codexs.extend(with_codex.iter().map(|thread| thread.session.clone()));
            listed.linux_only.extend(with_codex);
            sources.push(listed);
            if is_running {
                up.push(InstanceId::from(id.as_uuid()));
            }
            let of = daemon
                .store
                .call(move |store| store.conversation_links(id))
                .await?;
            links.extend(of.into_iter().map(|link| (id, link.session, link.parent)));
        }
        let logs: Vec<(cm_model::InstanceId, PathBuf)> = ids
            .iter()
            .map(|id| {
                let log = daemon.paths.instance_dir(*id);
                (*id, log.join("conversation-origins.jsonl"))
            })
            .collect();
        let cursor = cursor.map(str::to_owned);
        let reader = Arc::clone(&daemon);
        let (page, seen_by, started) = tokio::task::spawn_blocking(move || {
            let shared = if is_every_account {
                share_out(&mut sources)
            } else {
                HashMap::new()
            };
            let deadline = std::time::Instant::now() + LIST_BUDGET;
            let page =
                cm_conversations::history::list(&sources, cursor.as_deref(), limit, deadline)?;
            let seen_by = sharers(
                &shared,
                page.recent.iter().map(|entry| entry.chat.session.as_str()),
            );
            let started = if seen_by.is_empty() {
                HashMap::new()
            } else {
                reader.conversation_index.started(&logs)
            };
            Ok::<_, HistoryError>((page, seen_by, started))
        })
        .await
        .map_err(|error| crate::errors::internal("listing the conversations stopped", &error))?
        .map_err(|error| from_history(&error))?;
        let mut recent = page.recent;
        for entry in &mut recent {
            // A session is one conversation of this computer, under whichever account.
            entry.parent = links
                .iter()
                .find(|(_, session, _)| *session == entry.chat.session)
                .map(|(_, _, parent)| parent.clone());
            if codexs.contains(&entry.chat.session) {
                entry.provider = cm_proto::chat::Provider::Codex;
                entry.is_linux_only = false;
            }
        }
        let shared = seen_by
            .into_iter()
            .map(|(session, accounts)| {
                let sharing = Sharing {
                    started_by: started
                        .get(&session)
                        .map(|id| InstanceId::from(id.as_uuid())),
                    up: up
                        .iter()
                        .copied()
                        .filter(|id| accounts.contains(id))
                        .collect(),
                    accounts,
                };
                (session, sharing)
            })
            .collect();
        Ok(RecentPage {
            recent,
            cursor: page.cursor,
            shared,
        })
    }

    async fn locate(&self, chat: &ChatRef) -> Result<Location, ApiError> {
        let daemon = self.daemon()?;
        let instance = model_id(chat.instance);
        let (list, _, is_here) = here(&daemon, instance).await?;
        if !is_here {
            if is_yet_to_join(&daemon, instance).await? {
                return Err(not_together_yet());
            }
            return Ok(Location::Linux(super::linux_record::asker(
                &daemon, instance,
            )));
        }
        let session = chat.session.clone();
        let found = tokio::task::spawn_blocking(move || {
            let name = format!("{session}.jsonl");
            list.folders
                .iter()
                .find(|folder| {
                    std::fs::symlink_metadata(folder.join(&name)).is_ok_and(|meta| meta.is_file())
                })
                .and_then(|folder| Storage::new(folder, &session).ok())
        })
        .await
        .map_err(|error| crate::errors::internal("finding a conversation stopped", &error))?;
        match found {
            Some(storage) => Ok(Location::Here(storage)),
            // It may be among the account's own, which are still on their way here.
            None if records_in(&daemon, instance) == Records::Moving => Err(not_together_yet()),
            None => Ok(Location::Nowhere),
        }
    }

    fn is_in_linux(&self, instance: cm_model::InstanceId) -> Option<bool> {
        let daemon = self.daemon().ok()?;
        match records_in(&daemon, instance) {
            Records::Joined | Records::Moving | Records::Joining => Some(false),
            Records::Apart | Records::Own => Some(true),
            Records::Unsaid => None,
        }
    }

    async fn check_ready(&self, instance: cm_model::InstanceId) -> Result<(), ApiError> {
        crate::disk_locations::check_ready(&*self.daemon()?, instance).await
    }

    async fn providers(&self, instance: cm_model::InstanceId) -> Vec<Provider> {
        let found = match self.daemon() {
            Ok(daemon) => crate::resolve::instance(&daemon, &instance.to_string()).await,
            Err(error) => Err(error),
        };
        match found {
            Ok(account) => Provider::ALL
                .into_iter()
                .filter(|provider| account.has(*provider))
                .collect(),
            // What starts there says why it can't.
            Err(_) => vec![Provider::Claude],
        }
    }

    fn agent_problem(
        &self,
        instance: cm_model::InstanceId,
        provider: Provider,
    ) -> Option<SubSessionRefusal> {
        let daemon = self.daemon().ok()?;
        match provider {
            // One that is not installed yet is waited for, as for any conversation with it.
            Provider::Claude => {
                let handle = daemon.instances.get(instance)?;
                let problem = handle.engine_standing(None).problem;
                problem.map(|_| SubSessionRefusal::SignedOut)
            }
            Provider::Codex => match daemon.codex.status(instance) {
                Some(status) => codex_problem(&status),
                None => Some(SubSessionRefusal::NotInstalled),
            },
        }
    }

    fn near_limit(
        &self,
        instance: cm_model::InstanceId,
        provider: Provider,
        engine: Option<ClaudeEngine>,
    ) -> Option<NearLimit> {
        let daemon = self.daemon().ok()?;
        let worker = match provider {
            Provider::Claude => TeamMemberRef::Account(instance),
            Provider::Codex => {
                daemon.codex.need_quota(instance);
                TeamMemberRef::Codex(instance)
            }
        };
        NearLimit::of(daemon.crew.nearly_full(&worker, engine))
    }

    fn agent_changes(&self) -> Option<broadcast::Receiver<cm_model::InstanceId>> {
        Some(self.daemon().ok()?.codex.changes())
    }

    async fn is_codex_thread(&self, instance: cm_model::InstanceId, session: &str) -> bool {
        let Ok(daemon) = self.daemon() else {
            return false;
        };
        if daemon.codex.has_named(instance, session) {
            return true;
        }
        let thread = session.to_owned();
        let listed = daemon
            .store
            .call(move |store| store.is_codex_thread(instance, &thread))
            .await;
        let is_listed = listed.unwrap_or_else(|error| {
            tracing::warn!(%instance, code = %error.code, "could not tell whether a conversation is with Codex");
            false
        });
        if is_listed {
            return true;
        }
        let (folder, thread) = (daemon.paths.instance_dir(instance), session.to_owned());
        let is_kept = move || kept::standing(&folder, &thread).is_some();
        tokio::task::spawn_blocking(is_kept).await.unwrap_or(false)
    }

    async fn codex_threads(
        &self,
        instance: cm_model::InstanceId,
    ) -> Result<Vec<CodexThreadRecord>, ApiError> {
        let daemon = self.daemon()?;
        daemon
            .store
            .call(move |store| store.codex_threads(instance))
            .await
    }

    async fn codex_source(
        &self,
        instance: cm_model::InstanceId,
        session: &str,
    ) -> Result<CodexSource, ApiError> {
        let daemon = self.daemon()?;
        Ok(CodexSource {
            accounts: Arc::clone(&daemon.codex) as Arc<dyn CodexAccounts>,
            folder: daemon.paths.instance_dir(instance),
            listed: codex_thread(&daemon, instance, session).await?,
        })
    }

    async fn start_folder(
        &self,
        instance: cm_model::InstanceId,
        folder: &str,
    ) -> Result<String, ApiError> {
        let daemon = self.daemon()?;
        let instance = crate::resolve::instance(&daemon, &instance.to_string()).await?;
        crate::handlers::folders::require_shared(&daemon, &instance, folder).await
    }

    async fn sharing(&self, session: &str) -> Result<Sharing, ApiError> {
        super::record_lookup::sharing(&self.daemon()?, session).await
    }

    async fn sees(&self, instance: cm_model::InstanceId, session: &str) -> Result<bool, ApiError> {
        let daemon = self.daemon()?;
        let looking = super::record_lookup::sees(&daemon, instance, session);
        tokio::time::timeout(SEEN_WAIT, looking)
            .await
            .map_err(|_| ApiError::internal("the account's records were not read in time"))?
    }

    async fn record_place(
        &self,
        instance: cm_model::InstanceId,
        session: &str,
    ) -> Result<Option<RecordPlace>, ApiError> {
        let daemon = self.daemon()?;
        let Some(thread) = codex_thread(&daemon, instance, session).await? else {
            return super::record_lookup::record_place(&daemon, instance, session).await;
        };
        let account = crate::resolve::instance(&daemon, &instance.to_string()).await?;
        let rules = crate::sharing::conversation_rules(&daemon, &account).await?;
        Ok(Some(place_of(&thread, &rules)))
    }

    async fn is_open_in(
        &self,
        instance: cm_model::InstanceId,
        session: &str,
    ) -> Result<bool, ApiError> {
        Ok(!self.open_there(instance, session).await?.is_empty())
    }

    async fn is_open_in_desktop(
        &self,
        instance: cm_model::InstanceId,
        session: &str,
    ) -> Result<bool, ApiError> {
        let open = self.open_there(instance, session).await?;
        Ok(open.iter().any(|open| open.desktop))
    }

    fn with_claude_desktop(&self) -> Vec<cm_model::InstanceId> {
        self.daemon()
            .map(|daemon| daemon.desktop.with_claude())
            .unwrap_or_default()
    }

    async fn signed_in_as_owner(
        &self,
        session: &str,
        takers: &[Taker],
    ) -> Vec<cm_model::InstanceId> {
        let Ok(daemon) = self.daemon() else {
            return Vec::new();
        };
        session_owner::signed_in_as_owner(&daemon, session, takers).await
    }
}

#[cfg(test)]
mod tests {
    use cm_conversations::Folder;
    use cm_proto::chat::Timestamp;
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn a_conversation_with_codex_is_listed_by_this_computers_name_of_its_folder() {
        let app = Folder::new("/mnt/cm-host/c/Users/me/app", r"C:\Users\me\app");
        let rules = Rules::new(vec![app]);
        let thread = CodexThreadRecord {
            thread: "01a2a27a-e147-7863-b5d1-9c1962e8cee8".into(),
            cwd: "/mnt/cm-host/c/Users/me/app/.claude/worktrees/login".into(),
            title: None,
            preview: Some("Fix the login page".into()),
            is_headless: true,
            is_archived: false,
            created_at: Timestamp::UNIX_EPOCH,
            updated_at: Timestamp::UNIX_EPOCH,
        };
        let listed = LinuxOnly {
            session: thread.thread.clone(),
            title: "Fix the login page".into(),
            project: r"C:\Users\me\app".into(),
            worktree: Some("login".into()),
            updated_at: Timestamp::UNIX_EPOCH,
            is_headless: true,
        };
        // Whoever takes it up starts in the folder that this computer has by that name.
        let taken_up = RecordPlace {
            cwd: r"C:\Users\me\app\.claude\worktrees\login".into(),
            project: r"C:\Users\me\app".into(),
            worktree: Some("login".into()),
        };
        assert_eq!(place_of(&thread, &rules), taken_up);
        assert_eq!(placed(thread, &rules), listed);
    }
}
