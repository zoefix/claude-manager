//! What a phone its session gave `fullItems` reads beyond a conversation's stream
//! (`remote.md`, 第二期契約): a tool call whole (`chat.toolDetail`), a picture a tool gave back
//! (`chat.image` with a `tool:` id), and a background task's whole output (`chat.taskOutput`).
//! Each is read where the computer holds it, a page at a time within the contract's bounds.
//!
//! Left out whatever was given: a call of 駕駛員's tools, which says what it came to in its line,
//! and a member's request to have a command approved, whose command stays at the computer.

use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cm_chat_proto::desktop::{DesktopTaskKind, DesktopTaskState};
use cm_chat_proto::limits::{cut_bytes, encoded_len};
use cm_chat_proto::{
    ChatImageQuery, ChatItem, CrewCall, ItemBody, ItemTextQuery, ToolCall, ToolDetail,
};
use cm_remote::api::limits::{
    MAX_BODY_BYTES, TASK_OUTPUT_PAGE_BYTES, TOOL_DETAIL_PAGE_BYTES, image_chunk,
};
use cm_remote::api::{
    ApiError, ApiResponse, Method, Missing, TaskOutputPage, TaskOutputQuery, ToolDetailPage,
    ToolDetailQuery, parse_tool_image_id, tool_image_id,
};

use super::chats::{Chats, PhoneViewer};
use super::errors::to_phone_of_a_read;
use super::gate;
use super::session::{Allowed, allowed_now};
use super::work::Job;
use crate::crew::ASK_CALL;
use crate::remote::service::Answer;

/// Room in one answer for what goes around a page's text.
const AROUND: usize = 1024;
/// Output a page keeps before what the call was given goes too.
const MIN_OUTPUT_BYTES: usize = 1024;

fn no_item() -> ApiError {
    ApiError::NotFound {
        what: Missing::Item,
    }
}

fn no_image() -> ApiError {
    ApiError::NotFound {
        what: Missing::Image,
    }
}

fn no_task() -> ApiError {
    ApiError::NotFound {
        what: Missing::Task,
    }
}

fn fits<T: serde::Serialize>(value: &T) -> bool {
    encoded_len(value).is_ok_and(|len| len + AROUND <= MAX_BODY_BYTES)
}

/// A tool call a phone may read whole: none of 駕駛員's, nor a member's request to have a command
/// approved.
fn readable_call(item: ChatItem) -> Option<ToolCall> {
    let ItemBody::Tool(call) = item.body else {
        return None;
    };
    (call.name != ASK_CALL && CrewCall::of(&call).is_none()).then_some(*call)
}

/// The piece of `text` from byte `offset`, at most `max` bytes; `invalid{offset}` for one that
/// is past its end or not on a character's boundary.
fn piece_from(text: &str, offset: u32, max: usize) -> Result<&str, ApiError> {
    let start = usize::try_from(offset).unwrap_or(usize::MAX);
    let rest = text.get(start..).ok_or_else(|| ApiError::Invalid {
        field: "offset".to_owned(),
    })?;
    Ok(cut_bytes(rest, max))
}

fn next_of(offset: u32, taken: usize, is_more: bool) -> Option<u32> {
    is_more.then(|| offset.saturating_add(u32::try_from(taken).unwrap_or(u32::MAX)))
}

/// `chat.toolDetail`: memory's item, else the record's; the output whole, through the service's
/// own pages when the item holds only its start and end.
pub(super) fn tool_detail(
    chats: Arc<dyn Chats>,
    viewer: PhoneViewer,
    allowed: Allowed,
    query: ToolDetailQuery,
) -> Job {
    Job::Free(Box::pin(async move {
        gate::still_allowed(&allowed_now(&allowed), Method::ToolDetail)?;
        let held = chats.whole_item(&query.chat, &query.item).await;
        let call = held.and_then(readable_call).ok_or_else(no_item)?;
        let page = detail_page(&chats, &viewer, &query, call).await?;
        Ok(Answer::ready(ApiResponse::ToolDetail(page)))
    }))
}

async fn detail_page(
    chats: &Arc<dyn Chats>,
    viewer: &PhoneViewer,
    query: &ToolDetailQuery,
    call: ToolCall,
) -> Result<ToolDetailPage, ApiError> {
    let own = call.output.clone().unwrap_or_default();
    let (output, output_total, is_more) = match call.output_total {
        // The item holds only the output's start and end: the service has the rest.
        Some(total) => {
            let asked = ItemTextQuery {
                chat: query.chat.clone(),
                item: query.item.clone(),
                offset: query.offset,
            };
            match chats.item_text(viewer, asked).await {
                Ok(page) => {
                    let piece = cut_bytes(&page.text, TOOL_DETAIL_PAGE_BYTES).to_owned();
                    let is_more = piece.len() < page.text.len() || page.next.is_some();
                    (piece, total, is_more)
                }
                // Nothing more can be read of it now: what the item holds stands in.
                Err(_) if query.offset == 0 => {
                    let piece = piece_from(&own, 0, TOOL_DETAIL_PAGE_BYTES)?.to_owned();
                    let is_more = piece.len() < own.len();
                    let total = u32::try_from(own.len()).unwrap_or(u32::MAX);
                    (piece, total, is_more)
                }
                Err(error) => return Err(to_phone_of_a_read(&error, query.chat.instance)),
            }
        }
        None => {
            let piece = piece_from(&own, query.offset, TOOL_DETAIL_PAGE_BYTES)?.to_owned();
            let is_more =
                usize::try_from(query.offset).is_ok_and(|start| start + piece.len() < own.len());
            let total = u32::try_from(own.len()).unwrap_or(u32::MAX);
            (piece, total, is_more)
        }
    };
    let mut page = ToolDetailPage {
        input: None,
        detail: None,
        is_detail_cut: false,
        images: Vec::new(),
        next: next_of(query.offset, output.len(), is_more),
        output,
        output_total,
    };
    if query.offset == 0 {
        page.input = call.input;
        let (detail, images) = without_pictures(call.detail, &query.item);
        page.detail = detail;
        page.images = images;
    }
    fit_detail(&mut page, query.offset);
    Ok(page)
}

