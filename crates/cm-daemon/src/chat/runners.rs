//! The service's view of the task that runs one chat host's conversation: the daemon's own
//! runner ([`RunnerHandle`], `chat/handle.rs`) and, in tests of the `fake` build, scripted ones
//! that play the engine on lines a test writes (`chat/scripted/`). The service reaches a runner
//! only through [`Runner`], whose methods mean what the handle's of the same name do, and
//! starts one through a [`Starter`].

use std::sync::Arc;

use async_trait::async_trait;
use cm_chat::conversation::{
    CommandOutcome, HistoryBoundary, ItemText, OwnCard, SendState, SwitchReport, ViewerCommand,
    ViewerDesktopCommand, WaitingMessage, WantedSwitch,
};
use cm_proto::ApiError;
use cm_proto::chat::desktop::{ChatAppRequest, ChatDesktop};
use cm_proto::chat::{ChatItem, ChatItemsPage, ChatItemsQuery, ItemTextQuery, OpenChat};
use tokio::sync::{oneshot, watch};

use super::handle::RoleOpener;
pub(crate) use super::handle::{
    Answers, AskRefused, DeliveredImage, EndedChat, LaunchChoice, LaunchStart, Opened, OwnServer,
    OwnedLaunch, Question, RunnerConfig, RunnerEvent, RunnerGone, RunnerHandle, RunnerStart,
    RunnerStatus, RunsWith, WorktreeLaunch,
};
use crate::chat_host::Host;

/// The service's end of one runner. Every call answers [`RunnerGone`] once its task ended.
#[async_trait]
pub(crate) trait Runner: Send + Sync {
    fn status(&self) -> watch::Receiver<RunnerStatus>;
    async fn open(&self, request: OpenChat) -> Result<Opened, RunnerGone>;
    /// `chat.command`; `images` are the bytes of the images the command names, in order.
    async fn command(
        &self,
        command: ViewerCommand,
        images: Vec<DeliveredImage>,
    ) -> Result<CommandOutcome, RunnerGone>;
    /// A `send` of the daemon's own that goes in also while a turn runs, for Claude Code's next
    /// step.
    async fn next_step(
        &self,
        command: ViewerCommand,
        images: Vec<DeliveredImage>,
    ) -> Result<CommandOutcome, RunnerGone>;
    async fn desktop_command(
        &self,
        command: ViewerDesktopCommand,
    ) -> Result<CommandOutcome, RunnerGone>;
    /// A card of the daemon's own as it stands now: put up, or settled. Nothing for one that
    /// stands so already, and in a conversation that ended.
    async fn own_card(&self, _card: OwnCard) -> Result<(), RunnerGone> {
        Err(RunnerGone)
    }
    async fn items(&self, query: ChatItemsQuery) -> Result<ChatItemsPage, RunnerGone>;
    /// `chat.itemText` as memory answers it; a reply's or thinking's text it let go says how to
    /// find it in the record.
    async fn item_text(&self, query: ItemTextQuery) -> Result<Option<ItemText>, RunnerGone>;
    /// Item `item` as memory holds it now.
    async fn item(&self, item: String) -> Result<Option<ChatItem>, RunnerGone>;
    /// The `uuid` the session file gives a person's message (`user_ref`), once it is there.
    async fn reference_of(&self, item: String) -> Result<Option<String>, RunnerGone>;
    async fn desktop(&self) -> Result<ChatDesktop, RunnerGone>;
    async fn history_boundary(&self) -> Result<HistoryBoundary, RunnerGone>;
    /// Claude's requests of the app not yet answered, for a desktop that starts watching.
    async fn app_requests(&self) -> Result<Vec<ChatAppRequest>, RunnerGone>;
    async fn ask(&self, question: Question) -> Result<Answers, AskRefused>;
    /// `chat.seen`; every viewer is told at once.
    async fn seen(&self) -> Result<(), RunnerGone>;
    /// The person sent something in a conversation a plugin opened: it is theirs for good
    /// (`crate::chat::plugin_chats`). Nothing for any other conversation.
    async fn take_from_plugin(&self) -> Result<(), RunnerGone> {
        Ok(())
    }
    /// What became of the `send` under `key`, and the epoch of the log that says so.
    async fn send_state(&self, key: String) -> Result<(SendState, String), RunnerGone>;
    /// The messages that have not gone in yet, whole: the one going in until its Enter, then
    /// the queue. Viewers see only their first characters.
    async fn waiting(&self) -> Result<Vec<WaitingMessage>, RunnerGone>;
    /// Another model, effort or both for the conversation, before its next turn; the receiver
    /// hears once what came of it, or that it has to wait.
    async fn switch(
        &self,
        _wanted: WantedSwitch,
    ) -> Result<oneshot::Receiver<SwitchReport>, RunnerGone> {
        Err(RunnerGone)
    }
    /// Its model, its effort and what its model menu offers, with the switch that waits.
    async fn runs_with(&self) -> Result<RunsWith, RunnerGone> {
        Err(RunnerGone)
    }
    /// Whether its next turn is known to run on something else than `wanted`.
    async fn differs_from(&self, _wanted: WantedSwitch) -> Result<bool, RunnerGone> {
        Err(RunnerGone)
    }
    /// The switch as it failed after whoever asked was told that it waits; once.
    async fn take_failed_switch(&self) -> Result<Option<SwitchReport>, RunnerGone> {
        Ok(None)
    }
    async fn approx_bytes(&self) -> Result<usize, RunnerGone>;
    /// Lets go of the items' whole texts; the bytes it freed.
    async fn drop_full_texts(&self) -> Result<usize, RunnerGone>;
    async fn close(&self);
    /// Whether it was told to close. One with Codex first stops what the conversation runs, and
    /// takes nothing in meanwhile.
    fn is_closing(&self) -> bool {
        false
    }
    /// As [`Self::close`], for one that ended and that nobody gave up: another runner takes it
    /// up right away, or may later.
    async fn give_way(&self) {
        self.close().await;
    }
    async fn finished(&self);
    /// Whether [`Self::finished`] has resolved: the conversation is over, though the service
    /// may still list it for a moment.
    fn is_finished(&self) -> bool {
        false
    }
    /// Makes the runner now fail as a test asks; runners a test plays ignore it.
    #[cfg(all(feature = "fake", unix))]
    async fn fault(&self, _fault: super::probe::ChatFault) {}
}

