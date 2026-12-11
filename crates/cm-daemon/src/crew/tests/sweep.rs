//! Worktrees that closing left: cleaned up later, said while they stay, and never under a task
//! that goes on. And what a done task left uncommitted.

use std::time::Duration;

use cm_proto::{CrewOutcome, CrewTaskState, UpdateCrewGoal};
use pretty_assertions::assert_eq;
use serde_json::json;

use super::{Fixture, fixture};
use crate::crew::engine::End;
use crate::crew::git::{Cleaned, Committed, Swept};

const HOUR: Duration = Duration::from_secs(3600);

impl Fixture {
    /// A task that is done, its run over.
    async fn done(&self) -> String {
        let (task, run) = self.playing("Codex").await;
        self.member(
            &task,
            "report",
            json!({"outcome": "succeeded", "summary": "All done."}),
        )
        .await
        .unwrap();
        run.turn_ended("All done.").await;
        self.until(&task, CrewTaskState::Done).await;
        run.end(End::Stopped);
        self.until_that(&task, |_| true).await;
        task
    }

    /// One that closing could not clean up.
    async fn left(&self) -> String {
        let task = self.done().await;
        *self.places.cleans.lock().unwrap() = Some(Err("git said no".into()));
        self.lead("close", json!({"task": task, "how": "kept"}))
            .await
            .unwrap();
        *self.places.cleans.lock().unwrap() = None;
        assert!(self.view(&task).await.worktree.is_some());
        task
    }

    fn swept(&self) -> Vec<String> {
        std::mem::take(&mut *self.places.swept.lock().unwrap())
    }

    async fn kept(&self, task: &str) -> Option<String> {
        self.crew.task_detail(task).await.unwrap().kept
    }
}

#[tokio::test(start_paused = true)]
async fn what_closing_left_is_cleaned_up_later() {
    let fixture = fixture().await;
    let task = fixture.left().await;
    assert_eq!(fixture.kept(&task).await.as_deref(), Some("git said no"));
    fixture.crew.sweep().await;
    assert_eq!(fixture.swept(), [task.as_str()]);
    assert_eq!(fixture.view(&task).await.worktree, None);
    assert_eq!(fixture.kept(&task).await, None);
    fixture.crew.sweep().await;
    assert!(fixture.swept().is_empty(), "it is gone");
}

#[tokio::test(start_paused = true)]
async fn what_cannot_go_is_said_once_and_tried_again_later_each_time() {
    let fixture = fixture().await;
    let task = fixture.left().await;
    let stays = Swept::Cleaned(Cleaned {
        is_gone: false,
        kept: Some("secrets (.env)".into()),
    });
    *fixture.places.sweeps.lock().unwrap() = Some(Ok(stays));
    for wait in [HOUR, 6 * HOUR, 24 * HOUR] {
        fixture.crew.sweep().await;
        assert_eq!(fixture.swept(), [task.as_str()]);
        assert!(fixture.view(&task).await.worktree.is_some());
        tokio::time::sleep(wait - Duration::from_secs(60)).await;
        fixture.crew.sweep().await;
        assert!(fixture.swept().is_empty(), "not before {wait:?}");
        tokio::time::sleep(Duration::from_secs(120)).await;
    }
    assert_eq!(fixture.kept(&task).await.as_deref(), Some("secrets (.env)"));
    let said = fixture.crew.task_detail(&task).await.unwrap().history;
    let said = said
        .iter()
        .filter(|event| event.text.as_deref() == Some("secrets (.env)"));
    assert_eq!(said.count(), 1);
    // Nobody's Linux is up: not counted, and looked at again at once.
    *fixture.places.sweeps.lock().unwrap() = Some(Ok(Swept::NotNow));
    for _ in 0..2 {
        fixture.crew.sweep().await;
        assert_eq!(fixture.swept(), [task.as_str()]);
    }
}

