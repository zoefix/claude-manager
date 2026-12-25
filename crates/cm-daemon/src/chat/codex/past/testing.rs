//! An account for the tests of whoever reads the past of its conversation: its Codex, which
//! answers as the official server does, what the daemon kept, and the chat service over both.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_model::{InstanceId, Preferences};
use cm_proto::chat::{ChatItem, ChatRef, ItemBody, Timestamp};
use cm_proto::{ApiError, CodexModels, CodexStatus, ErrorCode};
use cm_store::CodexThreadRecord;
use serde_json::{Value, json};
use tokio::sync::{broadcast, watch};

use crate::chat::archive::{Archive, CodexSource, Location, RecentPage, RecordPlace};
use crate::chat::owners::Sharing;
use crate::chat::service::{ChatService, Surroundings};
use crate::chat_host::ChatHosts;
use crate::codex::kept::testing::{keep, unlist};
use crate::codex::official::{Turns, answered, turn};
use crate::codex::{CodexAccounts, PictureOf};
use crate::events::EventBus;

pub(in crate::chat::codex) const THREAD: &str = "01a2a5b0-0000-7000-8000-00000000000a";

/// What the account's Codex does instead of answering.
#[derive(Clone)]
pub(in crate::chat::codex) enum Trouble {
    Refuses(ErrorCode),
    /// Nothing, for as long as anybody waits.
    IsSilent,
}

/// The account, as the archive has it, and its Codex, which has one conversation.
pub(in crate::chat::codex) struct Account {
    folder: tempfile::TempDir,
    thread: String,
    turns: Turns,
    /// Its subagents' own.
    subagents: Mutex<HashMap<String, Turns>>,
    is_up: AtomicBool,
    trouble: Mutex<Option<Trouble>>,
    asked: Mutex<Vec<String>>,
    /// The pictures of its old messages, by the name and the place a relay finds each at.
    pictures: Mutex<HashMap<(String, u32), Vec<u8>>>,
    /// As it is listed.
    pub(in crate::chat::codex) row: Mutex<Option<CodexThreadRecord>>,
}

impl Account {
    /// Its Linux runs, and [`THREAD`] is of these turns.
    pub(in crate::chat::codex) fn with(turns: Vec<Value>) -> Arc<Self> {
        Self::of(THREAD, turns)
    }

    pub(in crate::chat::codex) fn of(thread: &str, turns: Vec<Value>) -> Arc<Self> {
        Arc::new(Self {
            folder: tempfile::tempdir().unwrap(),
            thread: thread.to_owned(),
            turns: Turns(turns),
            subagents: Mutex::default(),
            is_up: AtomicBool::new(true),
            trouble: Mutex::default(),
            asked: Mutex::default(),
            pictures: Mutex::default(),
            row: Mutex::new(Some(row(thread))),
        })
    }

    /// The daemon keeps the conversation as it is now.
    pub(in crate::chat::codex) fn keep(&self) {
        self.keep_within(usize::MAX);
    }

    /// The newest turns alone, as far as there is `room`.
    pub(in crate::chat::codex) fn keep_within(&self, room: usize) {
        keep(self.folder.path(), &row(&self.thread), &self.turns, room);
    }

    /// Somebody deleted it in a terminal, and the list was read since.
    pub(in crate::chat::codex) fn unlist(&self) {
        *self.row.lock().unwrap() = None;
        unlist(self.folder.path());
    }

    /// One of its subagents is `thread`, of these turns.
    pub(in crate::chat::codex) fn has_subagent(&self, thread: &str, turns: Vec<Value>) {
        let mut subagents = self.subagents.lock().unwrap();
        subagents.insert(thread.to_owned(), Turns(turns));
    }

    pub(in crate::chat::codex) fn stop(&self) {
        self.is_up.store(false, Ordering::Relaxed);
    }

    /// An old message has this picture there.
    pub(super) fn shows(&self, reference: &str, index: u32, bytes: &[u8]) {
        let place = (reference.to_owned(), index);
        self.pictures.lock().unwrap().insert(place, bytes.to_vec());
    }

    pub(in crate::chat::codex) fn has(&self, trouble: Trouble) {
        *self.trouble.lock().unwrap() = Some(trouble);
    }

    /// What its Codex was asked since somebody last wanted to know.
    pub(in crate::chat::codex) fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }

    pub(super) fn source(self: &Arc<Self>) -> CodexSource {
        CodexSource {
            accounts: Arc::clone(self) as Arc<dyn CodexAccounts>,
            folder: self.folder.path().to_owned(),
            listed: self.row.lock().unwrap().clone(),
        }
    }
}

/// The conversation as it is listed, in a folder of a Windows computer.
fn row(thread: &str) -> CodexThreadRecord {
    CodexThreadRecord {
        thread: thread.to_owned(),
        cwd: "/mnt/cm-host/c/Users/me/app".to_owned(),
        title: Some("Login".to_owned()),
        preview: Some("Fix the login page".to_owned()),
        is_headless: false,
        is_archived: false,
        created_at: Timestamp::from_second(1_798_021_710).unwrap(),
        updated_at: Timestamp::from_second(1_798_022_000).unwrap(),
    }
}

#[async_trait]
impl CodexAccounts for Account {
    fn status(&self, _: InstanceId) -> Option<CodexStatus> {
        None
    }

    fn models(&self, account: InstanceId) -> CodexModels {
        CodexModels {
            instance: account,
            models: Vec::new(),
            default_model: None,
            read_at: None,
        }
    }

    fn changes(&self) -> broadcast::Receiver<InstanceId> {
        broadcast::channel(1).1
    }

