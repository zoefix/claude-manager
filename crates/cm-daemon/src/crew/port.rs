//! The crew's side of `lead_port`.

use std::sync::Arc;
use std::time::Duration;

use cm_model::{InstanceId, Language, Provider};
use cm_proto::{
    ApiError, ClaudeEngine, CrewGoal, CrewHandInState, CrewLandingState, CrewMember, CrewProblem,
    CrewShortage, Event, Notice, NoticeCode, TeamMemberRef, TeamQuotaWindow,
};
use futures::future::BoxFuture;
use jiff::Timestamp;

use super::Crew;
use super::board::Task;
use super::goals::Goal;
use super::lead_port::{CrewForLead, LeadGoal, LeadGrant, LeadNews, LeadUpdate, LeadUsage};

/// Whether `task` is merged or closed now, or handed in by the command that runs now.
fn is_merged_now(task: &Task) -> bool {
    task.live.is_closing
        || task
            .hand_in
            .as_ref()
            .is_some_and(|hand_in| hand_in.state == CrewHandInState::Sending)
}

fn lead_goal(goal: &Goal) -> LeadGoal {
    LeadGoal {
        id: goal.id.clone(),
        project: goal.project.clone(),
        title: goal.title.clone(),
        folder: goal.folder.clone(),
        session: goal.session.clone(),
        lead: goal.lead.clone(),
        wanted: goal.wanted.clone(),
        is_archived: goal.is_archived,
        lead_changes: goal.lead_changes.clone(),
    }
}

impl CrewForLead for Crew {
    fn goal(&self, goal: &str) -> Option<LeadGoal> {
        self.state().goals.get(goal).map(lead_goal)
    }

    fn has_running_work(&self, goal: &str) -> bool {
        self.has_running_jobs(goal)
    }

    fn handover_page<'a>(&'a self, goal: &'a str) -> BoxFuture<'a, String> {
        Box::pin(self.handover_text(goal))
    }

    fn is_merging(&self, goal: &str) -> bool {
        let state = self.state();
        let is_landing = state.goals.get(goal).is_some_and(|found| {
            found
                .landing
                .as_ref()
                .is_some_and(|landing| landing.state == CrewLandingState::Landing)
        });
        is_landing
            || state
                .tasks
                .values()
                .any(|task| task.goal == goal && is_merged_now(task))
    }

    fn usage(&self, worker: &TeamMemberRef, choice: Option<ClaudeEngine>) -> Vec<LeadUsage> {
        self.lead_usage(worker, choice)
    }

    fn lead_alone(&self, goal: &str, worker: &TeamMemberRef, usage: LeadUsage) {
        let (title, name, provider) = {
            let state = self.state();
            let Some(found) = state.goals.get(goal) else {
                return;
            };
            let card = state.project(&found.project).and_then(|project| {
                let mut members = project.view.members.iter();
                members.find(|member| member.is_lead && member.worker == *worker)
            });
            let name = card.map(|card| card.name.clone()).unwrap_or_default();
            (found.title.clone(), name, state.provider_said(worker))
        };
        let mut notice = Notice::new(NoticeCode::CrewLeadNearlyFull, worker.account());
        let mut param = |key: &str, value: String| notice.params.insert(key.into(), value);
        param("goal", goal.to_owned());
        param("title", title);
        param("name", name);
        // Without it, Claude's: what waits then is worded by it.
        if let Some(provider) = provider {
            param("provider", provider.as_str().to_owned());
        }
        let window = match usage.window {
            TeamQuotaWindow::FiveHour => "five_hour",
            TeamQuotaWindow::Weekly => "weekly",
        };
        param("window", window.into());
        param("percent", usage.percent.to_string());
        if let Some(resets_at) = usage.resets_at {
            param("resetsAt", resets_at.to_string());
        }
        self.events.publish(Event::Notice(notice));
    }

    fn goals(&self) -> Vec<LeadGoal> {
        let mut goals: Vec<LeadGoal> = self.state().goals.values().map(lead_goal).collect();
        goals.sort_by(|left, right| left.id.cmp(&right.id));
        goals
    }

