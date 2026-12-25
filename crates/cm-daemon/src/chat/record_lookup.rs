//! Finding one conversation in the records this computer reads, for taking it up again
//! (`take_up.rs`): which accounts see it, and where its record says it ran; whether an account
//! has any record of it left ([`sight`]); and an account's folders of records here, which the
//! list reads as well (`archive.rs`).

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cm_conversations::history::ListSource;
use cm_conversations::{Judge, TranscriptScan};
use cm_instance::{ConversationMount, ConversationMove};
use cm_proto::chat::InstanceId;
use cm_proto::{ApiError, InstanceState};

use super::archive::{folders, model_id};
use super::owners::{Sharing, has_record};
use crate::daemon::Daemon;
use crate::runtime::Account;

/// How long this computer's folders of conversations may take to answer.
const ANSWER: Duration = Duration::from_secs(2);

/// Where a record says its conversation ran, as this computer names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RecordPlace {
    /// The folder it started in.
    pub(crate) cwd: String,
    /// The project it is listed under: the repository of a worktree it started in.
    pub(crate) project: String,
    /// The worktree it started in, by name.
    pub(crate) worktree: Option<String>,
}

/// Where an account's Claude Code finds its conversations, as its Linux has them now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Records {
    /// On this computer, every one of the account's own moved there.
    Joined,
    /// On this computer, while its Linux moves the account's own there: one shows before all of
    /// it is there.
    Moving,
    /// On this computer, while some of the account's own may still be on its Linux's disk.
    Joining,
    /// On its Linux's disk until this computer's are mounted there.
    Apart,
    /// On its Linux's disk: its conversations are not synced.
    Own,
    /// Its Linux does not run, or did not say.
    #[default]
    Unsaid,
}

/// What is known of an account's record of one conversation, before its Claude Code is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sight {
    /// There is one on this computer.
    There,
    /// There is none: every place the account's records can be in was read.
    Gone,
    /// There is none on this computer, and the account's are only in its Linux, which is not
    /// asked.
    InLinux,
    /// Its Claude Code cannot find it now, or only a part or an old copy of it, and may once
    /// everything is in place.
    NotYet,
    /// There is none on this computer, and the move there ended without all of the account's own:
    /// it stays where its Linux has it, and only its Claude Code can say whether it does.
    Unmoved,
    /// This computer cannot tell.
    Unknown,
}

/// The record of a conversation as this computer may hold it, shown to its account or not.
#[derive(Debug, Clone)]
pub(crate) struct KeptRecord {
    library: PathBuf,
    private: PathBuf,
    session: String,
}

impl KeptRecord {
    pub(crate) fn of(daemon: &Daemon, id: cm_model::InstanceId, session: String) -> Self {
        Self {
            library: daemon.mcp.home().join(".claude").join("projects"),
            private: daemon.paths.instance_dir(id).join("conversations"),
            session,
        }
    }

    pub(crate) fn session(&self) -> &str {
        &self.session
    }

    /// How large it is; `None` when this computer holds none, an error when none was found and
    /// not every folder could be read.
    pub(crate) async fn size(&self) -> io::Result<Option<u64>> {
        let Self {
            library,
            private,
            session,
        } = self.clone();
        tokio::task::spawn_blocking(move || kept(&library, &private, &session))
            .await
            .map_err(io::Error::other)?
    }

    /// Whether this computer holds it for certain.
    pub(crate) async fn is_here(&self) -> bool {
        let size = tokio::time::timeout(ANSWER, self.size()).await;
        matches!(size, Ok(Ok(Some(_))))
    }
}

