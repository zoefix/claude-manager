//! Handing a task in: what is kept of it, and the person's command, run in the background.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cm_proto::{CrewEventKind, CrewHandIn, CrewHandInState};
use jiff::Timestamp;
use tokio_util::sync::CancellationToken;

use super::back::Rejecter;
use super::command::{self, Failed, Ran, Run};
use super::output;
use crate::crew::Crew;
use crate::crew::actions::{By, Claim};
use crate::team::stream;

/// How long the hand-in command may take.
const LIMIT: Duration = Duration::from_secs(10 * 60);
const MAX_TITLE_CHARS: usize = 200;

const TOO_SLOW: &str = "the hand-in command did not finish within 10 minutes and was stopped; look at the project's queue before handing it in again";

impl Crew {
    /// Hands `commit`, the tip of the claimed task's branch, in; the command runs on after
    /// this. Not when a message came for the task since: whether it was handed in.
    pub(in crate::crew) async fn hand_in(
        self: &Arc<Self>,
        claim: &Claim<'_>,
        id: &str,
        commit: String,
        by: By,
    ) -> bool {
        let by_hand = self
            .hand_in_commands(id)
            .is_none_or(|commands| commands.status.is_none());
        let at = Timestamp::now();
        let mut hand_in = CrewHandIn {
            state: CrewHandInState::Sending,
            id: None,
            position: None,
            reason: None,
            commit: Some(commit.clone()),
            merged_commit: None,
            by_hand,
            is_released: false,
            at,
            checked_at: None,
            returned: 0,
        };
        // In one step with the look, so that no message gets between them.
        let is_taken = self.edit(id, |task| {
            let is_free = !claim.heard(task);
            if is_free {
                // Rejections that went back to its member count over all its hand-ins.
                hand_in.returned = task.hand_in.as_ref().map_or(0, |before| before.returned);
                task.hand_in = Some(hand_in);
            }
            is_free
        });
        if is_taken != Some(true) {
            return false;
        }
        self.hand_ins.handed(id, by);
        self.keep(id).await;
        self.publish_dependents(id);
        self.note(
            id,
            CrewEventKind::HandedIn,
            Some(by.speaker()),
            Some(commit),
        )
        .await;
        self.send_hand_in(id.to_owned(), at);
        self.kick();
        true
    }

    fn send_hand_in(self: &Arc<Self>, id: String, at: Timestamp) {
        let cancel = self.hand_ins.begin(&id, &self.closing);
        let crew = Arc::clone(self);
        self.spawn(async move {
            let Some(command) = crew.hand_in_commands(&id).map(|commands| commands.command) else {
                let reason = "the project hands nothing in any more".to_owned();
                crew.sent(&id, at, Err(reason)).await;
                return;
            };
            let outcome = match crew.run_for(&id, &command, LIMIT, &cancel).await {
                Ok(ran) => outcome(&ran),
                Err(Failed::TooSlow) => Err(TOO_SLOW.to_owned()),
                Err(Failed::Start(problem)) => {
                    Err(format!("the hand-in command could not run: {problem}"))
                }
                // Withdrawn, or Claude Manager closes.
                Err(Failed::Cancelled) => return,
            };
            crew.sent(&id, at, outcome).await;
        });
    }

    /// What came of the hand-in command of the hand-in made at `at`: the project's id of it,
    /// or why it was not taken.
    async fn sent(
        self: &Arc<Self>,
        id: &str,
        at: Timestamp,
        outcome: Result<Option<String>, String>,
    ) {
        // A mark by hand under way, which may yet fail, goes first.
        let _changing = self.hand_ins.changing(id).await;
        let is_sending = self
            .hand_in_of(id)
            .is_some_and(|hand_in| hand_in.at == at && hand_in.state == CrewHandInState::Sending);
        if !is_sending {
            return;
        }
        match outcome {
            Ok(project_id) => {
                self.change_pending(id, at, |hand_in| {
                    if hand_in.state == CrewHandInState::Sending {
                        hand_in.state = CrewHandInState::Queued;
                        hand_in.id = project_id;
                    }
                })
                .await;
                self.hand_ins.wake.notify_one();
            }
            Err(reason) => {
                self.reject_hand_in(id, at, Some(&reason), Rejecter::Command)
                    .await;
            }
        }
    }

    pub(super) fn hand_in_of(&self, id: &str) -> Option<CrewHandIn> {
        self.state().tasks.get(id)?.hand_in.clone()
    }

    /// Runs one of the project's commands for the task, in its repository.
    pub(super) async fn run_for(
        &self,
        id: &str,
        command: &str,
        limit: Duration,
        cancel: &CancellationToken,
    ) -> Result<Ran, Failed> {
        let Some((variables, cwd)) = self.hand_in_variables(id) else {
            return Err(Failed::Start("the task is not open".into()));
        };
        let mut env = self.team.computer().environment().await;
        env.retain(|(name, _)| !name.starts_with("CM_"));
        env.extend(variables);
        let run = Run {
            shell: self.hand_ins.shell(),
            command,
            cwd: &cwd,
            env,
            limit,
            runs: &self.hand_ins.runs,
        };
        command::run(run, cancel).await
    }

    /// The task as its commands get it, and the repository they run in.
    fn hand_in_variables(&self, id: &str) -> Option<(Vec<(String, String)>, PathBuf)> {
        let state = self.state();
        let task = state.tasks.get(id)?;
        let goal = state.goals.get(&task.goal)?;
        let repository = goal
            .repository
            .clone()
            .unwrap_or_else(|| goal.folder.clone());
        let hand_in = task.hand_in.as_ref();
        let title = stream::clean(&task.title, MAX_TITLE_CHARS);
        let text = |value: &Option<String>| value.clone().unwrap_or_default();
        let variables = [
            ("CM_TASK_ID", task.id.clone()),
            ("CM_TASK_TITLE", title),
            ("CM_TASK_REF", text(&task.reference)),
            ("CM_BRANCH", text(&task.branch)),
            ("CM_WORKTREE", text(&task.worktree)),
            ("CM_BASE", text(&task.base)),
            (
                "CM_COMMIT",
                hand_in
                    .and_then(|each| each.commit.clone())
                    .unwrap_or_default(),
            ),
            ("CM_GOAL_BRANCH", text(&goal.branch)),
            ("CM_PROJECT_DIR", repository.clone()),
            (
                "CM_HAND_IN_ID",
                hand_in.and_then(|each| each.id.clone()).unwrap_or_default(),
            ),
        ];
        let variables = variables
            .into_iter()
            // A variable holds no NUL.
            .map(|(name, value)| (name.to_owned(), value.replace('\0', "")))
            .collect();
        Some((variables, PathBuf::from(repository)))
    }
}

/// The project's id of it from a command that took it, or why it did not.
fn outcome(ran: &Ran) -> Result<Option<String>, String> {
    if ran.code == Some(0) {
        Ok(output::hand_in_id(&ran.stdout))
    } else {
        Err(output::failure(ran))
    }
}
