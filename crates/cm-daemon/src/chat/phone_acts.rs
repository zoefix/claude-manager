//! What a phone of the second contract version does beside a conversation, in process
//! (`docs/daemon-chat/remote.md`, 第二期契約): the computer's own controls beside the model and
//! stopping a background task, as the desktop's own commands; the files an `@` offers, from the
//! conversation's bridge; ending a conversation the service runs for phones; and the questions
//! about a project's worktrees, asked of a conversation that runs there. The remote layer checks
//! the phone first; nothing here goes to a phone as it is.

use std::sync::Arc;

use cm_chat::conversation::ViewerDesktopCommand;
use cm_chat::wire::BridgeMessage;
use cm_proto::chat::desktop::{ChatDesktopCommand, DesktopAction};
use cm_proto::chat::{Capability, ChatRef, ViewerRequest};
use cm_proto::chat_desktop::ChatQuestion;
use cm_proto::{ApiError, ErrorCode};

use super::ask::put_each;
use super::handlers::check;
use super::runner::config::WorktreeBase;
use super::runners::WorktreeLaunch;
use super::service::{ChatService, Found, Live, gone, refused};
use super::viewers::Viewer;

/// What the desktop asks for: the session's folder in Linux as its root, more than it shows.
const FILES_ASKED: u32 = 24;
const MAX_ROOT_CHARS: usize = 4096;

/// The worktree a phone's new conversation starts in, as the desktop's switch starts one: `name`
/// a worktree the project has (`is_existing`) opens it, any other or none makes one; `from_head`
/// is the person's choice of what a new one starts from (where the folder stands, or the default
/// branch as the remote last had it), the CLI's own without one.
pub(crate) fn phone_worktree(
    name: Option<String>,
    is_existing: bool,
    from_head: Option<bool>,
) -> WorktreeLaunch {
    WorktreeLaunch {
        name,
        base: if from_head == Some(true) {
            WorktreeBase::Head
        } else {
            WorktreeBase::Fresh
        },
        sets_base: from_head.is_some() && !is_existing,
        is_existing,
    }
}

/// Where a conversation is open, as `conversations.delete` names the places: a phone reads
/// `chatOpen{place}`.
pub(crate) fn open_at(place: &str) -> ApiError {
    ApiError::new(ErrorCode::ConversationInUse, "the conversation is open")
        .with_param("place", place)
}

impl ChatService {
    /// `chat.setting` and `chat.stopTask`: the desktop's own command, with what it needs given for
    /// this one alone. A sign-in that waits for the person at the computer refuses it, changing
    /// nothing.
    pub(crate) async fn phone_control(
        &self,
        viewer: &Viewer,
        chat: &ChatRef,
        key: String,
        action: DesktopAction,
    ) -> Result<(), ApiError> {
        let chat = self.resolve(chat);
        let live = self.live(&chat)?;
        if let DesktopAction::SetEngine { engine } = action {
            self.surroundings
                .engines
                .check(live.host.instance, engine)
                .await?;
        }
        let mut capabilities = viewer.capabilities.clone();
        capabilities.push(match action {
            DesktopAction::StopTask { .. } => Capability::Tasks,
            _ => Capability::DesktopControls,
        });
        let command = ChatDesktopCommand { chat, key, action };
        check(command.validate())?;
        let request = ViewerDesktopCommand {
            viewer: viewer.reference(),
            capabilities,
            command,
        };
        match live.runner.desktop_command(request).await {
            Ok(Ok(_)) => Ok(()),
            Ok(Err(refusal)) => Err(refused(refusal)),
            Err(error) => Err(gone(error)),
        }
    }

    /// `chat.files`: what the conversation's bridge lists of the session's folder for `query`,
    /// relative to it, best first; none when the bridge could not look.
    pub(crate) async fn phone_files(
        &self,
        chat: &ChatRef,
        query: &str,
    ) -> Result<Vec<String>, ApiError> {
        let live = self.live(&self.resolve(chat))?;
        let root = live
            .runner
            .desktop()
            .await
            .ok()
            .and_then(|desktop| desktop.session_cwd)
            .filter(|folder| folder.starts_with('/') && folder.len() <= MAX_ROOT_CHARS);
        let question = ChatQuestion::ListFiles {
            query: query.to_owned(),
            root,
            limit: FILES_ASKED,
        };
        match last_line(&live, question).await? {
            BridgeMessage::Files { entries, .. } => {
                Ok(entries.into_iter().map(|entry| entry.path).collect())
            }
            _ => Ok(Vec::new()),
        }
    }

