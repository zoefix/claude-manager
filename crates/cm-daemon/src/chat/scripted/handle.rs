//! The service's end of a scripted runner, as of the daemon's own: the same calls, answered by
//! the engine at once.

use std::sync::atomic::Ordering;

use async_trait::async_trait;
use cm_chat::conversation::{
    CommandOutcome, CommandRefused, HistoryBoundary, Input, ItemText, OwnCard, SendState,
    SwitchReport, ViewerCommand, ViewerDesktopCommand, WantedSwitch,
};
use cm_proto::chat::desktop::{ChatDesktop, DesktopAction};
use cm_proto::chat::{
    ChatAppRequest, ChatCommandResult, ChatItem, ChatItemsPage, ChatItemsQuery, ItemTextQuery,
    OpenChat, Timestamp,
};
use serde_json::json;
use tokio::sync::{mpsc, oneshot, watch};

use super::runner::{Scripted, lock};
use crate::chat::runners::{
    Answers, AskRefused, DeliveredImage, Opened, Question, Runner, RunnerGone, RunnerStatus,
    RunsWith,
};

impl Scripted {
    fn take_command(
        &self,
        input: Input,
        images: &[DeliveredImage],
    ) -> Result<CommandOutcome, RunnerGone> {
        if self.closed.is_cancelled() {
            return Err(RunnerGone);
        }
        if !images.is_empty() {
            let sizes: Vec<usize> = images.iter().map(|image| image.bytes.len()).collect();
            lock(&self.engine)
                .asked
                .push(json!({ "type": "delivered", "bytes": sizes }));
        }
        Ok(self.input(input).unwrap_or(Err(CommandRefused::NotReady)))
    }
}

#[async_trait]
impl Runner for Scripted {
    fn status(&self) -> watch::Receiver<RunnerStatus> {
        self.status.subscribe()
    }

    async fn open(&self, request: OpenChat) -> Result<Opened, RunnerGone> {
        if self.closed.is_cancelled() {
            return Err(RunnerGone);
        }
        self.give_held();
        let mut engine = lock(&self.engine);
        let (opened, effects) = engine.open(&request);
        let events = lock(&self.events).subscribe();
        self.take(&mut engine, effects, true);
        Ok(Opened {
            chat: engine.chat(),
            opened,
            events,
        })
    }

    async fn command(
        &self,
        mut command: ViewerCommand,
        images: Vec<DeliveredImage>,
    ) -> Result<CommandOutcome, RunnerGone> {
        command.command.chat = lock(&self.engine).own_id(&command.command.chat);
        self.take_command(Input::Command(command), &images)
    }

    async fn next_step(
        &self,
        mut command: ViewerCommand,
        images: Vec<DeliveredImage>,
    ) -> Result<CommandOutcome, RunnerGone> {
        command.command.chat = lock(&self.engine).own_id(&command.command.chat);
        self.take_command(Input::NextStep(command), &images)
    }

    async fn desktop_command(
        &self,
        mut command: ViewerDesktopCommand,
    ) -> Result<CommandOutcome, RunnerGone> {
        if self.closed.is_cancelled() {
            return Err(RunnerGone);
        }
        self.give_held();
        command.command.chat = lock(&self.engine).own_id(&command.command.chat);
        // Closing a menu changes what the engine types and sends: the engine carries it out.
        if command.command.action == DesktopAction::CloseMenu {
            return Ok(self
                .input(Input::Desktop(command))
                .unwrap_or(Err(CommandRefused::NotReady)));
        }
        let mut engine = lock(&self.engine);
        if command.command.chat != *engine.conversation.chat() {
            return Ok(Err(CommandRefused::OtherChat));
        }
        let now = tokio::time::Instant::now();
        if engine.desktop_keys.get(&command.command.key, now).is_some() {
            return Ok(Ok(ChatCommandResult::Done));
        }
        engine.desktop_keys.put(&command.command.key, (), now);
        if let DesktopAction::AnswerAppRequest { request, .. } = &command.command.action {
            lock(&self.requests).retain(|kept| &kept.id != request);
        }
        engine
            .asked
            .push(json!({ "type": "desktop", "action": command.command.action }));
        Ok(Ok(ChatCommandResult::Done))
    }

    async fn own_card(&self, card: OwnCard) -> Result<(), RunnerGone> {
        if self.closed.is_cancelled() {
            return Err(RunnerGone);
        }
        self.input(Input::OwnCard(card));
        Ok(())
    }

    async fn items(&self, query: ChatItemsQuery) -> Result<ChatItemsPage, RunnerGone> {
        self.give_held();
        self.lines_at_read();
        Ok(lock(&self.engine).conversation.items_before(&query))
    }

