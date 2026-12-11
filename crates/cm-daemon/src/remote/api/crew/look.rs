//! What the second phone version reads of 協作 (remote.md, 第二期契約): the inbox, a day's page,
//! a review's comments, what a task changed, conditions, jobs, machines, worktrees and agents.
//! A list longer than one page goes on from `after`, the place in it where the last page ended.

use std::sync::Arc;

use cm_proto as local;
use cm_remote::api::limits::{
    CREW_COMMENT_BYTES, CREW_COMMENT_EVIDENCE_BYTES, CREW_LINE_BYTES, MAX_CREW_AGENTS,
    MAX_CREW_DIGEST_ENTRIES, MAX_CREW_INBOX, MAX_CREW_JOBS, MAX_CREW_REVIEW_COMMENTS,
    MAX_CREW_WATCHES, MAX_CREW_WORKTREES,
};
use cm_remote::api::{
    ApiError, ApiRequest, ApiResponse, CrewAgents, CrewDigest, CrewInbox, CrewJobs,
    CrewOldWorktrees, CrewReviewComment, CrewReviewComments, CrewWatches, CrewWorktrees, Missing,
};
use serde::Serialize;

use super::errors::to_phone;
use super::fit;
use crate::remote::crew::Crews;
use crate::remote::crew::view::text::Places;
use crate::remote::crew::view::{Sight, View, words};

/// The answer to a read the second phone version added; `None` for any other request.
pub(super) async fn answer(
    crews: &Arc<dyn Crews>,
    request: ApiRequest,
    sight: Sight,
) -> Option<Result<ApiResponse, ApiError>> {
    let view = match crews.view() {
        Ok(view) => view.for_phone(sight),
        Err(error) => return Some(Err(to_phone(&error))),
    };
    Some(match request {
        ApiRequest::CrewInbox(get) => inbox(&view, &get.project, get.after.as_deref())
            .await
            .map(ApiResponse::CrewInbox),
        ApiRequest::CrewDigest(query) => digest(&view, query).await.map(ApiResponse::CrewDigest),
        ApiRequest::CrewReviewComments(query) => {
            comments(&view, &query.task, query.after.as_deref())
                .await
                .map(ApiResponse::CrewReviewComments)
        }
        ApiRequest::CrewTaskDiff(query) => super::diff::read(&view, query)
            .await
            .map(ApiResponse::CrewTaskDiff),
        ApiRequest::CrewWatches(query) => watches(&view, &query.project)
            .await
            .map(ApiResponse::CrewWatches),
        ApiRequest::CrewJobs(query) => jobs(&view, &query.project, query.after.as_deref())
            .await
            .map(ApiResponse::CrewJobs),
        ApiRequest::CrewMachines(query) => view
            .crew
            .machines(&query.project)
            .await
            .map(|machines| ApiResponse::CrewMachines(view.machines(&machines)))
            .map_err(|error| to_phone(&error)),
        ApiRequest::CrewWorktrees(query) => {
            worktrees(&view, &query.project, query.after.as_deref())
                .await
                .map(ApiResponse::CrewWorktrees)
        }
        ApiRequest::CrewOldWorktrees(query) => old_worktrees(&view, &query.project)
            .await
            .map(ApiResponse::CrewOldWorktrees),
        ApiRequest::CrewAgents(query) => agents(crews, &view, &query.project)
            .await
            .map(ApiResponse::CrewAgents),
        request => return super::third::answer(&view, request).await,
    })
}

fn invalid(field: &str) -> ApiError {
    ApiError::Invalid {
        field: field.to_owned(),
    }
}

/// Where in a list a page begins: `n` and the number of entries the pages before held.
pub(super) fn start(after: Option<&str>, len: usize) -> Result<usize, ApiError> {
    let Some(after) = after else {
        return Ok(0);
    };
    after
        .strip_prefix('n')
        .and_then(|number| number.parse::<usize>().ok())
        .filter(|start| *start <= len)
        .ok_or_else(|| invalid("after"))
}

/// Of `items` from `at` on, as many as `make` fits in a page; then where the next page begins.
pub(super) fn page<T: Clone, P: Serialize>(
    items: &[T],
    at: usize,
    make: impl Fn(Vec<T>, Option<String>) -> P,
) -> P {
    let rest = items.get(at..).unwrap_or_default();
    let mut count = rest.len();
    loop {
        let next = (at + count < items.len()).then(|| format!("n{}", at + count));
        let made = make(rest[..count].to_vec(), next);
        if count <= 1 || fit::fits_page(&made) {
            return made;
        }
        count = (count * 3 / 4).min(count - 1);
    }
}

