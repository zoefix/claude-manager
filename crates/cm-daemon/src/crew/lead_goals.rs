//! What a lead does with its project's other goals (`docs/crew.md`〈駕駛員開的目標〉): it opens one,
//! which the person is told of and may rename or archive, unless they turned that off or the
//! project has as many open as they allow; and it moves tasks that are not under way to another,
//! as long as nothing of its own goal's that has not landed goes along and nothing open there
//! waits on them or for them.

use std::sync::Arc;

use cm_proto::{
    ApiError, CrewEventKind, CrewGoal, CrewMember, CrewTask, CrewTaskState, CrewWorkspace,
    UpdateCrewGoal,
};

use super::actions::By;
use super::asks::notice::not_a_notice;
use super::board::state::Refused;
use super::directory::validate::{self, invalid};
use super::directory::{Project, project_not_found};
use super::git::TaskGit;
use super::goals::{Goal, MAX_TITLE_CHARS, NewGoal, goal_not_found};
use super::news::News;
use super::persist::{history_entry_by, refused, task_not_found};
use super::{Crew, State, words};

/// Longest brief of a goal a lead opens, in bytes.
const MAX_BRIEF_BYTES: usize = 32 * 1024;

/// How things stand in `project` for its leads to open a goal, as `state` has it.
pub(super) fn room_in(state: &State, project: &str) -> Option<Room> {
    let view = &state.project(project)?.view;
    let goals = state.goals.values();
    let open = goals
        .filter(|goal| goal.project == project && !goal.is_archived)
        .count();
    Some(Room {
        is_on: view.leads_open_goals,
        open,
        most: usize::try_from(view.max_open_goals).unwrap_or(usize::MAX),
    })
}

/// A task that cannot move now, and why.
fn not_now(why: String) -> ApiError {
    ApiError::invalid_request(why).with_param("reason", "not_now")
}

/// The lead card `goal`'s lead works as, else the one wanted for it.
fn lead_card<'a>(project: &'a Project, goal: &Goal) -> Option<&'a CrewMember> {
    let working = goal.lead.as_ref().and_then(|worker| {
        let mut cards = project.view.members.iter();
        cards.find(|card| card.is_lead && card.worker == *worker)
    });
    working.or_else(|| project.member(goal.wanted.as_deref()?))
}

/// A goal a lead opens.
pub(super) struct Opening {
    pub(super) title: String,
    pub(super) brief: String,
    /// A lead card's name; absent: the card of the lead that opens it.
    pub(super) lead: Option<String>,
    /// The local branch it starts from; absent: the folder's when its first task starts.
    pub(super) base: Option<String>,
}

/// How many goals a project has open, and how many its leads may reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Room {
    pub(super) is_on: bool,
    pub(super) open: usize,
    pub(super) most: usize,
}

impl Room {
    /// Why a lead opens no goal now.
    pub(super) fn refusal(self) -> Option<ApiError> {
        if !self.is_on {
            return Some(refused(&Refused(
                "the person turned off that pilots open goals in this project; ask them with ask_user, or go on in this goal",
            )));
        }
        (self.open >= self.most).then(|| {
            invalid(
                "title",
                "too_many_goals",
                format!(
                    "the project has {} goals open, as many as pilots may reach ({}); finish or have the person archive some, or ask them to allow more",
                    self.open, self.most
                ),
            )
            .with_param("limit", self.most)
        })
    }
}

impl Crew {
    /// How things stand for `goal`'s lead to open another.
    pub(super) fn goal_room(&self, goal: &str) -> Result<Room, ApiError> {
        let state = self.state();
        let found = state.goals.get(goal).ok_or_else(|| goal_not_found(goal))?;
        room_in(&state, &found.project).ok_or_else(|| project_not_found(&found.project))
    }

    /// The name of `goal`'s lead card, as leads call each other.
    pub(super) fn lead_card_name(&self, goal: &str) -> Option<String> {
        let state = self.state();
        let goal = state.goals.get(goal)?;
        let card = lead_card(state.project(&goal.project)?, goal)?;
        Some(card.name.clone())
    }