    /// `chat.end`: ends a conversation the service runs in a host of its own for phones, as the
    /// desktop's [結束對話] ends one a phone handed it; its record stays. One a tab of the app
    /// runs, or the app's own engine, is open there, and one Claude Code in the account's Linux
    /// holds outside the service is open in Linux: those are refused, changing nothing. One that
    /// runs nowhere has ended already.
    pub(crate) async fn end_for_phone(&self, chat: &ChatRef) -> Result<(), ApiError> {
        let chat = self.resolve(chat);
        match self.find(&chat) {
            Found::Live(live) => {
                if !super::phone_hosts::is_own(&live.host) {
                    return Err(open_at("thisComputer"));
                }
                tracing::info!(host = %live.host.id, "a phone ended a conversation the service ran for it");
                self.end_and_remove(&live).await;
                Ok(())
            }
            Found::Ended { .. } | Found::Closed => {
                if self.runs_on_app(&chat) {
                    return Err(open_at("thisComputer"));
                }
                if self.held_elsewhere(&chat).await.is_some() {
                    return Err(open_at("linux"));
                }
                Ok(())
            }
        }
    }

    /// A live conversation of `instance` that works in `folder`, or a folder under it, to ask
    /// its bridge about the folder's repository: the newest started first. None when nothing runs
    /// there.
    pub(crate) fn live_in_folder(
        &self,
        instance: cm_proto::chat::InstanceId,
        folder: &str,
    ) -> Option<Arc<Live>> {
        let account = cm_model::InstanceId::from(instance.as_uuid());
        self.lives()
            .into_iter()
            .filter(|live| live.host.instance == account && !live.is_teams())
            .filter(|live| live.runner.status().borrow().ended.is_none())
            .find(|live| is_within(&live.host.cwd, folder))
    }

    /// The folders the live conversations of `instance` work in, each once, newest started
    /// first: where to ask about the worktrees of the account's projects.
    pub(crate) fn live_folders(&self, instance: cm_proto::chat::InstanceId) -> Vec<String> {
        let account = cm_model::InstanceId::from(instance.as_uuid());
        let mut folders: Vec<String> = Vec::new();
        for live in self.lives() {
            let runs = live.runner.status().borrow().ended.is_none();
            let is_new = !folders.contains(&live.host.cwd);
            if live.host.instance == account && !live.is_teams() && runs && is_new {
                folders.push(live.host.cwd.clone());
            }
        }
        folders
    }

    /// The line that ends the answer of `live`'s bridge to `question`.
    pub(crate) async fn ask_live(
        &self,
        live: &Live,
        question: ChatQuestion,
    ) -> Result<BridgeMessage, ApiError> {
        let line = last_line(live, question).await?;
        Ok(self.with_codex_in_worktrees(live, line).await)
    }
}

async fn last_line(live: &Live, question: ChatQuestion) -> Result<BridgeMessage, ApiError> {
    let mut last = None;
    put_each(&live.asks, live.runner.as_ref(), question, |line| {
        last = Some(line);
        Ok(())
    })
    .await?;
    last.ok_or_else(|| ApiError::new(ErrorCode::Busy, "the bridge said nothing"))
}

/// Whether `path` is `folder` or inside it, on this computer: `/` or, on Windows, `\` between
/// names.
pub(crate) fn is_within(path: &str, folder: &str) -> bool {
    const SEPARATORS: [char; 2] = ['/', '\\'];
    let (path, folder) = (
        path.trim_end_matches(SEPARATORS),
        folder.trim_end_matches(SEPARATORS),
    );
    path == folder
        || path
            .strip_prefix(folder)
            .is_some_and(|rest| rest.starts_with(SEPARATORS))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_holds_itself_and_what_is_under_it_only() {
        assert!(is_within("/work/app", "/work/app"));
        assert!(is_within("/work/app/", "/work/app"));
        assert!(is_within("/work/app/web", "/work/app"));
        assert!(!is_within("/work/application", "/work/app"));
        assert!(!is_within("/work", "/work/app"));
        assert!(is_within(r"C:\Users\me\app\web", r"C:\Users\me\app"));
    }

    #[test]
    fn an_open_conversation_names_its_place_as_a_delete_does() {
        let open = open_at("linux");
        assert_eq!(open.code, ErrorCode::ConversationInUse);
        assert_eq!(open.param("place"), Some("linux"));
    }
}