    fn is_loaded(&self) -> bool {
        self.check().is_ok() && self.is_loaded.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn leads(&self, project: &str) -> Vec<CrewMember> {
        self.state()
            .project(project)
            .map(|project| {
                project
                    .view
                    .members
                    .iter()
                    .filter(|member| member.is_lead)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    fn folders(&self, project: &str) -> Vec<String> {
        self.state()
            .project(project)
            .map(|project| project.view.folders.clone())
            .unwrap_or_default()
    }

    fn handbook(&self, project: &str) -> String {
        self.state()
            .project(project)
            .map(|project| project.handbook.text.clone())
            .unwrap_or_default()
    }

    fn board_mode(&self, project: &str) -> cm_proto::CrewBoardMode {
        self.state()
            .project(project)
            .map_or(cm_proto::CrewBoardMode::Off, |project| project.view.board)
    }

    fn has_verifiers(&self, project: &str) -> bool {
        self.state().project(project).is_some_and(|project| {
            project
                .view
                .members
                .iter()
                .any(|member| member.is_verifier && !member.is_lead)
        })
    }

    fn switches_accounts(&self, project: &str, provider: Provider) -> bool {
        self.state()
            .project(project)
            .is_some_and(|project| project.switches_accounts(provider))
    }

    fn brief(&self, goal: &str) -> String {
        self.brief_of(goal)
    }

    fn language(&self) -> Language {
        self.persons_language()
    }

    fn take_conversion_note(&self, goal: &str) -> Option<String> {
        self.take_converted(goal)
    }

    fn news(&self, goal: &str) -> Option<LeadNews> {
        self.news_for(goal)
    }

    fn news_now(&self, goal: &str, is_turn_on: bool) -> Option<LeadNews> {
        Crew::news_now(self, goal, is_turn_on)
    }

    fn turn_state(&self, goal: &str, is_on: bool, card_since: Option<Timestamp>) {
        self.lead_turn(goal, is_on, card_since);
    }

    fn open_items<'a>(&'a self, goal: &'a str) -> BoxFuture<'a, String> {
        Box::pin(self.open_items_text(goal))
    }

    fn told<'a>(&'a self, goal: &'a str, ids: Vec<u64>) -> BoxFuture<'a, ()> {
        Box::pin(self.news_told(goal, ids))
    }

    fn person_spoke(&self, goal: &str, at: Timestamp) {
        self.goal_spoken_to(goal, at);
        // Speaking to a goal another lead opened is knowing of it.
        if let Some(crew) = self.arc() {
            let (seen, goal) = (Arc::clone(&crew), goal.to_owned());
            crew.spawn(async move {
                seen.new_goal_seen(&goal).await;
            });
        }
    }

    fn answered(&self, goal: &str) {
        let _ = self.answered.send(goal.to_owned());
    }

    fn is_paused(&self) -> bool {
        self.state().paused.is_some()
    }

    fn resting(
        &self,
        worker: &TeamMemberRef,
        choice: Option<ClaudeEngine>,
    ) -> Option<Option<Timestamp>> {
        let state = self.state();
        let sign_in = state.sign_in_of(worker, choice);
        self.limit_of(&state, &sign_in, Timestamp::now())
    }

    fn admit_lead<'a>(
        &'a self,
        goal: &'a str,
        account: InstanceId,
        is_person: bool,
    ) -> BoxFuture<'a, Option<CrewShortage>> {
        Box::pin(self.lead_short_of(goal, account, is_person))
    }

    fn ready_within(&self, account: InstanceId) -> BoxFuture<'_, Duration> {
        Box::pin(Crew::ready_within(self, account))
    }

    fn starts_again_in(
        &self,
        account: InstanceId,
        had: Duration,
        tries: u32,
    ) -> BoxFuture<'_, Option<Duration>> {
        Box::pin(self.lead_busy_wait(account, had, tries))
    }

