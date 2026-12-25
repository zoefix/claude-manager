//! A phone's `chat.branch` (`docs/daemon-chat/remote.md`, 第二期契約): a new conversation from a
//! copy of one, as the desktop's [編輯後重送], [倒回到這裡], [從這裡分出新對話] and
//! [複製成新對話] make one (`branch/branchActions.ts`), in a host the service makes for the
//! phone as it makes one for a phone's new conversation.
//!
//! - Going back and going on from a part of it copy Claude Code's record up to a message with the
//!   conversation's own bridge (`copy_session`), which only reads the record, and take the copy
//!   up with `--resume`; with nothing before the message, a new conversation starts in the same
//!   folder and worktree. A copy of all of it is Claude Code's own `--fork-session`.
//! - Going back takes the conversation's place: it ends, as the desktop closes its tab. Only one
//!   the service runs for phones does; one a tab of the app or Claude Code in the account's
//!   Linux has open is refused, nothing done. The others leave it as it is. The caller is given
//!   the one that ended, to tell the two apart in the list (`conversations/rewound.rs`).
//! - From a message of the person's, the copy ends just before it and it comes back as the
//!   draft, its pictures as new uploads; from one of Claude's replies, the copy ends before the
//!   person's next message, or holds everything when there is none.
//! - Their yes to a plan of Codex's counts as such a message, though nobody is shown its words. A
//!   copy that ends before it plans, as the conversation did then: it asks about the plan again.
//! - A copy that Codex has yet to name is answered once it has (`phone_ids.rs`), and only one
//!   that is there takes a conversation's place.
//! - Nothing goes on from a conversation in the middle of a turn, as at the desktop.

use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cm_chat::wire::{BridgeMessage, HistoryMessage};
use cm_model::Provider;
use cm_proto::chat::limits::MAX_IMAGE_BYTES;
use cm_proto::chat::{
    ChatImage, ChatImageQuery, ChatItem, ChatItemsQuery, ChatListEntry, ChatRef, ConversationState,
    ItemBody, PermissionModeId, notice,
};
use cm_proto::chat_desktop::{ChatQuestion, CopySessionMode};
use cm_proto::{ApiError, ErrorCode};
use tokio::time::Instant;

use super::launch::is_worktree_name;
use super::list::entry;
use super::phone_acts::open_at;
use super::phone_ids::named_by;
use super::runner::config::WorktreeLaunch;
use super::runners::{LaunchChoice, LaunchStart, RunnerConfig};
use super::service::{ChatService, Found, Live, in_use, unknown_chat};
use super::take_up::ModeFor;

/// Pages of items looked through, newest first, for the message after a reply.
const MAX_PAGES: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BranchWay {
    Rewind,
    Fork,
    Duplicate,
}

pub(crate) struct PhoneBranch {
    pub(crate) chat: ChatRef,
    pub(crate) way: BranchWay,
    /// An item's id; with `Rewind` and `Fork`.
    pub(crate) from: Option<String>,
}

pub(crate) struct Branched {
    pub(crate) chat: ChatRef,
    pub(crate) mode: PermissionModeId,
    /// The mode the conversation it came from ran in, when known.
    pub(crate) last: Option<PermissionModeId>,
    pub(crate) draft: Option<BranchedDraft>,
    /// The conversation it took the place of, as it last stood; with `Rewind` alone.
    pub(crate) left: Option<ChatListEntry>,
}

/// The message going back put back in the box: its words as Claude Code's record holds them,
/// and its pictures as new uploads of the account.
pub(crate) struct BranchedDraft {
    pub(crate) text: String,
    pub(crate) images: Vec<ChatImage>,
}

/// Where the copy ends.
enum Point {
    /// Before the person's message whose record id this is.
    Before(String),
    /// Before the turn that their yes to a plan opened.
    BeforeYes(String),
    All,
}

fn busy(reason: &str) -> ApiError {
    ApiError::new(
        ErrorCode::Busy,
        "the conversation cannot go on from there now",
    )
    .with_param("reason", reason)
}

/// The turn a yes to a plan opened; none of any other item.
fn turn_of_yes(body: &ItemBody) -> Option<&String> {
    match body {
        ItemBody::Notice { code, params } if code == notice::PLAN_GO_AHEAD => {
            params.get(notice::REF)
        }
        _ => None,
    }
}

