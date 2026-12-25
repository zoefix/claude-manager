//! The parts of the remote methods that run as deferred work: starting a conversation in a
//! folder the computer offered, cutting the service's pages to a phone's, and recording what
//! came of an action.

use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cm_chat_proto::{
    ChatAction, ChatCommand, ChatImageChunk, ChatStarted, ItemTextPage, PermissionModeId,
};
use cm_model::Provider;
use cm_proto::RemoteOutcome;
use cm_remote::api::{
    ApiError, BusyReason, ChatResumed, Method, Missing, PhoneCapability, PhoneCommand,
    ResumeConversation, StartConversation, limits, resume_mode,
};

use super::chats::{ModeFor, PhoneTakeUp, TakenUp};
use super::command::Commander;
use super::errors::{to_phone, to_phone_of};
use super::gate::{self, Action};
use super::session::{Allowed, Given, allowed_now, given_now, viewer_of};
use super::shown;
use super::text::defuse_mentions;
use super::whose::{self, Ears};
use crate::remote::audit;
use crate::remote::secrets::PhoneId;
use crate::remote::store::Keep;

/// Records what came of a phone's action.
pub(super) async fn audited<T>(
    keep: &Keep,
    phone: PhoneId,
    action: Action,
    instance: Option<cm_chat_proto::InstanceId>,
    conversation: Option<String>,
    result: Result<T, ApiError>,
) -> Result<T, ApiError> {
    let outcome = match &result {
        Ok(_) => RemoteOutcome::Succeeded,
        Err(
            ApiError::NotAllowed { .. } | ApiError::Unsupported { .. } | ApiError::Invalid { .. },
        ) => RemoteOutcome::Refused,
        Err(_) => RemoteOutcome::Failed,
    };
    keep.audit(audit::action(
        action.code(),
        phone,
        instance,
        conversation,
        outcome,
    ))
    .await;
    result
}

/// A message's mentions that could reach outside its folder are defused.
pub(super) fn defuse_command(mut command: ChatCommand) -> ChatCommand {
    if let ChatAction::Send { text, .. } = &mut command.action {
        *text = defuse_mentions(text);
    }
    command
}

/// Where a new conversation starts: a folder `folder.list` offered, named by the request's
/// `folder`, or one the computer found itself, such as a project's of the list.
pub(super) enum StartIn {
    Offered,
    Path(String),
}

pub(super) async fn start(
    chats: Arc<dyn super::Chats>,
    machine: Arc<dyn super::Machine>,
    (allowed, given): (&Allowed, &Given),
    phone: PhoneId,
    name: &str,
    mut request: StartConversation,
    place: StartIn,
) -> Result<ChatStarted, ApiError> {
    Ears::new(Arc::clone(&machine), Arc::clone(given)).check(request.account)?;
    let capabilities = allowed_now(allowed);
    let as_read = machine.account(request.account);
    let provider = whose::settle(as_read.as_ref(), request.provider);
    whose::check_can_begin(as_read.as_ref(), provider)?;
    let options = machine.options(request.account, provider);
    // Only one the phone names: its account's settings may say one that no phone is offered.
    let is_mode_offered = request
        .mode
        .is_none_or(|asked| options.modes.iter().any(|offered| offered.id == asked));
    let (mode, launch) = start_mode(request.mode, options.mode, &capabilities);
    request.mode = launch;
    let models = machine.models_taken(request.account, provider);
    let models = Some(models).filter(|models| !models.is_empty());
    gate::check_start(
        &capabilities,
        mode,
        request.model.as_deref(),
        models.as_deref(),
    )?;
    if !is_mode_offered {
        return Err(ApiError::Unsupported {
            what: "mode".to_owned(),
        });
    }
    gate::check_reader(&given_now(given), provider)?;
    gate::check_message(provider, &request.text)?;
    // Claude's go on as they were asked, which is as they always did.
    if provider == Provider::Codex {
        request.provider = Some(cm_chat_proto::Provider::Codex);
    }
    let path = match place {
        StartIn::Path(path) => path,
        StartIn::Offered => {
            let folders = machine
                .folders(request.account)
                .await
                .map_err(|error| to_phone(&error))?;
            folders
                .into_iter()
                .find(|folder| folder.id == request.folder)
                .ok_or(ApiError::NotFound {
                    what: Missing::Folder,
                })?
                .path
        }
    };
    request.text = defuse_mentions(&request.text);
    let viewer = viewer_of(phone, name, &capabilities, &given_now(given));
    let account = request.account;
    let worktree = request.worktree.take();
    let start = request.into_start_chat(path.clone());
    let started = match worktree {
        None => chats.start(&viewer, start).await,
        Some(worktree) => {
            let launch = super::worktrees::launch_in(&path, worktree).await?;
            chats.start_in_worktree(&viewer, start, launch).await
        }
    };
    started.map_err(|error| to_phone_of(&error, account))
}

