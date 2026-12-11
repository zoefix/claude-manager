//! Work that went into a branch other open tasks build on (〈系統主動提醒〉 1): a task merged
//! into its goal's branch, here or by the project's queue, or a goal landed on the work branch.
//! Each open task that changes the same files hears it once, without the files an unread notice
//! of its own names already; tasks in the goal's worktree hear that it changed.

use std::collections::BTreeSet;

use cm_proto::{
    CrewBoardFact, CrewClosed, CrewClosedHow, CrewPostKind, CrewTaskState, CrewWorkspace,
    TeamMemberRef,
};
use cm_store::CrewTaskFilter;
use jiff::Timestamp;

use super::{POSTING, fact, words};
use crate::crew::Crew;
use crate::crew::board::Task;
use crate::crew::board::record::from_json;
use crate::crew::scope::overlaps::is_one_work;
use crate::crew::threads::SystemPost;

/// Most closed tasks of a goal looked at for what a landing brought.
const MAX_LANDED_TASKS: u32 = 500;

/// Where a task works that a change to its goal's branch may concern.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    /// Its own worktree and branch: it has to take the change in.
    Own,
    /// The goal's worktree, which the change is made in.
    Goal,
}

/// Where `task` works, when it works, waits or asks and has started; a task that never started
/// begins from the goal's branch as it is then.
pub(super) fn place_of(task: &Task) -> Option<Place> {
    let is_open = matches!(
        task.state,
        CrewTaskState::Working | CrewTaskState::Waiting | CrewTaskState::Asking
    );
    if !is_open || task.started_at.is_none() {
        return None;
    }
    match task.workspace {
        CrewWorkspace::Own if task.branch.is_some() && task.worktree.is_some() => Some(Place::Own),
        CrewWorkspace::Goal => Some(Place::Goal),
        CrewWorkspace::Own => None,
    }
}

/// The files a reader is told of: changed by both, and named by no unread notice of its own.
pub(super) fn news_for(
    brought: &BTreeSet<String>,
    changed: &BTreeSet<String>,
    told: &BTreeSet<String>,
) -> Vec<String> {
    brought
        .intersection(changed)
        .filter(|path| !told.contains(*path))
        .cloned()
        .collect()
}

/// A task that may hear of it.
struct Reader {
    id: String,
    goal: String,
    project: String,
    worker: TeamMemberRef,
    named: String,
}

/// A notice of brought work, with what its words are made of until its files are final.
#[derive(Debug, Clone)]
pub(super) struct Telling {
    pub(super) post: SystemPost,
    /// How its words name its files; `None` when they name none.
    said: Option<Said>,
}

/// What a notice of brought work says besides its files.
#[derive(Debug, Clone)]
pub(super) enum Said {
    /// Another task of the goal was merged into its branch.
    Merged { task: String, branch: String },
    /// Another goal of the repository landed on the work branch.
    Landed { goal: String, into: String },
}

impl Said {
    pub(super) fn text(&self, files: &[String]) -> String {
        match self {
            Self::Merged { task, branch } => words::merged(task, branch, files),
            Self::Landed { goal, into } => words::landed(goal, into, files),
        }
    }
}

impl Crew {
    /// A task's work went into its goal's branch (`merged`): told in the background.
    pub(in crate::crew) fn notice_merged(&self, task: &str) {
        let task = task.to_owned();
        self.in_background(|crew| async move {
            let tellings = crew.plan_merged(&task).await;
            let _posting = POSTING.lock().await;
            let posts = crew.without_told(tellings).await;
            crew.post_notices(posts).await;
        });
    }

    /// A goal landed on its work branch at `at`: the tasks of other goals of its repository hear
    /// of the files it brought there that they change too.
    pub(in crate::crew) fn notice_landed(&self, goal: &str, at: Timestamp) {
        let goal = goal.to_owned();
        self.in_background(|crew| async move {
            let tellings = crew.plan_landed(&goal, at).await;
            let _posting = POSTING.lock().await;
            let posts = crew.without_told(tellings).await;
            crew.post_notices(posts).await;
        });
    }

