//! What a phone of the second contract version reads beside a conversation, in process
//! (`docs/daemon-chat/remote.md`, 第二期契約): the desktop's own panel as the service holds it, a
//! wake for each change of it, a refresh of one part of it, and the tail of what a background
//! command wrote. The remote layer (`remote/api/panel/`) makes the phone's panel of it field by
//! field; nothing here goes to a phone as it is.

use std::time::Duration;

use cm_chat::conversation::ViewerDesktopCommand;
use cm_chat::wire::{BridgeCommand, BridgeEvent, BridgeMessage};
use cm_proto::ApiError;
use cm_proto::chat::desktop::{ChatDesktop, ChatDesktopCommand, DesktopAction, DesktopRefresh};
use cm_proto::chat::{Capability, ChatRef, OpenChat};
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::{Instant, timeout_at};

use super::runners::RunnerEvent;
use super::service::{ChatService, Found, gone, refused};
use super::viewers::Viewer;

/// How long a phone's read of a background command's output waits on the bridge.
const TAIL_WAIT: Duration = Duration::from_secs(5);

impl ChatService {
    /// What the computer's app shows beside `chat`, as the service holds it for the desktop;
    /// none when nothing runs it here.
    pub(crate) async fn phone_desktop(&self, chat: &ChatRef) -> Option<ChatDesktop> {
        let Found::Live(live) = self.find(&self.resolve(chat)) else {
            return None;
        };
        live.runner.desktop().await.ok()
    }

    /// A wake for each change of [`Self::phone_desktop`]; none when nothing runs `chat` here.
    pub(crate) async fn phone_desktop_changes(&self, chat: &ChatRef) -> Option<DesktopChanges> {
        let chat = self.resolve(chat);
        let Found::Live(live) = self.find(&chat) else {
            return None;
        };
        let request = OpenChat {
            chat: chat.clone(),
            epoch: None,
            after: None,
        };
        let opened = live.runner.open(request).await.ok()?;
        Some(DesktopChanges {
            chat,
            events: opened.events,
        })
    }

    /// Has `chat` say one part of its panel again for a phone, as the desktop's own refresh
    /// does. Each part is only read from the CLI (`$.session.usage`, `$.command.list`, the
    /// settings): nothing runs in the conversation.
    pub(crate) async fn refresh_for_phone(
        &self,
        viewer: &Viewer,
        chat: &ChatRef,
        what: DesktopRefresh,
    ) -> Result<(), ApiError> {
        let chat = self.resolve(chat);
        let live = self.live(&chat)?;
        let mut capabilities = viewer.capabilities.clone();
        capabilities.push(Capability::DesktopControls);
        let command = ViewerDesktopCommand {
            viewer: viewer.reference(),
            capabilities,
            command: ChatDesktopCommand {
                chat,
                key: format!("phone-{}", uuid::Uuid::new_v4().simple()),
                action: DesktopAction::Refresh { what },
            },
        };
        match live.runner.desktop_command(command).await {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(refusal)) => Err(refused(refusal)),
            Err(error) => Err(gone(error)),
        }
    }

    /// What background command `task` (its CLI id) has written lately, read again from the
    /// account's Linux as the desktop's open task row does; none when it can be read no more,
    /// or the bridge says nothing of it in time.
    pub(crate) async fn task_tail(&self, chat: &ChatRef, task: &str) -> Option<String> {
        let Found::Live(live) = self.find(&self.resolve(chat)) else {
            return None;
        };
        let deadline = Instant::now() + TAIL_WAIT;
        let _turn = timeout_at(deadline, live.asks.acquire()).await.ok()?.ok()?;
        let asked = task.to_owned();
        let mut answers = live
            .runner
            .ask(Box::new(move |_| BridgeCommand::ReadTaskOutput {
                task: asked,
            }))
            .await
            .ok()?;
        loop {
            if let BridgeMessage::Event {
                event:
                    BridgeEvent::TaskOutput {
                        task: of,
                        text,
                        is_unreadable,
                    },
            } = timeout_at(deadline, answers.recv()).await.ok()??
                && of == task
            {
                return (!is_unreadable).then_some(text);
            }
        }
    }
}

/// Wakes each time what the desktop shows of one conversation may have changed.
pub(crate) struct DesktopChanges {
    chat: ChatRef,
    events: broadcast::Receiver<RunnerEvent>,
}

impl DesktopChanges {
    /// True after a change; false once the conversation goes on elsewhere (`/clear`, a fork
    /// named), its runner was rebuilt or it ended: look again with
    /// [`ChatService::phone_desktop_changes`].
    pub(crate) async fn changed(&mut self) -> bool {
        loop {
            match self.events.recv().await {
                Ok(RunnerEvent::DesktopChanged) | Err(RecvError::Lagged(_)) => return true,
                Ok(RunnerEvent::Succeeded { previous, .. }) if *previous.chat() == self.chat => {
                    return false;
                }
                Ok(RunnerEvent::Named { stand_in, .. }) if stand_in == self.chat => return false,
                Ok(_) => {}
                Err(RecvError::Closed) => return false,
            }
        }
    }
}