/// What decides it is not known yet, but shortly is: whose a conversation is while the daemon
/// starts, or its mode while its `claude` does.
pub(super) fn starting() -> ApiError {
    ApiError::Busy {
        reason: BusyReason::Unknown,
    }
}

/// `chat.resume`: the conversation goes on under the account it belongs to, in the mode
/// [`resume_mode`] gives this phone for the one it last ran in; one that already runs takes the
/// message as any live one does, checked as a command.
pub(super) async fn resume(
    chats: Arc<dyn super::Chats>,
    commander: &Commander,
    request: ResumeConversation,
) -> Result<ChatResumed, ApiError> {
    let capabilities = allowed_now(&commander.allowed);
    gate::still_allowed(&capabilities, Method::ResumeChat)?;
    if let Err(refused) = gate::check_slash(&request.text) {
        match chats.provider_of(&request.chat).await {
            Provider::Claude => return Err(refused),
            Provider::Codex => {}
        }
    }
    if !chats.are_crews_known() {
        return Err(starting());
    }
    // It goes on through the crew alone, which runs it with its tools and its own checks.
    if chats.is_crews(&request.chat) {
        return Err(ApiError::Unsupported {
            what: "crew".to_owned(),
        });
    }
    let given = given_now(&commander.given);
    if !whose::knows_codex(&given) {
        gate::check_reader(&given, chats.provider_of(&request.chat).await)?;
    }
    let viewer = viewer_of(commander.phone, &commander.name, &capabilities, &given);
    let confirmed = request.confirm_dangerous;
    let granted = capabilities.clone();
    let mode_for: ModeFor = Box::new(move |last| resume_mode(last, &granted, confirmed));
    let take_up = PhoneTakeUp {
        chat: request.chat.clone(),
        key: request.key.clone(),
        text: defuse_mentions(&request.text),
        images: request.images.clone(),
    };
    let account = request.chat.instance;
    let taken = chats
        .resume(&viewer, take_up, mode_for)
        .await
        .map_err(|error| to_phone_of(&error, account))?;
    Ok(match taken {
        TakenUp::Started {
            chat,
            mode,
            last,
            sent,
        } => {
            let (sent, unsent) = split(sent.map_err(|error| to_phone_of(&error, account)));
            let (mode, previous_mode) = shown::mode_and_previous(mode, last);
            ChatResumed {
                chat,
                mode,
                previous_mode,
                is_joined: false,
                sent,
                unsent,
            }
        }
        TakenUp::Running { chat, mode } => {
            let asked = request.chat.clone();
            let command = PhoneCommand {
                command: request.into_command(asked),
                seen: None,
            };
            let (sent, unsent) = split(commander.carry_out(command).await);
            ChatResumed {
                chat,
                mode: mode.map_or(PermissionModeId::Unknown, shown::mode),
                previous_mode: None,
                is_joined: true,
                sent,
                unsent,
            }
        }
    })
}

fn split<T, E>(result: Result<T, E>) -> (Option<T>, Option<E>) {
    match result {
        Ok(value) => (Some(value), None),
        Err(error) => (None, Some(error)),
    }
}

/// The mode a phone's new conversation is checked in, and the one it is started with (`None`:
/// the account's own). Named or not, the mode it starts in is checked, and it starts in the one
/// checked: the account's default could change before it starts. A default this phone may not
/// use, or one not known to a phone without full access, gives way to the CLI's `default`.
pub(super) fn start_mode(
    asked: Option<PermissionModeId>,
    default: Option<PermissionModeId>,
    capabilities: &cm_remote::api::PhoneCapabilities,
) -> (PermissionModeId, Option<PermissionModeId>) {
    let may_use = |mode| cm_remote::api::check_start_mode(mode, capabilities).is_ok();
    match (asked, default) {
        (Some(mode), _) => (mode, Some(mode)),
        // Full access without a word from the phone stays the account's to give.
        (None, Some(PermissionModeId::Bypass)) if may_use(PermissionModeId::Bypass) => {
            (PermissionModeId::Bypass, None)
        }
        (None, Some(mode)) if may_use(mode) => (mode, Some(mode)),
        // Whatever the account's default is, full access covers it.
        (None, None) if capabilities.contains(PhoneCapability::FullAccess) => {
            (PermissionModeId::Bypass, None)
        }
        (None, _) => (PermissionModeId::Default, Some(PermissionModeId::Default)),
    }
}

