//! What a task works with, as the app's lists name it
//! (`features/crew/model/runsWith.ts`): the model and effort its program said, else those chosen
//! for it; an agent's own settings or its model list fill in what neither says. What only the
//! worker itself knows is left out.

use std::sync::Weak;

use cm_model::InstanceId;
use cm_proto::chat::ModelChoice;
use cm_proto::{
    AgentModel, ClaudeEngine, CrewTask, STANDARD_TIER, TeamMemberRef, claude_model_name,
};
use cm_remote::api as phone;
use cm_remote::api::limits::CREW_RUNS_BYTES;

use super::View;
use super::text::Places;
use crate::codex::CodexAccounts;
use crate::crew::AgentReading;
use crate::daemon::Daemon;

/// Words that leave the choice to the program rather than name a model or an effort.
const UNNAMED: [&str; 2] = ["default", "auto"];
/// Codex's own names for the speeds it lists.
const TIERS: [(&str, &str); 2] = [("priority", "Fast"), ("ultrafast", "Ultrafast")];

/// What each account's Claude Code (`crate::claude_models`) and Codex offer; nothing without a
/// daemon.
#[derive(Clone, Default)]
pub(crate) struct AccountModels(Weak<Daemon>);

impl AccountModels {
    pub(crate) fn new(daemon: Weak<Daemon>) -> Self {
        Self(daemon)
    }

    fn of(&self, account: InstanceId, engine: Option<ClaudeEngine>) -> Vec<ModelChoice> {
        self.0.upgrade().map_or_else(Vec::new, |daemon| {
            crate::claude_models::of(&daemon, account, engine).models
        })
    }

    fn of_codex(&self, account: InstanceId) -> Vec<ModelChoice> {
        let daemon = self.0.upgrade();
        daemon.map_or_else(Vec::new, |daemon| daemon.codex.models(account).models)
    }
}

impl View {
    pub(super) fn runs_with(&self, task: &CrewTask, places: &Places) -> phone::CrewRunsWith {
        let (offered, agent) = match &task.worker {
            TeamMemberRef::Account(id) => {
                (self.claude.of(*id, self.crew.engine_of_card(task)), None)
            }
            TeamMemberRef::Codex(id) => (self.claude.of_codex(*id), None),
            TeamMemberRef::Agent(id) => {
                let reading = self.crew.agent_reading(id).unwrap_or_default();
                (Vec::new(), Some(reading))
            }
            TeamMemberRef::Unknown => (Vec::new(), None),
        };
        let runs = runs_with(task, &offered, agent.as_ref());
        let clean = |text: Option<String>| {
            let text = text?;
            let line = text.lines().next().unwrap_or_default();
            let line: String = line.chars().filter(|each| !each.is_control()).collect();
            Some(places.plain(line.trim(), CREW_RUNS_BYTES)).filter(|line| !line.is_empty())
        };
        phone::CrewRunsWith {
            model: clean(runs.model),
            model_name: clean(runs.model_name),
            effort: clean(runs.effort),
            takes_effort: runs.takes_effort,
            tier: clean(runs.tier),
            tier_name: clean(runs.tier_name),
        }
    }
}

fn named(value: Option<&str>) -> Option<&str> {
    let value = value?.trim();
    (!value.is_empty() && !UNNAMED.contains(&value)).then_some(value)
}

/// `offered`: what the account's Claude Code or Codex offers when an account does the task;
/// `agent`: what is known of it when an agent does.
fn runs_with(
    task: &CrewTask,
    offered: &[ModelChoice],
    agent: Option<&AgentReading>,
) -> phone::CrewRunsWith {
    let listed: &[AgentModel] = agent
        .map(|agent| agent.models.as_slice())
        .unwrap_or_default();
    let own_model = agent.and_then(|agent| agent.model.as_deref());
    let asked = task.model.as_deref().map(str::trim);
    let asked = asked.filter(|model| !model.is_empty()).or(own_model);
    let chosen = named(asked);
    let row = listed.iter().find(|model| match chosen {
        Some(id) => model.id == id,
        None => model.is_default,
    });
    let model = chosen.or_else(|| named(row.map(|row| row.id.as_str())));
    // As its runs are given it: an agent CLI's own effort goes only with its own model.
    let own_effort = agent
        .filter(|agent| agent.cli.is_none() || asked == own_model)
        .and_then(|agent| agent.effort.as_deref());
    let effort = named(task.effort.as_deref())
        .or_else(|| named(own_effort))
        .or_else(|| named(row.and_then(|row| row.default_effort.as_deref())));
    let tier = named_tier(task.tier.as_deref()).filter(|_| agent.is_some());
    let choice = model.and_then(|model| choice_of(model, offered));
    let efforts = row
        .map(|row| &row.efforts)
        .or_else(|| choice.and_then(|choice| choice.efforts.as_ref()));
    phone::CrewRunsWith {
        model: model.map(str::to_owned),
        model_name: model.map(|model| match choice {
            Some(choice) => choice.label.clone(),
            None => model_name(model, listed),
        }),
        effort: effort.map(str::to_owned),
        takes_effort: effort.is_some() || efforts.is_none_or(|efforts| !efforts.is_empty()),
        tier: tier.map(str::to_owned),
        tier_name: tier.map(|tier| tier_name(tier, listed)),
    }
}

/// A speed above the standard one.
fn named_tier(tier: Option<&str>) -> Option<&str> {
    tier.filter(|tier| !tier.is_empty() && *tier != STANDARD_TIER)
}

fn tier_name(tier: &str, listed: &[AgentModel]) -> String {
    let labelled = listed
        .iter()
        .flat_map(|model| &model.tiers)
        .find(|found| found.id == tier);
    if let Some(labelled) = labelled {
        return labelled.label.clone();
    }
    match TIERS.iter().find(|(id, _)| *id == tier) {
        Some((_, name)) => (*name).to_owned(),
        None => {
            let mut letters = tier.chars();
            let first = letters.next().map(|first| first.to_ascii_uppercase());
            first.into_iter().chain(letters).collect()
        }
    }
}

fn model_name(id: &str, listed: &[AgentModel]) -> String {
    match listed.iter().find(|model| model.id == id) {
        Some(model) => model.label.clone(),
        None => claude_model_name(id).unwrap_or_else(|| id.to_owned()),
    }
}

/// What Claude Code offers as `id`, however that is spelled: by its alias or the full name the
/// alias stands for, with what the CLI adds in brackets (`claude-opus-5-6[1m]`) or without.
fn choice_of<'a>(id: &str, offered: &'a [ModelChoice]) -> Option<&'a ModelChoice> {
    let plain = id.split('[').next().unwrap_or(id);
    offered
        .iter()
        .find(|choice| choice.id == plain)
        .or_else(|| {
            offered
                .iter()
                .find(|choice| choice.model.as_deref() == Some(plain))
        })
}

#[cfg(test)]
#[path = "runs_tests.rs"]
mod tests;