fn invalid_from() -> ApiError {
    ApiError::invalid_request("not a message to go on from").with_param("field", "from")
}

impl ChatService {
    /// `chat.branch` for a phone, which the remote layer checked; the new conversation
    /// runs in `mode_for` of the mode the copied one last ran in.
    pub(crate) async fn branch_for_phone(
        self: &Arc<Self>,
        request: PhoneBranch,
        mode_for: ModeFor,
    ) -> Result<Branched, ApiError> {
        let until = named_by();
        let chat = self.resolve(&ChatRef {
            instance: request.chat.instance,
            session: request.chat.session.to_ascii_lowercase(),
        });
        let live = match self.find(&chat) {
            Found::Live(live) if live.runner.status().borrow().ended.is_none() => Some(live),
            Found::Live(_) | Found::Ended { .. } | Found::Closed => None,
        };
        if request.way == BranchWay::Duplicate {
            return self.duplicate(&chat, live, mode_for, until).await;
        }
        let live = match live {
            Some(live) => live,
            None => return Err(self.not_live_for(&chat, request.way).await),
        };
        let is_rewind = request.way == BranchWay::Rewind;
        if is_rewind && !super::phone_hosts::is_own(&live.host) {
            return Err(open_at("thisComputer"));
        }
        let status = live.runner.status().borrow().clone();
        if is_turn_running(status.agent_state(), live.host.provider) {
            return Err(busy("working"));
        }
        let from = request.from.as_deref().ok_or_else(invalid_from)?;
        let item = self
            .whole_item(&chat, from)
            .await
            .ok_or_else(|| ApiError::not_found("item", "?"))?;
        let (point, prompt) = self.point_of(&chat, &item).await?;
        let is_planning = matches!(point, Point::BeforeYes(_));
        let (copy, at) = match point {
            Point::Before(at) | Point::BeforeYes(at) => (CopySessionMode::Before, Some(at)),
            Point::All => (CopySessionMode::All, None),
        };
        let question = ChatQuestion::CopySession {
            id: status.chat.session.clone(),
            at,
            mode: copy,
        };
        let copied = match self.ask_live(&live, question).await? {
            BridgeMessage::History(HistoryMessage::SessionCopied { id, prompt, .. }) => {
                (id, prompt)
            }
            _ => return Err(ApiError::internal("the record could not be copied")),
        };
        let launch = match &copied.0 {
            Some(copy) => LaunchStart::Resume {
                session: copy.to_ascii_lowercase(),
            },
            None => LaunchStart::New {
                session: uuid::Uuid::new_v4().hyphenated().to_string(),
            },
        };
        let mut choice = status.running.clone();
        if is_planning {
            choice.mode = Some(PermissionModeId::Plan);
        }
        choice.worktree = match &copied.0 {
            // A copy taken up goes back to its worktree by itself.
            Some(_) => None,
            None => status
                .worktree
                .clone()
                .filter(|name| is_worktree_name(name))
                .map(|name| WorktreeLaunch {
                    name: Some(name),
                    is_existing: true,
                    ..WorktreeLaunch::default()
                }),
        };
        let last = choice.mode;
        let mode = mode_for(last);
        choice.mode = Some(mode);
        let owner = live.host.instance;
        let started = self
            .start_branch(owner, &live.host.cwd, launch, choice, false)
            .await?;
        let id = self.id_of_copy(&started, until, is_rewind).await?;
        let draft = match prompt {
            Some(images) => Some(BranchedDraft {
                text: copied.1,
                images: self.draft_images(&chat, owner, &images).await,
            }),
            None => None,
        };
        let left = is_rewind.then(|| entry(&live, &status));
        if is_rewind {
            tracing::info!(host = %live.host.id, "a phone went back in a conversation: it ends");
            self.end_and_remove(&live).await;
        }
        Ok(Branched {
            chat: id,
            mode,
            last,
            draft,
            left,
        })
    }