/// Oldest first, as many as one answer holds; `total` says how many there are.
async fn old_worktrees(view: &View, project: &str) -> Result<CrewOldWorktrees, ApiError> {
    let found = view
        .crew
        .old_worktrees(project)
        .await
        .map_err(|error| to_phone(&error))?;
    let mut shown = view.old_worktrees(project, &found);
    while !fit::fits_body(&shown) && !shown.tasks.is_empty() {
        let kept = shown.tasks.len() * 3 / 4;
        shown.tasks.truncate(kept);
    }
    Ok(shown)
}

async fn inbox(view: &View, project: &str, after: Option<&str>) -> Result<CrewInbox, ApiError> {
    let found = view
        .crew
        .inbox(project)
        .await
        .map_err(|error| to_phone(&error))?;
    let items: Vec<_> = found
        .items
        .iter()
        .take(MAX_CREW_INBOX)
        .map(|item| view.inbox_item(project, item))
        .collect();
    let at = start(after, items.len())?;
    Ok(page(&items, at, |items, next| CrewInbox {
        project: project.to_owned(),
        items,
        next,
    }))
}

/// One list after the other, `after` counting what the pages before held of all of them.
async fn digest(
    view: &View,
    query: cm_remote::api::CrewDigestQuery,
) -> Result<CrewDigest, ApiError> {
    let day = words::day_from(query.day).ok_or_else(|| invalid("day"))?;
    let asked = local::CrewDigestQuery {
        project: query.project,
        day,
    };
    let found = view
        .crew
        .day_digest(&asked)
        .await
        .map_err(|error| to_phone(&error))?;
    let mut whole = view.digest(&found);
    let lists = [
        std::mem::take(&mut whole.merged),
        std::mem::take(&mut whole.returned),
        std::mem::take(&mut whole.working),
        std::mem::take(&mut whole.waiting),
    ]
    .map(|mut list| {
        list.truncate(MAX_CREW_DIGEST_ENTRIES);
        list
    });
    let mut boss = std::mem::take(&mut whole.boss);
    boss.truncate(MAX_CREW_DIGEST_ENTRIES);
    let mut quota = std::mem::take(&mut whole.quota);
    quota.truncate(MAX_CREW_DIGEST_ENTRIES);
    // Each entry is one of the lists': its list's number and itself.
    let mut entries: Vec<Entry> = Vec::new();
    for (list, items) in lists.into_iter().enumerate() {
        entries.extend(
            items
                .into_iter()
                .map(|item| Entry::Task(list, Box::new(item))),
        );
    }
    entries.extend(boss.into_iter().map(|item| Entry::Boss(Box::new(item))));
    entries.extend(quota.into_iter().map(|item| Entry::Quota(Box::new(item))));
    let at = start(query.after.as_deref(), entries.len())?;
    Ok(page(&entries, at, |entries, next| {
        let mut one = CrewDigest {
            next,
            ..whole.clone()
        };
        for entry in entries {
            match entry {
                Entry::Task(0, item) => one.merged.push(*item),
                Entry::Task(1, item) => one.returned.push(*item),
                Entry::Task(2, item) => one.working.push(*item),
                Entry::Task(_, item) => one.waiting.push(*item),
                Entry::Boss(item) => one.boss.push(*item),
                Entry::Quota(item) => one.quota.push(*item),
            }
        }
        one
    }))
}

/// One comment of a review; what `crew4` added only for a phone given it.
fn shown_comment(
    index: usize,
    file: String,
    comment: &local::CrewReviewComment,
    places: &Places,
    crew4: bool,
) -> CrewReviewComment {
    CrewReviewComment {
        index: u32::try_from(index).unwrap_or(u32::MAX),
        file,
        line: comment.line,
        text: places.text(&comment.text, CREW_COMMENT_BYTES),
        test: comment
            .test
            .as_deref()
            .map(|test| places.line(test, CREW_LINE_BYTES)),
        // A command's output, as a tool's reads: no secret's line.
        evidence: comment
            .evidence
            .as_deref()
            .filter(|_| crew4)
            .map(|evidence| places.said_text(evidence, CREW_COMMENT_EVIDENCE_BYTES)),
        is_unproven: crew4 && comment.is_unproven,
    }
}

#[derive(Clone)]
enum Entry {
    Task(usize, Box<cm_remote::api::CrewDigestEntry>),
    Boss(Box<cm_remote::api::CrewInboxItem>),
    Quota(Box<cm_remote::api::CrewDigestQuota>),
}

