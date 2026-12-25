//! The model and effort a card and its tasks name, as far as who does them takes these
//! (`docs/delegation.md`〈目錄 CLI 的模型與推理強度〉). A run leaves out what is not taken, and a
//! task never names what it does not run with. What an agent CLI from the catalog does not take
//! is refused where it is written. What another agent is never given is left out of the task,
//! and 駕駛員 hears so in the answer. What else a worker does not take, it says itself as a run
//! starts.

use cm_proto::{ApiError, CrewMember, TeamMemberRef};

use super::AgentReading;
use crate::crew::State;
use crate::crew::directory::validate::invalid;
use crate::team::agents::command;

/// A model and an effort, none where they are left to who does the work.
type Chosen = (Option<String>, Option<String>);

/// What a task runs with.
#[derive(Debug)]
pub(in crate::crew) struct Given {
    pub(in crate::crew) model: Option<String>,
    pub(in crate::crew) effort: Option<String>,
    /// What was named and the task goes without, in words for 駕駛員.
    pub(in crate::crew) left_out: Vec<String>,
}

impl State {
    fn agent_of(&self, worker: &TeamMemberRef) -> Option<&AgentReading> {
        match worker {
            TeamMemberRef::Agent(agent) => self.agents.get(agent),
            TeamMemberRef::Account(_) | TeamMemberRef::Codex(_) | TeamMemberRef::Unknown => None,
        }
    }

    /// What `card` names, as far as its tasks are given it.
    pub(in crate::crew) fn choice_of(&self, card: &CrewMember) -> Chosen {
        self.passed_on(&card.worker, self.known_to_cli(card))
    }

    /// What `card` names, without what its CLI does not take: a card from before this was
    /// checked may still name it.
    fn known_to_cli(&self, card: &CrewMember) -> Chosen {
        let (model, effort) = (card.model.clone(), card.effort.clone());
        let agent = self.agent_of(&card.worker);
        let Some((agent, cli)) = agent.and_then(|agent| Some((agent, agent.cli?))) else {
            return (model, effort);
        };
        let model = model.filter(|model| cli.checked_model(model).is_ok());
        let has_model = model.is_some() || agent.model.is_some();
        let effort = effort.filter(|effort| cli.checked_effort_with(effort, has_model).is_ok());
        (model, effort)
    }

    /// Whether any model, and any effort, is passed on to `worker`.
    fn takes(&self, worker: &TeamMemberRef) -> (bool, bool) {
        let kind = self.agent_of(worker).and_then(|agent| agent.kind);
        (
            kind.is_none_or(command::takes_model),
            kind.is_none_or(command::takes_effort),
        )
    }

    /// What of these a run of `worker` is given. What the CLI of a catalog agent takes of them
    /// is checked apart.
    fn passed_on(&self, worker: &TeamMemberRef, (model, effort): Chosen) -> Chosen {
        let (takes_model, takes_effort) = self.takes(worker);
        (
            model.filter(|model| takes_model && command::is_value(model)),
            effort.filter(|effort| takes_effort && command::is_value(effort)),
        )
    }

    /// What a task of `card` runs with: the model and effort written for it, else the card's.
    /// The card's effort was chosen for the model its tasks run with otherwise, and goes to no
    /// other one.
    pub(in crate::crew) fn choice_for(
        &self,
        card: &CrewMember,
        model: Option<String>,
        effort: Option<String>,
    ) -> Result<Given, ApiError> {
        let (card_model, card_effort) = self.choice_of(card);
        let own = self.agent_of(&card.worker);
        let usual = card_model
            .as_deref()
            .or(own.and_then(|agent| agent.model.as_deref()));
        let has_model = model.is_some() || usual.is_some();
        self.check_taken(&card.worker, model.as_deref(), effort.as_deref(), has_model)?;
        let written = (model, effort);
        let (model, effort) = self.passed_on(&card.worker, written.clone());
        let is_another = model.is_some() && model.as_deref() != usual;
        let effort = effort.or(card_effort.filter(|_| !is_another));
        let given = (model.or(card_model), effort);
        let left_out = self.left_out(card, &written, &given);
        let (model, effort) = given;
        Ok(Given {
            model,
            effort,
            left_out,
        })
    }

