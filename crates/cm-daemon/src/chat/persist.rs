//! `<data>/chats/<host>/conversation.json` (stage2.md, daemon 重新啟動): what a conversation the
//! daemon runs needs to go on after a restart, replaced whole whenever its queue or its state
//! changes. The id chain, how `claude` was started, the queue (its images in the host's
//! `images/`), the turn Codex ran, a switch of the model or the effort that waits, the messages
//! taken back, whether the last turn's end is unseen or never came, the title and how it ended.
//! It holds the person's words: owner-only like the host's record, never logged, and gone with
//! the host's folder on `chatHost.end`.

use std::io::{self, Read};
use std::path::Path;
use std::sync::Arc;

use cm_chat::conversation::{SwitchReport, WithdrawnKey};
use cm_model::Provider;
use cm_proto::chat::desktop::DesktopUsageLimit;
use cm_proto::chat::{ChatEndReason, Timestamp};
use serde::{Deserialize, Deserializer, Serialize};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use super::runner::config::{LaunchChoice, LaunchStart, RunnerConfig, SavedMessage};
use crate::chat_host::Host;
use crate::chat_host::files::replace_file;
use crate::mcp::codex::ConversationToken;

pub(crate) const FILE: &str = "conversation.json";
const FORMAT: u32 = 1;
/// Twenty messages of the longest, escaped, and room for the rest, three times over: a full
/// queue, what is going in and what was entered before it.
const MAX_BYTES: u64 = 3 * 32 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SavedConversation {
    pub(crate) format: u32,
    /// Every session the host ran, oldest first: the last is the conversation now, unless it is
    /// a fork whose own id is not known yet (then none is, and the list may be empty).
    pub(crate) chats: Vec<String>,
    pub(crate) start: LaunchStart,
    pub(crate) launch: LaunchChoice,
    /// The Linux path of the worktree `launch` opens, when `claude` made and named that itself:
    /// it is opened only while it is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) made_worktree: Option<String>,
    /// The mode and the model it last ran with, as far as its log said: what a phone that takes
    /// it up again starts it in. [繼續] starts it with `launch`, but for a model picked since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) last: Option<LaunchChoice>,
    /// The session whose file the conversation writes, once something was said in it: what
    /// [繼續] resumes. Until then it starts as it first did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) resume: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) parent: Option<String>,
    #[serde(default)]
    pub(crate) is_sub_session: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) tells_trust: bool,
    #[serde(default)]
    pub(crate) queue: Vec<SavedMessage>,
    /// The used-up limit the queue is kept for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) limit: Option<DesktopUsageLimit>,
    /// The turn that ran with Codex, by its server's id: that goes on when only its relay ends,
    /// and what ended before the next one came is news. Claude's ends with its program.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) running_turn: Option<String>,
    /// What the MCP programs of a conversation with Codex show: the same for as long as there is
    /// the conversation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) mcp_token: Option<ConversationToken>,
    /// Another model or effort its opener asked for: what has yet to go, or how it failed while
    /// the opener has yet to hear of that.
    #[serde(
        default,
        deserialize_with = "known_switch",
        skip_serializing_if = "Option::is_none"
    )]
    pub(crate) switch: Option<SwitchReport>,
    /// The messages taken back out of the queue within the hour, by their keys.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) withdrawn: Vec<WithdrawnKey>,
    #[serde(default)]
    pub(crate) is_unseen: bool,
    /// Its last turn did not finish: it ran as this was written, or was cut off before.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) is_turn_unfinished: bool,
    #[serde(default)]
    pub(crate) title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) ended_by: Option<ChatEndReason>,
    /// A new conversation nothing was ever sent in, with no message waiting: there is nothing in
    /// it to go back to.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) is_blank: bool,
    pub(crate) updated_at: Timestamp,
}