    /// What a merge of `id` tells, before what its readers have not read is left out. Its other
    /// variants and forks are other ways of the same work, and tasks of accounts an organization
    /// monitors hear nothing by themselves.
    pub(super) async fn plan_merged(&self, id: &str) -> Vec<Telling> {
        let wanted = id.to_owned();
        let found = self
            .store
            .call(move |store| Ok((store.crew_task(&wanted)?, store.crew_task_paths(&wanted)?)))
            .await;
        let Ok((Some(record), files)) = found else {
            return Vec::new();
        };
        if self.is_board_off(&record.project) {
            return Vec::new();
        }
        let ignored = self.ignored_in(&record.project);
        let brought = ignored.counted(&files);
        let (branch, readers) = {
            let state = self.state();
            // As the crew holds it while it does, else as it was kept.
            let merged_task = state
                .tasks
                .get(id)
                .cloned()
                .or_else(|| Task::from_record(record.clone()));
            let Some(branch) = state
                .goals
                .get(&record.goal)
                .filter(|goal| !goal.is_archived)
                .and_then(|goal| goal.branch.clone())
            else {
                return Vec::new();
            };
            let readers: Vec<(Reader, Place)> = state
                .tasks
                .values()
                .filter(|task| task.goal == record.goal && task.id != id)
                .filter(|task| {
                    merged_task
                        .as_ref()
                        .is_none_or(|merged| !is_one_work(merged, task))
                })
                .filter_map(|task| Some((reader(task), place_of(task)?)))
                .collect();
            (branch, readers)
        };
        let merged = words::task(id, &record.title);
        // A task that went on after a merge may be merged again: each merge is its own.
        let at = record.since.as_millisecond();
        let mut told = Vec::new();
        let mut in_goal = Vec::new();
        for (reader, place) in readers {
            if self.is_monitored(&reader.worker) {
                continue;
            }
            if place == Place::Goal {
                in_goal.push(reader.id);
                continue;
            }
            if brought.is_empty() {
                continue;
            }
            let Some(changed) = self.changed_now(&reader.id).await else {
                continue;
            };
            let files = news_for(&brought, &ignored.counted(&changed), &BTreeSet::new());
            if !files.is_empty() {
                told.push((reader, files));
            }
        }
        let lead = words::lead_merged(&merged, &named(&told));
        let said = Said::Merged {
            task: merged.clone(),
            branch,
        };
        let mut tellings: Vec<Telling> = told
            .into_iter()
            .map(|(reader, files)| Telling {
                post: SystemPost {
                    goal: record.goal.clone(),
                    to: vec![reader.id.clone()],
                    text: said.text(&files),
                    paths: files,
                    fact: fact(CrewBoardFact::Merged, Some(id), &record.title),
                    once: Some(format!("merged:{id}:{at}:{}", reader.id)),
                    thread: None,
                    for_lead: None,
                },
                said: Some(said.clone()),
            })
            .collect();
        if let Some(first) = tellings.first_mut() {
            first.post.for_lead = Some(lead);
        }
        if !in_goal.is_empty() {
            tellings.push(Telling {
                post: SystemPost {
                    goal: record.goal.clone(),
                    to: in_goal,
                    paths: brought.into_iter().collect(),
                    text: words::goal_merged(&merged),
                    fact: fact(CrewBoardFact::GoalMerged, Some(id), &record.title),
                    once: Some(format!("goal_merged:{id}:{at}")),
                    thread: None,
                    for_lead: None,
                },
                said: None,
            });
        }
        tellings
    }

