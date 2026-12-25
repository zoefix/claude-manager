//! A worker's sign-in: what usage limits, rests and troubles belong to. An account whose 桌面版
//! engine is another account than Claude Code's own has two (`docs/engines.md`): a limit of one
//! never rests the other. An agent whose model families each have their own usage
//! (Antigravity's Gemini and Claude/GPT) has one per family its tasks run: a family's limit
//! rests only its tasks, while the agent's trouble is all of them.

use cm_model::InstanceId;
use cm_proto::{ClaudeEngine, CrewProblem, TeamMemberRef};

use crate::crew::State;
use crate::crew::board::Task;

/// Marks the second in a kept state's key.
const SECOND: &str = "#desktop";
/// Comes before the model family in a kept state's key.
const FAMILY: char = '~';

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct SignIn {
    pub(in crate::crew) worker: TeamMemberRef,
    /// The account's second, Claude Desktop's.
    pub(in crate::crew) is_second: bool,
    /// The agent's model family, for its tasks whose model is of one.
    pub(in crate::crew) family: Option<String>,
}

impl SignIn {
    pub(in crate::crew) fn key(&self) -> String {
        let key = self.worker.key();
        let key = if self.is_second { key + SECOND } else { key };
        match &self.family {
            Some(family) => format!("{key}{FAMILY}{family}"),
            None => key,
        }
    }

    pub(in crate::crew) fn of_key(key: &str) -> Option<Self> {
        let (key, family) = match key.split_once(FAMILY) {
            Some((key, family)) => (key, Some(family.to_owned())),
            None => (key, None),
        };
        let (worker, is_second) = match key.strip_suffix(SECOND) {
            Some(worker) => (worker, true),
            None => (key, false),
        };
        let worker = crate::crew::board::record::worker_of(worker)?;
        let is_right = match worker {
            TeamMemberRef::Account(_) => family.is_none(),
            TeamMemberRef::Agent(_) => {
                !is_second && family.as_ref().is_none_or(|family| !family.is_empty())
            }
            TeamMemberRef::Codex(_) | TeamMemberRef::Unknown => !is_second && family.is_none(),
        };
        is_right.then_some(Self {
            worker,
            is_second,
            family,
        })
    }

    /// The sign-in as a whole, whatever model family it is of: whose trouble is everyone's.
    pub(in crate::crew) fn base(&self) -> Self {
        Self {
            family: None,
            ..self.clone()
        }
    }

    pub(in crate::crew) fn second_of(account: InstanceId) -> Self {
        Self {
            worker: TeamMemberRef::Account(account),
            is_second: true,
            family: None,
        }
    }

    /// `name`, its worker's or its account's, with which sign-in and model family this is.
    pub(super) fn named(&self, name: &str) -> String {
        let second = if self.is_second {
            " (Claude Desktop)"
        } else {
            ""
        };
        match &self.family {
            Some(family) => format!("{name}{second} ({family})"),
            None => format!("{name}{second}"),
        }
    }

    /// What its sign-in alone is asked with: the second is the 桌面版 engine's.
    pub(in crate::crew) fn engine(&self) -> Option<ClaudeEngine> {
        match (&self.worker, self.is_second) {
            (TeamMemberRef::Account(_), true) => Some(ClaudeEngine::Desktop),
            (TeamMemberRef::Account(_), false) => Some(ClaudeEngine::Cli),
            (TeamMemberRef::Codex(_) | TeamMemberRef::Agent(_) | TeamMemberRef::Unknown, _) => None,
        }
    }
}

impl From<&TeamMemberRef> for SignIn {
    fn from(worker: &TeamMemberRef) -> Self {
        Self {
            worker: worker.clone(),
            is_second: false,
            family: None,
        }
    }
}

impl From<TeamMemberRef> for SignIn {
    fn from(worker: TeamMemberRef) -> Self {
        Self {
            worker,
            is_second: false,
            family: None,
        }
    }
}

impl State {
    /// Whose limits and troubles are the task's: its run's, else its card's as it is now.
    pub(in crate::crew) fn sign_in(&self, task: &Task) -> SignIn {
        match &task.live.run {
            Some(run) => run.sign_in.clone(),
            None => SignIn {
                family: self.family_of(&task.worker, task.model.as_deref()),
                ..self.sign_in_of(&task.worker, self.engine_of(task))
            },
        }
    }

