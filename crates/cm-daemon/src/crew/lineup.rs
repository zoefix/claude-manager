//! Lineups (陣容): the cards 駕駛員 proposes for a goal, which the person applies as edited or
//! dismisses.

use std::sync::Arc;

use cm_proto::{
    ApiError, CrewLineup, CrewLineupCard, CrewMember, CrewWorker, Event, MAX_CREW_LINEUP,
    MAX_CREW_LINEUP_CHARS, NewCrewMember, TeamActor, TeamLineupState,
};
use cm_store::CrewLineupRecord;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use super::board::record::{from_json, from_word, json, word, worker_of};
use super::directory::Project;
use super::directory::validate::{self, invalid, is_same_name};
use super::news::News;
use super::{Crew, ids};

/// How long a decided lineup stays listed.
const LISTED: SignedDuration = SignedDuration::from_hours(7 * 24);

/// What `propose_lineup` gives.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Proposal {
    pub(super) intro: String,
    pub(super) cards: Vec<ProposedCard>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ProposedCard {
    name: String,
    /// `account:<id>` or `agent:<id>`.
    worker: String,
    reason: String,
    #[serde(default)]
    lead: bool,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    effort: Option<String>,
    #[serde(default)]
    tier: Option<String>,
    #[serde(default)]
    seats: Option<u32>,
    #[serde(default)]
    note: Option<String>,
    /// It verifies others' work once done (〈驗證員〉); left out keeps the card's own.
    #[serde(default)]
    verifier: Option<bool>,
}

/// A proposal as the store keeps it.
#[derive(Debug, Serialize, Deserialize)]
struct Body {
    intro: String,
    cards: Vec<(NewCrewMember, String)>,
}

fn lineup_not_found(lineup: &str) -> ApiError {
    ApiError::not_found("lineup", lineup)
}

/// A sentence for the person: one line, short, no secrets.
fn words(field: &str, text: &str) -> Result<String, ApiError> {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = validate::line(field, &text, MAX_CREW_LINEUP_CHARS)?;
    validate::no_secret(field, &text)?;
    Ok(text)
}

impl Crew {
    pub(super) async fn propose_lineup(
        self: &Arc<Self>,
        goal: &str,
        conversation: String,
        proposal: Proposal,
    ) -> Result<CrewLineup, ApiError> {
        let project = self.project(&self.goal_view(goal)?.project)?;
        let intro = words("intro", &proposal.intro)?;
        if proposal.cards.is_empty() || proposal.cards.len() > MAX_CREW_LINEUP {
            return Err(invalid(
                "cards",
                "count",
                format!("propose 1 to {MAX_CREW_LINEUP} cards"),
            ));
        }
        let mut cards: Vec<(NewCrewMember, String)> = Vec::with_capacity(proposal.cards.len());
        for card in proposal.cards {
            let reason = words("reason", &card.reason)?;
            let worker = worker_of(card.worker.trim()).ok_or_else(|| {
                invalid(
                    "worker",
                    "invalid",
                    "worker is account:<id> or agent:<id>, as members lists them",
                )
            })?;
            self.check_worker(&worker).await?;
            if cards
                .iter()
                .any(|(other, _)| is_same_name(&other.name, &card.name))
            {
                return Err(invalid(
                    "name",
                    "name",
                    format!("two cards are called {}", card.name.trim()),
                ));
            }
            // 駕駛員 says nothing of the sign-in: what the person chose on the card stays.
            let engine = project
                .member_named(&card.name)
                .filter(|before| before.worker == worker)
                .and_then(|before| before.engine);
            let member = NewCrewMember {
                name: card.name,
                worker,
                avatar: None,
                is_lead: card.lead,
                model: card.model,
                effort: card.effort,
                tier: card.tier,
                seats: card.seats,
                note: card.note,
                engine,
                spec_template: None,
                handbook_sections: None,
                is_verifier: card.verifier,
            };
            // Checked as it will be when it is applied.
            validate::member(
                member.clone(),
                "maaaaa".into(),
                project.member_named(&member.name),
                &[],
            )?;
            cards.push((member, reason));
        }
        let taken = self.store.call(|store| store.crew_ids()).await?;
        let record = CrewLineupRecord {
            id: ids::short(b'l', |id| taken.contains(id))?,
            project: project.view.id,
            goal: goal.to_owned(),
            conversation,
            body: json(&Body { intro, cards }),
            applied: None,
            state: word(&TeamLineupState::Pending),
            decided_by: None,
            created_at: Timestamp::now(),
            decided_at: None,
        };
        let added = record.clone();
        let superseded = self
            .store
            .call(move |store| store.add_crew_lineup(&added))
            .await?;
        for old in superseded {
            self.tell_lineup(old).await?;
        }
        self.tell_lineup(record).await
    }

