//! Tasks that did not start yet, whose member's account is used up, or nearly: where the person
//! turned that on (`Project::switches_accounts`), each goes to the next of the project's members
//! whose agent is the same provider's in another account and that could start it now
//! (`docs/crew.md`〈額度用完自動換帳號〉). What started stays where it is, and an account without
//! a card is never taken in.
//!
//! A task goes to an account this way once at most, and never back to one it was taken from: once
//! none is left it waits for the reset, as without this, and usage that comes back elsewhere does
//! not move it on.

use std::collections::{HashMap, HashSet};

use cm_model::InstanceId;
use cm_proto::{
    ApiError, CrewEventKind, CrewMember, CrewTaskState, CrewWiderFolder, TeamMemberRef,
};
use jiff::Timestamp;

use super::plan::missing;
use crate::crew::board::Task;
use crate::crew::board::record::{from_json, json};
use crate::crew::directory::is_next_account;
use crate::crew::news::News;
use crate::crew::workers::{Given, Worker};
use crate::crew::{Crew, State};

/// Where whom a task was with is kept once it went on by itself; the last colon keeps one id from
/// matching another.
fn mark(task: &str) -> String {
    format!("next-account:{task}:")
}

/// A task that went to the next account's member.
struct Gone {
    task: String,
    goal: String,
    /// Whom it was with so far, the new one too.
    been: Vec<TeamMemberRef>,
    /// The new member's card, and its name.
    card: String,
    name: String,
    news: News,
}

impl Crew {
    /// Called with the scheduler's turn held, before it looks what starts.
    pub(super) async fn go_to_next_accounts(&self) {
        let now = Timestamp::now();
        let (held_up, places) = self.held_up(now);
        if held_up.is_empty() {
            return;
        }
        let mut been = match self.been_with(held_up.clone()).await {
            Ok(been) => been,
            // Not known, it might go back and forth.
            Err(error) => {
                tracing::warn!(code = %error.code, "could not read whom tasks were with");
                return;
            }
        };
        let wider = self.wider_for(places).await;
        let gone: Vec<Gone> = {
            let mut state = self.state();
            held_up
                .iter()
                .filter_map(|id| {
                    let been = been.remove(id).unwrap_or_default();
                    self.hand_on(&mut state, id, been, &wider, now)
                })
                .collect()
        };
        for gone in gone {
            self.went(gone).await;
        }
    }

    /// The tasks that only their member's usage holds up while another could start them, in the
    /// order they start, and each of those accounts with the task's goal.
    fn held_up(&self, now: Timestamp) -> (Vec<String>, HashSet<(String, InstanceId)>) {
        let state = self.state();
        if state.paused.is_some() {
            return Default::default();
        }
        let mut held_up: Vec<&Task> = state
            .tasks
            .values()
            .filter(|task| may_go(&state, task) && self.used_up(&state, task, now).is_some())
            .collect();
        held_up.sort_by_key(|task| (task.rank, task.seq));
        let mut places = HashSet::new();
        let mut found = Vec::new();
        for task in held_up {
            let accounts: Vec<InstanceId> = self
                .free_cards(&state, task, now)
                .into_iter()
                .filter_map(|card| card.worker.account())
                .collect();
            if !accounts.is_empty() {
                found.push(task.id.clone());
                places.extend(accounts.into_iter().map(|of| (task.goal.clone(), of)));
            }
        }
        (found, places)
    }