#[tokio::test(start_paused = true)]
async fn a_task_that_goes_on_keeps_its_worktree() {
    let fixture = fixture().await;
    let task = fixture.left().await;
    // It is looked at when the message comes.
    let gate = fixture.places.close_gate();
    let sweeping = {
        let crew = std::sync::Arc::clone(&fixture.crew);
        tokio::spawn(async move { crew.sweep().await })
    };
    tokio::time::sleep(Duration::from_millis(50)).await;
    fixture
        .lead("send", json!({"task": task, "text": "one more"}))
        .await
        .unwrap();
    fixture.until(&task, CrewTaskState::Working).await;
    gate.add_permits(10);
    sweeping.await.unwrap();
    assert!(fixture.swept().is_empty());
    assert!(fixture.view(&task).await.worktree.is_some());
}

#[tokio::test(start_paused = true)]
async fn nothing_is_cleaned_up_while_all_is_paused() {
    let fixture = fixture().await;
    let task = fixture.left().await;
    fixture.crew.pause_all().await.unwrap();
    fixture.crew.sweep().await;
    assert!(fixture.swept().is_empty());
    fixture.crew.resume_all().await.unwrap();
    fixture.crew.sweep().await;
    assert_eq!(fixture.swept(), [task]);
}

#[tokio::test(start_paused = true)]
async fn an_archived_goals_worktree_goes_once_nothing_of_it_runs() {
    let fixture = fixture().await;
    let (_, run) = fixture.playing("Front").await;
    {
        let mut state = fixture.crew.state();
        let goal = state.goals.get_mut(&fixture.goal).unwrap();
        goal.worktree = Some("/r/.claude/worktrees/cm-goal-x".into());
        goal.state = cm_proto::CrewGoalState::Idle;
    }
    fixture.crew.sweep().await;
    fixture
        .crew
        .update_goal(UpdateCrewGoal {
            goal: fixture.goal.clone(),
            title: None,
            is_archived: Some(true),
            base: None,
        })
        .await
        .unwrap();
    fixture.crew.sweep().await;
    assert!(fixture.swept().is_empty(), "not archived, then a task runs");
    run.end(End::Exited {
        detail: "gone".into(),
    });
    tokio::time::sleep(Duration::from_secs(1)).await;
    fixture.crew.sweep().await;
    assert_eq!(fixture.swept(), [fixture.goal.as_str()]);
    assert!(fixture.crew.state().goals[&fixture.goal].worktree.is_none());
}