    /// What was written for a task of `card`, or else stands on the card, and is not in `given`.
    fn left_out(&self, card: &CrewMember, written: &Chosen, given: &Chosen) -> Vec<String> {
        let name = &card.name;
        let (takes_model, takes_effort) = self.takes(&card.worker);
        let why = |what: &str, is_taken: bool| {
            if is_taken {
                "it is not a name Claude Manager can pass on".to_owned()
            } else {
                format!("{name}'s agent takes no {what} from a task")
            }
        };
        let mut left = Vec::new();
        match (&written.0, &card.model, &given.0) {
            (Some(model), _, kept) if kept.as_ref() != Some(model) => {
                let instead = match kept {
                    Some(kept) => format!("{kept}, as {name}'s card says"),
                    None => "the agent's own".to_owned(),
                };
                left.push(format!(
                    "model {model} was left out: {}, so the task runs with {instead}",
                    why("model", takes_model)
                ));
            }
            (None, Some(model), None) => left.push(format!(
                "{name}'s card names the model {model}, which its agent does not take: the task \
                 runs with the agent's own"
            )),
            _ => {}
        }
        match (&written.1, &card.effort, &given.1) {
            (Some(effort), _, kept) if kept.as_ref() != Some(effort) => {
                let instead = match kept {
                    Some(kept) => format!("{kept}, as {name}'s card says"),
                    None => "the default one".to_owned(),
                };
                left.push(format!(
                    "effort {effort} was left out: {}, so the task runs at {instead}",
                    why("effort", takes_effort)
                ));
            }
            (None, Some(effort), None) if self.choice_of(card).1.is_none() => left.push(format!(
                "{name}'s card names the effort {effort}, which its agent does not take: the \
                 task runs at the default one"
            )),
            (None, Some(effort), None) => left.push(format!(
                "{name}'s card names the effort {effort}, which goes only with the model it was \
                 chosen for: the task runs at the default one (with a model, name the effort too)"
            )),
            _ => {}
        }
        left
    }

    /// A card about to be kept, with what its CLI takes. Refuses anything else that is new on
    /// it; what it named `before` already is left out, so that the rest can still be changed.
    pub(in crate::crew) fn card_as_taken(
        &self,
        mut card: CrewMember,
        before: Option<&CrewMember>,
    ) -> Result<CrewMember, ApiError> {
        let before = before.filter(|before| before.worker == card.worker);
        let is_new_model = before.is_none_or(|before| before.model != card.model);
        let is_new_effort = before.is_none_or(|before| before.effort != card.effort);
        let model = card.model.as_deref().filter(|_| is_new_model);
        let effort = card.effort.as_deref().filter(|_| is_new_effort);
        let own = self.agent_of(&card.worker);
        let has_model = card.model.is_some() || own.is_some_and(|agent| agent.model.is_some());
        self.check_taken(&card.worker, model, effort, has_model)?;
        (card.model, card.effort) = self.known_to_cli(&card);
        Ok(card)
    }

    /// Refuses a model or an effort that `worker`'s CLI does not take, in words that say what it
    /// does. `has_model`: whether the run has a model, wherever that is named.
    fn check_taken(
        &self,
        worker: &TeamMemberRef,
        model: Option<&str>,
        effort: Option<&str>,
        has_model: bool,
    ) -> Result<(), ApiError> {
        let Some(cli) = self.agent_of(worker).and_then(|agent| agent.cli) else {
            return Ok(());
        };
        if let Some(model) = model {
            cli.checked_model(model)
                .map_err(|why| invalid("model", "not_taken", why))?;
        }
        if let Some(effort) = effort {
            cli.checked_effort_with(effort, has_model)
                .map_err(|why| invalid("effort", "not_taken", why))?;
        }
        Ok(())
    }
}
