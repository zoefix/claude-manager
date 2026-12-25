//! `conversations.index`, `conversations.arrangeProjects` and `conversations.link`: an account's
//! whole conversation list (`docs/conversation-sync.md` 〈對話列表〉). While Linux has the
//! conversation view mounted, or is stopped with conversation sync on, it is read on this
//! computer, from the folders the view is made of, so it is there while Linux is stopped too;
//! while Linux runs without the view, or is stopped with sync off, it comes from Linux, or the
//! last list Linux gave. Transcripts are only read. Conversations with the account's Codex are
//! listed among them, from the store, where `crate::codex` keeps what Codex listed last. The
//! person's order of project folders and the links between sub-sessions and their parents are
//! kept in the store too.

mod assemble;
mod changes;
mod found;
mod guest;
mod host;
mod open;
mod origins;
mod read_on;
mod requests;
mod watch;

pub(crate) use watch::follow;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use cm_conversations::Rules;
use cm_model::{Instance, InstanceId};
use cm_proto::{
    ApiError, ArrangeProjects, ConversationIndex, ConversationIndexChanged,
    ConversationIndexSource, Event, InstanceState, InstanceTarget, LinkConversation,
};
use jiff::Timestamp;
use tokio::sync::broadcast;

use self::assemble::{Parts, assemble};
use self::changes::FolderChanges;
use self::found::Found;
use self::guest::GuestState;
use self::host::{HostLayout, HostMemo};
use self::open::OpenState;
use self::origins::OriginMemo;
use self::read_on::{ReadOn, read_on};
use crate::daemon::Daemon;
use crate::errors::{Chain, internal};
use crate::resolve;
use crate::runtime::Account;

/// Time one build may spend reading transcripts; past it the list says it is partial, and the
/// next build goes on from there.
const READ_BUDGET: Duration = Duration::from_secs(10);
/// How often an account's Linux is asked what it has open and, while its list is read there,
/// what it keeps.
const GUEST_EVERY: Duration = Duration::from_secs(10);
/// How long a list waits for Linux's listing before answering with the last one.
const LISTING_WAIT: Duration = Duration::from_secs(3);
/// Longest one listing in Linux may take.
const LISTING_LIMIT: Duration = Duration::from_secs(20);

/// Every account's list state; an account's is made when it is first asked for.
#[derive(Default)]
pub(crate) struct Indexes {
    accounts: Mutex<HashMap<InstanceId, Arc<AccountIndex>>>,
    origins: Arc<Mutex<OriginMemo>>,
    /// The folders lists are read from on this computer, watched while they are.
    folders: Arc<FolderChanges>,
    /// Accounts whose list changed since the phones' lists last read it.
    lists: Telling,
    /// Accounts whose conversations came, went or read otherwise since the phones' titles last
    /// read them.
    titles: Telling,
}

/// Accounts one kind of reader is to hear of.
struct Telling(broadcast::Sender<InstanceId>);

impl Default for Telling {
    fn default() -> Self {
        Self(broadcast::channel(64).0)
    }
}

#[derive(Default)]
struct AccountIndex {
    /// What earlier builds read of this computer's transcripts; held while one builds, so
    /// builds of one account take turns and each goes on from the last.
    host: Arc<tokio::sync::Mutex<HostMemo>>,
    guest: Arc<GuestState>,
    /// Held while Linux lists its conversations, so it does once at a time.
    listing: Arc<tokio::sync::Mutex<()>>,
    open: Arc<OpenState>,
    watch: Mutex<watch::Watched>,
}