/// One account's records on this computer (none when they are only in its Linux, which is not
/// asked), whether its Linux runs, and whether they are read here.
pub(super) async fn here(
    daemon: &Daemon,
    id: cm_model::InstanceId,
) -> Result<(ListSource, bool, bool), ApiError> {
    let instance = crate::resolve::instance(daemon, &id.to_string()).await?;
    let rules = crate::sharing::conversation_rules(daemon, &instance).await?;
    let account = daemon.instances.get(id).and_then(|handle| {
        let is_running =
            handle.with_status(|status| matches!(status.state, InstanceState::Running));
        is_running.then(|| handle.account().cloned()).flatten()
    });
    let is_running = account.is_some();
    let mount = account
        .as_ref()
        .and_then(crate::runtime::Account::conversation_mount);
    let is_sync_wanted =
        daemon.preferences.borrow().conversation_sync && instance.syncs_conversations();
    let is_here = match mount {
        Some(cm_instance::ConversationMount::Mounted(_)) => true,
        Some(_) => false,
        None => is_sync_wanted,
    };
    let mut list = ListSource {
        instance: InstanceId::from(id.as_uuid()),
        folders: Vec::new(),
        rules: rules.clone(),
        linux_only: Vec::new(),
    };
    if is_here {
        let library = daemon.mcp.home().join(".claude").join("projects");
        let private = daemon.paths.instance_dir(id).join("conversations");
        list.folders = tokio::task::spawn_blocking(move || folders(&library, &private, &rules))
            .await
            .map_err(|error| {
                crate::errors::internal("reading the conversations stopped", &error)
            })?;
    }
    Ok((list, is_running, is_here))
}

/// Whether `id`'s records on this computer hold `session`: its Claude Code can take the
/// conversation up there. False when they are only in its Linux, or cannot be read.
pub(crate) async fn has_record_here(
    daemon: &Daemon,
    id: cm_model::InstanceId,
    session: &str,
) -> bool {
    sees(daemon, id, session).await.unwrap_or(false)
}

/// Whether `words`, the last a `claude` showed, say that it found no conversation `session`.
/// They come off a terminal's rows, which may break them anywhere.
pub(crate) fn says_gone(words: &str, session: &str) -> bool {
    let plain: String = words
        .chars()
        .filter(|character| !character.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    let session = session.to_ascii_lowercase();
    plain.contains(&format!("noconversationfoundwithsessionid:{session}"))
}

/// What is known of `id`'s record of `session`. [`Sight::Gone`] only when that is certain: its
/// Linux runs on this computer's records with all of its own among them, and none is of
/// `session`.
pub(crate) async fn sight(daemon: &Daemon, id: cm_model::InstanceId, session: &str) -> Sight {
    look(daemon, id, session).await.unwrap_or_else(|error| {
        tracing::debug!(instance = %id, code = %error.code, "could not look for a conversation's record");
        Sight::Unknown
    })
}

async fn look(daemon: &Daemon, id: cm_model::InstanceId, session: &str) -> Result<Sight, ApiError> {
    let instance = crate::resolve::instance(daemon, &id.to_string()).await?;
    let is_wanted = daemon.preferences.borrow().conversation_sync && instance.syncs_conversations();
    let records = records_in(daemon, id);
    let size = KeptRecord::of(daemon, id, session.to_owned())
        .size()
        .await
        .inspect_err(|error| {
            tracing::debug!(instance = %id, kind = ?error.kind(), "not every folder of conversations could be read");
        });
    let is_kept = size.ok().map(|size| size.is_some());
    Ok(judge(records, is_wanted, is_kept))
}

/// Where `id`'s Claude Code finds its conversations now.
pub(crate) fn records_in(daemon: &Daemon, id: cm_model::InstanceId) -> Records {
    daemon
        .instances
        .get(id)
        .filter(|handle| handle.with_status(|status| status.state == InstanceState::Running))
        .and_then(|handle| handle.account().map(records_of))
        .unwrap_or_default()
}

/// As [`records_in`], of an account whose Linux runs.
pub(crate) fn records_of(account: &Account) -> Records {
    match account {
        #[cfg(all(feature = "fake", unix))]
        Account::Fake(account) => account.records(),
        Account::Real(_) => joined(account.conversation_mount(), account.conversation_move()),
    }
}

fn joined(mount: Option<ConversationMount>, moved: Option<ConversationMove>) -> Records {
    match mount {
        None => Records::Unsaid,
        Some(ConversationMount::Off) => Records::Own,
        Some(ConversationMount::Pending | ConversationMount::Failed(_)) => Records::Apart,
        Some(ConversationMount::Mounted(_)) => match moved {
            Some(ConversationMove::Done) => Records::Joined,
            Some(ConversationMove::Moving) => Records::Moving,
            Some(ConversationMove::Unfinished | ConversationMove::Unknown) | None => {
                Records::Joining
            }
        },
    }
}

/// `is_wanted`: the account's conversations are to be synced, as set. `is_kept`: this computer
/// holds a record; none when not every folder could be read.
fn judge(records: Records, is_wanted: bool, is_kept: Option<bool>) -> Sight {
    let is_own = records == Records::Own || (records == Records::Unsaid && !is_wanted);
    match (records, is_kept) {
        (Records::Moving, _) => Sight::NotYet,
        // Its Linux's disk may hold an old copy, which its Claude Code would go on from.
        (Records::Apart, Some(true) | None) => Sight::NotYet,
        (_, None) if is_own => Sight::InLinux,
        (_, None) => Sight::Unknown,
        (_, Some(true)) => Sight::There,
        _ if is_own => Sight::InLinux,
        (Records::Joined, _) => Sight::Gone,
        (Records::Joining, _) => Sight::Unmoved,
        (Records::Apart | Records::Own | Records::Unsaid, _) => Sight::Unknown,
    }
}

/// How large the largest record of `session` this computer holds is, in its library or among the
/// account's own, shown to the account or not; an error when none was found and not everything
/// could be read. Blocking.
fn kept(library: &Path, private: &Path, session: &str) -> io::Result<Option<u64>> {
    let own = match std::fs::read_dir(private) {
        // Made with the account's first conversation of its own.
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        folders => folders.and_then(|folders| largest(folders, session)),
    };
    // It is there while an account's view of it is: one that is away says nothing.
    let shared = std::fs::read_dir(library).and_then(|folders| largest(folders, session));
    match (own, shared) {
        (Ok(own), Ok(shared)) => Ok(own.max(shared)),
        (Ok(Some(size)), Err(_)) | (Err(_), Ok(Some(size))) => Ok(Some(size)),
        (Err(error), _) | (_, Err(error)) => Err(error),
    }
}

/// How large the largest record of `session` in one of `folders` is. Blocking.
fn largest(folders: std::fs::ReadDir, session: &str) -> io::Result<Option<u64>> {
    let name = format!("{session}.jsonl");
    let mut found: Option<u64> = None;
    let mut unread = None;
    for entry in folders {
        let folder = match entry {
            Ok(entry) => entry.path(),
            Err(error) => {
                unread = Some(error);
                break;
            }
        };
        match std::fs::symlink_metadata(folder.join(&name)) {
            Ok(record) => found = found.max(Some(record.len())),
            // None, unless the folder is a link to one that is away, such as on another disk.
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                unread = std::fs::metadata(&folder).err().or(unread);
            }
            Err(error) if error.kind() == io::ErrorKind::NotADirectory => {}
            Err(error) => unread = Some(error),
        }
    }
    match unread {
        Some(error) if found.is_none() => Err(error),
        _ => Ok(found),
    }
}

