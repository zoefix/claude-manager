//! What of each goal waits for the person, one item for each thing to act on.

use std::collections::HashSet;

use cm_proto::{
    CrewAskKind, CrewGoalState, CrewGoalWaitReason, CrewInboxItem, CrewInboxKind,
    CrewLandingProblem, CrewLandingState, CrewNext, CrewProblem, CrewRuleState, CrewTaskState,
    CrewUrgency, CrewWaitReason, TeamMemberName, TeamMemberRef,
};
use jiff::Timestamp;

use crate::crew::State;
use crate::crew::board::{Task, is_for_person};
use crate::crew::engine::is_org_settings;
use crate::crew::goals::Goal;
use crate::crew::workers::{Kind, SignIn};

/// What of a goal waits for the person.
#[derive(Default)]
pub(in crate::crew) struct OfGoal {
    pub(in crate::crew) items: Vec<CrewInboxItem>,
    /// The tasks that wait for one of those things.
    pub(in crate::crew) covered: HashSet<String>,
}

impl OfGoal {
    /// Adds an item unless its key is there; then the earlier of the two times stays.
    fn add(&mut self, item: CrewInboxItem) {
        match self.items.iter_mut().find(|found| found.key == item.key) {
            Some(found) => found.at = found.at.min(item.at),
            None => self.items.push(item),
        }
    }
}

fn item(key: String, kind: CrewInboxKind, at: Timestamp) -> CrewInboxItem {
    CrewInboxItem {
        key,
        kind,
        goal: None,
        task: None,
        title: None,
        worker: None,
        text: None,
        detail: None,
        options: Vec::new(),
        recommended: None,
        urgency: CrewUrgency::Normal,
        due: None,
        summary: None,
        passed_on: None,
        script: None,
        rule: None,
        id: None,
        folder: None,
        at,
    }
}

fn of_goal(goal: &Goal, key: String, kind: CrewInboxKind, at: Timestamp) -> CrewInboxItem {
    CrewInboxItem {
        goal: Some(goal.id.clone()),
        title: Some(goal.title.clone()),
        ..item(key, kind, at)
    }
}

impl State {
    pub(in crate::crew) fn goal_inbox(&self, goal: &Goal) -> OfGoal {
        let mut of = OfGoal::default();
        if goal.is_archived {
            return of;
        }
        for task in self.tasks.values().filter(|task| task.goal == goal.id) {
            self.task_items(task, &mut of);
        }
        self.goal_items(goal, &mut of);
        of
    }

    /// The goal's tasks that wait for the person with nothing in its inbox, `of`, about them.
    pub(super) fn beside(&self, goal: &Goal, of: &OfGoal) -> impl Iterator<Item = &Task> {
        self.tasks.values().filter(move |task| {
            task.goal == goal.id
                && task.state != CrewTaskState::Closed
                && !of.covered.contains(&task.id)
                && task.next(self.about(task, false)) == CrewNext::You
        })
    }

    /// How many things of the goal wait for the person: its inbox, and the tasks beside it.
    pub(in crate::crew) fn needs_you(&self, goal: &Goal) -> u32 {
        let of = self.goal_inbox(goal);
        let others = self.beside(goal, &of).count();
        u32::try_from(of.items.len() + others).unwrap_or(u32::MAX)
    }

    /// The project's items, each thing once, in no order yet.
    pub(super) fn project_inbox(&self, project: &str) -> Vec<CrewInboxItem> {
        let mut goals: Vec<&Goal> = self
            .goals
            .values()
            .filter(|goal| goal.project == project)
            .collect();
        goals.sort_by(|left, right| left.id.cmp(&right.id));
        let mut all = OfGoal::default();
        for goal in goals {
            for item in self.goal_inbox(goal).items {
                all.add(item);
            }
        }
        all.items
    }

    fn named(&self, worker: &TeamMemberRef) -> TeamMemberName {
        TeamMemberName {
            worker: worker.clone(),
            name: self.worker_name(worker).unwrap_or_default(),
        }
    }

    fn worker_item(
        &self,
        kind: CrewInboxKind,
        worker: &TeamMemberRef,
        at: Timestamp,
    ) -> CrewInboxItem {
        let word = match kind {
            CrewInboxKind::Authorize => "authorize",
            CrewInboxKind::OrgSettings => "org_settings",
            _ => "sign_in",
        };
        CrewInboxItem {
            worker: Some(self.named(worker)),
            ..item(format!("{word}:{}", worker.key()), kind, at)
        }
    }

