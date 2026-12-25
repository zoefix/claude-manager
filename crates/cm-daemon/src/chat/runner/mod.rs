//! One task per host the daemon runs a conversation in (stage2.md, 服務與執行者): it owns the
//! engine's `Conversation`, its screen and its timers, and takes everything in order from one
//! loop: the service's messages, the host's tap (the bridge's lines, the terminal's output and
//! how the roles fare), the engine's timers, the screen's next reading and the worktree's next
//! question. Nothing it does holds up the keepers of the host's programs.

mod account_switch;
mod apply;
mod breakage;
pub(crate) mod config;
mod desktop;
pub(crate) mod ended;
pub(crate) mod engine;
mod inbox;
mod lead_start;
mod lifecycle;
mod offered;
mod opener;
mod plugin_start;
pub(crate) mod questions;
mod records;
mod side;
mod spawn;
mod start_prompt;
pub(crate) mod timers;

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use cm_chat::conversation::{CommandOutcome, Conversation, Input, SwitchReport};
use cm_chat::wire::Ready;
use cm_proto::chat::{ChatRef, ChatStatus, PermissionModeId, Timestamp};
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio::time::Instant;

pub(crate) use self::breakage::RunnerExit;
use self::config::{LaunchStart, RunnerConfig};
pub(crate) use self::inbox::Message;
pub(crate) use self::opener::{DaemonOpener, RoleLink, RoleOpener, RoleSpec};
use self::questions::Questions;
pub(crate) use self::side::folder_name;
pub(crate) use self::spawn::{EVENT_DEPTH, Generation, INBOX_DEPTH, spawn};
use self::timers::Timers;
use super::effects::images::SendImages;
use super::follow::{ByteFollower, LineFollower};
use super::handle::{RunnerEvent, RunnerStatus};
use super::persist::{Persister, SavedConversation};
use super::recovery::Recovery;
use super::worktree::WorktreeFollow;
use crate::chat_host::{Host, HostHold, TapState};

/// What the runner counts for its logs, never with content.
#[derive(Debug, Default)]
pub(crate) struct Counters {
    pub(crate) unreadable_lines: u64,
    pub(crate) refused_types: u64,
}

pub(crate) struct Runner {
    pub(crate) host: Arc<Host>,
    pub(crate) opener: Arc<dyn RoleOpener>,
    pub(crate) config: RunnerConfig,
    pub(crate) conversation: Conversation,
    pub(crate) request_prefix: String,
    /// The sessions this host ran before the conversation now.
    pub(crate) chain: Vec<ChatRef>,
    /// What a fork answers to until its plugin names its own session: a name the daemon made,
    /// never the session it came from, kept out of the chain and `conversation.json`.
    pub(crate) stand_in: Option<ChatRef>,
    pub(crate) tap: watch::Receiver<TapState>,
    pub(crate) lines: Option<LineFollower>,
    pub(crate) screen: ByteFollower,
    pub(crate) timers: Timers,
    pub(crate) bridge: Option<RoleLink>,
    pub(crate) terminal: Option<RoleLink>,
    pub(crate) is_greeted: bool,
    pub(crate) is_bridge_told: bool,
    pub(crate) is_account_told: bool,
    pub(crate) is_hello: bool,
    /// What the terminal showed as its `claude` ended before its `hello`.
    pub(crate) last_words: Option<String>,
    /// The daemon's own `claude` getting going with nobody at its terminal.
    pub(crate) lead_start: Option<lead_start::LeadStart>,
    /// Claude Code's question about a conversation another account started (`docs/cross-account.md`).
    pub(crate) account_switch: Option<account_switch::AccountSwitch>,
    /// How a `claude` that has not begun is looked at.
    pub(crate) start_prompt: start_prompt::StartPrompt,
    /// What the bridge said once ready, which every `claude` of this conversation starts with.
    pub(crate) ready: Option<Ready>,
    /// How `claude` was last started, as the bridge's `ready` made it.
    pub(crate) taken: LaunchStart,
    /// The session whose file this conversation writes, once something was said in it: what
    /// starting `claude` again resumes. A fork's is never the session it came from.
    pub(crate) own_session: Option<String>,
    /// The session the plugin last said `claude` runs in.
    pub(crate) reported_session: Option<String>,
    /// The engine `claude` last started with, and a change of it under way.
    pub(crate) engine_use: crate::engines::EngineUse,
    pub(crate) engine: engine::EngineState,
    /// The models and efforts it offers.
    pub(crate) offered: offered::Offered,
    /// Its `claude` could not start for its engine's sign-in.
    pub(crate) refused: Option<cm_proto::ErrorCode>,
    /// A relaunch waits for the terminal it stopped to end, then starts `claude` in this mode.
    pub(crate) relaunch: Option<PermissionModeId>,
    pub(crate) images: SendImages,
    pub(crate) questions: Questions,
    pub(crate) worktree: WorktreeFollow,
    pub(crate) app_requests: HashMap<String, cm_proto::chat::desktop::ChatAppRequest>,
    pub(crate) shown_status: ChatStatus,
    pub(crate) is_switching: bool,
    /// Who waits to hear what came of the switch of the model or the effort they asked for.
    pub(crate) switch_waiters: Vec<oneshot::Sender<SwitchReport>>,
    /// The mode `claude` runs in and the model chosen for it, by a viewer or in the terminal, as
    /// the log last said.
    pub(crate) mode: Option<PermissionModeId>,
    pub(crate) picked_model: Option<String>,
    pub(crate) effort: Option<String>,
    pub(crate) first_words: Option<String>,
    pub(crate) cli_title: Option<String>,
    pub(crate) ended: Option<cm_proto::chat::ChatEndReason>,
    /// The desktop's revision when it was last said to have changed, and whether its `claude`
    /// lacked its tools then.
    pub(crate) desktop_shown: Option<(u64, bool)>,
    /// The desktop's revision when the running tasks in the status were last worked out.
    pub(crate) tasks_shown: Option<u64>,
    pub(crate) persisted: Option<SavedConversation>,
    pub(crate) persister: Persister,
    pub(crate) events: broadcast::Sender<RunnerEvent>,
    /// The conversation's status, which every runner it has in turn keeps.
    pub(crate) status: Arc<watch::Sender<RunnerStatus>>,
    /// Inputs that what the runner did gave rise to, fed once the current one is done.
    pub(crate) pending: VecDeque<Input>,
    pub(crate) counters: Counters,
    pub(crate) next_request: u64,
    pub(crate) is_done: bool,
    /// Why the task ends, once that is known.
    pub(crate) exit: Option<RunnerExit>,
    /// The breaks of this conversation, shared with its supervisor.
    pub(crate) recovery: Arc<Recovery>,
    /// A rebuild keeps the host until its bridge is open.
    pub(crate) hold: Option<HostHold>,
    /// A rebuild opens its bridge then.
    pub(crate) bridge_at: Option<Instant>,
}

