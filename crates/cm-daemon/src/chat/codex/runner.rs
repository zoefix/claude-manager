//! One task per host with a conversation with Codex: it owns the engine's conversation and its
//! timers, opens the relay, and takes everything in order from one loop, as Claude's runner
//! does (`crate::chat::runner`): the service's messages, the host's tap (the relay's lines and
//! how it fares), the engine's timers, and what the account's Codex offers.

use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use cm_chat::codex::{CodexConversation, CodexEffects, CodexInput};
use cm_chat::conversation::{CommandOutcome, SwitchReport};
use cm_model::InstanceId;
use cm_proto::chat::{
    ChatEndReason, ChatRef, ChatStatus, ModelChoice, PermissionModeId, Timestamp,
};
use cm_proto::{ApiError, ErrorCode};
use serde_json::Value;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio::time::Instant;

use super::ask::Asking;
use super::lifecycle::Relay;
use super::lines::Title;
use crate::chat::effects::images::SendImages;
use crate::chat::handle::{RunnerEvent, RunnerStatus};
use crate::chat::persist::{Persister, SavedConversation};
use crate::chat::recovery::Recovery;
use crate::chat::runner::config::RunnerConfig;
use crate::chat::runner::timers::Timers;
use crate::chat::runner::{Counters, Message, RoleOpener, RunnerExit, sleep_until};
use crate::chat_host::{Host, HostHold, Owned, RunnerSeat, TapState};
use crate::codex::CodexAccounts;
use crate::mcp::codex::{ConversationServers, Given};

/// The relay, and what the conversation is opened with over it.
pub(super) type Reached = (Owned, Given);

/// The relay on its way: the account's Codex made ready, the conversation's servers found, then
/// the role opened.
pub(super) type Opening = Pin<Box<dyn Future<Output = Result<Reached, ApiError>> + Send>>;

pub(super) struct CodexRunner {
    pub(super) host: Arc<Host>,
    /// The host's folder as Linux names it; none for one Linux cannot see.
    pub(super) folder: Option<String>,
    pub(super) opener: Arc<dyn RoleOpener>,
    pub(super) accounts: Arc<dyn CodexAccounts>,
    pub(super) servers: Arc<dyn ConversationServers>,
    pub(super) config: RunnerConfig,
    pub(super) conversation: CodexConversation,
    pub(super) tap: watch::Receiver<TapState>,
    /// The host stays while the relay is opened again; let go once the conversation is over.
    pub(super) seat: Option<RunnerSeat>,
    /// A rebuild keeps the host until its relay is open.
    pub(super) hold: Option<HostHold>,
    /// A rebuild opens its relay then, or the server is asked again for the conversation.
    pub(super) open_at: Option<Instant>,
    pub(super) opening: Option<Opening>,
    pub(super) relay: Relay,
    /// A relay of this runner was connected to the official server.
    pub(super) has_been_ready: bool,
    /// The version of the server it joined, where that is not the one the app put there.
    pub(super) strange_version: Option<String>,
    /// The server has the conversation open for this runner.
    pub(super) is_linked: bool,
    /// The engine's request that opens the conversation, until it is answered.
    pub(super) open_request: Option<Value>,
    /// It has none of this computer's MCP servers, which did not get ready in time.
    pub(super) lacks_tools: bool,
    /// Something of the conversation was told to its viewers.
    pub(super) has_items: bool,
    /// What the server asked last, by its official name, for the log.
    pub(super) last_asked: Option<String>,
    pub(super) timers: Timers,
    pub(super) asking: Asking,
    pub(super) images: SendImages,
    /// The name the service's viewers have for the conversation.
    pub(super) known_as: ChatRef,
    /// That name is the daemon's own: the server has not named the conversation yet.
    pub(super) is_stand_in: bool,
    /// The sessions this host ran before the conversation.
    pub(super) chain: Vec<ChatRef>,
    pub(super) title: Title,
    pub(super) shown_status: ChatStatus,
    pub(super) mode: Option<PermissionModeId>,
    pub(super) picked_model: Option<String>,
    pub(super) effort: Option<String>,
    pub(super) ended: Option<ChatEndReason>,
    /// Why Codex could not start the conversation.
    pub(super) refused: Option<ErrorCode>,
    /// Who waits to hear what came of the switch of the model or the effort they asked for.
    pub(super) switch_waiters: Vec<oneshot::Sender<SwitchReport>>,
    /// The desktop's revision when it was last said to have changed, and whether the conversation
    /// lacked its tools then.
    pub(super) desktop_shown: Option<(u64, bool)>,
    /// The desktop's revision when what the status takes from it was last worked out.
    pub(super) tasks_shown: Option<u64>,
    /// What the account's Codex offers, and who tells when that changes.
    pub(super) models: Vec<ModelChoice>,
    pub(super) offers: Option<broadcast::Receiver<InstanceId>>,
    pub(super) persisted: Option<SavedConversation>,
    pub(super) persister: Persister,
    pub(super) events: broadcast::Sender<RunnerEvent>,
    /// The conversation's status, which every runner it has in turn keeps.
    pub(super) status: Arc<watch::Sender<RunnerStatus>>,
    /// Inputs that what the runner did gave rise to, fed once the current one is done.
    pub(super) pending: VecDeque<CodexInput>,
    pub(super) counters: Counters,
    pub(super) is_account_told: bool,
    /// It is let go, and has until then to stop what the conversation runs.
    pub(super) closing_until: Option<Instant>,
    pub(super) is_closing_told: bool,
    /// What its relay was asked as it was let go, until that is written; none where it was let go
    /// without such a question.
    pub(super) last_words: Option<Vec<String>>,
    /// It is let go though nobody gave the conversation up: what it runs is not stopped.
    pub(super) gives_way: bool,
    /// It ended without a word to the server, which may go on with what it ran.
    pub(super) leaves_running: bool,
    /// The engine wants the relay ended: nothing is left to stop.
    pub(super) is_close_asked: bool,
    pub(super) closers: Vec<oneshot::Sender<()>>,
    pub(super) is_done: bool,
    /// Why the task ends, once that is known.
    pub(super) exit: Option<RunnerExit>,
    /// The breaks of this conversation, shared with its supervisor.
    pub(super) recovery: Arc<Recovery>,
}

