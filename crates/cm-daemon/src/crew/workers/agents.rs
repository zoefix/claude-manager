//! The agents on this computer as their tasks' model, effort and speed are told of them where a
//! task names none itself: their own settings, and the models they listed as far as these were
//! read. Nothing is asked of an agent for it.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use cm_proto::{AgentModel, ApiError, Event, HostAgentKind, TeamMemberRef};
use tokio::sync::broadcast;
use tokio_util::sync::CancellationToken;

use crate::crew::Crew;
use crate::team::agents::catalog::Cli;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct AgentReading {
    pub(crate) kind: Option<HostAgentKind>,
    /// The CLI of the catalog that a `cli` agent is.
    pub(crate) cli: Option<&'static Cli>,
    pub(crate) model: Option<String>,
    pub(crate) effort: Option<String>,
    /// Empty until it listed them.
    pub(crate) models: Vec<AgentModel>,
}

impl Crew {
    /// `None` for an agent that is not registered.
    pub(crate) fn agent_reading(&self, agent: &str) -> Option<AgentReading> {
        self.state().agents.get(agent).cloned()
    }

    /// Reads them anew, and tells of the open tasks of those that are not as before.
    pub(in crate::crew) async fn reload_agents(&self) -> Result<(), ApiError> {
        let found: HashMap<String, AgentReading> = self
            .team
            .agents_and_models()
            .await?
            .into_iter()
            .map(|(agent, models)| {
                let reading = AgentReading {
                    kind: Some(agent.kind),
                    cli: agent.cli,
                    model: agent.model,
                    effort: agent.effort,
                    models,
                };
                (agent.id, reading)
            })
            .collect();
        let told: Vec<String> = {
            let mut state = self.state();
            let before = std::mem::replace(&mut state.agents, found);
            let after = &state.agents;
            let changed: HashSet<&String> = before
                .keys()
                .chain(after.keys())
                .filter(|agent| before.get(*agent) != after.get(*agent))
                .collect();
            let of_changed = |worker: &TeamMemberRef| matches!(worker, TeamMemberRef::Agent(agent) if changed.contains(agent));
            let tasks = state.tasks.values();
            tasks
                .filter(|task| of_changed(&task.worker))
                .map(|task| task.id.clone())
                .collect()
        };
        for id in told {
            self.publish_task(&id);
        }
        Ok(())
    }

    /// Keeps them current.
    pub(in crate::crew) fn follow_agents(self: &Arc<Self>, shutdown: CancellationToken) {
        let crew = Arc::clone(self);
        let mut events = self.events.subscribe();
        let mut lists = self.team.model_lists();
        tokio::spawn(async move {
            loop {
                let is_stale = tokio::select! {
                    () = shutdown.cancelled() => return,
                    event = events.recv() => match event {
                        Ok(event) => matches!(event, Event::TeamAgents(_)),
                        Err(broadcast::error::RecvError::Lagged(_)) => true,
                        Err(broadcast::error::RecvError::Closed) => return,
                    },
                    changed = lists.changed() => match changed {
                        Ok(()) => true,
                        Err(_) => return,
                    },
                };
                if !is_stale {
                    continue;
                }
                if let Err(error) = crew.reload_agents().await {
                    tracing::warn!(code = %error.code, "could not read the agents on this computer");
                }
            }
        });
    }
}