/// How runners come to be.
pub(crate) trait Starter: Send + Sync {
    /// Takes `host` for the daemon's engine and starts its conversation as `config` says.
    fn start(&self, host: Arc<Host>, config: RunnerConfig) -> Result<Arc<dyn Runner>, ApiError>;
}

/// The daemon's own runners, which open the host's roles through `opener`.
pub(crate) struct DaemonStarter {
    opener: Arc<dyn RoleOpener>,
}

impl DaemonStarter {
    pub(crate) fn new(opener: Arc<dyn RoleOpener>) -> Self {
        Self { opener }
    }
}

impl Starter for DaemonStarter {
    fn start(&self, host: Arc<Host>, config: RunnerConfig) -> Result<Arc<dyn Runner>, ApiError> {
        let handle = RunnerHandle::start(RunnerStart {
            host,
            opener: Arc::clone(&self.opener),
            config,
        })?;
        Ok(Arc::new(handle))
    }
}

/// What starts runners before the daemon around the service is there to open roles: nothing,
/// so that `chat.start` is refused and the app runs the tab on its own engine.
pub(crate) struct Unavailable;

impl Starter for Unavailable {
    fn start(&self, _: Arc<Host>, _: RunnerConfig) -> Result<Arc<dyn Runner>, ApiError> {
        Err(super::unsupported())
    }
}

#[async_trait]
impl Runner for RunnerHandle {
    fn status(&self) -> watch::Receiver<RunnerStatus> {
        RunnerHandle::status(self)
    }

    async fn open(&self, request: OpenChat) -> Result<Opened, RunnerGone> {
        RunnerHandle::open(self, request).await
    }

