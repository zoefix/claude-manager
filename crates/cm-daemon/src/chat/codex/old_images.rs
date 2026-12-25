//! The images of a conversation's past, which the daemon holds no longer: a relay reads them out
//! of Codex's own record of it (`guest/codex/pictures.py`), the conversation's while it is open,
//! else the account's. One comes whole, though viewers ask for it piece by piece, so the last few
//! stay here a little while.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_chat::codex::recorded_picture;
use cm_chat::wire::{BridgeMessage, HistoryMessage};
use cm_proto::ApiError;
use cm_proto::chat::{ChatRef, ImageType};
use cm_proto::chat_desktop::ChatQuestion;
use tokio::time::Instant;

use crate::chat::archive::model_id;
use crate::chat::ask::put_each;
use crate::chat::images::sniff;
use crate::chat::service::Live;
use crate::codex::{CodexAccounts, PictureOf, Pieces};

const MAX_KEPT_BYTES: usize = 32 * 1024 * 1024;
pub(super) const KEPT_FOR: Duration = Duration::from_secs(5 * 60);

pub(crate) type OldImage = (ImageType, Arc<Vec<u8>>);

struct Kept {
    chat: ChatRef,
    id: String,
    image: OldImage,
    at: Instant,
}

/// The last few read, the oldest first.
#[derive(Default)]
pub(crate) struct OldImages {
    kept: Arc<Mutex<Vec<Kept>>>,
}

/// Those kept, but for the ones read a while ago.
fn current(kept: &Mutex<Vec<Kept>>) -> MutexGuard<'_, Vec<Kept>> {
    let mut kept = kept.lock().unwrap_or_else(PoisonError::into_inner);
    kept.retain(|one| one.at.elapsed() < KEPT_FOR);
    kept
}

impl OldImages {
    /// Image `id` of a message in `live`'s past.
    pub(crate) async fn read(&self, live: &Live, id: &str) -> Result<OldImage, ApiError> {
        let chat = live.chat();
        if let Some(image) = self.kept(&chat, id) {
            return Ok(image);
        }
        let image = image_of(from_its_relay(live, picture_of(&chat, id)?).await?)?;
        self.keep(chat, id, image.clone());
        Ok(image)
    }

    /// The same of `chat`, whose own relay does not run: its account's is asked.
    pub(crate) async fn read_closed(
        &self,
        codex: &dyn CodexAccounts,
        chat: ChatRef,
        id: &str,
    ) -> Result<OldImage, ApiError> {
        if let Some(image) = self.kept(&chat, id) {
            return Ok(image);
        }
        let read = codex.picture(model_id(chat.instance), picture_of(&chat, id)?);
        let image = image_of(read.await?)?;
        self.keep(chat, id, image.clone());
        Ok(image)
    }

    fn kept(&self, chat: &ChatRef, id: &str) -> Option<OldImage> {
        let kept = current(&self.kept);
        let same = kept.iter().find(|one| one.id == id && one.chat == *chat);
        same.map(|one| one.image.clone())
    }

    fn keep(&self, chat: ChatRef, id: &str, image: OldImage) {
        let mut kept = current(&self.kept);
        kept.push(Kept {
            chat,
            id: id.to_owned(),
            image,
            at: Instant::now(),
        });
        while kept.iter().map(|one| one.image.1.len()).sum::<usize>() > MAX_KEPT_BYTES {
            kept.remove(0);
        }
        // Gone in time, asked for again or not.
        let held = Arc::downgrade(&self.kept);
        tokio::spawn(async move {
            tokio::time::sleep(KEPT_FOR).await;
            if let Some(held) = held.upgrade() {
                drop(current(&held));
            }
        });
    }
}

fn no_image() -> ApiError {
    ApiError::not_found("item", "?")
}

/// Where Codex's record of `chat` has image `id`.
fn picture_of(chat: &ChatRef, id: &str) -> Result<PictureOf, ApiError> {
    let (reference, index) = recorded_picture(id).ok_or_else(no_image)?;
    Ok(PictureOf {
        thread: chat.session.clone(),
        reference: reference.to_owned(),
        index,
    })
}

/// Asks the relay for it, within the time and the turns a conversation's questions have.
async fn from_its_relay(live: &Live, picture: PictureOf) -> Result<Option<String>, ApiError> {
    let question = ChatQuestion::ReadImage {
        id: picture.thread,
        reference: picture.reference,
        index: picture.index,
    };
    let (mut pieces, mut count) = (Pieces::default(), None);
    put_each(&live.asks, live.runner.as_ref(), question, |line| {
        let may_be_one = match line {
            BridgeMessage::History(HistoryMessage::HistoryImageChunk { data, .. }) => {
                pieces.add(&data)
            }
            BridgeMessage::History(HistoryMessage::HistoryImageEnd { chunks, .. }) => {
                count = Some(chunks);
                true
            }
            _ => true,
        };
        may_be_one.then_some(()).ok_or_else(no_image)
    })
    .await?;
    Ok(count.and_then(|count| pieces.whole(count)))
}

/// What a relay read, in base64.
fn image_of(data: Option<String>) -> Result<OldImage, ApiError> {
    let bytes = data.and_then(|data| STANDARD.decode(data).ok());
    let bytes = bytes.ok_or_else(no_image)?;
    let media_type = sniff(&bytes).ok_or_else(no_image)?;
    Ok((media_type, Arc::new(bytes)))
}
