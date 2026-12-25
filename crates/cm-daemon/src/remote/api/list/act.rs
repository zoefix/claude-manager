//! What a phone changes in an account's list: through the same handlers as the app's own menus,
//! each checked against the phone's switches as they are when it runs, each recorded, and each
//! carried to its end even if the session ends meanwhile.

use std::sync::Arc;

use cm_chat_proto::{ChatRef, InstanceId};
use cm_proto::ErrorCode;
use cm_remote::api::{
    ApiError, ApiRequest, ApiResponse, ChatDeleted, DeleteChat, Done, Missing, MoveProject,
    OpenPlace, ProjectMove, StartConversation, StartInProject,
};

use super::super::deferred::{StartIn, audited, start};
use super::super::errors;
use super::super::gate::Action;
use super::super::session::{Allowed, Session, allowed_now, start_action};
use super::super::work::Job;
use crate::remote::list::build::Built;
use crate::remote::list::feed::{FeedKey, ListFeeds};
use crate::remote::list::{Lists, Running};
use crate::remote::service::Answer;

/// What the daemon said, as a phone reads it: a delete it refused says why in the list's words.
pub(super) fn to_phone(error: &cm_proto::ApiError) -> ApiError {
    match error.code {
        ErrorCode::ConversationInUse => ApiError::ChatOpen {
            place: match error.param("place") {
                Some("thisComputer") => OpenPlace::ThisComputer,
                Some("account") => OpenPlace::Account,
                Some("linux") => OpenPlace::Linux,
                Some("terminal") => OpenPlace::Terminal,
                _ => OpenPlace::Unknown,
            },
            account: None,
        },
        _ => errors::to_phone(error),
    }
}

/// [`to_phone`] for what was asked of a conversation of `account`'s, which its Codex may have to
/// carry out.
fn to_phone_of(error: &cm_proto::ApiError, account: InstanceId) -> ApiError {
    match errors::codex_block(error, account) {
        Some(block) => ApiError::CodexBlocked { block },
        None => to_phone(error),
    }
}

fn not_listed() -> ApiError {
    ApiError::NotFound {
        what: Missing::Conversation,
    }
}

/// The conversation `chat` names, unless 協作's: those are in no list.
fn listed(session: &Session, chat: &ChatRef) -> Result<(), ApiError> {
    if session.shared.chats.is_crews(chat) {
        return Err(not_listed());
    }
    Ok(())
}

/// The account's whole list as it is now, which holds every conversation a phone may change:
/// never a sub-agent's, 協作's (left out once the computer could tell them apart) or another
/// account's.
async fn every(feeds: &ListFeeds, key: FeedKey) -> Result<Arc<Built>, ApiError> {
    feeds
        .fresh(FeedKey {
            background: true,
            ..key
        })
        .await
        .map_err(|error| to_phone(&error))
}

/// The order of every project with `moved` one place up or down among those `shown`; none when
/// it is first or last already.
fn moved_order(
    all: &[String],
    shown: &[String],
    moved: &str,
    direction: ProjectMove,
) -> Option<Vec<String>> {
    let at = shown.iter().position(|path| path == moved)?;
    let neighbour = match direction {
        ProjectMove::Up => shown.get(at.checked_sub(1)?)?,
        ProjectMove::Down => shown.get(at + 1)?,
    };
    let mut order: Vec<String> = all.iter().filter(|path| *path != moved).cloned().collect();
    let place = order.iter().position(|path| path == neighbour)?;
    let place = match direction {
        ProjectMove::Up => place,
        ProjectMove::Down => place + 1,
    };
    order.insert(place, moved.to_owned());
    Some(order)
}

/// Every project's path in the order the move makes; none when nothing moves.
async fn move_project(
    feeds: &ListFeeds,
    key: FeedKey,
    request: &MoveProject,
) -> Result<Option<Vec<String>>, ApiError> {
    let shown = feeds.fresh(key).await.map_err(|error| to_phone(&error))?;
    let moved = shown
        .project_paths
        .get(&request.project)
        .ok_or(ApiError::NotFound {
            what: Missing::Project,
        })?
        .clone();
    // Those only background conversations hold keep their places too.
    let every = every(feeds, key).await?;
    Ok(moved_order(
        &every.ordered_paths(),
        &shown.ordered_paths(),
        &moved,
        request.direction,
    ))
}

