//! Projects and their member cards: kept in the store, held whole in memory.

mod account;
pub(super) mod convert;
pub(super) mod edit;
pub(super) mod picture;
pub(super) mod read_folders;
pub(super) mod sections;
mod settings;
pub(super) mod validate;

use std::sync::Arc;

use cm_proto::{ApiError, CrewHandbook, CrewMember, CrewProject, Event, TeamMemberRef};
use jiff::Timestamp;

use super::Crew;

/// A project as the crew holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Project {
    pub(super) view: CrewProject,
    pub(super) handbook: CrewHandbook,
}

impl Project {
    pub(super) fn member(&self, id: &str) -> Option<&CrewMember> {
        self.view.members.iter().find(|member| member.id == id)
    }

    /// A card by its id, or by its name regardless of case.
    pub(super) fn member_named(&self, named: &str) -> Option<&CrewMember> {
        self.member(named).or_else(|| {
            self.view
                .members
                .iter()
                .find(|member| validate::is_same_name(&member.name, named))
        })
    }

    /// The project's accounts, leads first, each once.
    pub(super) fn accounts(&self) -> Vec<cm_model::InstanceId> {
        let mut accounts = Vec::new();
        for member in &self.view.members {
            if let TeamMemberRef::Account(account) = member.worker
                && !accounts.contains(&account)
            {
                accounts.push(account);
            }
        }
        accounts
    }
}

pub(super) fn project_not_found(project: &str) -> ApiError {
    ApiError::not_found("project", project)
}

pub(super) fn member_not_found(member: &str) -> ApiError {
    ApiError::not_found("member", member)
}

impl Crew {
    pub(crate) fn projects(&self) -> Vec<CrewProject> {
        self.state()
            .projects
            .iter()
            .map(|project| project.view.clone())
            .collect()
    }

    pub(super) fn project(&self, id: &str) -> Result<Project, ApiError> {
        self.state()
            .project(id)
            .cloned()
            .ok_or_else(|| project_not_found(id))
    }

    /// A project's folders; none of one that is gone.
    pub(crate) fn folders_of(&self, id: &str) -> Vec<String> {
        let state = self.state();
        let project = state.project(id);
        project.map_or_else(Vec::new, |project| project.view.folders.clone())
    }

    /// Reads every project again and tells of those that look different.
    pub(super) async fn reload_projects(&self) -> Result<(), ApiError> {
        let read = self
            .store
            .call(|store| {
                let projects = store.crew_projects()?;
                let mut handbooks = Vec::with_capacity(projects.len());
                for project in &projects {
                    handbooks.push(store.crew_handbook(&project.id)?.unwrap_or_default());
                }
                Ok(projects.into_iter().zip(handbooks).collect::<Vec<_>>())
            })
            .await?;
        let projects: Vec<Project> = read
            .into_iter()
            .map(|(record, handbook)| convert::project(record, handbook))
            .collect();
        let changed: Vec<CrewProject> = {
            let mut state = self.state();
            let changed = projects
                .iter()
                .filter(|project| {
                    state
                        .project(&project.view.id)
                        .is_none_or(|before| before.view != project.view)
                })
                .map(|project| project.view.clone())
                .collect();
            state.projects = projects;
            changed
        };
        for project in changed {
            self.events.publish(Event::CrewProject(Box::new(project)));
        }
        Ok(())
    }

    pub(crate) fn handbook(&self, project: &str) -> Result<CrewHandbook, ApiError> {
        Ok(self.project(project)?.handbook)
    }

    pub(crate) async fn set_handbook(
        &self,
        project: &str,
        text: &str,
        by: cm_proto::TeamActor,
    ) -> Result<CrewHandbook, ApiError> {
        let text = validate::handbook(text)?;
        let _writing = self.writing.lock().await;
        let now = Timestamp::now();
        let (id, kept, word) = (
            project.to_owned(),
            text.clone(),
            super::board::record::word(&by),
        );
        let read = self
            .store
            .call(move |store| {
                store.set_crew_handbook(&id, &kept, &word, now)?;
                store.crew_handbook(&id)
            })
            .await?;
        let Some(read) = read else {
            return Err(project_not_found(project));
        };
        let handbook = CrewHandbook {
            project: project.to_owned(),
            text,
            updated_at: Some(now),
            by: Some(by),
            before: read.before,
        };
        if let Some(found) = self
            .state()
            .projects
            .iter_mut()
            .find(|found| found.view.id == project)
        {
            found.handbook = handbook.clone();
        }
        self.events
            .publish(Event::CrewHandbook(Box::new(handbook.clone())));
        Ok(handbook)
    }

    /// Keeps names current, and lets go of the cards of accounts and agents that went.
    pub(super) fn follow_names(self: &Arc<Self>, shutdown: tokio_util::sync::CancellationToken) {
        let crew = Arc::clone(self);
        let mut events = self.events.subscribe();
        tokio::spawn(async move {
            loop {
                let event = tokio::select! {
                    () = shutdown.cancelled() => return,
                    event = events.recv() => event,
                };
                let is_stale = match &event {
                    Ok(event) => crew.is_stale_after(event),
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => true,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                };
                if matches!(event, Ok(Event::TeamAgents(_))) {
                    if let Some(engine) = crew.engine() {
                        engine.refresh().await;
                    }
                    crew.agents_changed();
                }
                if matches!(event, Ok(Event::FolderChanged(_) | Event::FolderRemoved(_))) {
                    // What waits for a folder looks again.
                    crew.members_changed();
                }
                if is_stale {
                    let writing = crew.writing.lock().await;
                    let names = crew.reload_names().await;
                    if let Err(error) = names.and(crew.reload_projects().await) {
                        tracing::warn!(code = %error.code, "could not read the crew's projects");
                    }
                    drop(writing);
                    crew.members_changed();
                }
            }
        });
    }

    fn is_stale_after(&self, event: &Event) -> bool {
        let state = self.state();
        let known = |worker: &TeamMemberRef| state.names.get(worker).map(String::as_str);
        match event {
            Event::InstanceChanged(view) => {
                let worker = TeamMemberRef::Account(view.instance.id);
                known(&worker) != Some(view.instance.name.as_str())
            }
            Event::InstanceRemoved(removed) => known(&TeamMemberRef::Account(removed.id)).is_some(),
            Event::TeamAgents(agents) => {
                let count = state
                    .names
                    .keys()
                    .filter(|worker| matches!(worker, TeamMemberRef::Agent(_)))
                    .count();
                count != agents.len()
                    || agents.iter().any(|agent| {
                        known(&TeamMemberRef::Agent(agent.id.clone())) != Some(agent.name.as_str())
                    })
            }
            _ => false,
        }
    }

    /// Members, seats or holds changed: waiting tasks and goals are looked at again.
    pub(super) fn members_changed(self: &Arc<Self>) {
        self.kick();
        self.tell_workers();
        if let Some(lead) = self.lead() {
            lead.recheck();
        }
    }
}
