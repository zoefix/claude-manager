//! What the third phone version reads of 協作 (remote.md, 第三期契約): a goal's handover page and
//! flow, a project's dashboard and decisions. Only a session given `crew3` reads them; a dashboard
//! read with `refresh` has the command run sooner, and is kept in the log as an action is.

use cm_proto as local;
use cm_remote::api::{
    ApiError, ApiRequest, ApiResponse, CrewCounts, CrewDashboardQuery, CrewDecisions,
    CrewDecisionsQuery, CrewHandover, CrewNext, CrewTask, CrewTaskState,
};

use super::errors::to_phone;
use super::fit;
use crate::remote::crew::view::View;

/// The answer to a read the third phone version added; `None` for any other request.
pub(super) async fn answer(
    view: &View,
    request: ApiRequest,
) -> Option<Result<ApiResponse, ApiError>> {
    Some(match request {
        ApiRequest::CrewHandover(get) => handover(view, &get.goal)
            .await
            .map(ApiResponse::CrewHandover),
        ApiRequest::CrewFlow(get) => view
            .crew
            .flow(&get.goal)
            .await
            .map(|flow| ApiResponse::CrewFlow(View::flow(&flow)))
            .map_err(|error| to_phone(&error)),
        ApiRequest::CrewDashboard(query) => dashboard(view, query).await,
        ApiRequest::CrewDecisions(query) => {
            decisions(view, query).await.map(ApiResponse::CrewDecisions)
        }
        request => return super::fourth::answer(view, request).await,
    })
}

/// What is kept now; with `refresh`, the command runs too unless it ran just now.
pub(super) async fn dashboard(
    view: &View,
    query: CrewDashboardQuery,
) -> Result<ApiResponse, ApiError> {
    let asked = local::CrewDashboardQuery {
        project: query.project,
        refresh: query.refresh,
    };
    view.crew
        .dashboard(asked)
        .await
        .map(|dashboard| ApiResponse::CrewDashboard(view.dashboard(&dashboard)))
        .map_err(|error| to_phone(&error))
}

/// The oldest tasks go first until the page fits, `more` counting them by group; then, should
/// it still not fit, the longest of the other lists' oldest.
async fn handover(view: &View, goal: &str) -> Result<CrewHandover, ApiError> {
    let page = view
        .crew
        .handover(goal)
        .await
        .map_err(|error| to_phone(&error))?;
    let mut shown = view.handover(&page);
    let mut more = CrewCounts::default();
    while !fit::fits_body(&shown) {
        if let Some(task) = shown.tasks.pop() {
            count(&mut more, &task);
            continue;
        }
        let longest = [
            shown.answered.len(),
            shown.merged.len(),
            shown.watches.len(),
            shown.jobs.len(),
            shown.asks.len(),
        ];
        match longest.into_iter().enumerate().max_by_key(|(_, len)| *len) {
            Some((_, 0)) | None => break,
            Some((0, _)) => drop(shown.answered.pop()),
            Some((1, _)) => drop(shown.merged.pop()),
            Some((2, _)) => drop(shown.watches.pop()),
            Some((3, _)) => drop(shown.jobs.pop()),
            Some(_) => drop(shown.asks.pop()),
        }
    }
    if more != CrewCounts::default() {
        shown.more = Some(more);
    }
    Ok(shown)
}

/// A task left out, in its goal's group.
fn count(counts: &mut CrewCounts, task: &CrewTask) {
    let group = match (task.state, task.next) {
        (CrewTaskState::Closed, _) => &mut counts.closed,
        (_, CrewNext::You) => &mut counts.needs_you,
        (CrewTaskState::Waiting, _) => &mut counts.waiting,
        (CrewTaskState::Working, _) => &mut counts.working,
        _ => &mut counts.for_lead,
    };
    *group = group.saturating_add(1);
}

/// One page of the computer's, fewer when they would not fit; `next` is then where they end.
async fn decisions(view: &View, query: CrewDecisionsQuery) -> Result<CrewDecisions, ApiError> {
    let CrewDecisionsQuery {
        project,
        goal,
        text,
        after,
    } = query;
    let asked = local::CrewDecisionsQuery {
        project: project.clone(),
        goal,
        text,
        after,
        limit: None,
    };
    let page = view
        .crew
        .decisions(asked)
        .await
        .map_err(|error| to_phone(&error))?;
    let mut shown = CrewDecisions {
        project,
        decisions: page
            .decisions
            .iter()
            .map(|decision| view.decision(decision))
            .collect(),
        next: page.next,
    };
    let mut kept = page.decisions.len();
    while kept > 1 && !fit::fits_page(&shown) {
        kept -= 1;
        shown.decisions.truncate(kept);
        shown.next = page
            .decisions
            .get(kept - 1)
            .map(crate::crew::decision_cursor);
    }
    Ok(shown)
}