async fn delete(lists: &Arc<dyn Lists>, request: &DeleteChat) -> Result<ChatDeleted, ApiError> {
    let account = request.chat.instance;
    match lists.running(account) {
        None => {
            return Err(ApiError::NotFound {
                what: Missing::Account,
            });
        }
        Some(Running::No) => return Err(ApiError::AccountStopped { account }),
        Some(Running::Starting) => return Err(ApiError::AccountStarting { account }),
        Some(Running::Yes) => {}
    }
    match lists
        .delete(account, &request.chat.session, request.stop)
        .await
    {
        Ok(deleted) => Ok(ChatDeleted {
            removed: deleted.removed,
            is_kept_for_forks: deleted.is_kept_for_forks,
        }),
        Err(error) => {
            // A place that could not say whether it has it open counts as having it open.
            let is_unsure =
                error.code == ErrorCode::GuestUnreachable && error.param("place").is_some();
            let mut refused = if is_unsure {
                ApiError::ChatOpen {
                    place: OpenPlace::Unknown,
                    account: None,
                }
            } else {
                to_phone_of(&error, account)
            };
            if let (ApiError::ChatOpen { account, .. }, Some(name)) =
                (&mut refused, error.param("name"))
            {
                *account = lists.account_named(name).await;
            }
            Err(refused)
        }
    }
}

fn as_start(request: StartInProject) -> StartConversation {
    StartConversation {
        account: request.account,
        folder: request.project,
        key: request.key,
        text: request.text,
        images: request.images,
        mode: request.mode,
        confirm_dangerous: request.confirm_dangerous,
        model: request.model,
        worktree: request.worktree,
        provider: request.provider,
    }
}

impl Session {
    pub(super) fn serve_list_act(&mut self, request: ApiRequest) -> Result<ApiResponse, ApiError> {
        let (instance, chat) = match &request {
            ApiRequest::RenameChat(rename) => (rename.chat.instance, Some(rename.chat.clone())),
            ApiRequest::PinChat(pin) => (pin.chat.instance, Some(pin.chat.clone())),
            ApiRequest::DeleteChat(delete) => (delete.chat.instance, Some(delete.chat.clone())),
            ApiRequest::MoveProject(moved) => (moved.account, None),
            ApiRequest::ResetProjectOrder(reset) => (reset.account, None),
            ApiRequest::StartInProject(start) => (start.account, None),
            _ => return Err(ApiError::Internal),
        };
        self.check_account(instance)?;
        if let Some(chat) = &chat {
            listed(self, chat)?;
        }
        if let ApiRequest::StartInProject(start) = request {
            return self.serve_start_in_project(start);
        }
        let action = match &request {
            ApiRequest::RenameChat(_) => Action::RenameChat,
            ApiRequest::PinChat(_) => Action::PinChat,
            ApiRequest::DeleteChat(_) => Action::DeleteChat,
            _ => Action::ArrangeProjects,
        };
        let background = matches!(&request, ApiRequest::MoveProject(moved) if moved.background);
        let key = self.list_key(instance, background);
        let feeds = Arc::clone(&self.shared.lists);
        let allowed = Arc::clone(&self.allowed);
        let (keep, phone) = (self.keep.clone(), self.phone);
        let method = request.method();
        let work = async move {
            let done = act(&feeds, &allowed, key, &request).await;
            feeds.touch(instance);
            let conversation = chat.map(|chat| chat.session);
            let done = done.and_then(|answer| {
                if answer.method() == method {
                    Ok(answer)
                } else {
                    Err(ApiError::Internal)
                }
            });
            audited(&keep, phone, action, Some(instance), conversation, done).await
        };
        self.later(Job::Free(Box::pin(async move {
            tokio::spawn(work)
                .await
                .unwrap_or(Err(ApiError::Internal))
                .map(Answer::ready)
        })))
    }

