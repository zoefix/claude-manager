//! What keeps a member from working, as `members` tells a pilot: since when, what it said, when
//! it is tried again, whether it comes back by itself, and how many of the goal's tasks wait for
//! it (`docs/crew.md`〈失敗〉).

use std::collections::HashMap;

use cm_proto::{CrewProject, CrewTaskState, CrewWaitReason};
use serde_json::{Map, Value, json};

use super::lead_answers::local;
use crate::crew::Crew;
use crate::crew::workers::{Recovers, trouble};
use crate::team::stream::clean;

const MAX_DETAIL_CHARS: usize = 300;

/// By card, what more `members` says of what holds its worker.
pub(super) fn held(
    crew: &Crew,
    goal: &str,
    project: &CrewProject,
) -> HashMap<String, Map<String, Value>> {
    let state = crew.state();
    project
        .members
        .iter()
        .filter(|member| !member.is_lead)
        .filter_map(|member| {
            let mut fields = Map::new();
            if let Some(trouble) = trouble(&state, &state.card_sign_in(member)) {
                fields.insert("problem_since".into(), json!(local(trouble.since)));
                let detail = clean(&trouble.detail, MAX_DETAIL_CHARS);
                if !detail.is_empty() {
                    fields.insert("detail".into(), json!(detail));
                }
                if let Some(next) = trouble.next_try {
                    fields.insert("tried_again_at".into(), json!(local(next)));
                }
                fields.insert("recovers".into(), json!(recovers(trouble.recovers)));
            }
            let waiting = state
                .tasks
                .values()
                .filter(|task| {
                    task.goal == goal
                        && task.state == CrewTaskState::Waiting
                        && task.member.as_deref() == Some(member.id.as_str())
                        && task.live.wait.as_ref().is_some_and(|wait| {
                            matches!(wait.reason, CrewWaitReason::Resting | CrewWaitReason::Quota)
                        })
                })
                .count();
            if waiting > 0 {
                fields.insert("tasks_waiting_here".into(), json!(waiting));
            }
            (!fields.is_empty()).then(|| (member.id.clone(), fields))
        })
        .collect()
}

fn recovers(recovers: Recovers) -> &'static str {
    match recovers {
        Recovers::ByItself => {
            "by itself: it is checked again, later each time, and its tasks go on once it can work"
        }
        Recovers::MaybeByItself => {
            "maybe by itself: one of its tasks tries again, later each time, and the person was told; members wake tries it now, at most once in 5 minutes"
        }
        Recovers::NeedsPerson => {
            "only once the person fixes it, and they were told; it is checked again, later each time"
        }
    }
}
