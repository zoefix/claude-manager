//! Who else a post reaches: the named and the owners of a warning's paths, the people of a
//! decision's thread or every open task; each with where the post goes for it.

use std::sync::Arc;

use cm_proto::{
    CrewPostKind, CrewPostStage, CrewTaskState, CrewThreadState, MAX_CREW_POST_RECIPIENTS,
};

use super::NewPost;
use super::deliver::{Placement, awaits, place};
use super::plan::{Plan, Thread, ToLead};
use super::post::{Context, Named};
use super::record::{Party, stage_word};
use super::route::Paths;
use crate::crew::Crew;

impl Crew {
    /// A warning reaches the named and the owners of its paths, at most 6; a decision reaches
    /// the named, or the people of its thread, or (in a thread of its own, or to all) every
    /// open task, and answers what someone waits for in its thread.
    #[expect(clippy::too_many_arguments, reason = "one step of one post")]
    pub(super) async fn plan_spread(
        self: &Arc<Self>,
        plan: &mut Plan,
        context: &Context,
        author: &Party,
        post: &NewPost,
        named: &[Named],
        paths: &Paths,
        thread: &Thread<'_>,
    ) {
        let kind = post.kind;
        let mut tasks = tasks_of(named);
        if named.contains(&Named::Lead) {
            plan.lead = Some(ToLead::Line { owners_left: 0 });
        }
        if named.contains(&Named::You) {
            plan.is_to_person = true;
        }
        let is_thread_to_all = thread.posts.iter().any(|post| post.is_to_all);
        if post.is_to_all || (kind == CrewPostKind::Decision && named.is_empty()) {
            if post.is_to_all || thread.record.is_none() || is_thread_to_all {
                tasks = self.open_tasks_of(&context.goal);
            } else {
                tasks = self.people_of(thread);
            }
        } else if kind == CrewPostKind::Warning {
            if let Some(Party::Task(opener)) = thread.posts.first().map(Party::author_of)
                && Some(opener.as_str()) != author.task()
                && !tasks.contains(&opener)
            {
                tasks.push(opener);
            }
            let owners: Vec<String> = self
                .find_owners(&context.goal, author.task(), &paths.routed)
                .await
                .into_iter()
                .filter(|owner| !tasks.contains(owner))
                .collect();
            if tasks.len() + owners.len() > MAX_CREW_POST_RECIPIENTS {
                plan.notes.push(format!(
                    "{} tasks work on those paths, too many to send it to: the pilot was told \
                     instead",
                    owners.len()
                ));
                plan.lead = Some(ToLead::Line {
                    owners_left: owners.len(),
                });
            } else {
                tasks.extend(owners);
            }
            if tasks.is_empty() && plan.lead.is_none() && !plan.is_to_person {
                plan.notes
                    .push("no task works on those paths: the pilot was told instead".to_owned());
                plan.lead = Some(ToLead::Line { owners_left: 0 });
            }
        }
        // A decision in its thread answers what someone there waits for.
        let awaited = thread
            .record
            .filter(|_| kind == CrewPostKind::Decision)
            .map(|thread| thread.id.as_str());
        for task in &tasks {
            if Some(task.as_str()) != author.task() {
                self.add_task(plan, task, kind, false, awaited);
            }
        }
        if kind == CrewPostKind::Decision {
            plan.settles(CrewThreadState::Decided);
        } else if thread.record.is_none() {
            plan.thread_state = Some(CrewThreadState::Open);
        }
    }

    /// Adds the task with where the post goes for it; `None` when it is not the goal's.
    pub(super) fn add_task(
        &self,
        plan: &mut Plan,
        task: &str,
        kind: CrewPostKind,
        is_member_question: bool,
        awaited_in: Option<&str>,
    ) -> Option<Placement> {
        let state = self.state();
        let found = state.tasks.get(task)?;
        let is_awaited = awaited_in.is_some_and(|thread| awaits(found, thread));
        let placed = place(
            found,
            kind,
            is_member_question,
            is_awaited,
            self.is_live(&found.worker),
            false,
        );
        plan.tasks
            .push((task.to_owned(), found.member_name.clone(), placed));
        Some(placed)
    }

    fn open_tasks_of(&self, goal: &str) -> Vec<String> {
        self.state()
            .tasks
            .values()
            .filter(|task| {
                task.goal == goal && task.state != CrewTaskState::Closed && !task.is_read_only
            })
            .map(|task| task.id.clone())
            .collect()
    }

    /// The thread's tasks that are still open: who wrote in it or was sent it.
    fn people_of(&self, thread: &Thread<'_>) -> Vec<String> {
        let withdrawn = stage_word(CrewPostStage::Withdrawn);
        let tasks = thread
            .posts
            .iter()
            .filter_map(|post| post.author_task.clone())
            .chain(
                thread
                    .deliveries
                    .iter()
                    .filter(|delivery| delivery.stage != withdrawn)
                    .filter_map(|delivery| {
                        Party::from_key(&delivery.recipient)
                            .task()
                            .map(str::to_owned)
                    }),
            );
        let state = self.state();
        let mut people: Vec<String> = Vec::new();
        for task in tasks {
            let is_open = state
                .tasks
                .get(&task)
                .is_some_and(|found| found.state != CrewTaskState::Closed);
            if is_open && !people.contains(&task) {
                people.push(task);
            }
        }
        people
    }
}

pub(super) fn tasks_of(named: &[Named]) -> Vec<String> {
    named
        .iter()
        .filter_map(|one| match one {
            Named::Task(task) => Some(task.clone()),
            _ => None,
        })
        .collect()
}