    /// Whom of the [`next_cards`] the task could start with now.
    fn free_cards<'a>(&self, state: &'a State, task: &Task, now: Timestamp) -> Vec<&'a CrewMember> {
        let mut cards = next_cards(state, task);
        cards.retain(|card| {
            let sign_in = state.card_sign_in(card);
            let is_trying = state
                .workers
                .get(&sign_in.base())
                .is_some_and(Worker::is_trying);
            has_seat(state, card) && !is_trying && self.takes_new(state, &sign_in, now)
        });
        cards
    }

    fn hand_on(
        &self,
        state: &mut State,
        id: &str,
        mut been: Vec<TeamMemberRef>,
        wider: &HashMap<(String, InstanceId), CrewWiderFolder>,
        now: Timestamp,
    ) -> Option<Gone> {
        let task = state.tasks.get(id).filter(|task| may_go(state, task))?;
        let why = self.used_up(state, task, now)?;
        let needs_person = |card: &CrewMember| {
            let account = card.worker.account();
            account.is_some_and(|of| wider.contains_key(&(task.goal.clone(), of)))
        };
        let card = self
            .free_cards(state, task, now)
            .into_iter()
            .find(|card| !been.contains(&card.worker) && !needs_person(card))?
            .clone();
        // What was written for the task goes along, as the next is the same agent; what its card
        // gave it does not.
        let usual = state.card(task).map(|own| state.choice_of(own));
        let (usual_model, usual_effort) = usual.unwrap_or_default();
        let model = task.model.clone().filter(|_| task.model != usual_model);
        let effort = task.effort.clone().filter(|_| task.effort != usual_effort);
        let Given { model, effort, .. } = state.choice_for(&card, model, effort).ok()?;
        for worker in [&task.worker, &card.worker] {
            if !been.contains(worker) {
                been.push(worker.clone());
            }
        }
        let called = |worker: &TeamMemberRef, kept: &str| {
            let name = state.worker_name(worker);
            name.unwrap_or_else(|| kept.to_owned())
        };
        let gone = Gone {
            task: id.to_owned(),
            goal: task.goal.clone(),
            been,
            card: card.id.clone(),
            name: card.name.clone(),
            news: News::NextAccount {
                task: id.to_owned(),
                title: task.title.clone(),
                from: called(&task.worker, &task.worker_name),
                from_member: task.member_name.clone(),
                to: called(&card.worker, &card.worker_name),
                to_member: card.name.clone(),
                why,
            },
        };
        let task = state.tasks.get_mut(id)?;
        task.hand_to(card, model, effort, None);
        // What it waited for was the other account's.
        task.live.wait = None;
        Some(gone)
    }

    async fn went(&self, gone: Gone) {
        let id = gone.task.as_str();
        tracing::info!(
            task = id,
            "a task goes to the next account, as its own is used up"
        );
        let (key, been) = (mark(id), json(&gone.been));
        let kept = self
            .store
            .call(move |store| store.set_crew_mark(&key, &been))
            .await;
        if let Err(error) = kept {
            tracing::warn!(task = id, code = %error.code, "could not keep whom a task was with");
        }
        self.keep(id).await;
        if let Some(author) = self.verified_by(id) {
            self.verifier_moved(&author, &gone.card, &gone.name).await;
        }
        self.note(id, CrewEventKind::Moved, None, Some(gone.name))
            .await;
        self.tell(&gone.goal, gone.news, true).await;
    }

    /// Whom each of `tasks` was with that went on by itself before.
    async fn been_with(
        &self,
        tasks: Vec<String>,
    ) -> Result<HashMap<String, Vec<TeamMemberRef>>, ApiError> {
        let read = self
            .store
            .call(move |store| {
                tasks
                    .into_iter()
                    .map(|id| Ok((store.crew_mark(&mark(&id))?, id)))
                    .collect::<Result<Vec<_>, cm_store::StoreError>>()
            })
            .await?;
        let kept = |(been, id): (Option<String>, String)| Some((id, from_json(&been?)?));
        Ok(read.into_iter().filter_map(kept).collect())
    }

    /// The task is closed: whom it was with matters no more.
    pub(in crate::crew) async fn forget_next_accounts(&self, task: &str) {
        let key = mark(task);
        let forgotten = self
            .store
            .call(move |store| match store.crew_mark(&key)? {
                Some(_) => store.forget_crew_marks(&key).map(drop),
                None => Ok(()),
            })
            .await;
        if let Err(error) = forgotten {
            tracing::warn!(task, code = %error.code, "could not forget whom a task was with");
        }
    }
}

/// Whether the task did not start, waits for nothing but its member, and is of a project where
/// work of its member's provider goes on to the next account by itself.
fn may_go(state: &State, task: &Task) -> bool {
    let is_on = state
        .project(&task.project)
        .zip(task.worker.provider())
        .is_some_and(|(project, own)| project.switches_accounts(own));
    is_on
        && !task.is_read_only
        && task.started_at.is_none()
        && task.live.run.is_none()
        && is_ready(state, task)
}

/// Whether the task waits, for no other task, condition or conversation.
fn is_ready(state: &State, task: &Task) -> bool {
    task.state == CrewTaskState::Waiting
        && !task.live.is_closing
        && !task.live.is_chat_busy
        && task.live.hold.is_none()
        && missing(state, task).is_empty()
}

/// Whether the card has a seat to give away: what works on it, and what of its own is ready to
/// start, has one first.
fn has_seat(state: &State, card: &CrewMember) -> bool {
    let taken = state
        .tasks
        .values()
        .filter(|task| task.member.as_deref() == Some(card.id.as_str()))
        .filter(|task| task.state == CrewTaskState::Working || is_ready(state, task))
        .count();
    u32::try_from(taken).is_ok_and(|taken| taken < card.seats)
}

/// The cards whose agent is the same provider's in another account and that the task suits, from
/// the one after its own on around. A verifier's go to verifiers alone. One whose own card is held
/// waits there, as whoever holds it wants.
fn next_cards<'a>(state: &'a State, task: &Task) -> Vec<&'a CrewMember> {
    let Some(project) = state.project(&task.project) else {
        return Vec::new();
    };
    let cards = &project.view.members;
    let own = cards
        .iter()
        .position(|card| task.member.as_deref() == Some(card.id.as_str()));
    let Some((before, [own, after @ ..])) = own.map(|at| cards.split_at(at)) else {
        return Vec::new();
    };
    if own.is_held {
        return Vec::new();
    }
    after
        .iter()
        .chain(before)
        .filter(|card| !card.is_lead && !card.is_held && card.is_verifier == own.is_verifier)
        .filter(|card| is_next_account(&task.worker, &card.worker))
        .filter(|card| !has_other_part(state, task, card))
        .collect()
}

/// Whether the card did what the task is to review, or does another variant of it.
fn has_other_part(state: &State, task: &Task, card: &CrewMember) -> bool {
    let is_its = |other: &Task| other.member.as_deref() == Some(card.id.as_str());
    let reviewed = task.review.as_ref();
    let author = reviewed.and_then(|review| state.tasks.get(&review.of));
    let is_variant = |other: &Task| match (&task.variant, &other.variant) {
        (Some(own), Some(another)) => own.group == another.group && other.id != task.id,
        _ => false,
    };
    author.is_some_and(is_its)
        || state
            .tasks
            .values()
            .any(|other| is_variant(other) && is_its(other))
}

#[cfg(test)]
#[path = "next_account_tests.rs"]
mod tests;