    async fn tell_lineup(&self, record: CrewLineupRecord) -> Result<CrewLineup, ApiError> {
        let lineup = self.lineup_view(record, self.workers().await?)?;
        self.events
            .publish(Event::CrewLineup(Box::new(lineup.clone())));
        self.note_lineup(&lineup);
        Ok(lineup)
    }

    fn lineup_view(
        &self,
        record: CrewLineupRecord,
        workers: Vec<CrewWorker>,
    ) -> Result<CrewLineup, ApiError> {
        let body: Body = from_json(&record.body)
            .ok_or_else(|| ApiError::internal("the lineup could not be read"))?;
        let project = self.project(&record.project)?;
        Ok(CrewLineup {
            cards: body
                .cards
                .into_iter()
                .map(|(member, reason)| CrewLineupCard {
                    exists: project
                        .view
                        .members
                        .iter()
                        .any(|found| is_same_name(&found.name, &member.name)),
                    member,
                    reason,
                })
                .collect(),
            id: record.id,
            project: record.project,
            goal: record.goal,
            conversation: record.conversation,
            intro: body.intro,
            workers,
            state: from_word(&record.state).unwrap_or(TeamLineupState::Superseded),
            created_at: record.created_at,
            decided_at: record.decided_at,
            decided_by: record.decided_by.as_deref().and_then(from_word),
            applied: record.applied.as_deref().and_then(from_json),
        })
    }

    /// Pending ones and those decided lately, newest first.
    pub(crate) async fn lineups(&self, project: &str) -> Result<Vec<CrewLineup>, ApiError> {
        self.project(project)?;
        let (wanted, since) = (project.to_owned(), Timestamp::now() - LISTED);
        let records = self
            .store
            .call(move |store| store.crew_lineups(&wanted, since))
            .await?;
        let workers = self.workers().await?;
        records
            .into_iter()
            .map(|record| self.lineup_view(record, workers.clone()))
            .collect()
    }

    /// Those that wait for the person, in every project, newest first in each.
    pub(crate) async fn pending_lineups(&self) -> Result<Vec<CrewLineup>, ApiError> {
        let projects: Vec<String> = self
            .projects()
            .into_iter()
            .map(|project| project.id)
            .collect();
        let pending = word(&TeamLineupState::Pending);
        let records = self
            .store
            .call(move |store| {
                let mut records = Vec::new();
                for project in projects {
                    let listed = store.crew_lineups(&project, Timestamp::now())?;
                    records.extend(listed.into_iter().filter(|one| one.state == pending));
                }
                Ok(records)
            })
            .await?;
        if records.is_empty() {
            return Ok(Vec::new());
        }
        let workers = self.workers().await?;
        // One that cannot be read, or whose project just went, keeps no other from being seen.
        Ok(records
            .into_iter()
            .filter_map(|record| self.lineup_view(record, workers.clone()).ok())
            .collect())
    }

    async fn pending(&self, lineup: &str) -> Result<CrewLineupRecord, ApiError> {
        if !cm_proto::is_lineup_id(lineup) {
            return Err(lineup_not_found(lineup));
        }
        let wanted = lineup.to_owned();
        let record = self
            .store
            .call(move |store| store.crew_lineup(&wanted))
            .await?
            .ok_or_else(|| lineup_not_found(lineup))?;
        if record.state == word(&TeamLineupState::Pending) {
            Ok(record)
        } else {
            Err(decided())
        }
    }

