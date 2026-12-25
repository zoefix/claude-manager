//! Each host's `record.json` in `<data>/chats/<host>/`, replaced whole at every change so that
//! a daemon ended by any means finds the last one. The folders are the owner's alone; what is
//! in them is the person's own words and never logged. Blocking throughout.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use cm_model::{ChatEngine, InstanceId, Provider};
use cm_proto::chat::ChatRef;
use cm_proto::{ChatHostEndedBy, ChatRecord, MAX_CHAT_RECORD_BYTES};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::images::{self, StoredImage};
use super::limits::{self, MAX_CWD_LEN};
use crate::chat::persist;

const RECORD_FILE: &str = "record.json";
/// Staged files start with this, so that a write cut short is cleared at the next load.
pub(crate) const STAGED_PREFIX: &str = ".staged-";
const FORMAT: u32 = 1;
/// Room in `record.json` beside the record itself.
const ENVELOPE_BYTES: usize = 16 * 1024;

#[derive(Debug, thiserror::Error)]
pub(crate) enum StoreError {
    #[error("could not make a chat host's folder")]
    Folder(#[source] cm_platform::PathsError),
    #[error("could not {action} a chat host's record")]
    Io {
        action: &'static str,
        #[source]
        source: io::Error,
    },
    #[error("could not write a chat host's record")]
    Encode(#[source] serde_json::Error),
}

/// What `record.json` holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Saved {
    pub(crate) format: u32,
    pub(crate) id: String,
    pub(crate) instance: InstanceId,
    /// Whom its conversation is with, from its making on: left out for Claude, so that a record
    /// from before reads as Claude's.
    #[serde(default, skip_serializing_if = "Provider::is_claude")]
    pub(crate) provider: Provider,
    pub(crate) cwd: String,
    pub(crate) app_version: String,
    pub(crate) record: ChatRecord,
    pub(crate) revision: u32,
    pub(crate) created_at: Timestamp,
    /// Made, changed, or attached to; an ended host untouched for long is removed.
    pub(crate) touched_at: Timestamp,
    /// When its programs were last seen to end; `None` while they ran, or when the daemon
    /// stopped without saying.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) ended_at: Option<Timestamp>,
    /// Why they ended; left out for the daemon stopping with them, so that such a record reads as
    /// it always did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) ended_by: Option<ChatHostEndedBy>,
    /// Which engine ran the tab's conversation: left out for the app's, so that a record of
    /// stage 1 reads as it always did.
    #[serde(default = "app_engine", skip_serializing_if = "is_app_engine")]
    pub(crate) engine: ChatEngine,
    /// The conversation the daemon ran in it, the latest after a `/clear` or a fork's naming.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) chat: Option<ChatRef>,
}

fn app_engine() -> ChatEngine {
    ChatEngine::App
}

fn is_app_engine(engine: &ChatEngine) -> bool {
    *engine == ChatEngine::App
}

impl Saved {
    pub(crate) fn new(
        id: String,
        instance: InstanceId,
        cwd: String,
        app_version: String,
        record: ChatRecord,
    ) -> Self {
        let now = Timestamp::now();
        Self {
            format: FORMAT,
            id,
            instance,
            provider: Provider::Claude,
            cwd,
            app_version,
            record,
            revision: 1,
            created_at: now,
            touched_at: now,
            ended_at: None,
            ended_by: None,
            engine: ChatEngine::App,
            chat: None,
        }
    }