impl AccountIndex {
    fn watch(&self) -> MutexGuard<'_, watch::Watched> {
        self.watch.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Indexes {
    fn lock(&self) -> MutexGuard<'_, HashMap<InstanceId, Arc<AccountIndex>>> {
        self.accounts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn account(&self, id: InstanceId) -> Arc<AccountIndex> {
        Arc::clone(self.lock().entry(id).or_default())
    }

    /// Forgets accounts that are not in `ids`.
    fn keep_only(&self, ids: &[InstanceId]) {
        self.lock().retain(|id, _| ids.contains(id));
    }

    /// Accounts whose list a client asked for lately.
    fn watched(&self, now: Instant) -> Vec<InstanceId> {
        self.lock()
            .iter()
            .filter(|(_, account)| account.watch().is_watched(now))
            .map(|(id, _)| *id)
            .collect()
    }

    /// Accounts whose list changed since the phones' lists last read it, from now on.
    pub(crate) fn lists_told(&self) -> broadcast::Receiver<InstanceId> {
        self.lists.0.subscribe()
    }

    fn tell_lists(&self, id: InstanceId) {
        let _ = self.lists.0.send(id);
    }

    /// Accounts whose conversations came, went or read otherwise since the phones' titles last
    /// read them, from now on.
    pub(crate) fn titles_told(&self) -> broadcast::Receiver<InstanceId> {
        self.titles.0.subscribe()
    }

    fn tell_titles(&self, id: InstanceId) {
        let _ = self.titles.0.send(id);
    }

    /// Which account started each library conversation, as the origin logs of `logs` (every
    /// account, in the order they are kept) say; a log is read again only once it changed.
    /// Blocking.
    pub(crate) fn started(&self, logs: &[(InstanceId, PathBuf)]) -> HashMap<String, InstanceId> {
        self.origins
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .started(logs)
    }
}

/// `conversations.index`: what the app's windows were told is now this.
pub(crate) async fn index(
    daemon: &Daemon,
    params: InstanceTarget,
) -> Result<ConversationIndex, ApiError> {
    let index = read(daemon, params, |watch, index, now| {
        watch.requested(index, now)
    })
    .await?;
    // What nobody told of follows by itself.
    daemon.codex.look_at_list(index.instance);
    Ok(index)
}

/// [`index`] for a reader that is not one of the app's windows nor a phone's, such as the chat
/// service's recent conversations: the list is kept current as for any reader, but what the
/// others were told stays as it was, so a change this read saw first still reaches them.
pub(crate) async fn index_besides_windows(
    daemon: &Daemon,
    params: InstanceTarget,
) -> Result<ConversationIndex, ApiError> {
    read(daemon, params, |watch, _, now| watch.keep_current(now)).await
}

/// [`index`] for the phones' lists: what they were told is now this, and the windows' stays as it
/// was ([`Indexes::lists_told`] says when it changes again).
pub(crate) async fn index_for_lists(
    daemon: &Daemon,
    params: InstanceTarget,
) -> Result<ConversationIndex, ApiError> {
    let index = read(daemon, params, |watch, index, now| {
        watch.read_by_lists(index, now)
    })
    .await?;
    daemon.codex.look_at_list_on_a_phone(index.instance);
    Ok(index)
}

/// [`index`] for the titles a phone sees outside its list: what they were told is now this, the
/// others' stays as it was ([`Indexes::titles_told`] says when they read otherwise).
pub(crate) async fn index_for_titles(
    daemon: &Daemon,
    params: InstanceTarget,
) -> Result<ConversationIndex, ApiError> {
    read(daemon, params, |watch, index, now| {
        watch.read_by_titles(index, now)
    })
    .await
}

async fn read(
    daemon: &Daemon,
    params: InstanceTarget,
    mark: impl FnOnce(&mut watch::Watched, &ConversationIndex, Instant),
) -> Result<ConversationIndex, ApiError> {
    let instance = resolve::instance(daemon, &params.instance).await?;
    let state = daemon.conversation_index.account(instance.id);
    let index = build(daemon, &instance, &state).await?;
    mark(&mut state.watch(), &index, Instant::now());
    Ok(index)
}

/// `conversations.arrangeProjects`.
pub(crate) async fn arrange_projects(
    daemon: &Daemon,
    params: ArrangeProjects,
) -> Result<(), ApiError> {
    let projects = requests::checked_projects(params.projects)?;
    let instance = resolve::instance(daemon, &params.instance).await?;
    let id = instance.id;
    let count = projects.len();
    let is_changed = daemon
        .store
        .call(move |store| store.set_conversation_project_order(id, &projects))
        .await?;
    if is_changed {
        tracing::info!(instance = %id, projects = count, "arranged the conversation list");
        changed(daemon, id);
    }
    Ok(())
}

/// `conversations.link`.
pub(crate) async fn link(daemon: &Daemon, params: LinkConversation) -> Result<(), ApiError> {
    let link = requests::checked_link(params.session, params.parent, params.title)?;
    let instance = resolve::instance(daemon, &params.instance).await?;
    let id = instance.id;
    let is_linked = link.parent.is_some();
    let is_changed = daemon
        .store
        .call(move |store| match &link.parent {
            Some(parent) => store.link_conversation(
                id,
                &link.session,
                parent,
                link.title.as_deref(),
                Timestamp::now(),
            ),
            None => store.unlink_conversation(id, &link.session),
        })
        .await?;
    if is_changed {
        tracing::info!(instance = %id, is_linked, "linked a sub-session to its conversation");
        changed(daemon, id);
    }
    Ok(())
}

/// Forgets a conversation that was deleted: its links, its place in the last list Linux gave,
/// so neither that list nor a listing begun before the delete brings it back, and the lists
/// read on this computer before. Whether the list changed.
pub(crate) async fn forget(
    daemon: &Daemon,
    id: InstanceId,
    session: &str,
) -> Result<bool, ApiError> {
    let guest = Arc::clone(&daemon.conversation_index.account(id).guest);
    let folders = Arc::clone(&daemon.conversation_index.folders);
    let folder = daemon.paths.instance_dir(id);
    let gone = session.to_owned();
    let unlisted = tokio::task::spawn_blocking(move || {
        folders.count_own();
        let is_listed = guest.forget(&gone, &folder);
        if let Err(error) = guest.keep(&folder) {
            tracing::warn!(error = %Chain(&error), "could not keep the conversation list Linux gave");
        }
        is_listed
    })
    .await
    .map_err(|error| internal("forgetting a deleted conversation stopped", &error))?;
    let session = session.to_owned();
    let unlinked = daemon
        .store
        .call(move |store| store.forget_conversation_links(id, &session))
        .await?;
    Ok(unlisted || unlinked)
}

/// Forgets all that Linux kept on its own disk, which was deleted there; answers which they
/// were.
pub(crate) async fn forget_guests(
    daemon: &Daemon,
    id: InstanceId,
) -> Result<HashSet<String>, ApiError> {
    let guest = Arc::clone(&daemon.conversation_index.account(id).guest);
    let folder = daemon.paths.instance_dir(id);
    tokio::task::spawn_blocking(move || guest.forget_all(&folder))
        .await
        .map_err(|error| internal("forgetting the deleted conversations stopped", &error))?
        .map_err(|error| internal("could not delete the conversation list Linux gave", &error))
}

/// Holds off this computer's reads of an account's list, which watch and read its folder,
/// until dropped.
pub(crate) struct HostReadsPaused {
    _memo: tokio::sync::OwnedMutexGuard<HostMemo>,
}

/// Lets a read of the account's list on this computer end, stops watching its conversations,
/// and holds off further reads until the result is dropped, so the account's folder can be
/// moved: Windows refuses to move a folder while anything in it is open.
pub(crate) async fn pause_host_reads(daemon: &Daemon, id: InstanceId) -> HostReadsPaused {
    let memo = Arc::clone(&daemon.conversation_index.account(id).host)
        .lock_owned()
        .await;
    let folders = Arc::clone(&daemon.conversation_index.folders);
    let private = private_folder(daemon, id);
    if let Err(error) = tokio::task::spawn_blocking(move || folders.forget(&private)).await {
        tracing::warn!(instance = %id, error = %Chain(&error), "could not stop watching an account's conversations");
    }
    HostReadsPaused { _memo: memo }
}

/// Where the account's own conversations are kept on this computer.
fn private_folder(daemon: &Daemon, id: InstanceId) -> PathBuf {
    daemon.paths.instance_dir(id).join("conversations")
}

/// Tells every window the account's list changed.
pub(crate) fn changed(daemon: &Daemon, id: InstanceId) {
    // What a client fetches now is what the watcher compares with next.
    daemon.conversation_index.account(id).watch().forget_told();
    daemon
        .events
        .publish(Event::ConversationIndexChanged(ConversationIndexChanged {
            instance: id,
        }));
}

/// What was read for a list, before it is put together.
struct Read {
    source: ConversationIndexSource,
    found: Vec<Found>,
    /// Which account started each library conversation that one did.
    started: HashMap<String, InstanceId>,
    is_partial: bool,
    read_at: Timestamp,
}

impl Read {
    /// Of an account without Claude.
    fn nothing() -> Self {
        Self {
            source: ConversationIndexSource::Live,
            found: Vec::new(),
            started: HashMap::new(),
            is_partial: false,
            read_at: Timestamp::now(),
        }
    }

