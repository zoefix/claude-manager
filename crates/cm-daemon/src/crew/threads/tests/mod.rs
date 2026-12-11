//! The board in a crew with engines, git and a lead the test plays (`crew::tests`).
#![cfg(unix)]

mod answers;
mod delivery;
mod fixes;
mod limits;
mod routing;

use cm_proto::{CrewPostKind, CrewTaskState};
use serde_json::json;

use super::{NewPost, Posted};
use crate::crew::board::Stage;
use crate::crew::tests::Fixture;

/// A post of `kind` with `text`, to the tasks or names in `to`.
pub(super) fn post(kind: CrewPostKind, text: &str, to: &[&str]) -> NewPost {
    NewPost {
        kind,
        text: text.into(),
        to: to.iter().map(|name| (*name).to_owned()).collect(),
        is_to_lead: false,
        is_to_all: false,
        paths: Vec::new(),
        thread: None,
    }
}

pub(super) fn answer(thread: &str, text: &str) -> NewPost {
    NewPost {
        thread: Some(thread.into()),
        ..post(CrewPostKind::Answer, text, &[])
    }
}

pub(super) async fn posted(fixture: &Fixture, task: &str, new: NewPost) -> Posted {
    fixture
        .crew
        .board_post(task, new)
        .await
        .unwrap_or_else(|error| panic!("{}", error.message))
}

/// The text of the board digest that waits for the task, and its stage.
pub(super) fn digest(fixture: &Fixture, task: &str) -> Option<(String, Stage)> {
    let state = fixture.crew.state();
    let found = state.tasks.get(task)?;
    found
        .live
        .unread
        .iter()
        .find(|unread| unread.board.is_some())
        .map(|unread| (unread.text.clone(), unread.stage))
}

/// Reports done as a member does.
pub(super) async fn report(fixture: &Fixture, task: &str) -> serde_json::Value {
    fixture
        .member(
            task,
            "report",
            json!({"outcome": "succeeded", "summary": "done"}),
        )
        .await
        .unwrap()
}

pub(super) async fn state_of(fixture: &Fixture, task: &str) -> CrewTaskState {
    fixture.view(task).await.state
}

/// The next run of `task` that starts; the runs of others that start first are kept going.
pub(super) async fn run_of(
    fixture: &Fixture,
    task: &str,
) -> (
    crate::crew::tests::play::Played,
    Vec<crate::crew::tests::play::Played>,
) {
    let mut others = Vec::new();
    loop {
        let run = fixture.engines.next().await;
        if run.spec.task == task {
            return (run, others);
        }
        others.push(run);
    }
}

/// Lets go of the task's run and waits until the crew holds none.
pub(super) async fn without_run(
    fixture: &Fixture,
    task: &str,
    run: crate::crew::tests::play::Played,
) {
    drop(run);
    for _ in 0..2000 {
        let has_run = fixture
            .crew
            .state()
            .tasks
            .get(task)
            .is_some_and(|task| task.live.run.is_some());
        if !has_run {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    panic!("its run never ended");
}