    fn is_valid(&self, folder_name: &str) -> bool {
        self.format == FORMAT
            && self.id == folder_name
            && limits::is_id(&self.id)
            && self.cwd.len() <= MAX_CWD_LEN
            && limits::app_version(&self.app_version).is_some()
            && limits::check_record(&self.record).is_ok()
            && self
                .chat
                .as_ref()
                .is_none_or(|chat| cm_proto::chat::is_session_id(&chat.session))
            && (self.chat.is_none() || self.engine == ChatEngine::Daemon)
    }
}

/// A host found on disk.
#[derive(Debug)]
pub(crate) struct Loaded {
    pub(crate) saved: Saved,
    pub(crate) images: Vec<StoredImage>,
    /// Nothing was ever sent in the daemon's conversation, nor waits in it.
    pub(crate) is_blank: bool,
}

pub(crate) fn folder(root: &Path, id: &str) -> PathBuf {
    root.join(id)
}

/// Writes `saved` in place of the host's record, making its folder when needed.
pub(crate) fn save(root: &Path, saved: &Saved) -> Result<(), StoreError> {
    let folder = folder(root, &saved.id);
    cm_platform::create_private_dir(root).map_err(StoreError::Folder)?;
    cm_platform::create_private_dir(&folder).map_err(StoreError::Folder)?;
    let bytes = serde_json::to_vec(saved).map_err(StoreError::Encode)?;
    replace_file(&folder, RECORD_FILE, &bytes).map_err(|source| StoreError::Io {
        action: "write",
        source,
    })
}

/// Puts `bytes` at `folder/name` in one step, owner-only.
pub(crate) fn replace_file(folder: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let mut staged = tempfile::Builder::new()
        .prefix(STAGED_PREFIX)
        .tempfile_in(folder)?;
    #[cfg(windows)]
    cm_platform::protect_private_file(staged.path(), staged.as_file())?;
    cm_platform::check_private_file(staged.as_file())?;
    staged.write_all(bytes)?;
    staged.as_file().sync_all()?;
    staged
        .persist(folder.join(name))
        .map(drop)
        .map_err(|error| error.error)
}

/// Every host kept under `root`. Folders that are not a host's, or whose record is broken, are
/// left out; files a cut-short write left are removed.
pub(crate) fn load_all(root: &Path) -> Vec<Loaded> {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Vec::new(),
        Err(error) => {
            tracing::warn!(error = %crate::errors::Chain(&error), "could not read the chat hosts");
            return Vec::new();
        }
    };
    let mut loaded = Vec::new();
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if !is_folder || !limits::is_id(&name) {
            continue;
        }
        let folder = entry.path();
        clear_staged(&folder);
        match read(&folder) {
            Ok(saved) if saved.is_valid(&name) => loaded.push(Loaded {
                images: images::scan(&folder),
                is_blank: persist::load(&folder).is_some_and(|kept| kept.is_blank),
                saved,
            }),
            Ok(_) => tracing::warn!(host = %name, "ignoring a chat host whose record is not valid"),
            Err(error) => {
                tracing::warn!(host = %name, error = %crate::errors::Chain(&error), "could not read a chat host's record");
            }
        }
    }
    loaded
}

fn read(folder: &Path) -> io::Result<Saved> {
    let file = cm_platform::open_without_links(&folder.join(RECORD_FILE))?;
    let mut bytes = Vec::new();
    file.take((MAX_CHAT_RECORD_BYTES + ENVELOPE_BYTES) as u64)
        .read_to_end(&mut bytes)?;
    serde_json::from_slice(&bytes).map_err(io::Error::other)
}