    /// Adds the account's conversations with Codex.
    fn take_codex(&mut self, listed: impl Iterator<Item = Found>) {
        let before = self.found.len();
        self.found.extend(listed);
        // These are known, whether Linux ever listed the others or not.
        let has_some = self.found.len() > before;
        if has_some && self.source == ConversationIndexSource::Unknown {
            self.source = ConversationIndexSource::Saved;
        }
    }
}

async fn build(
    daemon: &Daemon,
    instance: &Instance,
    state: &Arc<AccountIndex>,
) -> Result<ConversationIndex, ApiError> {
    #[cfg(all(feature = "fake", unix))]
    crate::testing::note_read(crate::testing::ListRead::Build);
    let id = instance.id;
    let rules = crate::sharing::conversation_rules(daemon, instance).await?;
    let has_codex = instance.has_codex;
    let (links, order, with_codex) = daemon
        .store
        .call(move |store| {
            Ok((
                store.conversation_links(id)?,
                store.conversation_project_order(id)?,
                if has_codex {
                    store.codex_threads(id)?
                } else {
                    Vec::new()
                },
            ))
        })
        .await?;
    let (mut read, open) = if instance.has_claude {
        read_claude(daemon, instance, state, &rules).await?
    } else {
        (Read::nothing(), HashSet::new())
    };
    let with_codex = with_codex.into_iter().filter(|thread| !thread.is_archived);
    read.take_codex(with_codex.map(Found::from));
    // The crew's conversations never show in an account's list (`docs/crew.md`).
    let hidden = daemon.chat.hidden.all();
    read.found.retain(|found| {
        !hidden.contains(&found.session)
            && !daemon
                .chat
                .hidden
                .is_left(&found.session, &found.cwd, None, found.updated_at)
    });
    Ok(assemble(Parts {
        instance: id,
        source: read.source,
        found: read.found,
        rules: &rules,
        links: &links,
        order: &order,
        open: &open,
        started: &read.started,
        is_partial: read.is_partial,
        read_at: read.read_at,
    }))
}

/// The account's conversations with Claude, and those that are open somewhere.
async fn read_claude(
    daemon: &Daemon,
    instance: &Instance,
    state: &Arc<AccountIndex>,
    rules: &Rules,
) -> Result<(Read, HashSet<String>), ApiError> {
    let id = instance.id;
    let is_sync_wanted =
        daemon.preferences.borrow().conversation_sync && instance.syncs_conversations();
    let account = running_account(daemon, id);
    let mount = account.as_ref().and_then(Account::conversation_mount);
    let side = read_on(is_sync_wanted, mount.as_ref());
    let folder = daemon.paths.instance_dir(id);
    let read = async {
        if side == ReadOn::Host {
            let layout = HostLayout {
                library: daemon.mcp.home().join(".claude").join("projects"),
                private: private_folder(daemon, id),
                rules: rules.clone(),
            };
            let logs = daemon
                .instances
                .all_with_ids()
                .into_iter()
                .map(|(other, _)| {
                    let log = daemon.paths.instance_dir(other);
                    (other, log.join("conversation-origins.jsonl"))
                })
                .collect();
            read_host(
                state,
                layout,
                logs,
                Arc::clone(&daemon.conversation_index.origins),
                Arc::clone(&daemon.conversation_index.folders),
            )
            .await
        } else {
            read_guest(state, account.clone(), folder.clone()).await
        }
    };
    // Open in this computer's own Claude Code is open too, as a delete finds it.
    let home = daemon.mcp.home().to_owned();
    let here = async move {
        tokio::task::spawn_blocking(move || super::sessions_open_here(&home))
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or_default()
    };
    let (mut open, here, read) = tokio::join!(
        state.open.sessions(account.clone(), GUEST_EVERY),
        here,
        read
    );
    open.extend(here);
    Ok((read?, open))
}

/// The account's runtime while its Linux runs.
fn running_account(daemon: &Daemon, id: InstanceId) -> Option<Account> {
    let handle = daemon.instances.get(id)?;
    let is_running = handle.with_status(|status| matches!(status.state, InstanceState::Running));
    if is_running {
        handle.account().cloned()
    } else {
        None
    }
}

/// This computer's copies, read again only when something in their folders changed. The work
/// goes on to its end even if nobody waits any more, so what it read is kept for the next
/// build.
async fn read_host(
    state: &Arc<AccountIndex>,
    layout: HostLayout,
    logs: Vec<(InstanceId, PathBuf)>,
    origins: Arc<Mutex<OriginMemo>>,
    folders: Arc<FolderChanges>,
) -> Result<Read, ApiError> {
    let mut memo = Arc::clone(&state.host).lock_owned().await;
    let read_at = Timestamp::now();
    let (scan, started) = tokio::task::spawn_blocking(move || {
        let now = Instant::now();
        let scan = host::scan_if_changed(&layout, &mut memo, &folders, READ_BUDGET, now);
        let started = origins
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .started(&logs);
        (scan, started)
    })
    .await
    .map_err(|error| internal("reading the conversations stopped", &error))?;
    Ok(Read {
        source: ConversationIndexSource::Live,
        found: scan.found,
        started,
        is_partial: scan.is_partial,
        read_at,
    })
}

/// What Linux keeps on its own disk, asked at most every [`GUEST_EVERY`] while it runs; else
/// the last list.
async fn read_guest(
    state: &Arc<AccountIndex>,
    account: Option<Account>,
    folder: PathBuf,
) -> Result<Read, ApiError> {
    let is_running = account.is_some();
    if let Some(account) = account
        && !state.guest.was_tried_within(GUEST_EVERY)
        && let Ok(listing) = Arc::clone(&state.listing).try_lock_owned()
    {
        let guest = Arc::clone(&state.guest);
        let folder = folder.clone();
        let ask = tokio::spawn(async move {
            let _listing = listing;
            let known = guest.start();
            let answer =
                tokio::time::timeout(LISTING_LIMIT, account.list_conversations(&known)).await;
            let listing = match answer {
                Ok(Ok(listing)) => Some(listing),
                Ok(Err(error)) => {
                    tracing::warn!(code = %error.code, "Linux could not list its conversations");
                    None
                }
                Err(_) => {
                    tracing::warn!("Linux took too long to list its conversations");
                    None
                }
            };
            let kept = tokio::task::spawn_blocking(move || {
                guest.answered(listing, Timestamp::now(), &folder);
                guest.keep(&folder)
            })
            .await;
            if let Ok(Err(error)) = kept {
                tracing::warn!(error = %Chain(&error), "could not keep the conversation list Linux gave");
            }
        });
        let _ = tokio::time::timeout(LISTING_WAIT, ask).await;
    }
    let guest = Arc::clone(&state.guest);
    let answer = tokio::task::spawn_blocking(move || guest.answer(&folder, is_running))
        .await
        .map_err(|error| internal("reading the saved conversation list stopped", &error))?;
    Ok(match answer {
        Some((saved, is_live)) => Read {
            source: if is_live {
                ConversationIndexSource::Live
            } else {
                ConversationIndexSource::Saved
            },
            found: saved.conversations,
            started: HashMap::new(),
            is_partial: saved.is_partial,
            read_at: saved.read_at,
        },
        None => Read {
            source: ConversationIndexSource::Unknown,
            found: Vec::new(),
            started: HashMap::new(),
            is_partial: false,
            read_at: Timestamp::now(),
        },
    })
}

#[cfg(test)]
mod tests {
    use cm_store::CodexThreadRecord;

    use super::*;

    /// The list then says how old it is, not that nobody knows any.
    #[test]
    fn those_with_codex_are_known_where_linux_never_listed_the_others() {
        let thread = CodexThreadRecord {
            thread: "01a2a27a-e147-7863-b5d1-9c1962e8cee8".into(),
            cwd: "/home/user/notes".into(),
            title: None,
            preview: Some("Plan the week".into()),
            is_headless: false,
            is_archived: false,
            created_at: Timestamp::UNIX_EPOCH,
            updated_at: Timestamp::UNIX_EPOCH,
        };
        use ConversationIndexSource::{Live, Saved, Unknown};
        for (source, listed, expected) in [
            (Unknown, vec![], Unknown),
            (Unknown, vec![thread.clone()], Saved),
            (Live, vec![thread], Live),
        ] {
            let count = listed.len();
            let mut read = Read {
                source,
                found: Vec::new(),
                started: HashMap::new(),
                is_partial: false,
                read_at: Timestamp::now(),
            };
            read.take_codex(listed.into_iter().map(Found::from));
            assert_eq!((read.source, read.found.len()), (expected, count));
        }
    }
}