    fn serve_start_in_project(&mut self, request: StartInProject) -> Result<ApiResponse, ApiError> {
        let (chats, machine) = (
            Arc::clone(&self.shared.chats),
            Arc::clone(&self.shared.machine),
        );
        let feeds = Arc::clone(&self.shared.lists);
        let key = self.list_key(request.account, true);
        let (allowed, given) = (Arc::clone(&self.allowed), Arc::clone(&self.given));
        let (keep, phone, name) = (self.keep.clone(), self.phone, self.name.clone());
        self.later(Job::Free(Box::pin(async move {
            let request = as_start(request);
            let action = start_action(&request);
            let account = request.account;
            let started = async {
                let built = feeds
                    .holding(key, |built| built.project(&request.folder).is_some())
                    .await
                    .map_err(|error| to_phone(&error))?;
                let project = built.project(&request.folder).ok_or(ApiError::NotFound {
                    what: Missing::Project,
                })?;
                if project.is_linux_only {
                    return Err(ApiError::Unsupported {
                        what: "linuxOnly".to_owned(),
                    });
                }
                let path = built
                    .project_paths
                    .get(&request.folder)
                    .cloned()
                    .ok_or(ApiError::Internal)?;
                start(
                    chats,
                    machine,
                    (&allowed, &given),
                    phone,
                    &name,
                    request,
                    StartIn::Path(path),
                )
                .await
            }
            .await;
            let started = audited(&keep, phone, action, Some(account), None, started).await?;
            Ok(Answer::ready(ApiResponse::StartInProject(started)))
        })))
    }
}

/// One change, made with the computer's own handlers once the list says what it is about: only a
/// conversation the list holds; a sub-session keeps its place under its conversation, as at the
/// computer. The phone's switches are checked when it starts and again right before the change,
/// after the reads in between.
async fn act(
    feeds: &ListFeeds,
    allowed: &Allowed,
    key: FeedKey,
    request: &ApiRequest,
) -> Result<ApiResponse, ApiError> {
    let needed = request.capabilities();
    let still_allowed = || allowed_now(allowed).require(&needed);
    still_allowed()?;
    let lists = feeds.lists();
    let account = key.account;
    match request {
        ApiRequest::RenameChat(rename) => {
            every(feeds, key)
                .await?
                .row(&rename.chat.session)
                .ok_or_else(not_listed)?;
            still_allowed()?;
            let title = Some(rename.title.trim().to_owned()).filter(|title| !title.is_empty());
            lists
                .rename(account, &rename.chat.session, title)
                .await
                .map_err(|error| to_phone_of(&error, account))?;
            Ok(ApiResponse::RenameChat(Done {}))
        }
        ApiRequest::PinChat(pin) => {
            let every = every(feeds, key).await?;
            let row = every.row(&pin.chat.session).ok_or_else(not_listed)?;
            if pin.pinned && row.parent.is_some() {
                return Err(ApiError::Unsupported {
                    what: "subSession".to_owned(),
                });
            }
            still_allowed()?;
            lists
                .pin(account, &pin.chat.session, pin.pinned)
                .await
                .map_err(|error| to_phone(&error))?;
            Ok(ApiResponse::PinChat(Done {}))
        }
        ApiRequest::MoveProject(moved) => {
            if let Some(order) = move_project(feeds, key, moved).await? {
                still_allowed()?;
                lists
                    .arrange(account, order)
                    .await
                    .map_err(|error| to_phone(&error))?;
            }
            Ok(ApiResponse::MoveProject(Done {}))
        }
        ApiRequest::ResetProjectOrder(_) => {
            lists
                .arrange(account, Vec::new())
                .await
                .map_err(|error| to_phone(&error))?;
            Ok(ApiResponse::ResetProjectOrder(Done {}))
        }
        ApiRequest::DeleteChat(delete_chat) => {
            every(feeds, key)
                .await?
                .row(&delete_chat.chat.session)
                .ok_or_else(not_listed)?;
            still_allowed()?;
            delete(lists, delete_chat)
                .await
                .map(ApiResponse::DeleteChat)
        }
        _ => Err(ApiError::Internal),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn a_project_moves_past_its_shown_neighbour_and_hidden_ones_keep_their_place() {
        let all = paths(&["/a", "/hidden", "/b", "/c"]);
        let shown = paths(&["/a", "/b", "/c"]);
        assert_eq!(
            moved_order(&all, &shown, "/b", ProjectMove::Up),
            Some(paths(&["/b", "/a", "/hidden", "/c"]))
        );
        assert_eq!(
            moved_order(&all, &shown, "/a", ProjectMove::Down),
            Some(paths(&["/hidden", "/b", "/a", "/c"]))
        );
        assert_eq!(moved_order(&all, &shown, "/a", ProjectMove::Up), None);
        assert_eq!(moved_order(&all, &shown, "/c", ProjectMove::Down), None);
        assert_eq!(moved_order(&all, &shown, "/x", ProjectMove::Up), None);
    }
}