    /// What of a sign-in's trouble only the person ends.
    fn persons_trouble(&self, sign_in: &SignIn) -> Option<CrewInboxKind> {
        let worker = self.workers.get(sign_in)?;
        // No check sees whether the settings load now, so a task tries from time to time: the
        // card stays until one gets through.
        if worker.lacks_org_settings() {
            return Some(CrewInboxKind::OrgSettings);
        }
        if !worker.needs_person() {
            return None;
        }
        match worker.kind {
            Kind::Unavailable {
                problem: CrewProblem::NeedsAuthorization,
                ..
            } => Some(CrewInboxKind::Authorize),
            Kind::Unavailable {
                problem: CrewProblem::SignedOut,
                ..
            } => Some(CrewInboxKind::SignIn),
            _ => None,
        }
    }

    fn task_items(&self, task: &Task, of: &mut OfGoal) {
        let about = |key: String, kind: CrewInboxKind, at: Timestamp| CrewInboxItem {
            goal: Some(task.goal.clone()),
            task: Some(task.id.clone()),
            title: Some(task.title.clone()),
            worker: Some(self.named(&task.worker)),
            ..item(key, kind, at)
        };
        let found = match task.state {
            CrewTaskState::Asking => task
                .question
                .as_ref()
                .filter(|question| is_for_person(question))
                .map(|question| {
                    let (kind, word) = if question.command.is_some() {
                        (CrewInboxKind::Approval, "approval")
                    } else {
                        (CrewInboxKind::Question, "question")
                    };
                    let key = format!("{word}:{}:{}", task.id, question.id);
                    // A command 駕駛員 had first is the person's since it was passed on.
                    let since = question
                        .passed_on
                        .as_ref()
                        .map_or(question.at, |passed| passed.at);
                    CrewInboxItem {
                        text: Some(question.text.clone()),
                        detail: question.command.clone(),
                        options: question.options.clone(),
                        summary: question.summary.clone(),
                        passed_on: question.passed_on.clone(),
                        script: question.script.clone(),
                        id: Some(question.id.clone()),
                        ..about(key, kind, since)
                    }
                }),
            CrewTaskState::Waiting => task.live.wait.as_ref().and_then(|wait| {
                if let Some(folder) = &wait.wider {
                    let key = format!("folder:{}", task.id);
                    return Some(CrewInboxItem {
                        folder: Some(folder.clone()),
                        ..about(key, CrewInboxKind::Folder, task.since)
                    });
                }
                if wait.reason != CrewWaitReason::Resting {
                    return None;
                }
                let sign_in = self.sign_in(task).base();
                let kind = self.persons_trouble(&sign_in)?;
                Some(self.worker_item(kind, &sign_in.worker, task.since))
            }),
            // 駕駛員's hand-in, with the command that runs once the person says yes.
            CrewTaskState::Done | CrewTaskState::Stopped => {
                self.hand_in_asked(task).map(|(command, at)| CrewInboxItem {
                    detail: Some(command),
                    ..about(format!("hand_in:{}", task.id), CrewInboxKind::HandIn, at)
                })
            }
            _ => None,
        };
        if let Some(found) = found {
            of.covered.insert(task.id.clone());
            of.add(found);
        }
    }