    fn is_up(&self, _: InstanceId) -> bool {
        self.is_up.load(Ordering::Relaxed)
    }

    async fn ready(&self, _: InstanceId) -> Result<(), ApiError> {
        panic!("whoever only reads starts nothing")
    }

    async fn call(&self, _: InstanceId, method: &str, params: Value) -> Result<Value, ApiError> {
        let thread = params["threadId"].as_str().unwrap_or_default();
        let subagent = self.subagents.lock().unwrap().get(thread).cloned();
        assert!(subagent.is_some() || thread == self.thread, "{thread}");
        self.asked.lock().unwrap().push(method.to_owned());
        let trouble = self.trouble.lock().unwrap().clone();
        match trouble {
            Some(Trouble::Refuses(code)) => return Err(ApiError::new(code, "no")),
            Some(Trouble::IsSilent) => std::future::pending().await,
            None => {}
        }
        // What opens a conversation, or leaves it, is only said to have come.
        let turns = subagent.as_ref().unwrap_or(&self.turns);
        let answer = turns.answer(method, &params);
        let refused = |error: Value| ApiError::new(ErrorCode::CodexServerFailed, error.to_string());
        answer.unwrap_or(Ok(json!({}))).map_err(refused)
    }

    async fn picture(
        &self,
        account: InstanceId,
        picture: PictureOf,
    ) -> Result<Option<String>, ApiError> {
        if !self.is_up(account) {
            return Err(ApiError::new(ErrorCode::InstanceNotRunning, "it is off"));
        }
        assert_eq!(picture.thread, self.thread);
        self.asked.lock().unwrap().push("read_image".to_owned());
        let place = (picture.reference, picture.index);
        let pictures = self.pictures.lock().unwrap();
        Ok(pictures.get(&place).map(|bytes| STANDARD.encode(bytes)))
    }

    fn heard(&self, _: InstanceId) -> broadcast::Receiver<Arc<Value>> {
        broadcast::channel(1).1
    }
}

/// [`Account`] behind the chat service.
struct Records(Arc<Account>);

#[async_trait]
impl Archive for Records {
    async fn recent(
        &self,
        _: Option<cm_proto::chat::InstanceId>,
        _: Option<&str>,
        _: Option<u32>,
    ) -> Result<RecentPage, ApiError> {
        Ok(RecentPage::default())
    }

    async fn locate(&self, _: &ChatRef) -> Result<Location, ApiError> {
        panic!("Claude Code has no record of a conversation with Codex")
    }

    async fn is_codex_thread(&self, _: InstanceId, session: &str) -> bool {
        session == self.0.thread
    }

    async fn codex_source(&self, _: InstanceId, session: &str) -> Result<CodexSource, ApiError> {
        assert_eq!(session, self.0.thread);
        Ok(self.0.source())
    }

    async fn start_folder(&self, _: InstanceId, folder: &str) -> Result<String, ApiError> {
        Ok(folder.to_owned())
    }

    async fn sharing(&self, _: &str) -> Result<Sharing, ApiError> {
        panic!("no account shares its conversations with Codex")
    }

    async fn record_place(&self, _: InstanceId, _: &str) -> Result<Option<RecordPlace>, ApiError> {
        Ok(Some(RecordPlace {
            cwd: r"C:\Users\me\app".to_owned(),
            project: r"C:\Users\me\app".to_owned(),
            worktree: None,
        }))
    }

    async fn is_open_in(&self, _: InstanceId, _: &str) -> Result<bool, ApiError> {
        panic!("Claude Code has no conversation with Codex open")
    }

    fn with_claude_desktop(&self) -> Vec<InstanceId> {
        vec![InstanceId::from(uuid::Uuid::nil())]
    }
}

/// The chat service over `account`, whose hosts are in `folder`.
pub(in crate::chat::codex) fn service(account: &Arc<Account>, folder: &Path) -> Arc<ChatService> {
    let (_, preferences) = watch::channel(Preferences::default());
    let hosts = ChatHosts::new(
        &folder.join("data"),
        &folder.join("run"),
        EventBus::new(),
        preferences,
        Duration::from_secs(60),
    );
    ChatService::new(Surroundings {
        hosts,
        accounts: Arc::new(|_| true),
        archive: Arc::new(Records(Arc::clone(account))),
        engines: Arc::new(crate::chat::engines::testing::Memory::default()),
    })
}

/// A question and its answer, so many times.
pub(in crate::chat::codex) fn turns(count: u32) -> Vec<Value> {
    let turn = |number| {
        let answer = answered(&format!("answer-{number}"), &format!("answer {number}"));
        turn(number, &format!("question {number}"), &[answer])
    };
    (1..=count).map(turn).collect()
}

/// What [`said`] reads of those of [`turns`] with these numbers.
pub(in crate::chat::codex) fn words(numbers: impl IntoIterator<Item = u32>) -> Vec<String> {
    let turn = |number| {
        [
            format!("person: question {number}"),
            format!("codex: answer {number}"),
        ]
    };
    numbers.into_iter().flat_map(turn).collect()
}

/// What a viewer reads, a line an item, but for where the turns end.
pub(in crate::chat::codex) fn said(items: &[ChatItem]) -> Vec<String> {
    let line = |item: &ChatItem| match &item.body {
        ItemBody::User { text, .. } => Some(format!("person: {text}")),
        ItemBody::Assistant { text, .. } => Some(format!("codex: {text}")),
        ItemBody::Tool(call) => Some(format!("ran: {}", call.name)),
        ItemBody::TurnEnd { .. } => None,
        other => Some(format!("{other:?}")),
    };
    items.iter().filter_map(line).collect()
}