    async fn command(
        &self,
        command: ViewerCommand,
        images: Vec<DeliveredImage>,
    ) -> Result<CommandOutcome, RunnerGone> {
        RunnerHandle::command(self, command, images).await
    }

    async fn next_step(
        &self,
        command: ViewerCommand,
        images: Vec<DeliveredImage>,
    ) -> Result<CommandOutcome, RunnerGone> {
        RunnerHandle::next_step(self, command, images).await
    }

    async fn desktop_command(
        &self,
        command: ViewerDesktopCommand,
    ) -> Result<CommandOutcome, RunnerGone> {
        RunnerHandle::desktop_command(self, command).await
    }

    async fn own_card(&self, card: OwnCard) -> Result<(), RunnerGone> {
        RunnerHandle::own_card(self, card).await
    }

    async fn items(&self, query: ChatItemsQuery) -> Result<ChatItemsPage, RunnerGone> {
        RunnerHandle::items(self, query).await
    }

    async fn item_text(&self, query: ItemTextQuery) -> Result<Option<ItemText>, RunnerGone> {
        RunnerHandle::item_text(self, query).await
    }

    async fn item(&self, item: String) -> Result<Option<ChatItem>, RunnerGone> {
        RunnerHandle::item(self, item).await
    }

    async fn reference_of(&self, item: String) -> Result<Option<String>, RunnerGone> {
        RunnerHandle::reference_of(self, item).await
    }

    async fn desktop(&self) -> Result<ChatDesktop, RunnerGone> {
        RunnerHandle::desktop(self).await
    }

    async fn history_boundary(&self) -> Result<HistoryBoundary, RunnerGone> {
        RunnerHandle::history_boundary(self).await
    }

    async fn app_requests(&self) -> Result<Vec<ChatAppRequest>, RunnerGone> {
        RunnerHandle::app_requests(self).await
    }

    async fn ask(&self, question: Question) -> Result<Answers, AskRefused> {
        RunnerHandle::ask(self, question).await
    }

    async fn seen(&self) -> Result<(), RunnerGone> {
        RunnerHandle::seen(self).await
    }

    async fn take_from_plugin(&self) -> Result<(), RunnerGone> {
        RunnerHandle::take_from_plugin(self).await
    }

    async fn send_state(&self, key: String) -> Result<(SendState, String), RunnerGone> {
        RunnerHandle::send_state(self, key).await
    }

    async fn waiting(&self) -> Result<Vec<WaitingMessage>, RunnerGone> {
        RunnerHandle::waiting(self).await
    }

    async fn switch(
        &self,
        wanted: WantedSwitch,
    ) -> Result<oneshot::Receiver<SwitchReport>, RunnerGone> {
        RunnerHandle::switch(self, wanted).await
    }

    async fn runs_with(&self) -> Result<RunsWith, RunnerGone> {
        RunnerHandle::runs_with(self).await
    }

    async fn differs_from(&self, wanted: WantedSwitch) -> Result<bool, RunnerGone> {
        RunnerHandle::differs_from(self, wanted).await
    }

    async fn take_failed_switch(&self) -> Result<Option<SwitchReport>, RunnerGone> {
        RunnerHandle::take_failed_switch(self).await
    }

    async fn approx_bytes(&self) -> Result<usize, RunnerGone> {
        RunnerHandle::approx_bytes(self).await
    }

    async fn drop_full_texts(&self) -> Result<usize, RunnerGone> {
        RunnerHandle::drop_full_texts(self).await
    }

    async fn close(&self) {
        RunnerHandle::close(self).await;
    }

    fn is_closing(&self) -> bool {
        RunnerHandle::is_closing(self)
    }

    async fn give_way(&self) {
        RunnerHandle::give_way(self).await;
    }

    async fn finished(&self) {
        RunnerHandle::finished(self).await;
    }

    fn is_finished(&self) -> bool {
        RunnerHandle::is_finished(self)
    }

    #[cfg(all(feature = "fake", unix))]
    async fn fault(&self, fault: super::probe::ChatFault) {
        RunnerHandle::fault(self, fault).await;
    }
}
