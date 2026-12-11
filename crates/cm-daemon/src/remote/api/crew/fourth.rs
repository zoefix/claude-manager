//! The board on a phone (`crew4`, `docs/crew-board.md`): a page of a goal's board, a thread, and
//! what the person does on it, through the same calls as the app's (`crew::handlers`). Only a
//! session given `crew4` reads or does any of it; the dispatcher refused the rest already, and
//! it is checked again here, as `computer.get` may have changed since.

use cm_proto as local;
use cm_remote::api::{
    ApiError, ApiRequest, ApiResponse, CrewBoard, CrewBoardQuery, CrewThread, PostCrewBoard,
    SettleCrewThread,
};

use super::errors::to_phone;
use super::fit;
use super::said::said;
use crate::crew::threads::Settler;
use crate::remote::crew::view::{View, words};

/// The answer to a read of the board; `None` for any other request.
pub(super) async fn answer(
    view: &View,
    request: ApiRequest,
) -> Option<Result<ApiResponse, ApiError>> {
    Some(match request {
        ApiRequest::CrewBoard(query) => board(view, query).await.map(ApiResponse::CrewBoard),
        ApiRequest::CrewThread(get) => thread(view, &get.thread).await.map(ApiResponse::CrewThread),
        _ => return None,
    })
}

/// What the person does on the board; `None` for any other request.
pub(super) async fn carry_out(
    view: &View,
    request: ApiRequest,
) -> Option<Result<ApiResponse, ApiError>> {
    Some(match request {
        ApiRequest::PostCrewBoard(post) => {
            post_on(view, post).await.map(ApiResponse::PostCrewBoard)
        }
        ApiRequest::SettleCrewThread(settle) => settle_thread(view, settle)
            .await
            .map(ApiResponse::SettleCrewThread),
        ApiRequest::WakeCrewThread(wake) => wake_task(view, &wake.thread)
            .await
            .map(ApiResponse::WakeCrewThread),
        _ => return None,
    })
}

fn given_crew4(view: &View) -> Result<(), ApiError> {
    if view.crew4 {
        Ok(())
    } else {
        Err(ApiError::Unsupported {
            what: "crew4".to_owned(),
        })
    }
}

fn invalid(field: &str) -> ApiError {
    ApiError::Invalid {
        field: field.to_owned(),
    }
}

async fn board(view: &View, query: CrewBoardQuery) -> Result<CrewBoard, ApiError> {
    given_crew4(view)?;
    let CrewBoardQuery {
        goal,
        filter,
        after,
    } = query;
    let filter = filter.unwrap_or_default();
    let kind = match filter.kind {
        Some(kind) => Some(words::post_kind_from(kind).ok_or_else(|| invalid("filter"))?),
        None => None,
    };
    let filter = local::CrewBoardFilter {
        kind,
        member: filter.member,
    };
    let page = view
        .crew
        .board_page(&goal, filter, after.as_deref())
        .await
        .map_err(|error| to_phone(&error))?;
    let posts = page
        .threads
        .iter()
        .flat_map(|thread| &thread.posts)
        .chain(&page.decisions);
    let titles = view.titles(posts).await;
    Ok(fit_page(view.board(&page, &titles)))
}

/// What the person opens: what was on its way to them in it is read.
async fn thread(view: &View, thread: &str) -> Result<CrewThread, ApiError> {
    given_crew4(view)?;
    let thread = view
        .crew
        .board_thread(thread)
        .await
        .map_err(|error| to_phone(&error))?;
    Ok(shown_thread(view, &thread).await)
}

async fn post_on(view: &View, post: PostCrewBoard) -> Result<CrewThread, ApiError> {
    given_crew4(view)?;
    let PostCrewBoard {
        key: _,
        goal,
        thread,
        kind,
        to,
        is_to_lead,
        is_to_all,
        paths,
        text,
    } = post;
    let kind = words::post_kind_from(kind).ok_or_else(|| invalid("kind"))?;
    let posted = view
        .crew
        .person_board_post(local::PostCrewBoard {
            goal,
            thread,
            kind,
            to,
            is_to_lead,
            is_to_all,
            paths,
            text: said("text", &text)?,
        })
        .await
        .map_err(|error| to_phone(&error))?;
    Ok(shown_thread(view, &posted).await)
}

async fn settle_thread(view: &View, settle: SettleCrewThread) -> Result<CrewThread, ApiError> {
    given_crew4(view)?;
    let SettleCrewThread { thread, to, text } = settle;
    let to = words::settle_from(to).ok_or_else(|| invalid("to"))?;
    let text = text.map(|text| said("text", &text)).transpose()?;
    let settled = view
        .crew
        .board_settle(None, &thread, to, text, Settler::Person)
        .await
        .map_err(|error| to_phone(&error))?;
    Ok(shown_thread(view, &settled).await)
}

async fn wake_task(view: &View, thread: &str) -> Result<CrewThread, ApiError> {
    given_crew4(view)?;
    let woken = view
        .crew
        .board_wake(thread)
        .await
        .map_err(|error| to_phone(&error))?;
    Ok(shown_thread(view, &woken).await)
}

/// A thread as one answer holds it.
pub(super) async fn shown_thread(view: &View, thread: &local::CrewThread) -> CrewThread {
    let titles = view.titles(&thread.posts).await;
    fit_thread(view.thread(thread, &titles))
}

/// The oldest posts after the first go until it fits; `more` counts them.
pub(super) fn fit_thread(mut thread: CrewThread) -> CrewThread {
    let mut left_out: u32 = 0;
    while !fit::fits_body(&thread) && thread.posts.len() > 1 {
        thread.posts.remove(1);
        left_out = left_out.saturating_add(1);
    }
    if left_out > 0 {
        thread.more = Some(thread.more.unwrap_or(0).saturating_add(left_out));
    }
    thread
}

/// The last threads go until the page fits, then the oldest decisions; `next` then starts
/// after the last thread kept.
fn fit_page(mut page: CrewBoard) -> CrewBoard {
    let mut is_cut = false;
    while !fit::fits_page(&page) && page.threads.len() > 1 {
        page.threads.pop();
        is_cut = true;
    }
    while !fit::fits_page(&page) && !page.decisions.is_empty() {
        page.decisions.pop();
    }
    if is_cut && let Some(last) = page.threads.last() {
        page.next = Some(cursor_after(last));
    }
    page
}

/// The computer's own cursor of a page of the board, as `crew::threads` writes it: when the
/// thread last changed, in milliseconds, and its id.
fn cursor_after(thread: &CrewThread) -> String {
    format!("{}:{}", thread.updated_at.as_millisecond(), thread.id)
}

#[cfg(all(test, unix))]
#[path = "fourth_tests.rs"]
mod tests;
