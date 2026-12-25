//! What viewers ask of a conversation: `chat.command` (the engine decides, and keeps the keys),
//! the desktop's own controls (whose keys the service keeps), `chat.seen`, and `chat.addImage`.
//! Every request is checked again here, so that every caller gets the same rules.

use cm_chat::conversation::{
    Checked, CommandRefused, SendState, ViewerCommand, ViewerDesktopCommand,
};
use cm_proto::chat::desktop::{ChatDesktopCommand, DesktopAction};
use cm_proto::chat::{
    AddChatImage, ChatAction, ChatCommand, ChatCommandResult, ChatImageAdded, ChatRef,
    ViewerRequest,
};
use cm_proto::{ApiError, ChatSendState, SubSessionModels, SubSessionSwitches};

use super::handlers::check;
use super::service::{ChatService, Found, gone, refused};
use super::sub_sessions;
use super::viewers::Viewer;

impl ChatService {
    /// `chat.command`: the first answer to a card counts; a key sent again gets its first
    /// result back.
    pub(crate) async fn command(
        &self,
        viewer: &Viewer,
        command: ChatCommand,
    ) -> Result<ChatCommandResult, ApiError> {
        self.command_checked(viewer, command, None).await
    }

    /// [`Self::command`] for one that was checked against where the conversation stood
    /// (`checked`): the conversation carries it out only while it still stands so, in the same
    /// step, and otherwise turns it away with `reason: modeChanged` or `cardChanged`.
    pub(crate) async fn command_checked(
        &self,
        viewer: &Viewer,
        command: ChatCommand,
        checked: Option<Checked>,
    ) -> Result<ChatCommandResult, ApiError> {
        self.carry_out(viewer, command, checked, false).await
    }

    /// `is_next_step`: a `send` of the daemon's own that goes in also while a turn runs.
    pub(super) async fn carry_out(
        &self,
        viewer: &Viewer,
        mut command: ChatCommand,
        checked: Option<Checked>,
        is_next_step: bool,
    ) -> Result<ChatCommandResult, ApiError> {
        if let Some(plugin) = viewer.as_plugin() {
            super::plugin_chats::check_command(plugin, &mut command)?;
        }
        check(command.validate())?;
        check(command.check_rights(&viewer.capabilities))?;
        // Its images were given under the account it names, which may not be the one that
        // holds the conversation here.
        let instance = command.chat.instance;
        command.chat = match self.find(&command.chat) {
            // A window was told what its copy goes by now, and is told again: only a phone goes
            // on by the stand-in.
            Found::Live(live) if live.is_stand_in(&command.chat) && !viewer.is_phone() => {
                command.chat
            }
            _ => self.resolve(&command.chat),
        };
        let live = self.live(&command.chat)?;
        // A window ended its `claude`: a message would go with it.
        if matches!(command.action, ChatAction::Send { .. }) && live.host.is_closed() {
            return Err(super::service::ended());
        }
        if let Some(plugin) = viewer.as_plugin() {
            super::plugin_chats::check_owner(plugin, &live)?;
        }
        super::plugin_chats::check_fixed(&live, &command.action)?;
        // The person's own message or answer in a plugin's conversation makes it theirs for
        // good, before it goes in, so the plugin never reads it.
        let is_persons_message = viewer.is_person()
            && matches!(
                command.action,
                ChatAction::Send { .. } | ChatAction::Answer { .. }
            );
        if is_persons_message && super::plugin_chats::is_plugins_still(&live) {
            live.runner.take_from_plugin().await.map_err(gone)?;
        }
        // A sub-session's card is the sub-session rules' to carry out.
        // Boxed: starting one sends its brief through here.
        let answered = Box::pin(self.sub_sessions.answer(&live, viewer, &command)).await;
        if let Some(answered) = answered {
            let mut result = answered?;
            result.redact_for(&viewer.capabilities);
            return Ok(result);
        }
        let ids = match &command.action {
            ChatAction::Send { images, .. } => images.clone(),
            _ => Vec::new(),
        };
        // One sent again under its key took its images the first time: they are missed only when
        // the conversation does not know the key.
        let (delivered, missing) = match self.images.take(instance, &ids) {
            Ok(delivered) => (delivered, None),
            Err(missing) => (Vec::new(), Some(missing)),
        };
        let give_back = || {
            if missing.is_none() {
                self.images.put_back(instance, &ids);
            }
        };
        let chat_images = delivered.iter().map(|image| image.image.clone()).collect();
        let request = ViewerCommand {
            viewer: viewer.reference(),
            kind: viewer.kind(),
            is_persons: viewer.is_person(),
            capabilities: viewer.capabilities.clone(),
            command,
            images: chat_images,
            checked,
        };
        let outcome = if is_next_step {
            live.runner.next_step(request, delivered).await
        } else {
            live.runner.command(request, delivered).await
        };
        let result = match outcome {
            Ok(Ok(result)) => result,
            Ok(Err(refusal)) => {
                give_back();
                return match (refusal, missing) {
                    (CommandRefused::Invalid(_), Some(missing)) => Err(missing),
                    (refusal, _) => Err(refused(refusal)),
                };
            }
            Err(error) => {
                give_back();
                return Err(gone(error));
            }
        };
        let mut result = match result {
            ChatCommandResult::Withdrawn { text, images } => {
                let ids: Vec<String> = images.iter().map(|image| image.id.clone()).collect();
                ChatCommandResult::Withdrawn {
                    text,
                    images: self.images.put_back(instance, &ids),
                }
            }
            other => other,
        };
        result.redact_for(&viewer.capabilities);
        Ok(result)
    }