    /// What a landing tells the tasks of the repository's other goals; tasks of accounts an
    /// organization monitors hear nothing by themselves.
    pub(super) async fn plan_landed(&self, goal: &str, at: Timestamp) -> Vec<Telling> {
        let found = {
            let state = self.state();
            state.goals.get(goal).map(|found| {
                let place = found.repository.clone().unwrap_or(found.folder.clone());
                let into = found.work_branch.clone().unwrap_or_default();
                (found.project.clone(), found.title.clone(), place, into)
            })
        };
        let Some((project, title, place, into)) = found else {
            return Vec::new();
        };
        let brought = self
            .ignored_in(&project)
            .counted(self.landed_paths(goal, at).await);
        if brought.is_empty() || into.is_empty() {
            return Vec::new();
        }
        let readers: Vec<Reader> = {
            let state = self.state();
            state
                .tasks
                .values()
                .filter(|task| task.goal != goal && place_of(task) == Some(Place::Own))
                .filter(|task| {
                    state.goals.get(&task.goal).is_some_and(|other| {
                        !other.is_archived
                            && other.repository.clone().unwrap_or(other.folder.clone()) == place
                    })
                })
                .map(reader)
                .collect()
        };
        let mut told: Vec<(Reader, Vec<String>)> = Vec::new();
        for reader in readers {
            if self.is_board_off(&reader.project) || self.is_monitored(&reader.worker) {
                continue;
            }
            let Some(changed) = self.changed_now(&reader.id).await else {
                continue;
            };
            let changed = self.ignored_in(&reader.project).counted(&changed);
            let files = news_for(&brought, &changed, &BTreeSet::new());
            if !files.is_empty() {
                told.push((reader, files));
            }
        }
        let said = Said::Landed {
            goal: title.clone(),
            into: into.clone(),
        };
        let mut tellings = Vec::new();
        let goals: BTreeSet<String> = told.iter().map(|(reader, _)| reader.goal.clone()).collect();
        for of_goal in goals {
            let mine: Vec<&(Reader, Vec<String>)> = told
                .iter()
                .filter(|(reader, _)| reader.goal == of_goal)
                .collect();
            let listed: Vec<(String, Vec<String>)> = mine
                .iter()
                .map(|(reader, files)| (reader.named.clone(), files.clone()))
                .collect();
            let mut lead = Some(words::lead_landed(&title, &into, &listed));
            for (reader, files) in mine {
                tellings.push(Telling {
                    post: SystemPost {
                        goal: of_goal.clone(),
                        to: vec![reader.id.clone()],
                        paths: files.clone(),
                        text: said.text(files),
                        fact: fact(CrewBoardFact::Landed, None, &title),
                        once: Some(format!(
                            "landed:{goal}:{}:{}",
                            at.as_millisecond(),
                            reader.id
                        )),
                        thread: None,
                        for_lead: lead.take(),
                    },
                    said: Some(said.clone()),
                });
            }
        }
        tellings
    }

    /// The files the goal's tasks merged since its last landing brought to the work branch at
    /// `at`, as they were recorded when each was merged.
    async fn landed_paths(&self, goal: &str, at: Timestamp) -> Vec<String> {
        let filter = CrewTaskFilter {
            project: None,
            goal: Some(goal.to_owned()),
            states: vec!["closed"],
            member: None,
            reference: None,
            text: None,
            before: None,
            limit: MAX_LANDED_TASKS,
            result: None,
        };
        let read = self
            .store
            .call(move |store| {
                let (tasks, _) = store.crew_task_page(&filter)?;
                let mut paths = Vec::new();
                for task in tasks {
                    let closed: Option<CrewClosed> = task.closed.as_deref().and_then(from_json);
                    let is_landed_now = closed.is_some_and(|closed| {
                        closed.how == CrewClosedHow::Merged
                            && closed.landed_at.is_some_and(|landed| {
                                landed.as_millisecond() == at.as_millisecond()
                            })
                    });
                    if is_landed_now {
                        paths.extend(store.crew_task_paths(&task.id)?);
                    }
                }
                Ok(paths)
            })
            .await;
        read.unwrap_or_else(|error| {
            tracing::warn!(goal, code = %error.code, "could not read what a landing brought");
            Vec::new()
        })
    }

    /// Leaves out of each notice of a merge or a landing the files an unread one of its reader's
    /// names already, and a worktree's change its readers were told of and have not read. A line
    /// for 駕駛員 goes with the next notice of its goal when its own is left out.
    pub(super) async fn without_told(&self, tellings: Vec<Telling>) -> Vec<SystemPost> {
        let mut kept: Vec<SystemPost> = Vec::with_capacity(tellings.len());
        let mut carried: Option<(String, String)> = None;
        for mut telling in tellings {
            let post = &mut telling.post;
            if let Some((goal, line)) = carried.take() {
                if goal == post.goal && post.for_lead.is_none() {
                    post.for_lead = Some(line);
                } else {
                    carried = Some((goal, line));
                }
            }
            match self.told_less(telling).await {
                Ok(post) => kept.push(post),
                Err(Some(line)) => carried = Some(line),
                Err(None) => {}
            }
        }
        kept
    }