/// The service's page of text, cut to a phone's.
pub(super) fn smaller_text(offset: u32, page: ItemTextPage) -> Result<ItemTextPage, ApiError> {
    let cut = limits::item_text_page(&page.text, 0)?;
    let next = match cut.next {
        Some(taken) => Some(offset.saturating_add(taken)),
        None => page.next,
    };
    Ok(ItemTextPage {
        text: cut.text,
        next,
    })
}

/// The service's piece of an image, cut to a phone's.
pub(super) fn smaller_chunk(
    offset: u32,
    chunk: ChatImageChunk,
) -> Result<ChatImageChunk, ApiError> {
    let bytes = STANDARD
        .decode(&chunk.data)
        .map_err(|_: base64::DecodeError| ApiError::Internal)?;
    let cut = limits::image_chunk(chunk.media_type, &bytes, 0)?;
    let next = match cut.next {
        Some(taken) => Some(offset.saturating_add(taken)),
        None => chunk.next,
    };
    Ok(ChatImageChunk {
        media_type: cut.media_type,
        data: cut.data,
        next,
    })
}

#[cfg(test)]
mod tests {
    use cm_remote::api::PhoneCapabilities;

    use super::*;

    #[test]
    fn a_new_conversation_falls_back_to_a_mode_the_phone_may_use() {
        use PermissionModeId::{AcceptEdits, Auto, Bypass, Default, Plan};
        use PhoneCapability::{Answer, FullAccess, Send, View};
        let sends = PhoneCapabilities::of(&[View, Send]);
        let answers = PhoneCapabilities::of(&[View, Send, Answer]);
        let full = PhoneCapabilities::of(&[View, Send, Answer, FullAccess]);
        assert_eq!(
            start_mode(Some(Plan), Some(Auto), &sends),
            (Plan, Some(Plan))
        );
        assert_eq!(start_mode(None, Some(Auto), &full), (Auto, Some(Auto)));
        assert_eq!(
            start_mode(None, Some(Auto), &answers),
            (Default, Some(Default)),
            "the computer's default needs full access"
        );
        assert_eq!(
            start_mode(None, Some(AcceptEdits), &answers),
            (AcceptEdits, Some(AcceptEdits))
        );
        assert_eq!(
            start_mode(None, Some(AcceptEdits), &sends),
            (Default, Some(Default))
        );
        assert_eq!(start_mode(None, Some(Bypass), &full), (Bypass, None));
        assert_eq!(
            start_mode(None, Some(Bypass), &sends),
            (Default, Some(Default))
        );
        assert_eq!(start_mode(None, None, &full), (Bypass, None));
        assert_eq!(start_mode(None, None, &sends), (Default, Some(Default)));
        assert_eq!(
            start_mode(Some(Auto), None, &sends),
            (Auto, Some(Auto)),
            "a mode the phone named is checked as it is, and refused there"
        );
    }

    #[test]
    fn pages_are_cut_to_what_a_phone_takes() {
        let text = "a".repeat(limits::ITEM_TEXT_PAGE_BYTES + 10);
        let page = smaller_text(
            100,
            ItemTextPage {
                text: text.clone(),
                next: Some(9_000_000),
            },
        )
        .unwrap();
        assert_eq!(page.text.len(), limits::ITEM_TEXT_PAGE_BYTES);
        assert_eq!(
            page.next,
            Some(100 + u32::try_from(limits::ITEM_TEXT_PAGE_BYTES).unwrap())
        );
        let whole = smaller_text(
            0,
            ItemTextPage {
                text: "short".to_owned(),
                next: Some(5),
            },
        )
        .unwrap();
        assert_eq!(whole.next, Some(5));

        let bytes = vec![7u8; limits::IMAGE_CHUNK_BYTES + 1];
        let chunk = smaller_chunk(
            0,
            ChatImageChunk {
                media_type: cm_chat_proto::ImageType::Png,
                data: STANDARD.encode(&bytes),
                next: None,
            },
        )
        .unwrap();
        assert_eq!(
            chunk.next,
            Some(u32::try_from(limits::IMAGE_CHUNK_BYTES).unwrap())
        );
    }
}