/// As [`has_record_here`], an error when the records cannot be read.
pub(super) async fn sees(
    daemon: &Daemon,
    id: cm_model::InstanceId,
    session: &str,
) -> Result<bool, ApiError> {
    let (list, _, _) = here(daemon, id).await?;
    holds(list, session).await
}

async fn holds(list: ListSource, session: &str) -> Result<bool, ApiError> {
    let session = session.to_owned();
    tokio::task::spawn_blocking(move || {
        list.folders
            .iter()
            .any(|folder| has_record(folder, &session))
    })
    .await
    .map_err(|error| crate::errors::internal("finding a conversation stopped", &error))
}

/// The accounts whose records on this computer hold `session`, oldest first, the one whose
/// origin log says it started it when several do, and those whose Linux runs.
pub(super) async fn sharing(daemon: &Arc<Daemon>, session: &str) -> Result<Sharing, ApiError> {
    let mut accounts = Vec::new();
    let mut up = Vec::new();
    for (id, _) in daemon.instances.all_with_ids() {
        let (list, is_running, _) = here(daemon, id).await?;
        if holds(list, session).await? {
            let account = InstanceId::from(id.as_uuid());
            accounts.push(account);
            if is_running {
                up.push(account);
            }
        }
    }
    accounts.sort_unstable();
    let started_by = if accounts.len() > 1 {
        let logs: Vec<(cm_model::InstanceId, PathBuf)> = accounts
            .iter()
            .map(|account| {
                let id = model_id(*account);
                (
                    id,
                    daemon
                        .paths
                        .instance_dir(id)
                        .join("conversation-origins.jsonl"),
                )
            })
            .collect();
        let reader = Arc::clone(daemon);
        let named = session.to_owned();
        tokio::task::spawn_blocking(move || {
            reader
                .conversation_index
                .started(&logs)
                .get(&named)
                .copied()
        })
        .await
        .map_err(|error| crate::errors::internal("reading where it started stopped", &error))?
        .map(|id| InstanceId::from(id.as_uuid()))
    } else {
        None
    };
    Ok(Sharing {
        accounts,
        started_by,
        up,
    })
}

