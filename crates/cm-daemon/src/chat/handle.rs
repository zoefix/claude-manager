//! The chat service's hold on a conversation the daemon runs itself (stage2.md, 服務與執行者).
//!
//! One runner task per chat host owns the engine's `Conversation` (and, after `/clear`, the one
//! that goes on), the terminal's live screen and the engine's timers. It opens the host's bridge
//! and `claude` itself, feeds the engine everything in one mailbox in order of arrival, and does
//! what the engine asks. A [`RunnerHandle`] is how the service reaches it:
//!
//! - [`RunnerHandle::start`] takes a live host that has never run a role, and returns at once;
//!   the account boots, the bridge opens and `claude` starts in the runner's own time.
//! - [`RunnerHandle::open`] is `chat.open`: the events after `after` or a snapshot, together with
//!   a subscription that starts right after them, so a viewer misses nothing and gets nothing
//!   twice. A subscriber that falls behind gets `Lagged` from the broadcast; it opens again with
//!   the `after` it has.
//! - [`RunnerHandle::status`] says where the conversation stands, for the list, the idle rule
//!   and pushes, and which conversation it is now: it changes with `/clear`, whose predecessor
//!   comes once as [`RunnerEvent::Succeeded`], readable but ended, and once with a fork's
//!   `hello`, which names the fork in place ([`RunnerEvent::Named`]). It is never behind an
//!   event: one who heard of `ended` reads a status that ended.
//! - [`RunnerHandle::command`] is `chat.command`, images resolved and delivered with it;
//!   [`RunnerHandle::desktop_command`] the desktop's own controls and [`RunnerHandle::desktop`]
//!   what its panel shows; [`RunnerHandle::ask`] a question for the bridge (`chat.ask`), whose
//!   answers come back by request id; [`RunnerHandle::history_boundary`] where `chat.items`
//!   goes on in Claude Code's record; [`RunnerHandle::send_state`] what became of a message
//!   whose answer never came; [`RunnerHandle::approx_bytes`] and
//!   [`RunnerHandle::drop_full_texts`] the service's bound on memory.
//! - The runner ends when the host is removed (`chatHost.end`, which deletes
//!   `conversation.json` with the host's folder) or on [`RunnerHandle::close`]; a conversation
//!   that ended stays readable until then. [`RunnerHandle::finished`] resolves once it ended.
//! - A runner that ends though nobody let it go, or under which a program ends, is followed by
//!   another (`chat/supervisor.rs`): calls wait for it, what only reads is asked again of it,
//!   and its log has a new `epoch`, so that its viewers' feeds open it afresh. A command's key
//!   an earlier runner took is answered as it was, never carried out twice.
//!
//! Every call answers [`RunnerGone`] once the conversation's last runner has ended.

use std::sync::Arc;

use cm_chat::conversation::{
    CommandOutcome, Conversation, HistoryBoundary, ItemText, OwnCard, SendState, SwitchReport,
    ViewerCommand, ViewerDesktopCommand, WantedSwitch,
};
use cm_chat::wire::{BridgeCommand, BridgeMessage};
use cm_proto::ApiError;
use cm_proto::chat::desktop::{ChatAppRequest, ChatDesktop, DesktopRunningTask};
use cm_proto::chat::{
    ChatControls, ChatEndReason, ChatEvent, ChatItemsPage, ChatItemsQuery, ChatOpened, ChatRef,
    ChatStatus, ConversationState, ItemTextQuery, OpenChat, Timestamp,
};
use tokio::sync::{broadcast, mpsc, oneshot, watch};

use super::answered::Answer;
// What the service builds a start from.
use super::runner::Message;
#[allow(unused_imports)]
pub(crate) use super::runner::config::{
    LaunchChoice, LaunchStart, OwnServer, OwnedLaunch, RunnerConfig, SavedMessage, WorktreeLaunch,
};
pub(crate) use super::runner::ended::EndedChat;
#[allow(unused_imports)]
pub(crate) use super::runner::{DaemonOpener, RoleOpener, RoleSpec};
use super::supervisor::{self, Shared, Spawn};
use crate::chat_host::Host;

/// Times a call that only reads is put to the runners that follow one another.
const MAX_READS: usize = 4;

