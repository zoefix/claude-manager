//! A lead's `goals`, and `move` with `goal` (`docs/crew.md`〈駕駛員開的目標〉).

use cm_proto::{ApiError, CrewGoal};
use serde_json::{Value, json};

use super::lead::Lead;
use super::lead_answers as answers;
use super::lead_args::{Goals, Move};
use super::lead_more::{Target, target};
use crate::crew::actions::By;
use crate::crew::directory::validate::invalid;
use crate::crew::lead_goals::Opening;
use crate::team::stream::clean;

const OPENED: &str = "Its pilot takes it up with your brief; the person was told and may rename or archive it. Hand it tasks of yours with move and goal, or go on here.";

impl Lead<'_> {
    /// A goal as a lead sees it among the project's; its lead is named by its card.
    fn row(&self, goal: &CrewGoal) -> Value {
        let counts = &goal.counts;
        let open = counts.needs_you + counts.working + counts.waiting + counts.for_lead;
        let lead = self.crew.lead_card_name(&goal.id);
        let mut row = json!({
            "id": goal.id,
            "title": clean(&goal.title, 80),
            "state": goal.state,
            "lead": lead.map(|name| clean(&name, 80)),
            "open_tasks": open,
        });
        if goal.id == self.goal {
            row["yours"] = json!(true);
        }
        row
    }

    pub(super) async fn goals(&self, goals: Goals) -> Result<Value, ApiError> {
        match (goals.title, goals.brief) {
            (Some(title), Some(brief)) => {
                let _begun = self.call.begin().await?;
                let opening = Opening {
                    title,
                    brief,
                    lead: goals.lead,
                    base: goals.base,
                };
                let goal = self.crew.open_goal_by_lead(self.goal, opening).await?;
                Ok(json!({"goal": self.row(&goal), "next": OPENED}))
            }
            (None, None) if goals.lead.is_none() && goals.base.is_none() => self.list_goals(),
            _ => Err(invalid(
                "title",
                "with_brief",
                "give title and brief (and lead: a pilot card, base: the local branch it starts from, if you want) to open a goal; nothing to list them",
            )),
        }
    }

    fn list_goals(&self) -> Result<Value, ApiError> {
        let room = self.crew.goal_room(self.goal)?;
        let goals = self.crew.goals(&self.project()?)?;
        let rows: Vec<Value> = goals
            .iter()
            .filter(|goal| !goal.is_archived)
            .map(|goal| self.row(goal))
            .collect();
        let next = if !room.is_on {
            "The person turned off that pilots open goals here; move can still hand tasks to these."
        } else if room.open >= room.most {
            "No more goals now: as many are open as the person allows. move can hand tasks to these."
        } else {
            "Open one with title and brief for work that is its own; move with goal hands tasks to one."
        };
        Ok(json!({
            "goals": rows,
            "may_open": room.is_on && room.open < room.most,
            "open": room.open,
            "most": room.most,
            "next": next,
        }))
    }

    /// `move` with `goal`: the tasks, not under way, go to another goal of the project.
    pub(super) async fn move_to_goal(&self, moving: Move) -> Result<Value, ApiError> {
        let Some(goal) = moving.goal else {
            return Err(invalid("goal", "missing", "give goal"));
        };
        if moving.member.is_some() || moving.tier.is_some() {
            return Err(invalid(
                "goal",
                "one_of",
                "give member (and tier), or goal, not both",
            ));
        }
        let (ids, is_one) = match target(moving.task, moving.tasks)? {
            Target::One(task) => (vec![task], true),
            Target::Many(tasks) => (tasks, false),
        };
        let mut rows = Vec::with_capacity(ids.len());
        let mut moved = Vec::new();
        {
            let _begun = self.call.begin().await?;
            for id in ids {
                let outcome = match self.own(&id).await {
                    Ok(_) => self.crew.move_to_goal(&id, &goal, By::Lead).await,
                    Err(error) => Err(error),
                };
                match outcome {
                    Ok(task) => {
                        moved.push(task.id.clone());
                        rows.push(answers::row(&task));
                    }
                    Err(error) if is_one => return Err(error),
                    Err(error) => rows.push(json!({"id": clean(&id, 20), "error": error.message})),
                }
            }
        }
        if !moved.is_empty() {
            self.crew.tell_moved_in(self.goal, &goal, moved).await;
        }
        let next = "They are that goal's now: its pilot hears of them. Go on with the rest here.";
        if is_one && let Some(task) = rows.pop() {
            return Ok(json!({"task": task, "next": next}));
        }
        Ok(json!({"results": rows, "next": next}))
    }
}