    fn goal_items(&self, goal: &Goal, of: &mut OfGoal) {
        for ask in &goal.asks {
            let (kind, word) = match ask.kind {
                CrewAskKind::Question => (CrewInboxKind::Ask, "ask"),
                CrewAskKind::Report => (CrewInboxKind::Report, "report"),
                CrewAskKind::NewGoal => (CrewInboxKind::NewGoal, "new_goal"),
            };
            let mut found = of_goal(goal, format!("{word}:{}", ask.id), kind, ask.at);
            if let Some(task) = ask.task.as_ref().and_then(|id| self.tasks.get(id)) {
                found.title = Some(task.title.clone());
            }
            found.task.clone_from(&ask.task);
            found.text = Some(ask.text.clone());
            found.options.clone_from(&ask.options);
            found.recommended.clone_from(&ask.recommended);
            found.urgency = ask.urgency;
            found.due = ask.due;
            found.id = Some(ask.id.clone());
            of.add(found);
        }
        if let Some(found) = self.merge_item(goal) {
            of.add(found);
        }
        // The board's threads that wait for the person (`docs/crew-board.md`).
        for thread in self.threads_for_person(goal) {
            let key = format!("thread:{}", thread.thread);
            of.add(CrewInboxItem {
                task: thread.task,
                text: Some(thread.text),
                id: Some(thread.thread),
                ..of_goal(goal, key, CrewInboxKind::Thread, thread.at)
            });
        }
        for lineup in &goal.lineups {
            let key = format!("lineup:{}", lineup.id);
            of.add(CrewInboxItem {
                text: Some(lineup.intro.clone()),
                id: Some(lineup.id.clone()),
                ..of_goal(goal, key, CrewInboxKind::Lineup, lineup.at)
            });
        }
        let proposed = goal
            .rules
            .iter()
            .filter(|rule| rule.state == CrewRuleState::Proposed);
        for rule in proposed {
            let key = format!("rule:{}:{}", goal.id, rule.id);
            of.add(CrewInboxItem {
                text: Some(rule.reason.clone().unwrap_or_else(|| rule.value.clone())),
                detail: Some(crate::crew::allow::written(rule)),
                rule: Some(rule.clone()),
                id: Some(rule.id.clone()),
                ..of_goal(goal, key, CrewInboxKind::Rule, rule.proposed_at)
            });
        }
        if let Some(since) = goal.menu_since {
            let key = format!("menu:{}", goal.id);
            of.add(CrewInboxItem {
                worker: goal.lead.as_ref().map(|lead| self.named(lead)),
                ..of_goal(goal, key, CrewInboxKind::LeadMenu, since)
            });
        }
        if let Some(since) = goal.card_since {
            let key = format!("card:{}", goal.id);
            of.add(of_goal(goal, key, CrewInboxKind::ChatCard, since));
        }
        if let Some(found) = self.waiting_goal_item(goal) {
            of.add(found);
        }
    }

    /// The goal's branch waits for the person's yes before it lands.
    fn merge_item(&self, goal: &Goal) -> Option<CrewInboxItem> {
        let project = &self.project(&goal.project)?.view;
        // Where the project's own queue takes the work, no goal is landed here.
        let asks = project.ask_before_landing && project.hand_in.is_none();
        let landing = goal
            .landing
            .as_ref()
            .filter(|landing| asks && landing.ahead > 0)?;
        let is_waiting = match landing.state {
            CrewLandingState::Blocked => landing.problem == Some(CrewLandingProblem::AskFirst),
            CrewLandingState::Open => !self
                .tasks
                .values()
                .any(|task| task.goal == goal.id && task.state != CrewTaskState::Closed),
            CrewLandingState::Landing | CrewLandingState::Landed => false,
        };
        is_waiting.then(|| {
            let key = format!("merge:{}", goal.id);
            of_goal(goal, key, CrewInboxKind::Merge, goal.updated_at)
        })
    }

    /// What only the person gives a goal that waits for a lead.
    fn waiting_goal_item(&self, goal: &Goal) -> Option<CrewInboxItem> {
        let waiting = goal
            .waiting
            .as_ref()
            .filter(|_| goal.state == CrewGoalState::Waiting)?;
        let kind = match waiting.reason {
            CrewGoalWaitReason::NeedsAuthorization => CrewInboxKind::Authorize,
            CrewGoalWaitReason::SignedOut => CrewInboxKind::SignIn,
            // Its lead's program ended, saying so itself.
            CrewGoalWaitReason::Unavailable
                if waiting.detail.as_deref().is_some_and(is_org_settings) =>
            {
                CrewInboxKind::OrgSettings
            }
            CrewGoalWaitReason::FolderNotShared => {
                let folder = waiting.wider.clone()?;
                let key = format!("folder:{}", goal.id);
                return Some(CrewInboxItem {
                    folder: Some(folder),
                    ..of_goal(goal, key, CrewInboxKind::Folder, goal.updated_at)
                });
            }
            _ => return None,
        };
        Some(match &waiting.worker {
            Some(worker) => self.worker_item(kind, &worker.worker, goal.updated_at),
            None => of_goal(goal, format!("lead:{}", goal.id), kind, goal.updated_at),
        })
    }
}

#[cfg(test)]
#[path = "items_tests.rs"]
mod tests;