/// What starts a runner.
pub(crate) struct RunnerStart {
    /// A live host no role ever ran in; the runner takes it for the daemon's engine.
    pub(crate) host: Arc<Host>,
    /// How the host's roles are checked and opened, as `terminal.attach` would.
    pub(crate) opener: Arc<dyn RoleOpener>,
    pub(crate) config: RunnerConfig,
}

/// What the conversation added, and what else a viewer of it hears of.
#[derive(Debug, Clone)]
pub(crate) enum RunnerEvent {
    /// Events of `chat`'s log, numbered, in order; nothing else gives them out.
    Events {
        chat: ChatRef,
        events: Arc<[ChatEvent]>,
    },
    /// `/clear`: `previous`'s log ended with `Cleared {next}`, and the same `claude` goes on as
    /// `next`, which [`RunnerHandle::open`] opens from now on.
    Succeeded {
        previous: Arc<EndedChat>,
        next: ChatRef,
    },
    /// A fork's plugin said `hello` with the fork's own session: the conversation that answered
    /// to `stand_in` (a name the daemon made, never a session's) is `chat` from now on, the same
    /// log going on under it. Nothing ended; [`RunnerHandle::open`] opens it as `chat`.
    Named { stand_in: ChatRef, chat: ChatRef },
    /// What only the desktop shows changed: ask [`RunnerHandle::desktop`] when you push it.
    DesktopChanged,
    /// Claude asks the app (sub-sessions); the engine leaves these to the desktop. One that was
    /// withdrawn comes again with `is_withdrawn`.
    AppRequest(ChatAppRequest),
}

/// Why the `claude` of a conversation the daemon runs could not get going by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClaudeStuck {
    /// Its folder trust prompt could not be answered.
    TrustPrompt,
    /// It asks whether to turn on Code Mode, which is the person's to answer.
    CodeMode,
    /// Its plugin did not say `hello` in time after its terminal opened.
    NotReady,
    /// Its own tools did not get ready, and without them it is not started.
    NoTools,
}

/// Messages kept for a used-up limit, which the person sends (`ChatDesktop::usage_limit`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeptMessages {
    /// Claude Code's name for the limit's window, where it told.
    pub(crate) window: Option<String>,
    /// When the limit is over, where it told.
    pub(crate) resets_at: Option<Timestamp>,
    pub(crate) count: u32,
}

impl KeptMessages {
    pub(crate) fn of(conversation: &Conversation) -> Option<Self> {
        let limit = conversation.usage_limit()?;
        Some(Self {
            window: limit.window.clone(),
            resets_at: limit.resets_at,
            count: u32::try_from(conversation.waiting().len()).unwrap_or(u32::MAX),
        })
    }
}

/// What a conversation runs with, for whoever switches it from outside.
#[derive(Debug, Clone, Default)]
pub(crate) struct RunsWith {
    /// Its model and effort now, and what its model menu offers.
    pub(crate) controls: ChatControls,
    /// What another conversation is asked for to run on the same.
    pub(crate) own: WantedSwitch,
    /// The last switch asked for, while it waits or where it came to nothing.
    pub(crate) switch: Option<SwitchReport>,
}

impl RunsWith {
    pub(crate) fn of(conversation: &Conversation) -> Self {
        Self {
            controls: conversation.chat_controls(),
            own: conversation.own_choice(),
            switch: conversation.unmet_switch().cloned(),
        }
    }
}