    /// Why a conversation that runs nowhere here cannot be gone on from: going back refuses
    /// where it is open, since it would take its place.
    async fn not_live_for(&self, chat: &ChatRef, way: BranchWay) -> ApiError {
        let is_rewind = way == BranchWay::Rewind;
        if self.runs_on_app(chat) {
            return if is_rewind {
                open_at("thisComputer")
            } else {
                in_use()
            };
        }
        if self.held_elsewhere(chat).await.is_some() {
            return if is_rewind {
                open_at("linux")
            } else {
                in_use()
            };
        }
        self.not_live(chat).unwrap_or_else(unknown_chat)
    }

    /// Where the copy ends for `item`, and the pictures of the person's message that comes back
    /// as the draft, when it is one.
    async fn point_of(
        &self,
        chat: &ChatRef,
        item: &ChatItem,
    ) -> Result<(Point, Option<Vec<ChatImage>>), ApiError> {
        match &item.body {
            ItemBody::User {
                reference, images, ..
            } => {
                let at = reference.clone().ok_or_else(|| busy("notRecorded"))?;
                Ok((Point::Before(at), Some(images.clone())))
            }
            ItemBody::Assistant { .. } => {
                let Some(next) = self.next_message(chat, item).await? else {
                    return Ok((Point::All, None));
                };
                let point = match &next.body {
                    ItemBody::User { reference, .. } => reference.clone().map(Point::Before),
                    body => turn_of_yes(body).cloned().map(Point::BeforeYes),
                };
                Ok((point.ok_or_else(|| busy("notRecorded"))?, None))
            }
            _ => Err(invalid_from()),
        }
    }

    /// The person's first message after `item`, or yes to a plan, newest pages first until
    /// `item`'s.
    async fn next_message(
        &self,
        chat: &ChatRef,
        item: &ChatItem,
    ) -> Result<Option<ChatItem>, ApiError> {
        let mut cursor = format!("o{}", u64::MAX);
        let mut next: Option<ChatItem> = None;
        for _ in 0..MAX_PAGES {
            let page = self
                .page(ChatItemsQuery {
                    chat: chat.clone(),
                    cursor: cursor.clone(),
                    limit: None,
                })
                .await?;
            let mut reached = false;
            for later in page.items.into_iter().rev() {
                if later.id == item.id {
                    reached = true;
                    break;
                }
                let is_message = matches!(later.body, ItemBody::User { .. });
                if is_message || turn_of_yes(&later.body).is_some() {
                    next = Some(later);
                }
            }
            match page.earlier {
                Some(earlier) if !reached => cursor = earlier,
                _ => return Ok(next),
            }
        }
        Err(busy("tooFar"))
    }

    /// The pictures of the message that comes back, each read whole and kept again as a new
    /// upload of `owner`: one that cannot be read is left out.
    async fn draft_images(
        &self,
        chat: &ChatRef,
        owner: cm_model::InstanceId,
        images: &[ChatImage],
    ) -> Vec<ChatImage> {
        let instance = cm_proto::chat::InstanceId::from(owner.as_uuid());
        let mut kept = Vec::new();
        for image in images {
            let Some(bytes) = self.whole_image(chat, &image.id).await else {
                continue;
            };
            if let Ok(added) = self
                .images
                .add(instance, &STANDARD.encode(&bytes), None, None, None)
            {
                kept.push(added.image);
            }
        }
        kept
    }

    async fn whole_image(&self, chat: &ChatRef, image: &str) -> Option<Vec<u8>> {
        let mut bytes = Vec::new();
        let mut offset = 0;
        loop {
            let chunk = self
                .image(ChatImageQuery {
                    chat: chat.clone(),
                    image: image.to_owned(),
                    offset,
                })
                .await
                .ok()?;
            bytes.extend(STANDARD.decode(chunk.data).ok()?);
            if bytes.len() > MAX_IMAGE_BYTES {
                return None;
            }
            match chunk.next {
                Some(next) if next > offset => offset = next,
                Some(_) => return None,
                None => return Some(bytes),
            }
        }
    }