pub(crate) async fn sleep_until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

/// The watcher's clock is the standard one; the runner's, tokio's, which tests pause.
pub(crate) fn std_now() -> std::time::Instant {
    Instant::now().into_std()
}

impl Runner {
    async fn run(
        mut self,
        mut messages: mpsc::Receiver<Message>,
        first: cm_chat::conversation::Effects,
    ) -> RunnerExit {
        let given_up = self
            .config
            .rebuild
            .as_ref()
            .filter(|rebuild| rebuild.is_given_up);
        let given_up = given_up.map(|rebuild| rebuild.cause);
        tracing::info!(host = %self.host.id, is_rebuilt = self.config.rebuild.is_some(), "running a conversation");
        self.apply(first).await;
        self.note_interrupted().await;
        self.restore_queue().await;
        match given_up {
            Some(cause) => self.park(cause).await,
            None if self.bridge_at.is_none() => self.open_bridge().await,
            None => {}
        }
        while !self.is_done {
            let poll_at = self.screen.next_poll().map(Instant::from_std);
            let lead_due = self.lead_start_due();
            let start_due = self.start_prompt_due();
            let switch_due = self.account_switch_due();
            tokio::select! {
                message = messages.recv() => match message {
                    Some(message) => self.on_message(message).await,
                    None => self.done(),
                },
                changed = self.tap.changed() => match changed {
                    Ok(()) => self.follow().await,
                    Err(_) => self.done(),
                },
                () = sleep_until(self.timers.next()) => self.fire_timers().await,
                () = sleep_until(poll_at) => self.poll_screen().await,
                () = sleep_until(self.worktree.due()) => {
                    self.ask_worktree();
                    self.drain().await;
                }
                () = sleep_until(self.bridge_at) => {
                    self.bridge_at = None;
                    self.open_bridge().await;
                }
                () = sleep_until(lead_due) => self.look_at_lead_start().await,
                () = sleep_until(start_due) => self.look_at_start_prompt().await,
                () = sleep_until(switch_due) => self.look_at_account_switch(),
                () = self.offered.changed() => {
                    self.offer_models();
                    self.drain().await;
                }
            }
            self.try_engine().await;
        }
        self.stopped_by_itself();
        self.hand_on_texts();
        self.finish();
        tracing::info!(
            host = %self.host.id,
            unreadable = self.counters.unreadable_lines,
            refused = self.counters.refused_types,
            untrusted = self.screen.untrusted_reads(),
            rebuilds = self.screen.rebuilds,
            "the conversation's runner ended"
        );
        self.exit.take().unwrap_or(RunnerExit::Stopped)
    }

    /// Feeds the engine `input` and does what it asks, then what that gave rise to.
    pub(crate) async fn feed(&mut self, input: Input) -> Option<CommandOutcome> {
        let mut effects = self.conversation.handle(Timestamp::now(), input);
        let reply = effects.reply.take();
        self.apply(effects).await;
        self.drain().await;
        reply
    }

    /// Feeds the inputs the runner's own doings gave rise to.
    pub(crate) async fn drain(&mut self) {
        while let Some(next) = self.pending.pop_front() {
            let effects = self.conversation.handle(Timestamp::now(), next);
            self.apply(effects).await;
        }
    }

    async fn fire_timers(&mut self) {
        for timer in self.timers.due(Instant::now()) {
            self.feed(Input::Timer(timer)).await;
        }
    }

    async fn poll_screen(&mut self) {
        for observation in self.screen.poll(std_now()) {
            self.feed(Input::Screen(observation)).await;
        }
        // An observation nobody waits for any more is still read off: nothing to do.
        self.after_input();
    }

    /// An id for a request of the runner's own, apart from the engine's: `kind` is one letter
    /// the engine does not use.
    pub(crate) fn request_id(&mut self, kind: char) -> String {
        let id = format!("{}{kind}-{}", self.request_prefix, self.next_request);
        self.next_request += 1;
        id
    }

    /// The task ends: the programs end with it unless the host went already.
    fn finish(&mut self) {
        for link in [self.bridge.take(), self.terminal.take()]
            .into_iter()
            .flatten()
        {
            link.stop();
        }
    }
}