/// Where the conversation stands, whenever any of it changes.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RunnerStatus {
    pub(crate) host: String,
    /// Its plugin said `hello`: its `claude` got going.
    pub(crate) is_linked: bool,
    /// The daemon's own `claude` that could not get going by itself (`runner::lead_start`).
    pub(crate) stuck: Option<ClaudeStuck>,
    /// What its terminal last showed, when its `claude` ended before its plugin said `hello`: why
    /// it would not start. Of Codex, what its server said as it did not open the conversation.
    pub(crate) last_words: Option<String>,
    /// Its Claude Code compacts the conversation.
    pub(crate) is_compacting: bool,
    /// `/clear` ran and nothing was said since: `chat` is still the conversation it left.
    pub(crate) is_cleared: bool,
    /// The conversation now, the latest after a `/clear`.
    pub(crate) chat: ChatRef,
    /// The conversations this host ran before `chat`, oldest first.
    pub(crate) chain: Vec<ChatRef>,
    pub(crate) epoch: String,
    pub(crate) status: ChatStatus,
    /// How it stands but for a card of the daemon's own, where that card alone needs the person.
    pub(crate) but_for_own_card: Option<ConversationState>,
    pub(crate) title: String,
    pub(crate) cwd: String,
    /// The worktree the session's directory is in, by name.
    pub(crate) worktree: Option<String>,
    pub(crate) parent: Option<String>,
    /// The session a fork is made from, whose record holds its past until it writes its own.
    pub(crate) origin: Option<String>,
    /// Its `claude` took up an earlier conversation, whose model it goes on with.
    pub(crate) is_resumed: bool,
    pub(crate) is_unseen: bool,
    /// Once set the conversation takes no more commands; its log stays readable.
    pub(crate) ended: Option<ChatEndReason>,
    /// The mode, the model a viewer named and the effort `claude` runs with now, as far as the
    /// log said: what a rebuild starts it with.
    /// Its `claude` could not start for its engine's sign-in (`crate::engines`).
    pub(crate) refused: Option<cm_proto::ErrorCode>,
    pub(crate) running: LaunchChoice,
    pub(crate) kept: Option<KeptMessages>,
    /// The tasks still running, for the sidebar (`chat.tasks`). A change of these alone leaves
    /// `updated_at` as it was: the list entry is the same.
    pub(crate) tasks: Vec<DesktopRunningTask>,
    pub(crate) updated_at: Timestamp,
}

impl RunnerStatus {
    /// How its agent stands, which a card of the daemon's own keeps from nothing.
    pub(crate) fn agent_state(&self) -> ConversationState {
        self.but_for_own_card.unwrap_or(self.status.state)
    }

    /// Whether its agent needs the person, whatever the daemon itself asks.
    pub(crate) fn agent_waits(&self) -> bool {
        self.status.need.is_some() && self.but_for_own_card.is_none()
    }
}

/// `chat.open`: the page or snapshot, and the events that follow it.
pub(crate) struct Opened {
    /// The id the conversation goes by, and those events with it, whichever of its ids it was
    /// asked for by.
    pub(crate) chat: ChatRef,
    pub(crate) opened: ChatOpened,
    pub(crate) events: broadcast::Receiver<RunnerEvent>,
}

/// An image a `send` names, as the image store had it: the runner keeps it in the host's folder
/// until its message went in, so a queue survives a restart.
#[derive(Debug, Clone)]
pub(crate) struct DeliveredImage {
    pub(crate) image: cm_proto::chat::ChatImage,
    pub(crate) bytes: Vec<u8>,
}

/// A question for the bridge, given the request id the runner chose for it.
pub(crate) type Question = Box<dyn FnOnce(String) -> BridgeCommand + Send>;

/// Every line the bridge answers a question with, until the receiver is dropped.
pub(crate) type Answers = mpsc::UnboundedReceiver<BridgeMessage>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the conversation's runner has ended")]
pub(crate) struct RunnerGone;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum AskRefused {
    #[error("the conversation's bridge is not running")]
    NotRunning,
    #[error("too many questions wait for the bridge")]
    Busy,
    /// Nobody answers a question of its kind in this conversation.
    #[error("the conversation does not answer such a question")]
    Unsupported,
    #[error(transparent)]
    Gone(#[from] RunnerGone),
}

/// The service's end of one conversation's runners. Cheap to clone; every clone reaches the
/// same ones.
#[derive(Clone)]
pub(crate) struct RunnerHandle {
    shared: Arc<Shared>,
}

impl RunnerHandle {
    /// Takes `start.host` for the daemon's engine and starts the conversation: refused for a
    /// host that ended, runs on another engine, or ran a role already.
    pub(crate) fn start(start: RunnerStart) -> Result<Self, ApiError> {
        Self::start_with(start, Arc::new(super::runner::spawn))
    }

    /// The same with runners that `spawn` makes.
    pub(crate) fn start_with(start: RunnerStart, spawn: Spawn) -> Result<Self, ApiError> {
        let shared = supervisor::start(start, spawn)?;
        Ok(Self { shared })
    }