/// How the relay on its way fared, once.
async fn opened(opening: &mut Option<Opening>) -> Result<Reached, ApiError> {
    match opening {
        Some(on_its_way) => {
            let opened = on_its_way.await;
            *opening = None;
            opened
        }
        None => std::future::pending().await,
    }
}

/// Resolves when what `account`'s Codex offers may have changed.
async fn offers_changed(offers: &mut Option<broadcast::Receiver<InstanceId>>, account: InstanceId) {
    while let Some(changes) = offers {
        match changes.recv().await {
            Ok(changed) if changed != account => {}
            Ok(_) | Err(RecvError::Lagged(_)) => return,
            Err(RecvError::Closed) => *offers = None,
        }
    }
    std::future::pending().await
}

impl CodexRunner {
    pub(super) async fn run(
        mut self,
        mut messages: mpsc::Receiver<Message>,
        first: CodexEffects,
    ) -> RunnerExit {
        tracing::info!(host = %self.host.id, is_rebuilt = self.config.rebuild.is_some(), "running a conversation with Codex");
        self.apply(first).await;
        self.restore().await;
        self.begin().await;
        while !self.is_done {
            let account = self.host.instance;
            tokio::select! {
                message = messages.recv() => match message {
                    Some(message) => self.on_message(message).await,
                    None => self.done(),
                },
                changed = self.tap.changed() => match changed {
                    Ok(()) => self.follow().await,
                    Err(_) => self.done(),
                },
                opened = opened(&mut self.opening) => self.on_opened(opened).await,
                () = sleep_until(self.timers.next()) => self.fire_timers().await,
                () = sleep_until(self.open_at) => self.open_again().await,
                () = sleep_until(self.closing_until) => self.closing_overdue().await,
                () = offers_changed(&mut self.offers, account) => self.offer_models().await,
            }
            self.settle().await;
        }
        self.stopped_by_itself();
        self.relay.stop();
        tracing::info!(
            host = %self.host.id,
            unreadable = self.counters.unreadable_lines,
            "the runner of a conversation with Codex ended"
        );
        self.exit.take().unwrap_or(RunnerExit::Stopped)
    }

    /// Feeds the engine `input` and does what it asks, then what that gave rise to.
    pub(super) async fn feed(&mut self, input: CodexInput) -> Option<CommandOutcome> {
        let mut effects = self.conversation.handle(Timestamp::now(), input);
        let reply = effects.reply.take();
        self.apply(effects).await;
        self.drain().await;
        reply
    }

    /// Feeds the inputs the runner's own doings gave rise to.
    pub(super) async fn drain(&mut self) {
        while let Some(next) = self.pending.pop_front() {
            let effects = self.conversation.handle(Timestamp::now(), next);
            self.apply(effects).await;
        }
    }

    async fn fire_timers(&mut self) {
        for timer in self.timers.due(Instant::now()) {
            self.feed(CodexInput::Timer(timer)).await;
        }
    }

    async fn offer_models(&mut self) {
        let models = self.accounts.models(self.host.instance).models;
        if models != self.models {
            self.models.clone_from(&models);
            self.feed(CodexInput::Models(models)).await;
        }
    }

    /// The runner is let go: whatever ended under it before stays its reason.
    pub(super) fn done(&mut self) {
        self.is_done = true;
        self.exit.get_or_insert(RunnerExit::Done);
        for closer in self.closers.drain(..) {
            let _ = closer.send(());
        }
    }
}