/// One another version of the app kept in words unknown here is let go: the rest still counts.
fn known_switch<'de, D: Deserializer<'de>>(from: D) -> Result<Option<SwitchReport>, D::Error> {
    let kept = serde_json::Value::deserialize(from)?;
    Ok(serde_json::from_value(kept).unwrap_or_default())
}

impl SavedConversation {
    pub(crate) fn new(config: &RunnerConfig) -> Self {
        let mut chats = config.chain.clone();
        // A fork is never the session it came from; its own comes with its `hello`.
        if !matches!(config.start, LaunchStart::Fork { .. }) {
            let named = config.named.as_deref();
            chats.push(named.unwrap_or(config.start.session()).to_owned());
        }
        Self {
            format: FORMAT,
            chats,
            start: config.start.clone(),
            launch: config.launch.clone(),
            made_worktree: config.made_worktree.clone(),
            last: None,
            resume: match &config.start {
                LaunchStart::Resume { session } => Some(session.clone()),
                LaunchStart::New { .. } | LaunchStart::Fork { .. } => None,
            },
            parent: config.parent.clone(),
            is_sub_session: config.is_sub_session,
            tells_trust: config.tells_trust,
            queue: config.queue.clone(),
            limit: config.limit.clone(),
            running_turn: config.running_turn.clone(),
            mcp_token: config.mcp_token.clone(),
            switch: config.switch.clone(),
            withdrawn: config.withdrawn.clone(),
            is_unseen: config.is_unseen,
            is_turn_unfinished: config.is_turn_unfinished,
            title: config.title.clone(),
            ended_by: None,
            is_blank: false,
            updated_at: Timestamp::now(),
        }
    }

    /// The mode and the model it last ran with, else those it started with.
    pub(crate) fn last_known(&self) -> LaunchChoice {
        let last = self.last.clone().unwrap_or_default();
        LaunchChoice {
            provider: self.launch.provider,
            mode: last.mode.or(self.launch.mode),
            model: last.model.or_else(|| self.launch.model.clone()),
            effort: last.effort.or_else(|| self.launch.effort.clone()),
            tier: last.tier.or_else(|| self.launch.tier.clone()),
            worktree: None,
            engine: self.launch.engine,
            last_engine: self.launch.last_engine,
            plugin: self.launch.plugin.clone(),
        }
    }

    /// The model [繼續] names: the one picked last, where the start named one. Named none,
    /// `claude` resumes a session on that session's own.
    fn named_model(&self) -> Option<String> {
        let started = self.launch.model.as_ref()?;
        let last = self.last.as_ref().and_then(|last| last.model.as_ref());
        Some(last.unwrap_or(started).clone())
    }

    /// The speed [繼續] goes on at: the one chosen last.
    fn chosen_tier(&self) -> Option<String> {
        let last = self.last.as_ref().and_then(|last| last.tier.as_ref());
        last.or(self.launch.tier.as_ref()).cloned()
    }

    /// The id Codex's server gave a new conversation, while no turn of it was heard.
    fn named_unheard(&self) -> Option<&String> {
        let is_new = matches!(self.start, LaunchStart::New { .. }) && self.resume.is_none();
        let last = self.chats.last();
        last.filter(|last| {
            is_new
                && self.launch.provider == Provider::Codex
                && last.as_str() != self.start.session()
        })
    }