fn clear_staged(folder: &Path) {
    for folder in [folder.to_path_buf(), images::folder(folder)] {
        let Ok(entries) = fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.filter_map(Result::ok) {
            if entry
                .file_name()
                .to_string_lossy()
                .starts_with(STAGED_PREFIX)
            {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

/// Removes a host's folder and everything in it.
pub(crate) fn remove(folder: &Path) {
    match fs::remove_dir_all(folder) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => {
            tracing::warn!(error = %crate::errors::Chain(&error), "could not remove a chat host's files");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use cm_model::Preferences;
    use serde_json::json;
    use tokio::sync::watch;

    use super::*;
    use crate::chat_host::ChatHosts;
    use crate::events::EventBus;

    fn saved(id: &str) -> Saved {
        Saved::new(
            id.into(),
            InstanceId::generate(),
            "/Users/someone/app".into(),
            "0.1.41".into(),
            ChatRecord(json!({"v": 1, "draft": "words"})),
        )
    }

    #[test]
    fn records_survive_and_are_replaced_whole() {
        let dir = tempfile::TempDir::new().unwrap();
        let root = dir.path().join("chats");
        let mut first = saved(&limits::new_id());
        save(&root, &first).unwrap();
        first.revision = 2;
        first.record = ChatRecord(json!({"v": 1, "draft": "more words"}));
        save(&root, &first).unwrap();
        let loaded = load_all(&root);
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].saved, first);
        let names: Vec<_> = fs::read_dir(folder(&root, &first.id))
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, [RECORD_FILE], "no staged file is left");
    }

    #[test]
    fn the_engine_and_the_conversation_the_daemon_ran_come_back() {
        let dir = tempfile::TempDir::new().unwrap();
        let root = dir.path().join("chats");
        let app = saved(&limits::new_id());
        save(&root, &app).unwrap();
        let written = fs::read_to_string(folder(&root, &app.id).join(RECORD_FILE)).unwrap();
        assert!(
            !written.contains("engine") && !written.contains("\"chat\""),
            "a stage 1 record reads as before: {written}"
        );
        let mut daemons = saved(&limits::new_id());
        daemons.engine = ChatEngine::Daemon;
        daemons.chat = Some(ChatRef {
            instance: cm_proto::chat::InstanceId::from(daemons.instance.as_uuid()),
            session: "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b".into(),
        });
        save(&root, &daemons).unwrap();
        let mut odd = saved(&limits::new_id());
        odd.chat = daemons.chat.clone();
        save(&root, &odd).unwrap();
        let loaded = load_all(&root);
        let found = |id: &str| loaded.iter().find(|host| host.saved.id == id);
        assert_eq!(found(&app.id).map(|host| &host.saved), Some(&app));
        assert_eq!(found(&daemons.id).map(|host| &host.saved), Some(&daemons));
        assert!(
            found(&odd.id).is_none(),
            "an app's host names no conversation"
        );
    }

    /// A record of Claude's says nothing of a provider, and one that says nothing is Claude's,
    /// as before there was another.
    #[test]
    fn only_a_record_that_is_not_claudes_names_its_provider() {
        let dir = tempfile::TempDir::new().unwrap();
        let root = dir.path().join("chats");
        let made = saved(&limits::new_id());
        save(&root, &made).unwrap();
        let file = folder(&root, &made.id).join(RECORD_FILE);
        // As an earlier version wrote it.
        let earlier = json!({
            "format": 1,
            "id": made.id,
            "instance": made.instance,
            "cwd": "/Users/someone/app",
            "appVersion": "0.1.41",
            "record": {"v": 1, "draft": "words"},
            "revision": 3,
            "createdAt": "2026-12-01T08:00:00Z",
            "touchedAt": "2026-12-01T09:00:00Z",
            "endedAt": "2026-12-01T09:00:00Z",
        });
        fs::write(&file, earlier.to_string()).unwrap();
        let mut host = load_all(&root).remove(0).saved;
        assert_eq!(host.provider, Provider::Claude);
        let written = |host: &Saved| -> serde_json::Value {
            save(&root, host).unwrap();
            serde_json::from_slice(&fs::read(&file).unwrap()).unwrap()
        };
        assert_eq!(written(&host), earlier);

        host.provider = Provider::Codex;
        let mut codexs = earlier;
        codexs["provider"] = json!("codex");
        assert_eq!(written(&host), codexs);
        assert_eq!(load_all(&root).remove(0).saved, host);
    }

    #[tokio::test]
    async fn a_host_that_came_back_says_whom_it_is_with_and_keeps_it_through_every_change() {
        let dir = tempfile::TempDir::new().unwrap();
        let (data, run) = (dir.path().join("data"), dir.path().join("run"));
        let root = data.join("chats");
        let mut codexs = saved(&limits::new_id());
        codexs.provider = Provider::Codex;
        save(&root, &codexs).unwrap();
        let (_preferences, receiver) = watch::channel(Preferences::default());
        let hosts = ChatHosts::new(
            &data,
            &run,
            EventBus::new(),
            receiver,
            Duration::from_secs(60),
        );

        let host = hosts.get(&codexs.id, |_| true).await.unwrap();
        assert_eq!(host.view().provider, Provider::Codex);
        // Saved again as it came back: its daemon had not said when it ended.
        let kept = load_all(&root).remove(0).saved;
        assert!(kept.ended_at.is_some());
        assert_eq!(kept.provider, Provider::Codex);

        // As `chatHost.update` replaces its tab's record.
        let mut changed = host.saved(&host.lock());
        changed.record = ChatRecord(json!({"v": 1, "draft": "more words"}));
        changed.revision += 1;
        save(&root, &changed).unwrap();
        host.lock().take_record(changed);
        assert_eq!(host.view().provider, Provider::Codex);
        let kept = load_all(&root).remove(0).saved;
        assert_eq!((kept.revision, kept.provider), (2, Provider::Codex));
        assert_eq!(host.saved(&host.lock()), kept);
    }

    #[cfg(unix)]
    #[test]
    fn folders_and_records_are_the_owners_alone() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::TempDir::new().unwrap();
        let root = dir.path().join("chats");
        let host = saved(&limits::new_id());
        save(&root, &host).unwrap();
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&root), 0o700);
        assert_eq!(mode(&folder(&root, &host.id)), 0o700);
        assert_eq!(mode(&folder(&root, &host.id).join(RECORD_FILE)), 0o600);
    }

    #[test]
    fn broken_or_foreign_folders_are_left_out() {
        let dir = tempfile::TempDir::new().unwrap();
        let root = dir.path().join("chats");
        let good = saved(&limits::new_id());
        save(&root, &good).unwrap();
        let mut moved = saved(&limits::new_id());
        save(&root, &moved).unwrap();
        moved.id = limits::new_id();
        let moved_folder = folder(&root, &moved.id);
        fs::create_dir_all(&moved_folder).unwrap();
        fs::write(
            moved_folder.join(RECORD_FILE),
            serde_json::to_vec(&saved("not-this-folder")).unwrap(),
        )
        .unwrap();
        let broken = folder(&root, &limits::new_id());
        fs::create_dir_all(&broken).unwrap();
        fs::write(broken.join(RECORD_FILE), b"{").unwrap();
        fs::write(broken.join(format!("{STAGED_PREFIX}x")), b"half").unwrap();
        fs::create_dir_all(root.join("not-a-host")).unwrap();

        let ids: Vec<_> = load_all(&root)
            .into_iter()
            .map(|host| host.saved.id)
            .collect();
        assert_eq!(ids.len(), 2, "{ids:?}");
        assert!(ids.contains(&good.id));
        assert!(!broken.join(format!("{STAGED_PREFIX}x")).exists());
        assert!(load_all(&dir.path().join("missing")).is_empty());
    }
}