    /// The sign-in a card's new tasks run with.
    pub(in crate::crew) fn card_sign_in(&self, card: &cm_proto::CrewMember) -> SignIn {
        SignIn {
            family: self.family_of(&card.worker, card.model.as_deref()),
            ..self.sign_in_of(&card.worker, card.engine)
        }
    }

    /// The model family `model`, else the agent's own model or the default it lists, counts
    /// against, for an agent whose families each have their own usage.
    pub(in crate::crew) fn family_of(
        &self,
        worker: &TeamMemberRef,
        model: Option<&str>,
    ) -> Option<String> {
        let TeamMemberRef::Agent(agent) = worker else {
            return None;
        };
        let reading = self.agents.get(agent)?;
        let listed = reading.models.iter().find(|model| model.is_default);
        let model = model
            .filter(|model| !model.trim().is_empty())
            .or(reading.model.as_deref())
            .or(listed.map(|model| model.id.as_str()))?;
        crate::team::agent_quota::model_family(reading.kind?, model)
    }

    /// The engine the task's next run asks for: its card's, else what its conversation last ran
    /// with under the same worker.
    pub(in crate::crew) fn engine_of(&self, task: &Task) -> Option<ClaudeEngine> {
        let last = task
            .live
            .last
            .as_ref()
            .filter(|last| task.session.is_some() && last.worker == task.worker);
        self.card(task)
            .and_then(|card| card.engine)
            .or_else(|| last?.engine())
    }

    pub(in crate::crew) fn sign_in_of(
        &self,
        worker: &TeamMemberRef,
        choice: Option<ClaudeEngine>,
    ) -> SignIn {
        let is_second = match (worker, &self.linux) {
            (TeamMemberRef::Account(account), Some(linux)) => linux
                .engine(*account, choice)
                .is_some_and(|standing| standing.is_second),
            _ => false,
        };
        SignIn {
            worker: worker.clone(),
            is_second,
            family: None,
        }
    }
}

/// A check sees it: once one passes, it is over.
pub(in crate::crew) fn is_checked(problem: CrewProblem) -> bool {
    matches!(
        problem,
        CrewProblem::ProgramMissing | CrewProblem::NeedsAuthorization
    )
}

/// Only a person changes it.
pub(in crate::crew) fn is_persons(problem: CrewProblem) -> bool {
    matches!(
        problem,
        CrewProblem::SignedOut
            | CrewProblem::VersionNotAllowed
            | CrewProblem::NeedsAuthorization
            | CrewProblem::OrgSettings
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_read_back_and_an_agent_has_one_sign_in() {
        let account = InstanceId::generate();
        let own = SignIn::from(TeamMemberRef::Account(account));
        let second = SignIn::second_of(account);
        assert_ne!(own, second);
        assert_eq!(SignIn::of_key(&own.key()), Some(own.clone()));
        assert_eq!(SignIn::of_key(&second.key()), Some(second.clone()));
        assert_eq!(own.engine(), Some(ClaudeEngine::Cli));
        assert_eq!(second.engine(), Some(ClaudeEngine::Desktop));
        let agent = SignIn::from(TeamMemberRef::Agent("a0001".into()));
        assert_eq!(SignIn::of_key(&agent.key()), Some(agent.clone()));
        assert_eq!(SignIn::of_key(&format!("{}#desktop", agent.key())), None);
        assert_eq!(agent.engine(), None);
        let family = SignIn {
            family: Some("Claude/GPT".into()),
            ..agent.clone()
        };
        assert_eq!(SignIn::of_key(&family.key()), Some(family.clone()));
        assert_ne!(family, agent);
        assert_eq!(family.base(), agent);
        assert_eq!(SignIn::of_key(&format!("{}~Gemini", own.key())), None);
        assert_eq!(SignIn::of_key(&format!("{}~", agent.key())), None);
        let codex = SignIn::from(TeamMemberRef::Codex(account));
        assert_ne!(codex, own);
        assert_eq!(SignIn::of_key(&codex.key()), Some(codex.clone()));
        assert_eq!(SignIn::of_key(&format!("{}#desktop", codex.key())), None);
        assert_eq!(SignIn::of_key(&format!("{}~Gemini", codex.key())), None);
        assert_eq!(codex.engine(), None);
    }
}