/// A call's typed detail with no picture's bytes in it, and the ids `chat.image` reads them by.
fn without_pictures(detail: Option<ToolDetail>, item: &str) -> (Option<ToolDetail>, Vec<String>) {
    match detail {
        Some(ToolDetail::Image {
            media_type,
            data,
            bytes,
        }) => {
            let images = data
                .and_then(|_| tool_image_id(item, 0))
                .into_iter()
                .collect();
            let detail = ToolDetail::Image {
                media_type,
                data: None,
                bytes,
            };
            (Some(detail), images)
        }
        detail => (detail, Vec::new()),
    }
}

/// Within one answer: the typed detail goes first, then the output's piece shrinks. What the
/// call was given is bounded far below an answer; only past that would it go too.
fn fit_detail(page: &mut ToolDetailPage, offset: u32) {
    if fits(page) {
        return;
    }
    if page.detail.take().is_some() {
        page.is_detail_cut = true;
    }
    let halve = |page: &mut ToolDetailPage| {
        let kept = cut_bytes(&page.output, page.output.len() / 2).len();
        page.output.truncate(kept);
        page.next = next_of(offset, kept, true);
    };
    while !fits(page) && page.output.len() > MIN_OUTPUT_BYTES {
        halve(page);
    }
    if !fits(page) {
        page.input = None;
    }
    while !fits(page) && !page.output.is_empty() {
        halve(page);
    }
}

/// `chat.image` of a picture a tool call gave back, when `query` names one: memory's item, else
/// the record's, its bytes as the call gave them.
pub(super) fn tool_image(chats: &Arc<dyn Chats>, query: &ChatImageQuery) -> Option<Job> {
    let (item, index) = parse_tool_image_id(&query.image)?;
    let item = item.to_owned();
    let chats = Arc::clone(chats);
    let query = query.clone();
    Some(Job::Free(Box::pin(async move {
        let held = chats.whole_item(&query.chat, &item).await;
        let call = held.and_then(readable_call).ok_or_else(no_image)?;
        let Some(ToolDetail::Image {
            media_type,
            data: Some(data),
            ..
        }) = call.detail.filter(|_| index == 0)
        else {
            return Err(no_image());
        };
        let bytes = STANDARD.decode(data.as_bytes()).map_err(|_| no_image())?;
        let chunk = image_chunk(media_type, &bytes, query.offset)?;
        Ok(Answer::ready(ApiResponse::ChatImage(chunk)))
    })))
}

/// `chat.taskOutput`: what the panel holds of the task's result; for a background command that
/// still runs, what it has written lately, read again from the account's Linux.
pub(super) fn task_output(chats: Arc<dyn Chats>, allowed: Allowed, query: TaskOutputQuery) -> Job {
    Job::Free(Box::pin(async move {
        gate::still_allowed(&allowed_now(&allowed), Method::TaskOutput)?;
        let desktop = chats.desktop(&query.chat).await.ok_or_else(no_task)?;
        let task = desktop
            .tasks
            .into_iter()
            .find(|task| task.id == query.task)
            .ok_or_else(no_task)?;
        let is_running = task.state == DesktopTaskState::Running;
        let tail = match (&task.cli_id, task.kind) {
            (Some(cli), DesktopTaskKind::Shell) if is_running && query.offset == 0 => {
                chats.task_tail(&query.chat, cli).await
            }
            _ => None,
        };
        let (text, total) = match tail {
            Some(tail) => {
                let total = u32::try_from(tail.len()).unwrap_or(u32::MAX);
                (tail, total)
            }
            None => {
                let held = u32::try_from(task.result.len()).unwrap_or(u32::MAX);
                (task.result, task.result_total.unwrap_or(held).max(held))
            }
        };
        let page = output_page(&text, query.offset, total, is_running)?;
        Ok(Answer::ready(ApiResponse::TaskOutput(page)))
    }))
}

fn output_page(
    text: &str,
    offset: u32,
    total: u32,
    is_running: bool,
) -> Result<TaskOutputPage, ApiError> {
    let mut room = TASK_OUTPUT_PAGE_BYTES;
    loop {
        let piece = piece_from(text, offset, room)?;
        let is_more = usize::try_from(offset).is_ok_and(|start| start + piece.len() < text.len());
        let page = TaskOutputPage {
            output: piece.to_owned(),
            total,
            is_running,
            next: next_of(offset, piece.len(), is_more),
        };
        // Escapes can make JSON up to six times the text.
        if fits(&page) || room <= 4 {
            return Ok(page);
        }
        room /= 2;
    }
}

#[cfg(test)]
#[path = "detail_tests.rs"]
mod tests;