#[tokio::test(start_paused = true)]
async fn a_deleted_projects_closed_tasks_are_cleaned_up() {
    let fixture = fixture().await;
    let task = fixture.left().await;
    let open = fixture.done().await;
    fixture.crew.delete_project(&fixture.project).await.unwrap();
    for _ in 0..200 {
        if !fixture.places.swept.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    tokio::time::sleep(Duration::from_secs(60)).await;
    let swept = fixture.swept();
    assert!(swept.contains(&task) && !swept.contains(&open), "{swept:?}");
}

/// 62E8RQXZ-6.
#[tokio::test(start_paused = true)]
async fn what_a_done_task_left_is_committed_once_its_run_ended() {
    let fixture = fixture().await;
    *fixture.places.commits.lock().unwrap() = Committed {
        is_committed: true,
        left_out: Some("secrets (.env) were not committed".into()),
    };
    let (task, run) = fixture.playing("Codex").await;
    fixture
        .member(
            &task,
            "report",
            json!({"outcome": "succeeded", "summary": "All done."}),
        )
        .await
        .unwrap();
    run.turn_ended("All done.").await;
    let done = fixture.until(&task, CrewTaskState::Done).await;
    assert_eq!(done.outcome, Some(CrewOutcome::Succeeded));
    assert!(fixture.places.committed.lock().unwrap().is_empty());
    run.end(End::Stopped);
    for _ in 0..200 {
        if !fixture.places.committed.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(*fixture.places.committed.lock().unwrap(), [task.as_str()]);
    tokio::time::sleep(Duration::from_millis(50)).await;
    let read = fixture.lead("read", json!({"task": task})).await.unwrap();
    assert_eq!(read["task"]["branch"], format!("cm/{task}"));
    assert_eq!(
        read["task"]["worktree"],
        format!(".claude/worktrees/{task}")
    );
    assert!(read.to_string().contains("secrets (.env)"), "{read}");
}

impl Fixture {
    /// The closed task as one of before the rewrite, whose id is shorter.
    async fn as_old(&self, task: &str) -> String {
        let (old, from) = (task[..5].to_owned(), task.to_owned());
        let id = old.clone();
        self.store
            .call(move |store| {
                let mut record = store.crew_task(&from)?.expect("the store has it");
                let worktree = record.worktree.clone().expect("it has one");
                store.forget_crew_worktree(&from, &worktree)?;
                record.id.clone_from(&id);
                store.add_crew_tasks(&[(record, "spec".into())])?;
                for entry in store.crew_history(&from)? {
                    store.add_crew_history(&id, &entry)?;
                }
                Ok(())
            })
            .await
            .unwrap();
        old
    }
}

/// The owner's decision of 2026-12-02: nothing of before the rewrite is removed unasked.
#[tokio::test(start_paused = true)]
async fn what_old_tasks_left_goes_only_once_the_person_agreed() {
    let fixture = fixture().await;
    let new = fixture.left().await;
    let old = fixture.left().await;
    let old = fixture.as_old(&old).await;
    fixture.crew.sweep().await;
    assert_eq!(fixture.swept(), [new.as_str()]);
    let listed = fixture.crew.old_worktrees(&fixture.project).await.unwrap();
    assert_eq!((listed.total, listed.is_agreed), (1, false));
    assert_eq!(listed.tasks[0].task, old);
    assert!(!listed.tasks[0].folder.contains('/'));
    assert_eq!(listed.tasks[0].kept.as_deref(), Some("git said no"));

    // It stays when it is tried: said, and tried again when the person asks again.
    let stays = Swept::Cleaned(Cleaned {
        is_gone: false,
        kept: Some("secrets (.env)".into()),
    });
    *fixture.places.sweeps.lock().unwrap() = Some(Ok(stays));
    let agreed = fixture
        .crew
        .clean_old_worktrees(&fixture.project)
        .await
        .unwrap();
    assert!(agreed.is_agreed);
    fixture.crew.sweep().await;
    assert_eq!(fixture.swept(), [old.as_str()]);
    fixture.crew.sweep().await;
    assert!(fixture.swept().is_empty(), "later");
    let listed = fixture.crew.old_worktrees(&fixture.project).await.unwrap();
    assert_eq!(listed.tasks[0].kept.as_deref(), Some("secrets (.env)"));
    *fixture.places.sweeps.lock().unwrap() = None;
    fixture
        .crew
        .clean_old_worktrees(&fixture.project)
        .await
        .unwrap();
    fixture.crew.sweep().await;
    assert_eq!(fixture.swept(), [old.as_str()]);
    let listed = fixture.crew.old_worktrees(&fixture.project).await.unwrap();
    assert_eq!((listed.total, listed.tasks.len()), (0, 0));
    assert!(fixture.crew.old_worktrees("gzzzzz").await.is_err());
}

#[tokio::test(start_paused = true)]
async fn a_deleted_project_leaves_what_the_person_did_not_agree_to() {
    let fixture = fixture().await;
    let old = fixture.left().await;
    let old = fixture.as_old(&old).await;
    let new = fixture.left().await;
    fixture.crew.delete_project(&fixture.project).await.unwrap();
    tokio::time::sleep(Duration::from_secs(60)).await;
    let swept = fixture.swept();
    assert!(swept.contains(&new) && !swept.contains(&old), "{swept:?}");
}

/// More than a page that stays does not keep the rest from its turn.
#[tokio::test(start_paused = true)]
async fn every_closed_task_has_its_turn_in_a_round() {
    let fixture = fixture().await;
    let first = fixture.left().await;
    let record = {
        let id = first.clone();
        let read = fixture.store.call(move |store| store.crew_task(&id)).await;
        read.unwrap().unwrap()
    };
    let more: Vec<_> = (0..450)
        .map(|number| {
            let mut record = record.clone();
            record.id = format!("tz{number:04}");
            (record, "spec".to_owned())
        })
        .collect();
    fixture
        .store
        .call(move |store| store.add_crew_tasks(&more))
        .await
        .unwrap();
    let stays = Swept::Cleaned(Cleaned {
        is_gone: false,
        kept: Some("why".into()),
    });
    *fixture.places.sweeps.lock().unwrap() = Some(Ok(stays));
    fixture.crew.sweep().await;
    assert_eq!(fixture.swept().len(), 451);
}