/// Where `instance`'s record of `session` says it ran, as this computer names it.
pub(super) async fn record_place(
    daemon: &Daemon,
    instance: cm_model::InstanceId,
    session: &str,
) -> Result<Option<RecordPlace>, ApiError> {
    let (list, _, _) = here(daemon, instance).await?;
    let session = session.to_owned();
    tokio::task::spawn_blocking(move || place_of(&list, &session))
        .await
        .map_err(|error| crate::errors::internal("reading a record stopped", &error))
}

/// Where the record of `session` in one of `list`'s folders says it ran. Blocking.
fn place_of(list: &ListSource, session: &str) -> Option<RecordPlace> {
    let folder = list
        .folders
        .iter()
        .find(|folder| has_record(folder, session))?;
    let path = folder.join(format!("{session}.jsonl"));
    let mut file = cm_platform::open_without_links(&path).ok()?;
    let len = file.metadata().ok()?.len();
    // As the list reads it, so that whatever is listed can be taken up.
    let cwd = TranscriptScan::read(&mut file, len).ok()?.transcript.cwd?;
    let cwd = Judge::new(&list.rules).listed(folder, cwd);
    let place = list.rules.place(&cwd);
    Some(RecordPlace {
        cwd: place.cwd,
        project: place.project,
        worktree: place.worktree,
    })
}

#[cfg(test)]
mod tests {
    use cm_instance::{ConversationLayout, MountProblem, MountProblemKind};

    use super::*;

    const SESSION: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
    const OTHER: &str = "1c8d7a3f-9e2b-4d4c-8f60-2b3c4d5e6f70";