    /// Where the conversation stands, whichever runner runs it.
    pub(crate) fn status(&self) -> watch::Receiver<RunnerStatus> {
        self.shared.status.clone()
    }

    /// Once to the runner now: what does something is not done twice.
    async fn call<T>(
        &self,
        message: impl FnOnce(oneshot::Sender<T>) -> Message,
    ) -> Result<T, RunnerGone> {
        let reached = self.shared.current(None).await.ok_or(RunnerGone)?;
        let (reply, answer) = oneshot::channel();
        reached
            .inbox
            .send(message(reply))
            .await
            .map_err(|_| RunnerGone)?;
        answer.await.map_err(|_| RunnerGone)
    }

    /// What only reads: a runner that ended before it answered is followed by the next one.
    async fn read<T>(
        &self,
        message: impl Fn(oneshot::Sender<T>) -> Message,
    ) -> Result<T, RunnerGone> {
        let mut failed = None;
        for _ in 0..MAX_READS {
            let reached = self.shared.current(failed).await.ok_or(RunnerGone)?;
            let (reply, answer) = oneshot::channel();
            if reached.inbox.send(message(reply)).await.is_ok()
                && let Ok(value) = answer.await
            {
                return Ok(value);
            }
            failed = Some(reached.generation);
        }
        Err(RunnerGone)
    }

    /// A command under its key: one an earlier runner took is answered as it was then; one
    /// whose runner ended before it answered, as the first time.
    async fn keyed(
        &self,
        is_desktop: bool,
        key: &str,
        message: impl Fn(oneshot::Sender<CommandOutcome>) -> Message,
    ) -> Result<CommandOutcome, RunnerGone> {
        let mut failed = None;
        for _ in 0..MAX_READS {
            let reached = self.shared.current(failed).await.ok_or(RunnerGone)?;
            match self.shared.answered(is_desktop, key, reached.generation) {
                Some(Answer::Result(result)) => return Ok(Ok(result)),
                Some(Answer::Lost) => return Err(RunnerGone),
                None => {}
            }
            let (reply, answer) = oneshot::channel();
            // Not taken: nothing was done, and the next runner may take it.
            if reached.inbox.send(message(reply)).await.is_err() {
                failed = Some(reached.generation);
                continue;
            }
            let Ok(outcome) = answer.await else {
                self.shared
                    .remember(is_desktop, key, reached.generation, Answer::Lost);
                return Err(RunnerGone);
            };
            if let Ok(result) = &outcome {
                let answer = Answer::Result(result.clone());
                self.shared
                    .remember(is_desktop, key, reached.generation, answer);
            }
            return Ok(outcome);
        }
        Err(RunnerGone)
    }

    pub(crate) async fn open(&self, request: OpenChat) -> Result<Opened, RunnerGone> {
        self.read(|reply| Message::Open {
            request: request.clone(),
            reply,
        })
        .await
    }

    /// `chat.command`; `images` are the bytes of the images `command.images` names, in order.
    pub(crate) async fn command(
        &self,
        command: ViewerCommand,
        images: Vec<DeliveredImage>,
    ) -> Result<CommandOutcome, RunnerGone> {
        self.send_command(command, images, false).await
    }

    /// A `send` of the daemon's own that goes in also while a turn runs, for Claude Code's next
    /// step.
    pub(crate) async fn next_step(
        &self,
        command: ViewerCommand,
        images: Vec<DeliveredImage>,
    ) -> Result<CommandOutcome, RunnerGone> {
        self.send_command(command, images, true).await
    }

    async fn send_command(
        &self,
        command: ViewerCommand,
        images: Vec<DeliveredImage>,
        is_next_step: bool,
    ) -> Result<CommandOutcome, RunnerGone> {
        let key = command.command.key.clone();
        self.keyed(false, &key, |reply| Message::Command {
            command: Box::new(command.clone()),
            images: images.clone(),
            is_next_step,
            reply,
        })
        .await
    }

