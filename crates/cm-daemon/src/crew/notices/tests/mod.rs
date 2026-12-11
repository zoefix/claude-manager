//! What each notice would post, with the crew, its engines and git the test plays. The tasks of
//! a goal wait for one that works; each test sets them as it needs.

mod merges;
mod overlaps;
mod rounds;
mod stalls;

use cm_proto::{CrewBoardFact, CrewTaskState, CrewWorkspace, TeamChangedFile};
use jiff::Timestamp;
use serde_json::{Value, json};

use super::merged::Telling;
use crate::crew::board::Task;
use crate::crew::tests::play::Played;
use crate::crew::tests::{Fixture, fixture};
use crate::crew::threads::SystemPost;

struct Board {
    fixture: Fixture,
    blocker: String,
    /// The blocker's run, which goes on.
    _run: Played,
}

async fn board() -> Board {
    let fixture = fixture().await;
    let blocker = fixture.start("Codex").await;
    let run = fixture.engines.next().await;
    run.started("s-0").await;
    fixture.until(&blocker, CrewTaskState::Working).await;
    fixture.until_branch().await;
    Board {
        fixture,
        blocker,
        _run: run,
    }
}

impl Board {
    /// A task of the goal's that waits for the blocker, as `more` says.
    async fn task(&self, more: Value) -> String {
        self.task_of(&self.fixture.goal, "Codex", more).await
    }

    async fn task_of(&self, goal: &str, member: &str, mut more: Value) -> String {
        let mut item = json!({"title": "Do it", "spec": "All of it.", "member": member});
        if goal == self.fixture.goal {
            more["depends_on"] = json!([self.blocker]);
        }
        for (name, value) in more.as_object().unwrap() {
            item[name] = value.clone();
        }
        let answer = self
            .fixture
            .crew
            .call_lead_tool(goal, "start", json!({"tasks": [item]}))
            .await
            .unwrap();
        answer["tasks"][0]["id"]
            .as_str()
            .unwrap_or_else(|| panic!("{answer}"))
            .to_owned()
    }

    fn edit(&self, id: &str, change: impl FnOnce(&mut Task)) {
        let mut state = self.fixture.crew.state();
        change(state.tasks.get_mut(id).unwrap());
    }

    /// It started, and works on in a worktree of its own.
    fn started(&self, id: &str) {
        self.edit(id, |task| {
            task.started_at = Some(Timestamp::UNIX_EPOCH);
            task.branch = Some(format!("cm/{}", task.id));
            task.base = Some("a".repeat(40));
            task.worktree = Some(format!("/work/{}", task.id));
        });
    }

    /// It started, in the goal's worktree.
    fn started_in_goal(&self, id: &str) {
        self.edit(id, |task| {
            task.started_at = Some(Timestamp::UNIX_EPOCH);
            task.workspace = CrewWorkspace::Goal;
        });
    }

    /// What the store recorded it changed, and what git says it changed now.
    async fn changed(&self, id: &str, paths: &[&str]) {
        let paths: Vec<String> = paths.iter().map(|path| (*path).to_owned()).collect();
        let files = paths
            .iter()
            .map(|path| TeamChangedFile {
                path: path.clone(),
                added: Some(1),
                removed: Some(0),
            })
            .collect();
        self.fixture
            .places
            .changed_by
            .lock()
            .unwrap()
            .insert(id.to_owned(), files);
        let wanted = id.to_owned();
        self.fixture
            .store
            .call(move |store| store.set_crew_task_paths(&wanted, &paths))
            .await
            .unwrap();
    }

    fn set_project(&self, change: impl FnOnce(&mut cm_proto::CrewProject)) {
        let mut state = self.fixture.crew.state();
        let project = state
            .projects
            .iter_mut()
            .find(|project| project.view.id == self.fixture.project)
            .unwrap();
        change(&mut project.view);
    }

    fn goal_title(&self, goal: &str) -> String {
        self.fixture.crew.goal_view(goal).unwrap().title
    }
}

fn posts(tellings: Vec<Telling>) -> Vec<SystemPost> {
    tellings.into_iter().map(|telling| telling.post).collect()
}

fn kind(post: &SystemPost) -> Option<CrewBoardFact> {
    post.fact.as_ref().map(|fact| fact.kind)
}

fn about(post: &SystemPost) -> Option<&str> {
    post.fact.as_ref().and_then(|fact| fact.task.as_deref())
}