async fn comments(
    view: &View,
    task: &str,
    after: Option<&str>,
) -> Result<CrewReviewComments, ApiError> {
    let detail = view
        .crew
        .task_detail(task)
        .await
        .map_err(|error| to_phone(&error))?;
    let places = view.places_of(&detail.task);
    let shown: Vec<CrewReviewComment> = detail
        .report_card
        .iter()
        .flat_map(|card| card.comments.iter())
        .take(MAX_CREW_REVIEW_COMMENTS)
        .enumerate()
        .map(|(index, comment)| {
            let file = view.relative(
                &detail.task.project,
                detail.task.worktree.as_deref(),
                &comment.file,
            );
            shown_comment(index, file, comment, &places, view.crew4)
        })
        .collect();
    let at = start(after, shown.len())?;
    Ok(page(&shown, at, |comments, next| CrewReviewComments {
        task: task.to_owned(),
        comments,
        next,
    }))
}

/// Pending first, then those that ended, the latest first.
async fn watches(view: &View, project: &str) -> Result<CrewWatches, ApiError> {
    let mut found = view
        .crew
        .watches(project)
        .await
        .map_err(|error| to_phone(&error))?;
    found.sort_by_key(|watch| {
        (
            watch.state != local::CrewWatchState::Pending,
            std::cmp::Reverse(watch.ended_at.unwrap_or(watch.at)),
        )
    });
    let mut shown = CrewWatches {
        project: project.to_owned(),
        watches: found
            .iter()
            .take(MAX_CREW_WATCHES)
            .map(|watch| view.watch(watch))
            .collect(),
    };
    while !fit::fits_body(&shown) && !shown.watches.is_empty() {
        shown.watches.pop();
    }
    Ok(shown)
}

/// Running first, then those that ended, the latest first.
async fn jobs(view: &View, project: &str, after: Option<&str>) -> Result<CrewJobs, ApiError> {
    let mut found = view
        .crew
        .jobs(project)
        .await
        .map_err(|error| to_phone(&error))?;
    found.sort_by_key(|job| {
        (
            job.state != local::CrewJobState::Running,
            std::cmp::Reverse(job.ended_at.unwrap_or(job.started_at)),
        )
    });
    let shown: Vec<_> = found
        .iter()
        .take(MAX_CREW_JOBS)
        .map(|job| view.job(job))
        .collect();
    let at = start(after, shown.len())?;
    Ok(page(&shown, at, |jobs, next| CrewJobs {
        project: project.to_owned(),
        jobs,
        next,
    }))
}

pub(super) async fn worktrees(
    view: &View,
    project: &str,
    after: Option<&str>,
) -> Result<CrewWorktrees, ApiError> {
    let found = view
        .crew
        .worktrees(project)
        .await
        .map_err(|error| to_phone(&error))?;
    let shown: Vec<_> = found
        .items
        .iter()
        .take(MAX_CREW_WORKTREES)
        .map(|entry| view.worktree(entry))
        .collect();
    let at = start(after, shown.len())?;
    Ok(page(&shown, at, |worktrees, next| CrewWorktrees {
        project: project.to_owned(),
        worktrees,
        is_measuring: found.is_measuring,
        next,
    }))
}

/// The same in every project: the project is only looked for.
async fn agents(
    crews: &Arc<dyn Crews>,
    view: &View,
    project: &str,
) -> Result<CrewAgents, ApiError> {
    if !view.crew.projects().iter().any(|found| found.id == project) {
        return Err(ApiError::NotFound {
            what: Missing::Project,
        });
    }
    let found = crews.agents().await.map_err(|error| to_phone(&error))?;
    let mut shown = CrewAgents {
        agents: found
            .iter()
            .take(MAX_CREW_AGENTS)
            .map(|agent| view.agent(agent))
            .collect(),
    };
    while !fit::fits_body(&shown) && !shown.agents.is_empty() {
        shown.agents.pop();
    }
    Ok(shown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_crew4_phone_reads_a_comments_evidence_and_that_it_is_unproven() {
        let comment: local::CrewReviewComment = serde_json::from_value(serde_json::json!({
            "file": "src/a.rs", "line": 3, "text": "The token never expires",
            "evidence": "cargo test auth\nexport API_KEY=abc123KEY-SECRET\nFAILED",
            "isUnproven": true,
        }))
        .expect("a comment");
        let places = Places::default();
        let older = shown_comment(0, "src/a.rs".into(), &comment, &places, false);
        assert_eq!((older.evidence, older.is_unproven), (None, false));
        let shown = shown_comment(0, "src/a.rs".into(), &comment, &places, true);
        assert!(shown.is_unproven);
        let evidence = shown.evidence.expect("evidence").text;
        assert_eq!(evidence, "cargo test auth\n…\nFAILED");
    }
}