    /// `from`'s lead opens a goal of its project, in the same folder; the person is told.
    pub(super) async fn open_goal_by_lead(
        self: &Arc<Self>,
        from: &str,
        opening: Opening,
    ) -> Result<CrewGoal, ApiError> {
        let title = validate::line("title", &opening.title, MAX_TITLE_CHARS)?;
        validate::no_secret("title", &title)?;
        // Another lead's first message names it: it cannot pose as Claude Manager's words there.
        let title = not_a_notice(&title);
        let brief = words::plain("brief", &opening.brief)?;
        let brief = validate::text("brief", &brief, MAX_BRIEF_BYTES)?;
        if brief.is_empty() {
            return Err(invalid(
                "brief",
                "empty",
                "give the goal a brief: it is all its pilot knows",
            ));
        }
        validate::no_secret("brief", &brief)?;
        if let Some(refusal) = self.goal_room(from)?.refusal() {
            return Err(refusal);
        }
        let (mut made, from_title) = {
            let state = self.state();
            let goal = state.goals.get(from).ok_or_else(|| goal_not_found(from))?;
            let project = state
                .project(&goal.project)
                .ok_or_else(|| project_not_found(&goal.project))?;
            let folder = Self::goal_folder(project, Some(&goal.folder))?;
            let wanted = match &opening.lead {
                Some(name) => {
                    let card = project
                        .member_named(name)
                        .filter(|card| card.is_lead)
                        .ok_or_else(|| {
                            invalid(
                                "lead",
                                "unknown_member",
                                "the project has no pilot card of that name; members lists them",
                            )
                        })?;
                    Some(card.id.clone())
                }
                None => lead_card(project, goal).map(|card| card.id.clone()),
            };
            let made = NewGoal {
                project: goal.project.clone(),
                title,
                folder,
                wanted,
                is_by_lead: true,
                base: None,
            };
            (made, goal.title.clone())
        };
        if let Some(base) = &opening.base {
            let project = self.project(&made.project)?;
            made.base = self.chosen_base(&project, &made.folder, base).await?;
        }
        let id = self.make_goal(made).await?;
        tracing::info!(goal = %id, from, "a lead opened a goal");
        let text = super::lead::opened(&from_title, from, &brief);
        let taken = match self.tell_new_goal(&id, &from_title).await {
            Ok(()) => self.take_goal_up(&id, text, Vec::new()).await,
            Err(error) => Err(error),
        };
        if let Err(error) = taken {
            self.put_away(&id).await;
            return Err(error);
        }
        self.goal_view(&id)
    }

    /// A goal a lead opened that the person could not be told of, or that could not be taken
    /// up: its notice settled, archived.
    async fn put_away(self: &Arc<Self>, id: &str) {
        self.settle_new_goal(id, None).await;
        let archive = UpdateCrewGoal {
            goal: id.to_owned(),
            title: None,
            is_archived: Some(true),
            base: None,
        };
        if let Err(error) = self.update_goal(archive).await {
            tracing::warn!(goal = id, code = %error.code, "could not archive a goal a lead opened");
        }
    }