    /// How [繼續] goes on after a restart: the session the conversation writes, resumed (it
    /// finds its worktree by itself), or, when nothing was said in it yet, started as it first
    /// was, in the worktree `claude` made then; in the mode and effort it started with, the
    /// queue handed back to the engine.
    pub(crate) fn resume_config(&self) -> Option<RunnerConfig> {
        let chain = match self.chats.split_last() {
            Some((_, chain)) => chain,
            None if matches!(self.start, LaunchStart::Fork { .. }) => &[],
            None => return None,
        };
        let start = match &self.resume {
            Some(session) => LaunchStart::Resume {
                session: session.clone(),
            },
            None => self.start.clone(),
        };
        let (worktree, made_worktree) = match start {
            LaunchStart::Resume { .. } => (None, None),
            _ => (self.launch.worktree.clone(), self.made_worktree.clone()),
        };
        let mut config = RunnerConfig::new(
            start,
            LaunchChoice {
                worktree,
                model: self.named_model(),
                tier: self.chosen_tier(),
                ..self.launch.clone()
            },
        );
        config.made_worktree = made_worktree;
        config.title = self.title.clone();
        config.parent = self.parent.clone();
        config.is_sub_session = self.is_sub_session;
        config.tells_trust = self.tells_trust;
        config.queue = self.queue.clone();
        config.limit = self.limit.clone();
        config.running_turn = self.running_turn.clone();
        config.named = self.named_unheard().cloned();
        config.mcp_token = self.mcp_token.clone();
        config.switch = self.switch.clone();
        config.withdrawn = self.withdrawn.clone();
        config.is_unseen = self.is_unseen;
        // Started as it first was, or forked again, it has no turn behind it.
        config.is_turn_unfinished =
            self.is_turn_unfinished && matches!(config.start, LaunchStart::Resume { .. });
        config.chain = chain.to_vec();
        Some(config)
    }
}

/// Replaces `folder`'s `conversation.json`; the folder must exist, so that a host removed
/// meanwhile is never made again. Blocking.
pub(crate) fn save(folder: &Path, saved: &SavedConversation) -> io::Result<()> {
    let bytes = serde_json::to_vec(saved).map_err(io::Error::other)?;
    replace_file(folder, FILE, &bytes)
}

/// What a host's `conversation.json` says; none when there is none or it is not one. Blocking.
pub(crate) fn load(folder: &Path) -> Option<SavedConversation> {
    let file = cm_platform::open_without_links(&folder.join(FILE)).ok()?;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES).read_to_end(&mut bytes).ok()?;
    let saved: SavedConversation = serde_json::from_slice(&bytes).ok()?;
    let is_sound = saved.format == FORMAT
        && (!saved.chats.is_empty() || matches!(saved.start, LaunchStart::Fork { .. }))
        && saved
            .chats
            .iter()
            .chain(&saved.resume)
            .map(String::as_str)
            .chain(std::iter::once(saved.start.session()))
            .all(cm_proto::chat::is_session_id);
    is_sound.then_some(saved)
}

/// Writes the newest state off the runner's task, in order, the last one always.
pub(crate) struct Persister {
    host: Arc<Host>,
    latest: watch::Sender<Option<SavedConversation>>,
}

impl Persister {
    /// Also gives what is cancelled once the persister is dropped and the last state written,
    /// for whoever starts the conversation again from what was kept.
    pub(crate) fn start(host: Arc<Host>) -> (Self, CancellationToken) {
        let (latest, receiver) = watch::channel(None);
        let flushed = CancellationToken::new();
        tokio::spawn(write_all(Arc::clone(&host), receiver, flushed.clone()));
        (Self { host, latest }, flushed)
    }

    pub(crate) fn save(&self, saved: SavedConversation) {
        self.host.lock().is_blank = saved.is_blank;
        self.latest.send_replace(Some(saved));
    }
}

async fn write_all(
    host: Arc<Host>,
    mut latest: watch::Receiver<Option<SavedConversation>>,
    flushed: CancellationToken,
) {
    let _flushed = flushed.drop_guard();
    while latest.changed().await.is_ok() {
        let Some(saved) = latest.borrow_and_update().clone() else {
            continue;
        };
        // A removal waits for this before it deletes the folder.
        let _saving = host.saving.lock().await;
        if host.lock().is_removed {
            return;
        }
        let folder = host.folder.clone();
        let written = tokio::task::spawn_blocking(move || save(&folder, &saved)).await;
        if !matches!(written, Ok(Ok(()))) {
            tracing::warn!(host = %host.id, "could not keep a conversation's state");
        }
    }
}

#[cfg(test)]
#[path = "persist_tests.rs"]
mod tests;