    fn update<'a>(
        &'a self,
        goal: &'a str,
        update: LeadUpdate,
    ) -> BoxFuture<'a, Result<CrewGoal, ApiError>> {
        Box::pin(self.lead_update(goal, update))
    }

    fn observed(
        &self,
        worker: &TeamMemberRef,
        choice: Option<ClaudeEngine>,
        until: Option<Timestamp>,
        problem: Option<CrewProblem>,
    ) {
        self.lead_observed(worker, choice, until, problem);
    }

    fn grant(&self, goal: &str, account: InstanceId, session: &str) -> LeadGrant {
        self.grants.grant_lead(goal, account, session)
    }
}

impl Crew {
    /// The person had `task` go on.
    pub(super) fn person_started(&self, task: &str) {
        let goal = self.state().tasks.get(task).map(|task| task.goal.clone());
        if let Some(goal) = goal {
            self.person_acted(&goal);
        }
    }

    /// The person started something in `goal`: its lead hears of news again.
    pub(super) fn person_acted(&self, goal: &str) {
        if let Some(lead) = self.lead() {
            lead.acted(goal);
        }
    }

    /// Members, capacities and what is under way, in a few lines.
    fn brief_of(&self, goal: &str) -> String {
        let state = self.state();
        let Some(found) = state.goals.get(goal) else {
            return String::new();
        };
        let Some(project) = state.project(&found.project) else {
            return String::new();
        };
        let mut text = String::from("Members (name: worker, seats, note):\n");
        for member in project.view.members.iter().filter(|member| !member.is_lead) {
            let held = match (&member.held_by, member.is_held) {
                (_, false) => String::new(),
                (None, true) => ", held by the person".to_owned(),
                (Some(plugin), true) => {
                    format!(", held by {}", crate::plugins::said::who(plugin))
                }
            };
            text.push_str(&format!(
                "- {}: {}, {} at once{held}{}\n",
                member.name,
                member.worker_name,
                member.seats,
                member
                    .note
                    .as_deref()
                    .map(|note| format!(". {note}"))
                    .unwrap_or_default(),
            ));
        }
        if project.view.members.iter().all(|member| member.is_lead) {
            text.push_str("- none yet: propose a lineup when the goal needs one\n");
        }
        if !project.view.capacities.is_empty() {
            let capacities: Vec<String> = project
                .view
                .capacities
                .iter()
                .map(|capacity| format!("{} {}", capacity.name, capacity.limit))
                .collect();
            text.push_str(&format!("Capacities: {}\n", capacities.join(", ")));
        }
        if project.view.hand_in.is_some() {
            text.push_str(
                "The project hands work in to its own queue: `merge` hands a task in. There is no landing here, so never `land` or offer to.\n",
            );
        } else if project.view.ask_before_landing {
            text.push_str(
                "The project asks before landing: the user agrees first, then `land` with agreed: true.\n",
            );
        }
        if project.view.dashboard_command.is_some() {
            text.push_str("The project has a dashboard: `machines` gives its latest numbers.\n");
        }
        let counts = state.counts(found);
        text.push_str(&format!(
            "Tasks: {} working, {} waiting, {} for you, {} waiting for the person, {} closed\n",
            counts.working, counts.waiting, counts.for_lead, counts.needs_you, counts.closed
        ));
        text
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::CrewHandIn;

    use super::*;
    use crate::crew::board::record::tests::task;

    fn handed_in(state: CrewHandInState) -> Task {
        let mut task = task("t1");
        task.hand_in = Some(CrewHandIn {
            state,
            id: None,
            position: None,
            reason: None,
            commit: None,
            merged_commit: None,
            by_hand: false,
            is_released: false,
            at: Timestamp::UNIX_EPOCH,
            checked_at: None,
            returned: 0,
        });
        task
    }

    #[test]
    fn a_hand_in_on_its_way_counts_as_merging() {
        assert!(!is_merged_now(&task("t1")));
        assert!(is_merged_now(&handed_in(CrewHandInState::Sending)));
        assert!(
            !is_merged_now(&handed_in(CrewHandInState::Queued)),
            "the project's queue takes it on by itself"
        );
        let mut closing = task("t1");
        closing.live.is_closing = true;
        assert!(is_merged_now(&closing));
    }
}