    /// `chat.desktopCommand`: its shape, rights and conversation are checked as a
    /// `chat.command`'s are, and it is refused before `hello` and once the conversation ended.
    /// Ultracode, fast mode, the output style and stopping a task are the engine's, answered
    /// once per `key`; what the CLI made of them shows in [`RunnerHandle::desktop`].
    pub(crate) async fn desktop_command(
        &self,
        command: ViewerDesktopCommand,
    ) -> Result<CommandOutcome, RunnerGone> {
        let key = command.command.key.clone();
        self.keyed(true, &key, |reply| Message::Desktop {
            command: Box::new(command.clone()),
            reply,
        })
        .await
    }

    /// A card of the daemon's own, as it stands now.
    pub(crate) async fn own_card(&self, card: OwnCard) -> Result<(), RunnerGone> {
        self.read(|reply| Message::OwnCard {
            card: Box::new(card.clone()),
            reply,
        })
        .await
    }

    pub(crate) async fn items(&self, query: ChatItemsQuery) -> Result<ChatItemsPage, RunnerGone> {
        self.read(|reply| Message::Items {
            query: query.clone(),
            reply,
        })
        .await
    }

    /// `chat.itemText` as memory answers it; for an item only a runner before a rebuild had,
    /// how that one's let-go text is found in the record.
    pub(crate) async fn item_text(
        &self,
        query: ItemTextQuery,
    ) -> Result<Option<ItemText>, RunnerGone> {
        let item = query.item.clone();
        let text = self
            .read(|reply| Message::ItemText {
                query: query.clone(),
                reply,
            })
            .await?;
        Ok(text.or_else(|| self.shared.earlier.text(&item)))
    }

    /// Item `item` as memory holds it now, its whole text aside; else as a runner before a
    /// rebuild had it, for a reply or thinking whose whole text that one let go.
    pub(crate) async fn item(
        &self,
        item: String,
    ) -> Result<Option<cm_proto::chat::ChatItem>, RunnerGone> {
        let held = self
            .read(|reply| Message::Item {
                item: item.clone(),
                reply,
            })
            .await?;
        Ok(held.or_else(|| self.shared.earlier.item(&item)))
    }

    /// The id the session file gives a person's message, for paging back through its history.
    pub(crate) async fn reference_of(&self, item: String) -> Result<Option<String>, RunnerGone> {
        self.read(|reply| Message::Reference {
            item: item.clone(),
            reply,
        })
        .await
    }

    /// `chat.desktop`: what only the desktop shows, as the contract gives it. Ask again on
    /// [`RunnerEvent::DesktopChanged`].
    pub(crate) async fn desktop(&self) -> Result<ChatDesktop, RunnerGone> {
        self.read(|reply| Message::DesktopView { reply }).await
    }

    /// Where `chat.items` goes on in Claude Code's record once memory's pages ran out.
    pub(crate) async fn history_boundary(&self) -> Result<HistoryBoundary, RunnerGone> {
        self.read(|reply| Message::HistoryBoundary { reply }).await
    }

    /// About how many bytes the conversation holds in memory, its `/clear` successor's
    /// included; the runner's own screen is not counted.
    pub(crate) async fn approx_bytes(&self) -> Result<usize, RunnerGone> {
        self.read(|reply| Message::ApproxBytes { reply }).await
    }

    /// Lets go of the items' whole texts, which `chat.itemText` then reads from Claude Code's
    /// record; the bytes it freed.
    pub(crate) async fn drop_full_texts(&self) -> Result<usize, RunnerGone> {
        self.read(|reply| Message::DropFullTexts { reply }).await
    }

    /// Claude's requests of the app not yet answered, for a desktop that starts watching.
    pub(crate) async fn app_requests(&self) -> Result<Vec<ChatAppRequest>, RunnerGone> {
        self.read(|reply| Message::AppRequests { reply }).await
    }

    /// Sends `question` to the bridge under a request id of the runner's; the receiver gets every
    /// line that names that id. Dropping it forgets the question.
    pub(crate) async fn ask(&self, question: Question) -> Result<Answers, AskRefused> {
        self.call(|reply| Message::Ask { question, reply }).await?
    }

    /// `chat.seen`: the person saw the conversation since its last turn ended; every viewer is
    /// told at once.
    pub(crate) async fn seen(&self) -> Result<(), RunnerGone> {
        self.read(|reply| Message::Seen { reply }).await
    }

    /// See [`super::runners::Runner::take_from_plugin`].
    pub(crate) async fn take_from_plugin(&self) -> Result<(), RunnerGone> {
        self.read(|reply| Message::TakenFromPlugin { reply }).await
    }