    /// [複製成新對話]: all of it, as Claude Code's own `--fork-session`, beside it; it may run
    /// anywhere or nowhere.
    async fn duplicate(
        self: &Arc<Self>,
        chat: &ChatRef,
        live: Option<Arc<Live>>,
        mode_for: ModeFor,
        until: Instant,
    ) -> Result<Branched, ApiError> {
        let (owner, cwd, mut choice) = match &live {
            Some(live) => {
                let status = live.runner.status().borrow().clone();
                (live.host.instance, live.host.cwd.clone(), status.running)
            }
            None => {
                let plan = self
                    .plan(chat, None)
                    .await
                    .map_err(|block| block.refusal())?;
                (plan.owner, plan.cwd, plan.last)
            }
        };
        choice.worktree = None;
        let last = choice.mode;
        let mode = mode_for(last);
        choice.mode = Some(mode);
        let launch = LaunchStart::Fork {
            session: chat.session.clone(),
        };
        let started = self.start_branch(owner, &cwd, launch, choice, true).await?;
        Ok(Branched {
            chat: self.id_of_copy(&started, until, false).await?,
            mode,
            last,
            draft: None,
            left: None,
        })
    }

    /// The new conversation, in a host of the phone's own in `cwd` checked as `chat.start`
    /// checks a folder; a fork goes by a stand-in until its plugin names it.
    async fn start_branch(
        self: &Arc<Self>,
        owner: cm_model::InstanceId,
        cwd: &str,
        launch: LaunchStart,
        mut choice: LaunchChoice,
        is_fork: bool,
    ) -> Result<Arc<Live>, ApiError> {
        self.surroundings.archive.check_ready(owner).await?;
        let starts = self.starts.lock().await;
        let cwd = self
            .start_in(owner, cwd, None)
            .await
            .map_err(|block| block.refusal())?;
        let host = self.phone_host(owner, choice.provider, &cwd).await?;
        if choice.engine.is_none()
            && let LaunchStart::Fork { session } = &launch
        {
            choice.engine = self.engine_of(owner, session).await;
        }
        let mut config = RunnerConfig::new(launch, choice);
        config.recovery = self.recovery();
        let is_stand_in = config.has_stand_in();
        let runner = match self.starter().start(Arc::clone(&host), config) {
            Ok(runner) => runner,
            Err(error) => {
                self.surroundings.hosts.remove(&host).await;
                return Err(error);
            }
        };
        let live = Arc::new(Live::new(runner, host, is_stand_in));
        self.add(Arc::clone(&live));
        super::monitor::spawn(self, &live);
        drop(starts);
        tracing::info!(host = %live.host.id, instance = %owner, is_fork, "started a conversation a phone went on from another");
        Ok(live)
    }
}

/// Whether a turn runs that a copy would cut in two.
fn is_turn_running(state: ConversationState, provider: Provider) -> bool {
    match state {
        ConversationState::Replying
        | ConversationState::NeedsApproval
        | ConversationState::NeedsAnswer => true,
        ConversationState::NeedsPlanReview => match provider {
            Provider::Claude => true,
            // Its plan is ready once its turn is over, and the yes opens another.
            Provider::Codex => false,
        },
        ConversationState::Idle
        | ConversationState::Finished
        | ConversationState::Failed
        | ConversationState::Unknown => false,
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn a_plan_that_waits_is_a_turn_of_claudes_alone() {
        let runs = |state| Provider::ALL.map(|provider| is_turn_running(state, provider));
        assert_eq!(Provider::ALL, [Provider::Claude, Provider::Codex]);
        assert_eq!(runs(ConversationState::NeedsPlanReview), [true, false]);
        assert_eq!(runs(ConversationState::NeedsAnswer), [true, true]);
        assert_eq!(runs(ConversationState::Idle), [false, false]);
    }

    /// One put into a turn that ran opened none, and no other notice has a turn to go back to.
    #[test]
    fn only_a_yes_that_opened_a_turn_is_gone_back_to() {
        let told = |code: &str, turn: Option<&str>| ItemBody::Notice {
            code: code.to_owned(),
            params: turn
                .map(|turn| (notice::REF.to_owned(), turn.to_owned()))
                .into_iter()
                .collect(),
        };
        let yes = told(notice::PLAN_GO_AHEAD, Some("t2"));
        assert_eq!(turn_of_yes(&yes).map(String::as_str), Some("t2"));
        for other in [
            told(notice::PLAN_GO_AHEAD, None),
            told(notice::TURN_ERROR, Some("t2")),
        ] {
            assert_eq!(turn_of_yes(&other), None, "{other:?}");
        }
    }
}
