//! The work behind what a phone reads of a conversation: opening it, paging back, a whole text,
//! a piece of an image, and saying it saw it. What comes back goes through [`super::shown`] on
//! its way out, and a whole text or an image a phone may not read never reaches the service. A
//! picture a tool gave back ([`super::detail`]) is read only by a phone shown tool calls whole.

use std::sync::Arc;

use cm_chat_proto::{
    ChatImageQuery, ChatItemsQuery, ChatOpened, ItemTextPage, ItemTextQuery, MarkChatSeen, OpenChat,
};
use cm_remote::api::{ApiError, ApiResponse, Done, Missing, limits};

use super::chats::{Chats, PhoneViewer};
use super::deferred::{smaller_chunk, smaller_text};
use super::errors::{to_phone, to_phone_of_a_read};
use super::shown::attachment_note::without_attachment_note;
use super::shown::{self, ShownFeed, Sight, Streaming};
use super::work::Job;
use crate::crew::without_command;
use crate::remote::service::Answer;

/// `chat.open`. What its notifications showed stays recorded: a phone looks at the card before
/// it answers from a notification, and the answer is still held to what that one showed.
pub(super) fn open(chats: Arc<dyn Chats>, viewer: PhoneViewer, request: OpenChat) -> Job {
    Job::Free(Box::pin(async move {
        let chat = request.chat.clone();
        let asked_epoch = request.epoch.clone().unwrap_or_default();
        let (opened, feed) = chats
            .open(&viewer, request)
            .await
            .map_err(|error| to_phone_of_a_read(&error, chat.instance))?;
        let mut streaming = Streaming::of(chats.is_crews(&chat), Sight::of(&viewer));
        let opened = streaming.opened(opened);
        let epoch = match &opened {
            ChatOpened::Snapshot(snapshot) => snapshot.epoch.clone(),
            ChatOpened::Events { .. } | ChatOpened::Unknown => asked_epoch,
        };
        Ok(Answer::Opened {
            chat,
            epoch,
            opened,
            feed: Box::new(ShownFeed::new(feed, streaming)),
        })
    }))
}

pub(super) fn items(chats: Arc<dyn Chats>, viewer: PhoneViewer, query: ChatItemsQuery) -> Job {
    Job::Free(Box::pin(async move {
        let is_crews = chats.is_crews(&query.chat);
        let account = query.chat.instance;
        let page = chats
            .items(&viewer, query)
            .await
            .map_err(|error| to_phone_of_a_read(&error, account))?;
        let page = shown::page(page, is_crews, Sight::of(&viewer));
        Ok(Answer::ready(ApiResponse::ChatItems(page)))
    }))
}

/// Only what [`shown::may_read_text`] lets a phone read whole reaches the service.
pub(super) fn item_text(chats: Arc<dyn Chats>, viewer: PhoneViewer, query: ItemTextQuery) -> Job {
    Job::Free(Box::pin(async move {
        let held = chats.item(&query.chat, &query.item).await;
        if !shown::may_read_text(held.as_ref(), &query.item, Sight::of(&viewer)) {
            return Err(ApiError::NotFound {
                what: Missing::Item,
            });
        }
        let page = if shown::is_persons(held.as_ref(), &query.item) {
            persons_text(&chats, &viewer, query).await?
        } else {
            let (offset, account) = (query.offset, query.chat.instance);
            let page = chats
                .item_text(&viewer, query)
                .await
                .map_err(|error| to_phone_of_a_read(&error, account))?;
            smaller_text(offset, page)?
        };
        Ok(Answer::ready(ApiResponse::ItemText(page)))
    }))
}

/// A page of a person's message as a phone is shown it. The attachment note may lie across the
/// service's pages: the whole is read, and offsets are into what the phone is shown of it.
async fn persons_text(
    chats: &Arc<dyn Chats>,
    viewer: &PhoneViewer,
    query: ItemTextQuery,
) -> Result<ItemTextPage, ApiError> {
    let mut whole = String::new();
    let mut offset = 0;
    loop {
        let asked = ItemTextQuery {
            offset,
            ..query.clone()
        };
        let page = chats
            .item_text(viewer, asked)
            .await
            .map_err(|error| to_phone_of_a_read(&error, query.chat.instance))?;
        whole.push_str(&page.text);
        match page.next {
            Some(next) if next > offset => offset = next,
            _ => break,
        }
    }
    let shown = without_attachment_note(&whole, false);
    let cut = without_command(&shown);
    limits::item_text_page(cut.as_deref().unwrap_or(&shown), query.offset)
}

/// Only an id that can name nothing but a person's image reaches the service; one of a picture a
/// tool gave back is read here, for a phone shown tool calls whole.
pub(super) fn image(
    chats: Arc<dyn Chats>,
    viewer: &PhoneViewer,
    query: ChatImageQuery,
) -> Result<Job, ApiError> {
    if Sight::of(viewer) == Sight::Full
        && let Some(job) = super::detail::tool_image(&chats, &query)
    {
        return Ok(job);
    }
    if !shown::may_read_image(&query.image) {
        return Err(ApiError::NotFound {
            what: Missing::Image,
        });
    }
    Ok(Job::Free(Box::pin(async move {
        let (offset, account) = (query.offset, query.chat.instance);
        let chunk = chats
            .image(query)
            .await
            .map_err(|error| to_phone_of_a_read(&error, account))?;
        Ok(Answer::ready(ApiResponse::ChatImage(smaller_chunk(
            offset, chunk,
        )?)))
    })))
}

/// `chat.seen`: the service tells every viewer, and the notifications follow.
pub(super) fn seen(chats: Arc<dyn Chats>, request: MarkChatSeen) -> Job {
    Job::Free(Box::pin(async move {
        chats
            .seen(&request.chat)
            .await
            .map_err(|error| to_phone(&error))?;
        Ok(Answer::ready(ApiResponse::MarkSeen(Done {})))
    }))
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::{ChatItem, ItemBody, Timestamp};
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::remote::secrets::PhoneId;
    use crate::remote::testing::chats::{FakeChats, chat};

    #[tokio::test]
    async fn a_whole_text_comes_without_the_command_asked_for() {
        let told = "[Claude Manager approval] The person approved the command you asked about.";
        let notice = format!("{told} Run it once:\ngit push");
        let chats = Arc::new(FakeChats::default());
        chats.hold(vec![ChatItem {
            id: "u-1".to_owned(),
            order: 1,
            at: Timestamp::UNIX_EPOCH,
            fallback: None,
            body: ItemBody::User {
                text: String::new(),
                text_total: None,
                images: Vec::new(),
                from_queue: false,
                is_automatic: true,
                is_report: false,
                reference: None,
            },
        }]);
        chats.hold_text("u-1", notice);
        let viewer = PhoneViewer {
            phone: PhoneId::from_bytes([1; 16]),
            name: "phone".to_owned(),
            capabilities: Vec::new(),
        };
        let query = ItemTextQuery {
            chat: chat(),
            item: "u-1".to_owned(),
            offset: 0,
        };
        let Job::Free(job) = item_text(chats, viewer, query) else {
            panic!("it runs beside the others");
        };
        let Ok(Answer::Ready(response)) = job.await else {
            panic!("a text");
        };
        let ApiResponse::ItemText(page) = *response else {
            panic!("a page of the text");
        };
        assert_eq!(page.text, told);
    }
}
