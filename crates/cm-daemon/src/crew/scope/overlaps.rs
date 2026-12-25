//! Which unclosed tasks of a project have scopes that overlap. Reviews change nothing, and the
//! variants of one fan-out or a fork and its origin are meant to cover the same files.

use std::collections::HashMap;

use cm_proto::{CrewTaskState, MAX_CREW_WARNINGS};

use super::paths;
use crate::crew::State;
use crate::crew::board::Task;

impl State {
    /// Sets `live.overlaps` of the project's tasks; the ids of those whose answer changed.
    pub(super) fn set_overlaps(&mut self, project: &str) -> Vec<String> {
        let mut found: HashMap<String, Vec<String>> = HashMap::new();
        {
            let mut scoped: Vec<(&Task, &str)> = self
                .tasks
                .values()
                .filter(|task| {
                    task.project == project
                        && task.state != CrewTaskState::Closed
                        && task.review.is_none()
                        && !task.scope.is_empty()
                })
                .filter_map(|task| {
                    let goal = self.goals.get(&task.goal)?;
                    let place = goal.repository.as_deref().unwrap_or(&goal.folder);
                    Some((task, place))
                })
                .collect();
            scoped.sort_by_key(|(task, _)| task.seq);
            for (index, (one, place)) in scoped.iter().enumerate() {
                for (other, there) in &scoped[index + 1..] {
                    if place == there
                        && !is_one_work(one, other)
                        && paths::overlap(&one.scope, &other.scope)
                    {
                        found
                            .entry(one.id.clone())
                            .or_default()
                            .push(other.id.clone());
                        found
                            .entry(other.id.clone())
                            .or_default()
                            .push(one.id.clone());
                    }
                }
            }
        }
        let mut changed = Vec::new();
        for task in self
            .tasks
            .values_mut()
            .filter(|task| task.project == project)
        {
            let mut overlaps = found.remove(&task.id).unwrap_or_default();
            overlaps.truncate(MAX_CREW_WARNINGS);
            if task.live.overlaps != overlaps {
                task.live.overlaps = overlaps;
                changed.push(task.id.clone());
            }
        }
        changed
    }
}

/// Whether the two are ways of doing one thing, of which only one is to be merged.
pub(in crate::crew) fn is_one_work(one: &Task, other: &Task) -> bool {
    let group = |task: &Task| task.variant.as_ref().map(|variant| variant.group.clone());
    let forked = |task: &Task| task.forked_from.clone();
    (group(one).is_some() && group(one) == group(other))
        || forked(one).as_deref() == Some(&other.id)
        || forked(other).as_deref() == Some(&one.id)
        || (forked(one).is_some() && forked(one) == forked(other))
}

#[cfg(test)]
mod tests {
    use cm_proto::CrewVariant;
    use cm_store::CrewGoalRecord;
    use jiff::Timestamp;
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::crew::board::record::tests::task;
    use crate::crew::goals::Goal;

    fn state(scopes: &[&str]) -> State {
        let mut state = State::default();
        state.goals.insert("oaaaaa".into(), goal());
        for (index, scope) in scopes.iter().enumerate() {
            let mut task = task(&format!("taaaa{index}"));
            task.seq = i64::try_from(index).unwrap();
            task.scope = vec![(*scope).to_owned()];
            state.tasks.insert(task.id.clone(), task);
        }
        state
    }

    fn goal() -> Goal {
        Goal::from_record(CrewGoalRecord {
            id: "oaaaaa".into(),
            project: "gaaaaa".into(),
            title: "Ship".into(),
            folder: "/work".into(),
            session: None,
            lead: None,
            lead_provider: cm_model::Provider::default(),
            state: "idle".into(),
            lead_changes: "[]".into(),
            repository: None,
            branch: None,
            base: None,
            work_branch: None,
            worktree: None,
            landing: None,
            is_archived: false,
            created_at: Timestamp::UNIX_EPOCH,
            updated_at: Timestamp::UNIX_EPOCH,
        })
    }

    fn overlaps(state: &State, id: &str) -> Vec<String> {
        state.tasks[id].live.overlaps.clone()
    }

    #[test]
    fn tasks_that_cover_the_same_files_are_named_to_each_other() {
        let mut state = state(&["src", "src/api", "docs"]);
        let changed = state.set_overlaps("gaaaaa");
        assert_eq!(changed, ["taaaa0", "taaaa1"]);
        assert_eq!(overlaps(&state, "taaaa0"), ["taaaa1"]);
        assert_eq!(overlaps(&state, "taaaa1"), ["taaaa0"]);
        assert!(overlaps(&state, "taaaa2").is_empty());
        assert!(state.set_overlaps("gaaaaa").is_empty(), "nothing new");
        state.tasks.get_mut("taaaa1").unwrap().state = CrewTaskState::Closed;
        assert_eq!(state.set_overlaps("gaaaaa"), ["taaaa0", "taaaa1"]);
        assert!(overlaps(&state, "taaaa0").is_empty());
    }

    #[test]
    fn variants_and_forks_of_one_work_are_not() {
        let mut state = state(&["src", "src", "src", "src"]);
        let variant = |index| CrewVariant {
            group: "vaaaaa".into(),
            index,
            of: 2,
        };
        state.tasks.get_mut("taaaa0").unwrap().variant = Some(variant(1));
        state.tasks.get_mut("taaaa1").unwrap().variant = Some(variant(2));
        state.tasks.get_mut("taaaa2").unwrap().forked_from = Some("taaaa3".into());
        state.set_overlaps("gaaaaa");
        assert_eq!(overlaps(&state, "taaaa0"), ["taaaa2", "taaaa3"]);
        assert_eq!(overlaps(&state, "taaaa2"), ["taaaa0", "taaaa1"]);
    }
}