    /// Applies a pending lineup as `members` says (as proposed without it): a card whose name
    /// the project has is changed, others are added, none is removed. `goal`: only a lineup of
    /// that goal.
    pub(super) async fn apply_lineup(
        self: &Arc<Self>,
        lineup: &str,
        members: Option<Vec<NewCrewMember>>,
        by: TeamActor,
        goal: Option<&str>,
    ) -> Result<CrewLineup, ApiError> {
        let record = self.pending(lineup).await?;
        if goal.is_some_and(|goal| goal != record.goal) {
            return Err(lineup_not_found(lineup));
        }
        let body: Body = from_json(&record.body)
            .ok_or_else(|| ApiError::internal("the lineup could not be read"))?;
        let proposed: Vec<NewCrewMember> = body.cards.into_iter().map(|(card, _)| card).collect();
        // A card edited before it is applied keeps what the proposal said of verifying, unless
        // the edit says otherwise (a phone that knows no verifiers says nothing).
        let cards = match members {
            None => proposed,
            Some(mut edited) => {
                for card in &mut edited {
                    if card.is_verifier.is_none() {
                        card.is_verifier = proposed
                            .iter()
                            .find(|found| is_same_name(&found.name, &card.name))
                            .and_then(|found| found.is_verifier);
                    }
                }
                edited
            }
        };
        if cards.len() > MAX_CREW_LINEUP {
            return Err(invalid(
                "members",
                "count",
                format!("at most {MAX_CREW_LINEUP} cards at once"),
            ));
        }
        for card in &cards {
            self.check_worker(&card.worker).await?;
        }
        let mut ids = Vec::with_capacity(cards.len());
        for _ in &cards {
            ids.push(self.new_member_id().await?);
        }
        let applied = json(&cards);
        let names: Vec<String> = cards
            .iter()
            .map(|card| card.name.trim().to_owned())
            .collect();
        self.change_project(&record.project, |project| {
            if by == TeamActor::Lead {
                lead_may_apply(project, &cards)?;
            }
            let had_lead = project.view.members.iter().any(|member| member.is_lead);
            for (card, id) in cards.into_iter().zip(ids) {
                let at = project
                    .view
                    .members
                    .iter()
                    .position(|member| is_same_name(&member.name, &card.name));
                let before = at.map(|at| project.view.members[at].clone());
                let others: Vec<&CrewMember> = project
                    .view
                    .members
                    .iter()
                    .enumerate()
                    .filter(|(index, _)| Some(*index) != at)
                    .map(|(_, member)| member)
                    .collect();
                let id = before.as_ref().map_or(id, |before| before.id.clone());
                let member = validate::member(card, id, before.as_ref(), &others)?;
                match at {
                    Some(at) => project.view.members[at] = member,
                    None => project.view.members.push(member),
                }
            }
            if had_lead && !project.view.members.iter().any(|member| member.is_lead) {
                return Err(invalid(
                    "members",
                    "last_lead",
                    "the project would have no pilot left; keep one card that pilots",
                ));
            }
            Ok(())
        })
        .await?;
        let record = self
            .decide(lineup, TeamLineupState::Applied, by, Some(applied))
            .await?;
        self.decided(&record, true, names, by).await;
        self.tell_lineup(record).await
    }

    pub(super) async fn dismiss_lineup(
        self: &Arc<Self>,
        lineup: &str,
    ) -> Result<CrewLineup, ApiError> {
        self.pending(lineup).await?;
        let record = self
            .decide(lineup, TeamLineupState::Dismissed, TeamActor::User, None)
            .await?;
        self.decided(&record, false, Vec::new(), TeamActor::User)
            .await;
        self.tell_lineup(record).await
    }

    async fn decide(
        &self,
        lineup: &str,
        state: TeamLineupState,
        by: TeamActor,
        applied: Option<String>,
    ) -> Result<CrewLineupRecord, ApiError> {
        let (id, state, by) = (lineup.to_owned(), word(&state), word(&by));
        self.store
            .call(move |store| {
                store.decide_crew_lineup(&id, &state, &by, Timestamp::now(), applied.as_deref())
            })
            .await?
            .ok_or_else(decided)
    }

    /// 駕駛員 hears what the person decided.
    async fn decided(
        &self,
        record: &CrewLineupRecord,
        applied: bool,
        cards: Vec<String>,
        by: TeamActor,
    ) {
        if by == TeamActor::User {
            self.tell(&record.goal, News::Lineup { applied, cards }, true)
                .await;
        }
    }
}

/// A lead applies a lineup on the person's word, but not one that lets anybody into the project
/// who is not in it (its work, and the folder, are theirs then), makes a lead, or changes who
/// leads: only the person's own press does that.
fn lead_may_apply(project: &Project, cards: &[NewCrewMember]) -> Result<(), ApiError> {
    let members = &project.view.members;
    let is_persons = cards.iter().any(|card| {
        let is_new = !members.iter().any(|member| member.worker == card.worker);
        let makes_lead = card.is_lead
            && !members
                .iter()
                .any(|member| member.is_lead && member.worker == card.worker);
        let changes_lead = members.iter().any(|member| {
            member.is_lead
                && is_same_name(&member.name, &card.name)
                && (!card.is_lead || member.worker != card.worker)
        });
        is_new || makes_lead || changes_lead
    });
    if is_persons {
        return Err(ApiError::invalid_request(
            "this lineup adds an account or agent the project does not have, or changes who pilots it, which only the person can: ask them to press 套用 on the card",
        )
        .with_param("reason", "needs_person"));
    }
    Ok(())
}

fn decided() -> ApiError {
    ApiError::invalid_request("the lineup was decided already").with_param("reason", "decided")
}