    #[test]
    fn a_record_that_begins_with_a_large_picture_says_where_it_ran() {
        let folder = tempfile::tempdir().unwrap();
        // As Claude Code writes a message down: where comes after what it holds.
        let data = "A".repeat(1536 * 1024);
        let picture = format!(r#"{{"type":"image","source":{{"data":"{data}"}}}}"#);
        let message = format!(r#"{{"role":"user","content":[{picture}]}}"#);
        std::fs::write(
            folder.path().join(format!("{SESSION}.jsonl")),
            format!("{{\"type\":\"user\",\"message\":{message},\"cwd\":\"/w/app\"}}\n"),
        )
        .unwrap();
        let list = ListSource {
            instance: OTHER.parse().unwrap(),
            folders: vec![folder.path().to_owned()],
            rules: cm_conversations::Rules::default(),
            linux_only: Vec::new(),
        };
        assert_eq!(place_of(&list, SESSION).unwrap().cwd, "/w/app");
        assert_eq!(place_of(&list, OTHER), None);
    }

    #[test]
    fn only_claude_codes_own_words_about_that_conversation_say_it_is_gone() {
        let said = format!("No conversation found with session ID: {SESSION}");
        assert!(says_gone(&said, SESSION));
        assert!(says_gone(&said, &SESSION.to_uppercase()));
        let broken = format!(
            "$ claude\n  No conversation found with sess\n  ion ID: {}\n{}\n",
            &SESSION[..9],
            &SESSION[9..]
        );
        assert!(says_gone(&broken, SESSION), "a narrow terminal breaks it");
        assert!(!says_gone(&said, OTHER), "another conversation's");
        for other in [
            "",
            "No conversation found to continue",
            "API Error: Unable to connect to API (ENOTFOUND)",
            "OAuth session expired and could not be refreshed · Please run /login",
            "Error: ENOENT: no such file or directory, scandir '/home/u/.claude/projects'",
            "This conversation was started in Code Mode and can only be resumed in it",
        ] {
            assert!(!says_gone(other, SESSION), "{other}");
        }
    }

    #[test]
    fn a_record_is_gone_only_where_everything_was_read() {
        use Records::{Apart, Joined, Joining, Moving, Own, Unsaid};
        let (kept, none, unread) = (Some(true), Some(false), None);
        for (records, is_wanted, is_kept, sight) in [
            (Joined, true, none, Sight::Gone),
            (Joined, true, kept, Sight::There),
            (Joined, true, unread, Sight::Unknown),
            // Whatever is there may be the beginning of one.
            (Moving, true, kept, Sight::NotYet),
            (Moving, true, none, Sight::NotYet),
            (Moving, true, unread, Sight::NotYet),
            // Some of its own stay on its Linux's disk.
            (Joining, true, none, Sight::Unmoved),
            (Joining, true, kept, Sight::There),
            // This computer's are not mounted: its Claude Code finds none of them yet, or an
            // old copy on its Linux's disk.
            (Apart, true, kept, Sight::NotYet),
            (Apart, true, unread, Sight::NotYet),
            (Apart, true, none, Sight::Unknown),
            // Its Linux does not run.
            (Unsaid, true, kept, Sight::There),
            (Unsaid, true, none, Sight::Unknown),
            (Unsaid, false, none, Sight::InLinux),
            (Own, true, none, Sight::InLinux),
            (Own, false, unread, Sight::InLinux),
            // Synced before: the person may turn that on again.
            (Own, false, kept, Sight::There),
        ] {
            assert_eq!(
                judge(records, is_wanted, is_kept),
                sight,
                "{records:?} {is_wanted} {is_kept:?}"
            );
        }
    }

    #[test]
    fn everything_is_in_place_only_once_mounted_and_moved() {
        let mounted = || {
            Some(ConversationMount::Mounted(ConversationLayout {
                library: "/l".into(),
                private: "/p".into(),
                rules: cm_conversations::Rules::new(Vec::new()),
            }))
        };
        let failed = ConversationMount::Failed(MountProblem {
            kind: MountProblemKind::FolderUnavailable,
            detail: String::new(),
        });
        assert_eq!(
            joined(mounted(), Some(ConversationMove::Done)),
            Records::Joined
        );
        assert_eq!(
            joined(mounted(), Some(ConversationMove::Moving)),
            Records::Moving
        );
        for moved in [
            None,
            Some(ConversationMove::Unfinished),
            Some(ConversationMove::Unknown),
        ] {
            assert_eq!(joined(mounted(), moved), Records::Joining);
        }
        // An answer of an earlier mount changes nothing.
        let done = || Some(ConversationMove::Done);
        assert_eq!(joined(Some(failed), done()), Records::Apart);
        assert_eq!(
            joined(Some(ConversationMount::Pending), done()),
            Records::Apart
        );
        assert_eq!(joined(Some(ConversationMount::Off), None), Records::Own);
        assert_eq!(joined(None, None), Records::Unsaid);
    }

    #[test]
    fn every_folder_is_looked_through_and_one_that_is_away_leaves_it_open() {
        let home = tempfile::tempdir().unwrap();
        let library = home.path().join("projects");
        let private = home.path().join("conversations");
        let look = || kept(&library, &private, SESSION);
        assert!(look().is_err(), "a library that is away says nothing");

        let project = library.join("-w-app");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(library.join("notes.txt"), "x").unwrap();
        std::fs::write(project.join(format!("{OTHER}.jsonl")), "{}\n").unwrap();
        assert_eq!(look().unwrap(), None);

        let own = private.join("-w-own");
        std::fs::create_dir_all(&own).unwrap();
        let record = |folder: &Path| folder.join(format!("{SESSION}.jsonl"));
        for folder in [&project, &own] {
            std::fs::write(record(folder), "{}\n").unwrap();
            assert_eq!(look().unwrap(), Some(3), "{folder:?}");
            std::fs::remove_file(record(folder)).unwrap();
        }
        assert_eq!(look().unwrap(), None);
        for (first, second) in [(&project, &own), (&own, &project)] {
            std::fs::write(record(first), "{}\n").unwrap();
            std::fs::write(record(second), "{}\n{}\n").unwrap();
            assert_eq!(look().unwrap(), Some(6), "the one that has all of it");
        }
        for folder in [&project, &own] {
            std::fs::remove_file(record(folder)).unwrap();
        }

        #[cfg(unix)]
        {
            let away = home.path().join("disk");
            std::os::unix::fs::symlink(&away, library.join("-w-away")).unwrap();
            assert!(look().is_err(), "it may be on the disk that is away");
            std::fs::write(record(&own), "{}\n").unwrap();
            assert_eq!(look().unwrap(), Some(3), "found, the rest does not matter");
        }
    }
}
