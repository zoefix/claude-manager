//! Conversations the daemon starts itself, for a goal's 駕駛員 (`crate::crew::lead`) or a task's
//! member (`crate::crew::engine`): each in a host of its own, made for the run and removed when
//! it ends, which no account's lists show. Watching and commanding work as for any live
//! conversation; the daemon's own messages go in as a viewer of its own.

use std::sync::Arc;
use std::time::Duration;

use cm_chat::conversation::ViewerDesktopCommand;
use cm_proto::chat::desktop::{ChatDesktopCommand, DesktopAction};
use cm_proto::chat::{Capability, ChatAction, ChatCommand, ChatCommandResult, SendWhen};
use cm_proto::{ApiError, ChatRecord};

use super::runners::RunnerConfig;
use super::service::{ChatService, Live, gone, refused};
use super::viewers::Viewer;
use crate::chat_host::team_owned;

/// How long ending a run waits for its programs before the host goes anyway.
const END_WAIT: Duration = Duration::from_secs(15);

/// A 駕駛員 conversation to start.
pub(crate) struct TeamStart {
    pub(crate) instance: cm_model::InstanceId,
    /// The goal's folder, as the team names it.
    pub(crate) folder: String,
    pub(crate) team: String,
    pub(crate) goal: String,
    pub(crate) config: RunnerConfig,
}

/// A conversation the daemon runs itself, to start.
pub(crate) struct OwnedStart {
    pub(crate) instance: cm_model::InstanceId,
    /// A path on this computer inside a folder shared with the account.
    pub(crate) folder: String,
    /// What its host is for (`chat_host::team_owned`).
    pub(crate) record: ChatRecord,
    /// `config.recovery` is the caller's: how what ends under it is rebuilt.
    pub(crate) config: RunnerConfig,
}

impl ChatService {
    /// Starts a 駕駛員 conversation in a new host of its own.
    pub(crate) async fn start_for_team(
        self: &Arc<Self>,
        start: TeamStart,
    ) -> Result<Arc<Live>, ApiError> {
        let mut config = start.config;
        config.recovery = self.recovery();
        let live = self
            .start_owned(OwnedStart {
                instance: start.instance,
                folder: start.folder,
                record: team_owned::record(&start.team, &start.goal),
                config,
            })
            .await?;
        tracing::info!(host = %live.host.id, instance = %start.instance, goal = start.goal, "started a team's main conversation");
        Ok(live)
    }

    /// How many more members' conversations could start now.
    pub(crate) fn member_chat_room(&self) -> usize {
        self.surroundings.hosts.member_room()
    }

    /// Starts a conversation the daemon runs itself in a new host of its own.
    pub(crate) async fn start_owned(
        self: &Arc<Self>,
        start: OwnedStart,
    ) -> Result<Arc<Live>, ApiError> {
        let cwd = self
            .surroundings
            .archive
            .start_folder(start.instance, &start.folder)
            .await?;
        let made = self
            .surroundings
            .hosts
            .create(
                start.instance,
                start.config.launch.provider,
                cwd,
                start.record,
                cm_proto::VERSION.to_owned(),
            )
            .await?;
        let host = self
            .surroundings
            .hosts
            .get(&made.id, |account| (self.surroundings.accounts)(account))
            .await?;
        let is_stand_in = start.config.has_stand_in();
        let runner = match self.starter().start(Arc::clone(&host), start.config) {
            Ok(runner) => runner,
            Err(error) => {
                self.surroundings.hosts.remove(&host).await;
                return Err(error);
            }
        };
        let live = Arc::new(Live::new(runner, host, is_stand_in));
        self.add(Arc::clone(&live));
        super::monitor::spawn(self, &live);
        Ok(live)
    }

    /// Sends `text` into `live` as the daemon, once the conversation can take it.
    pub(crate) async fn send_as_daemon(
        &self,
        live: &Live,
        key: String,
        text: String,
    ) -> Result<ChatCommandResult, ApiError> {
        self.send_images_as_daemon(live, key, text, Vec::new())
            .await
    }

    /// The same with `images`, ids of `chat.addImage`.
    pub(crate) async fn send_images_as_daemon(
        &self,
        live: &Live,
        key: String,
        text: String,
        images: Vec<String>,
    ) -> Result<ChatCommandResult, ApiError> {
        let command = ChatCommand {
            chat: live.chat(),
            key,
            action: ChatAction::Send {
                text,
                images,
                when: SendWhen::Queue,
            },
            viewer: None,
        };
        self.command(&Viewer::daemon(), command).await
    }

    /// Sends `text` into `live` as the daemon for Claude Code's next step, a turn under way or
    /// not; `images` are ids of `chat.addImage`.
    pub(crate) async fn tell_as_daemon(
        &self,
        live: &Live,
        key: String,
        text: String,
        images: Vec<String>,
    ) -> Result<ChatCommandResult, ApiError> {
        let command = ChatCommand {
            chat: live.chat(),
            key,
            action: ChatAction::Send {
                text,
                images,
                when: SendWhen::Queue,
            },
            viewer: None,
        };
        self.carry_out(&Viewer::daemon(), command, None, true).await
    }

    /// Takes the daemon's message sent with `sent` back out of `live`'s queue; refused once it
    /// went in.
    pub(crate) async fn unqueue_as_daemon(
        &self,
        live: &Live,
        key: String,
        sent: String,
    ) -> Result<(), ApiError> {
        let command = ChatCommand {
            chat: live.chat(),
            key,
            action: ChatAction::Unqueue {
                entry: sent,
                is_back_to_box: false,
            },
            viewer: None,
        };
        self.command(&Viewer::daemon(), command).await?;
        Ok(())
    }

    /// Closes the menu of the CLI's own that holds `live`'s terminal with Esc, as the app's
    /// button does: refused (`busy`) where anything else holds it, `not_found` where none does.
    pub(crate) async fn close_menu_as_daemon(
        &self,
        live: &Live,
        key: String,
    ) -> Result<(), ApiError> {
        let request = ViewerDesktopCommand {
            viewer: Viewer::daemon().reference(),
            capabilities: vec![Capability::DesktopControls],
            command: ChatDesktopCommand {
                chat: live.chat(),
                key,
                action: DesktopAction::CloseMenu,
            },
        };
        match live.runner.desktop_command(request).await {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(refusal)) => Err(refused(refusal)),
            Err(error) => Err(gone(error)),
        }
    }

    /// Stops the turn under way in `live`, if any.
    pub(crate) async fn interrupt_as_daemon(
        &self,
        live: &Live,
        key: String,
    ) -> Result<(), ApiError> {
        let command = ChatCommand {
            chat: live.chat(),
            key,
            action: ChatAction::Stop,
            viewer: None,
        };
        self.command(&Viewer::daemon(), command).await?;
        Ok(())
    }

    /// Ends a conversation the daemon runs, as the service lets go (nothing is rebuilt), and
    /// removes its host. Its record stays, for the next one or for a delete to remove.
    pub(crate) async fn end_and_remove(&self, live: &Live) {
        live.runner.close().await;
        if tokio::time::timeout(END_WAIT, live.runner.finished())
            .await
            .is_err()
        {
            tracing::warn!(host = %live.host.id, "a conversation of the daemon's own took long to end; its host goes anyway");
        }
        self.surroundings.hosts.remove(&live.host).await;
    }
}