    async fn item_text(&self, query: ItemTextQuery) -> Result<Option<ItemText>, RunnerGone> {
        Ok(lock(&self.engine).conversation.find_item_text(&query))
    }

    async fn item(&self, item: String) -> Result<Option<ChatItem>, RunnerGone> {
        Ok(lock(&self.engine).conversation.item(&item).cloned())
    }

    async fn reference_of(&self, item: String) -> Result<Option<String>, RunnerGone> {
        Ok(lock(&self.engine)
            .conversation
            .reference_of(&item)
            .map(str::to_owned))
    }

    async fn desktop(&self) -> Result<ChatDesktop, RunnerGone> {
        Ok(lock(&self.engine).conversation.chat_desktop())
    }

    async fn history_boundary(&self) -> Result<HistoryBoundary, RunnerGone> {
        Ok(lock(&self.engine).conversation.history_boundary())
    }

    async fn app_requests(&self) -> Result<Vec<ChatAppRequest>, RunnerGone> {
        Ok(lock(&self.requests).clone())
    }

    async fn ask(&self, question: Question) -> Result<Answers, AskRefused> {
        if self.closed.is_cancelled() {
            return Err(AskRefused::Gone(RunnerGone));
        }
        let id = format!("ask-{}", self.next_ask.fetch_add(1, Ordering::Relaxed));
        let command = question(id.clone());
        if let Ok(line) = command.encode()
            && let Ok(sent) = serde_json::from_str(&line)
        {
            lock(&self.engine).asked.push(sent);
        }
        let (sender, receiver) = mpsc::unbounded_channel();
        lock(&self.asks).push((id, sender));
        Ok(receiver)
    }

    async fn take_from_plugin(&self) -> Result<(), RunnerGone> {
        Scripted::take_from_plugin(self);
        Ok(())
    }

    async fn seen(&self) -> Result<(), RunnerGone> {
        self.give_held();
        let mut engine = lock(&self.engine);
        let effects = engine.conversation.seen(Timestamp::now());
        self.take(&mut engine, effects, true);
        Ok(())
    }

    async fn send_state(&self, key: String) -> Result<(SendState, String), RunnerGone> {
        self.give_held();
        let conversation = &mut lock(&self.engine).conversation;
        let state = conversation.send_state(Timestamp::now(), &key);
        Ok((state, conversation.log().epoch().to_owned()))
    }

    async fn waiting(&self) -> Result<Vec<cm_chat::conversation::WaitingMessage>, RunnerGone> {
        self.give_held();
        Ok(lock(&self.engine).conversation.untaken())
    }

    /// It is told at once how far the switch came: no script answers one.
    async fn switch(
        &self,
        wanted: WantedSwitch,
    ) -> Result<oneshot::Receiver<SwitchReport>, RunnerGone> {
        self.take_command(Input::SwitchWhenIdle(wanted), &[])?
            .map_err(|_| RunnerGone)?;
        let (reply, came) = oneshot::channel();
        if let Some(report) = lock(&self.engine).conversation.switch_report() {
            let _ = reply.send(report.clone());
        }
        Ok(came)
    }

    async fn runs_with(&self) -> Result<RunsWith, RunnerGone> {
        self.give_held();
        Ok(RunsWith::of(&lock(&self.engine).conversation))
    }

    async fn differs_from(&self, wanted: WantedSwitch) -> Result<bool, RunnerGone> {
        self.give_held();
        Ok(lock(&self.engine).conversation.differs_from(&wanted))
    }

    async fn close(&self) {
        self.is_closing.store(true, Ordering::SeqCst);
        let takes = *lock(&self.closes_after);
        if !takes.is_zero() {
            tokio::time::sleep(takes).await;
        }
        self.closed.cancel();
    }

    fn is_closing(&self) -> bool {
        self.is_closing.load(Ordering::SeqCst)
    }

    async fn give_way(&self) {
        lock(&self.engine).asked.push(json!({ "type": "gave_way" }));
        self.close().await;
    }

    async fn finished(&self) {
        self.closed.cancelled().await;
    }

    fn is_finished(&self) -> bool {
        self.closed.is_cancelled()
    }

    async fn approx_bytes(&self) -> Result<usize, RunnerGone> {
        Ok(self.approx())
    }

    async fn drop_full_texts(&self) -> Result<usize, RunnerGone> {
        self.sheds.fetch_add(1, Ordering::Relaxed);
        Ok(lock(&self.engine).conversation.drop_full_texts())
    }
}