    /// `chat.sendState`: what became of the `send` under `key`, for the window that never heard.
    pub(crate) async fn send_state(
        &self,
        chat: &ChatRef,
        key: String,
    ) -> Result<ChatSendState, ApiError> {
        let live = self.live(&self.resolve(chat))?;
        let (state, epoch) = live.runner.send_state(key).await.map_err(gone)?;
        let state = match state {
            // The window takes that, of the very log it sent to, for one that never came.
            SendState::Unknown | SendState::Unstarted => cm_proto::SendState::Unknown,
            SendState::Waiting => cm_proto::SendState::Waiting,
            SendState::Taken => cm_proto::SendState::Taken,
            SendState::Withdrawn => cm_proto::SendState::Withdrawn,
        };
        Ok(ChatSendState { state, epoch })
    }

    /// `chat.subSessionModels`: whether the open sub-sessions of `chat` go on with what it runs
    /// with.
    pub(crate) async fn sub_session_models(
        &self,
        chat: &ChatRef,
    ) -> Result<SubSessionModels, ApiError> {
        let live = self.live(&self.resolve(chat))?;
        sub_sessions::compare(self, &live).await
    }

    /// `chat.switchSubSessions`: they do from now on, each from its next turn at the latest.
    pub(crate) async fn switch_sub_sessions(
        &self,
        chat: &ChatRef,
    ) -> Result<SubSessionSwitches, ApiError> {
        let live = self.live(&self.resolve(chat))?;
        sub_sessions::switch_to_own(self, &live).await
    }

    /// `chat.desktopCommand`: the desktop's own controls; the engine answers a key once.
    pub(crate) async fn desktop_command(
        &self,
        viewer: &Viewer,
        command: ChatDesktopCommand,
    ) -> Result<(), ApiError> {
        if !viewer.is_desktop() {
            return Err(super::unsupported());
        }
        check(command.validate())?;
        check(command.check_rights(&viewer.capabilities))?;
        let live = self.live(&command.chat)?;
        if let DesktopAction::SetEngine { engine } = command.action {
            self.surroundings
                .engines
                .check(live.host.instance, engine)
                .await?;
        }
        let request = ViewerDesktopCommand {
            viewer: viewer.reference(),
            capabilities: viewer.capabilities.clone(),
            command,
        };
        match live.runner.desktop_command(request).await {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(refusal)) => Err(refused(refusal)),
            Err(error) => Err(gone(error)),
        }
    }

    /// `chat.seen`: the person saw the conversation; every viewer is told at once.
    pub(crate) async fn seen(&self, chat: &ChatRef) -> Result<(), ApiError> {
        let mut record = self.resolve(chat);
        let live = self.live(&record);
        record.session.make_ascii_lowercase();
        let is_hidden = self.hidden.is_hidden(&record.session);
        let live = match live {
            Ok(live) => live,
            // What the crew told of it is seen, though nothing runs it any more.
            Err(_) if is_hidden => {
                self.tell_hidden_seen(record);
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        live.runner.seen().await.map_err(gone)?;
        if is_hidden || live.is_teams() {
            self.tell_hidden_seen(live.chat());
        }
        Ok(())
    }

    /// Why a command to `chat` would not be carried out because it is not live here; `None`
    /// once it is.
    pub(crate) fn not_live(&self, chat: &ChatRef) -> Option<ApiError> {
        self.live(&self.resolve(chat)).err()
    }

    /// `chat.addImage`.
    pub(crate) fn add_image(
        &self,
        viewer: &Viewer,
        image: &AddChatImage,
    ) -> Result<ChatImageAdded, ApiError> {
        check(image.validate())?;
        check(image.check_rights(&viewer.capabilities))?;
        if !(self.surroundings.accounts)(cm_model::InstanceId::from(image.instance.as_uuid())) {
            return Err(ApiError::not_found("account", "?"));
        }
        self.images.add(
            image.instance,
            &image.data,
            image.upload.as_deref(),
            image.offset,
            image.total,
        )
    }
}
