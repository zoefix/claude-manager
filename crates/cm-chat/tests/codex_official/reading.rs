//! What a reader asks of the server, and the pages that come of it.

use cm_chat::codex::past::{Past, PastPage};
use cm_chat_proto::ChatItem;

use super::Server;

pub fn page(
    past: &mut Past,
    server: &mut Server,
    place: Option<&str>,
    limit: Option<u32>,
) -> PastPage {
    look(past, server, place, limit).expect("the place")
}

pub fn look(
    past: &mut Past,
    server: &mut Server,
    place: Option<&str>,
    limit: Option<u32>,
) -> Option<PastPage> {
    let asked = past.page(place, limit, &mut |method, params| {
        server.answer(method, params)
    });
    asked.expect("an answer")
}

/// The whole text of `item`, put together from its pages.
pub fn text(
    past: &mut Past,
    server: &mut Server,
    item: &str,
    near: Option<&str>,
) -> Option<String> {
    let mut whole = String::new();
    let mut offset = 0;
    loop {
        let ask = &mut |method: &str, params| server.answer(method, params);
        let page = past.text(item, near, offset, ask).expect("an answer")?;
        whole.push_str(&page.text);
        match page.next {
            Some(next) => offset = next,
            None => return Some(whole),
        }
    }
}

/// `items`, one after the other as one page.
pub fn numbered(mut items: Vec<ChatItem>) -> Vec<ChatItem> {
    for (item, order) in items.iter_mut().zip(0..) {
        item.order = order;
    }
    items
}

pub fn ids(items: &[ChatItem]) -> Vec<&str> {
    items.iter().map(|item| item.id.as_str()).collect()
}