    /// The notice as its readers are to read it; `Err` with its line for 駕駛員, if any, when
    /// it tells nothing new.
    async fn told_less(
        &self,
        Telling { mut post, said }: Telling,
    ) -> Result<SystemPost, Option<(String, String)>> {
        let kind = post.fact.as_ref().map(|fact| fact.kind);
        if kind == Some(CrewBoardFact::GoalMerged) {
            let mut readers = Vec::new();
            for reader in std::mem::take(&mut post.to) {
                if self
                    .told_of(&reader, CrewBoardFact::GoalMerged)
                    .await
                    .is_none()
                {
                    readers.push(reader);
                }
            }
            post.to = readers;
        } else if let [reader] = post.to.as_slice() {
            let mut told = BTreeSet::new();
            for kind in [CrewBoardFact::Merged, CrewBoardFact::Landed] {
                told.extend(self.told_of(reader, kind).await.unwrap_or_default());
            }
            let brought: BTreeSet<String> = post.paths.iter().cloned().collect();
            let files = news_for(&brought, &brought, &told);
            if files.len() < post.paths.len() {
                if let Some(said) = &said {
                    post.text = said.text(&files);
                }
                post.paths = files;
            }
            if post.paths.is_empty() {
                post.to.clear();
            }
        }
        if post.to.is_empty() {
            return Err(post.for_lead.map(|line| (post.goal, line)));
        }
        Ok(post)
    }

    /// The paths of the unread notices of `kind` to `task`; `None` when there is none.
    async fn told_of(&self, task: &str, kind: CrewBoardFact) -> Option<BTreeSet<String>> {
        let unread = self.unread_warnings(task).await;
        let mut found = unread
            .into_iter()
            .filter(|post| post.kind == CrewPostKind::System)
            .filter(|post| post.fact.as_ref().is_some_and(|fact| fact.kind == kind))
            .peekable();
        found.peek()?;
        Some(found.flat_map(|post| post.paths).collect())
    }
}

fn reader(task: &Task) -> Reader {
    Reader {
        id: task.id.clone(),
        goal: task.goal.clone(),
        project: task.project.clone(),
        worker: task.worker.clone(),
        named: words::task(&task.id, &task.title),
    }
}

fn named(told: &[(Reader, Vec<String>)]) -> Vec<(String, Vec<String>)> {
    told.iter()
        .map(|(reader, files)| (reader.named.clone(), files.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::crew::board::record::tests::task;

    fn set(paths: &[&str]) -> BTreeSet<String> {
        paths.iter().map(|path| (*path).to_owned()).collect()
    }

    #[test]
    fn a_reader_hears_of_the_files_both_changed_that_it_was_not_told_of() {
        let brought = set(&["a.rs", "b.rs", "c.rs"]);
        let changed = set(&["b.rs", "c.rs", "d.rs"]);
        assert_eq!(news_for(&brought, &changed, &set(&[])), ["b.rs", "c.rs"]);
        assert_eq!(news_for(&brought, &changed, &set(&["b.rs"])), ["c.rs"]);
        assert!(news_for(&brought, &changed, &set(&["b.rs", "c.rs"])).is_empty());
        assert!(news_for(&brought, &set(&["x.rs"]), &set(&[])).is_empty());
    }

    #[test]
    fn only_started_open_tasks_with_a_worktree_hear_of_a_merge() {
        let mut working = task("taaaa0");
        working.state = CrewTaskState::Working;
        working.started_at = Some(Timestamp::UNIX_EPOCH);
        working.branch = Some("cm/a".into());
        working.worktree = Some("/w/a".into());
        assert_eq!(place_of(&working), Some(Place::Own));

        let mut never = working.clone();
        never.started_at = None;
        assert_eq!(
            place_of(&never),
            None,
            "it starts from the goal's branch as it is"
        );

        let mut done = working.clone();
        done.state = CrewTaskState::Done;
        assert_eq!(place_of(&done), None);

        let mut no_worktree = working.clone();
        no_worktree.worktree = None;
        assert_eq!(place_of(&no_worktree), None);

        let mut in_goal = working.clone();
        in_goal.workspace = CrewWorkspace::Goal;
        in_goal.branch = None;
        assert_eq!(place_of(&in_goal), Some(Place::Goal));

        for state in [CrewTaskState::Waiting, CrewTaskState::Asking] {
            let mut other = working.clone();
            other.state = state;
            assert_eq!(place_of(&other), Some(Place::Own), "{state:?}");
        }
    }

    #[test]
    fn a_notice_said_again_names_only_the_new_files() {
        let said = Said::Merged {
            task: "“A” (taaaa0)".into(),
            branch: "cm/goal/o".into(),
        };
        let text = said.text(&["b.rs".to_owned()]);
        assert!(text.contains("changing `b.rs`, which"), "{text}");
        assert!(!text.contains("a.rs"), "{text}");
        let landed = Said::Landed {
            goal: "Billing".into(),
            into: "main".into(),
        };
        assert!(
            landed
                .text(&["c.rs".to_owned()])
                .contains("changing `c.rs`, which")
        );
    }
}