    /// What became of the `send` under `key`, and the epoch of the log that says so. One an
    /// earlier runner answered, and the one now knows nothing of, went in there.
    pub(crate) async fn send_state(&self, key: String) -> Result<(SendState, String), RunnerGone> {
        let (state, epoch) = self
            .read(|reply| Message::SendState {
                key: key.clone(),
                reply,
            })
            .await?;
        let went_before = state == SendState::Unknown
            && matches!(
                self.shared.answered(false, &key, u32::MAX),
                Some(Answer::Result(_))
            );
        let state = if went_before { SendState::Taken } else { state };
        Ok((state, epoch))
    }

    /// The messages that have not gone in yet, whole, oldest first: the one going in until its
    /// Enter, then the queue (a rebuilt runner's, the queue it took back).
    pub(crate) async fn waiting(
        &self,
    ) -> Result<Vec<cm_chat::conversation::WaitingMessage>, RunnerGone> {
        self.read(|reply| Message::Waiting { reply }).await
    }

    /// Another model, effort or both for the conversation, before its next turn, in the order
    /// asked for. Once this returns the runner has it; the receiver hears once what came of it,
    /// or that it has to wait, and nothing when the conversation or its runner ended first.
    pub(crate) async fn switch(
        &self,
        wanted: WantedSwitch,
    ) -> Result<oneshot::Receiver<SwitchReport>, RunnerGone> {
        let _turn = self.shared.switching.lock().await;
        let mut failed = None;
        for _ in 0..MAX_READS {
            let reached = self.shared.current(failed).await.ok_or(RunnerGone)?;
            let (reply, came) = oneshot::channel();
            let wanted = wanted.clone();
            let message = Message::Switch { wanted, reply };
            // Not taken: nothing was done, and the next runner may take it.
            if reached.inbox.send(message).await.is_ok() {
                return Ok(came);
            }
            failed = Some(reached.generation);
        }
        Err(RunnerGone)
    }

    /// Its model, its effort and what its model menu offers, with the switch that waits.
    pub(crate) async fn runs_with(&self) -> Result<RunsWith, RunnerGone> {
        self.read(|reply| Message::RunsWith { reply }).await
    }

    /// Whether its next turn is known to run on something else than `wanted`.
    pub(crate) async fn differs_from(&self, wanted: WantedSwitch) -> Result<bool, RunnerGone> {
        self.read(|reply| Message::DiffersFrom {
            wanted: wanted.clone(),
            reply,
        })
        .await
    }

    /// The switch as it failed after whoever asked was told that it waits; once.
    pub(crate) async fn take_failed_switch(&self) -> Result<Option<SwitchReport>, RunnerGone> {
        self.call(|reply| Message::TakeFailedSwitch { reply }).await
    }

    /// The service lets go: the programs end and the task with them, and nothing is rebuilt.
    pub(crate) async fn close(&self) {
        self.shared.close();
        self.finished().await;
    }

    /// Whether the service let go: one with Codex stops what it runs before it ends.
    pub(crate) fn is_closing(&self) -> bool {
        self.shared.is_closing()
    }

    /// The same for a conversation that ended and that nobody gave up, as where another runner
    /// takes it up right away: what it left running, where that outlives its programs, goes on.
    pub(crate) async fn give_way(&self) {
        if let Some(reached) = self.shared.current(None).await {
            let _ = reached.inbox.send(Message::GiveWay).await;
        }
        self.close().await;
    }

    /// Resolves once the conversation's last runner ended and nothing more is rebuilt: let go,
    /// its host gone, or a rebuild given up and that runner let go too.
    pub(crate) async fn finished(&self) {
        self.shared.finished().cancelled().await;
    }

    /// Whether [`Self::finished`] has resolved.
    pub(crate) fn is_finished(&self) -> bool {
        self.shared.finished().is_cancelled()
    }

    /// Makes the runner now fail as a test asks.
    #[cfg(all(feature = "fake", unix))]
    pub(crate) async fn fault(&self, fault: super::probe::ChatFault) {
        if let Some(reached) = self.shared.current(None).await {
            let _ = reached.inbox.send(Message::Fault(fault)).await;
        }
    }
}
