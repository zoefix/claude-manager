//! `chat.branch` (`remote.md`, 第二期契約): a new conversation from a copy of one, as the
//! computer's app makes one, run for the phone in the mode `chat.resume` would choose. Sent
//! again with its key, it gets the first answer back and nothing is done a second time.

use std::sync::Arc;

use cm_chat_proto::limits::{cut_chars, encoded_len};
use cm_remote::api::{
    ApiError, ApiResponse, BranchChat, BranchDraft, BranchKind, ChatBranched, Method, limits,
    resume_mode,
};

use super::acts::open_or_phone;
use super::chats::{BranchWay, BranchedDraft, ModeFor, PhoneBranch};
use super::deferred::{audited, starting};
use super::gate::{self, Action};
use super::session::{Session, allowed_now, given_now};
use super::shown;
use super::whose::knows_codex;
use super::work::Job;
use crate::remote::service::Answer;

/// Room in one answer for what goes around the draft.
const AROUND: usize = 4096;

fn way(kind: BranchKind) -> BranchWay {
    match kind {
        BranchKind::Rewind => BranchWay::Rewind,
        BranchKind::Fork => BranchWay::Fork,
        BranchKind::Duplicate => BranchWay::Duplicate,
    }
}

/// The draft as one answer holds it: previews go from the last picture first, then the words
/// are cut.
fn fitted(answer: &mut ChatBranched) {
    let fits = |answer: &ChatBranched| {
        encoded_len(answer).is_ok_and(|len| len + AROUND <= limits::MAX_BODY_BYTES)
    };
    while !fits(answer) {
        let Some(draft) = answer.draft.as_mut() else {
            return;
        };
        if let Some(image) = draft
            .images
            .iter_mut()
            .rev()
            .find(|image| image.thumbnail.is_some())
        {
            image.thumbnail = None;
            continue;
        }
        let keep = draft.text.chars().count() / 2;
        if keep == 0 {
            return;
        }
        draft.text = cut_chars(&draft.text, keep).to_owned();
        draft.is_cut = true;
    }
}

fn draft_of(draft: BranchedDraft) -> BranchDraft {
    BranchDraft {
        text: draft.text,
        is_cut: false,
        images: draft.images,
    }
}

impl Session {
    pub(super) fn serve_branch(&mut self, branch: BranchChat) -> Result<ApiResponse, ApiError> {
        let chats = Arc::clone(&self.shared.chats);
        let shared = Arc::clone(&self.shared);
        let (allowed, given) = (Arc::clone(&self.allowed), Arc::clone(&self.given));
        let (keep, phone) = (self.keep.clone(), self.phone);
        let key = (
            phone,
            branch.chat.session.to_ascii_lowercase(),
            branch.key.clone(),
        );
        let work = async move {
            let chat = branch.chat.clone();
            let done = async {
                let capabilities = allowed_now(&allowed);
                gate::still_allowed(&capabilities, Method::BranchChat)?;
                if !chats.are_crews_known() {
                    return Err(starting());
                }
                // A conversation of 協作's goes on through the crew alone.
                if chats.is_crews(&chat) {
                    return Err(ApiError::Unsupported {
                        what: "crew".to_owned(),
                    });
                }
                // A phone whose words may not go there could say nothing in what it went on to.
                let given = given_now(&given);
                if !knows_codex(&given) {
                    gate::check_reader(&given, chats.provider_of(&chat).await)?;
                }
                let confirmed = branch.confirm_dangerous;
                let mode_for: ModeFor =
                    Box::new(move |last| resume_mode(last, &capabilities, confirmed));
                let request = PhoneBranch {
                    chat: chat.clone(),
                    way: way(branch.kind),
                    from: branch.from,
                };
                let branched = chats
                    .branch(request, mode_for)
                    .await
                    .map_err(|error| open_or_phone(&error, chat.instance))?;
                let (mode, previous_mode) = shown::mode_and_previous(branched.mode, branched.last);
                let mut answer = ChatBranched {
                    chat: branched.chat,
                    mode,
                    previous_mode,
                    draft: branched.draft.map(draft_of),
                };
                fitted(&mut answer);
                Ok(answer)
            }
            .await;
            let account = Some(chat.instance);
            audited(
                &keep,
                phone,
                Action::Branch,
                account,
                Some(chat.session),
                done,
            )
            .await
        };
        self.later(Job::Free(Box::pin(async move {
            let branched = shared.answers.branched.answer(key, work).await?;
            Ok(Answer::ready(ApiResponse::BranchChat(branched)))
        })))
    }
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::{ChatImage, ChatRef, ImageType, InstanceId, PermissionModeId};

    use super::*;

    #[test]
    fn a_draft_too_large_for_an_answer_loses_previews_then_words() {
        let image = |n: u8| ChatImage {
            id: format!("img-{n}"),
            media_type: ImageType::Png,
            bytes: 10,
            thumbnail: Some("A".repeat(40_000)),
        };
        let mut answer = ChatBranched {
            chat: ChatRef {
                instance: InstanceId::from(uuid::Uuid::nil()),
                session: "33333333-2222-4333-8444-555555555555".to_owned(),
            },
            mode: PermissionModeId::Default,
            previous_mode: None,
            draft: Some(BranchDraft {
                text: "字".repeat(60_000),
                is_cut: false,
                images: (0..4).map(image).collect(),
            }),
        };
        fitted(&mut answer);
        assert!(encoded_len(&answer).unwrap() + AROUND <= limits::MAX_BODY_BYTES);
        let draft = answer.draft.unwrap();
        assert_eq!(draft.images.len(), 4, "every picture stays");
        assert!(
            draft.images[0].thumbnail.is_some(),
            "the first preview stays"
        );
        assert!(draft.images[3].thumbnail.is_none(), "the last goes first");
        assert!(!draft.is_cut, "{}", draft.text.len());

        let mut long = ChatBranched {
            draft: Some(BranchDraft {
                text: "字".repeat(200_000),
                is_cut: false,
                images: vec![image(1)],
            }),
            ..answer_without_draft()
        };
        fitted(&mut long);
        let draft = long.draft.unwrap();
        assert!(draft.is_cut && draft.images[0].thumbnail.is_none());
        assert!(draft.text.starts_with('字'));
    }

    fn answer_without_draft() -> ChatBranched {
        ChatBranched {
            chat: ChatRef {
                instance: InstanceId::from(uuid::Uuid::nil()),
                session: "33333333-2222-4333-8444-555555555555".to_owned(),
            },
            mode: PermissionModeId::Plan,
            previous_mode: None,
            draft: None,
        }
    }
}