    /// Moves a task that is not under way from its goal to another goal of its project.
    pub(super) async fn move_to_goal(
        self: &Arc<Self>,
        id: &str,
        to: &str,
        by: By,
    ) -> Result<CrewTask, ApiError> {
        if !self.state().tasks.contains_key(id) {
            self.closed_task(id).await?;
            return Err(refused(&Refused(
                "the task is closed; it stays in its goal",
            )));
        }
        let (from, to_title) = {
            let state = self.state();
            let task = state.tasks.get(id).ok_or_else(|| task_not_found(id))?;
            let target = state
                .goals
                .get(to)
                .filter(|goal| goal.project == task.project)
                .ok_or_else(|| {
                    invalid(
                        "goal",
                        "unknown_goal",
                        "the project has no such goal; goals lists them",
                    )
                })?;
            let is_reviewed = state.tasks.values().any(|other| {
                other
                    .review
                    .as_ref()
                    .is_some_and(|review| review.of == task.id)
            });
            let why = if target.is_archived {
                Some("that goal is archived")
            } else if target.id == task.goal {
                Some("the task is in that goal already")
            } else if task.review.is_some() {
                Some("a review stays with the goal of the task it reviews")
            } else if is_reviewed {
                Some("a review of it is open here; close the review first")
            } else if task.variant.is_some() {
                Some("a variant stays with the others of its fan-out")
            } else if task.live.hold.is_some() {
                Some("it waits for a condition of its own; stop it first")
            } else if task.workspace == CrewWorkspace::Goal && task.started_at.is_some() {
                Some("it worked in this goal's worktree; hand the work out anew in the other goal")
            } else {
                None
            };
            if let Some(why) = why {
                return Err(refused(&Refused(why)));
            }
            // What is open of this goal and waits on it, or that it waits on, would wait across
            // goals: neither lead would see all of it.
            let is_open_here = |other: &&super::board::Task| {
                other.goal == task.goal && other.state != CrewTaskState::Closed
            };
            let waits_on: Vec<&str> = task
                .depends_on
                .iter()
                .filter(|other| state.tasks.get(*other).as_ref().is_some_and(is_open_here))
                .map(String::as_str)
                .collect();
            if !waits_on.is_empty() {
                return Err(not_now(format!(
                    "it waits for {} of this goal; take them out of its depends_on with update first, or move it once they are merged or closed",
                    waits_on.join(", ")
                )));
            }
            let waited_by: Vec<&str> = state
                .tasks
                .values()
                .filter(is_open_here)
                .filter(|other| other.depends_on.contains(&task.id))
                .map(|other| other.id.as_str())
                .collect();
            if !waited_by.is_empty() {
                let (wait, whose) = if waited_by.len() == 1 {
                    ("waits", "its")
                } else {
                    ("wait", "their")
                };
                return Err(not_now(format!(
                    "{} of this goal {wait} for it; take it out of {whose} depends_on with update first",
                    waited_by.join(", ")
                )));
            }
            (task.goal.clone(), target.title.clone())
        };
        self.check_not_pending(id)?;
        let states = [
            CrewTaskState::Waiting,
            CrewTaskState::Stopped,
            CrewTaskState::Done,
        ];
        let _claim = self.claim(id, &states).await?;
        self.leaves_nothing_behind(id, &from, to).await?;
        // Its history says when it came: for this goal's landing it is new work from then on.
        let note = format!("to goal “{to_title}” ({to})");
        let entry = history_entry_by(CrewEventKind::Moved, &by, Some(note));
        if !self.move_with_asks(id, &from, to, entry).await? {
            return Err(task_not_found(id));
        }
        self.edit(id, |task| task.goal = to.to_owned());
        self.keep(id).await;
        // What it was asked on the old goal's board goes to that goal's pilot.
        self.board_withdraw(id).await;
        self.publish_counts(&from);
        self.task_view(id).await
    }

    /// Tells `to`'s lead of the tasks `from`'s lead moved there.
    pub(super) async fn tell_moved_in(&self, from: &str, to: &str, tasks: Vec<String>) {
        let Ok(title) = self.goal_view(from).map(|goal| goal.title) else {
            return;
        };
        let news = News::MovedIn {
            from: from.to_owned(),
            title,
            tasks,
        };
        self.tell(to, news, true).await;
    }

    /// A task with a branch goes to another goal only where nothing of its goal's branch that
    /// has not landed comes along.
    async fn leaves_nothing_behind(&self, id: &str, from: &str, to: &str) -> Result<(), ApiError> {
        let task = {
            let state = self.state();
            let task = state.tasks.get(id).ok_or_else(|| task_not_found(id))?;
            TaskGit::of(task)
        };
        if task.branch.is_none() && task.base.is_none() && task.from.is_none() {
            return Ok(());
        }
        let (old, new) = (self.goal_git(from)?, self.goal_git(to)?);
        if old.folder != new.folder {
            return Err(refused(&Refused(
                "its branch is in another folder than that goal's; hand the work out anew there",
            )));
        }
        match self.repos.holds_unlanded(old, new, task).await {
            Ok(false) => Ok(()),
            Ok(true) => Err(refused(&Refused(
                "its branch holds work of this goal's that has not landed, which would go along; land this goal first, or hand the work out anew in the other goal",
            ))),
            Err(why) => Err(ApiError::invalid_request(format!(
                "git could not say whether its branch holds work of this goal's ({why}); it stays here"
            ))),
        }
    }
}

#[cfg(test)]
#[path = "lead_goals_tests.rs"]
mod tests;
