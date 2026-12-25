//! The person's changes to projects and member cards (and a lineup's).

use std::path::Path;
use std::sync::Arc;

use cm_model::{InstanceId, Provider};
use cm_proto::{
    AddCrewMember, ApiError, CrewCapacity, CrewHandbook, CrewMember, CrewMemberTarget, CrewProject,
    CrewTaskState, DEFAULT_CREW_NEWS_MINUTES, DEFAULT_CREW_OPEN_GOALS, DEFAULT_CREW_WATCHES, Event,
    HoldCrewMember, MAX_CREW_PROJECTS, MoveCrewMember, NewCrewMember, NewCrewProject, Removed,
    TeamMemberRef, UpdateCrewMember, UpdateCrewProject,
};
use jiff::Timestamp;

use super::validate::{self, invalid};
use super::{Project, convert, member_not_found, project_not_found, read_folders, settings};
use crate::crew::{Crew, ids};

impl Crew {
    pub(crate) async fn create_project(
        self: &Arc<Self>,
        params: NewCrewProject,
    ) -> Result<CrewProject, ApiError> {
        let name = params
            .name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(validate::project_name)
            .transpose()?;
        let folders = self.checked_folders(params.folders).await?;
        if name.is_none() && folders.is_empty() {
            return Err(invalid(
                "name",
                "empty",
                "a project needs a name or a folder to be called after",
            ));
        }
        let _writing = self.writing.lock().await;
        if self.state().projects.len() >= MAX_CREW_PROJECTS {
            return Err(invalid(
                "project",
                "too_many",
                format!("at most {MAX_CREW_PROJECTS} projects"),
            )
            .with_param("limit", MAX_CREW_PROJECTS));
        }
        let taken = self.store.call(|store| store.crew_ids()).await?;
        let id = ids::short(b'g', |id| taken.contains(id))?;
        let now = Timestamp::now();
        let mut members = Vec::new();
        if let Some(account) = params.lead {
            let new = NewCrewMember {
                name: self.lead_name().to_owned(),
                worker: self.lead_of(account, params.lead_provider).await?,
                avatar: None,
                is_lead: true,
                model: None,
                effort: None,
                tier: None,
                seats: None,
                note: None,
                engine: None,
                spec_template: None,
                handbook_sections: None,
                is_verifier: None,
            };
            let member = ids::short(b'm', |id| taken.contains(id))?;
            members.push(validate::member(new, member, None, &[])?);
        }
        self.check_workers(&members).await?;
        let project = Project {
            view: CrewProject {
                id: id.clone(),
                name,
                from_account: None,
                folders,
                members,
                capacities: Vec::new(),
                ask_before_landing: false,
                hand_in: None,
                keep_merged_worktrees: false,
                spare_worktrees: 0,
                member_commands: Vec::new(),
                member_read_folders: Vec::new(),
                machine_command: None,
                dashboard_command: None,
                leads_open_goals: true,
                max_open_goals: DEFAULT_CREW_OPEN_GOALS,
                board: cm_proto::CrewBoardMode::On,
                board_ignored: Vec::new(),
                default_verifier: None,
                news_minutes: DEFAULT_CREW_NEWS_MINUTES,
                max_watches: DEFAULT_CREW_WATCHES,
                switch_codex_accounts: false,
                created_at: now,
                updated_at: now,
            },
            handbook: CrewHandbook {
                project: id.clone(),
                text: String::new(),
                updated_at: None,
                by: None,
                before: None,
            },
        };
        self.keep_project(project).await?;
        tracing::info!(project = %id, "made a project of the crew");
        Ok(self.project(&id)?.view)
    }

    pub(crate) async fn update_project(
        self: &Arc<Self>,
        params: UpdateCrewProject,
    ) -> Result<CrewProject, ApiError> {
        let changes = settings::Changes::of(&params)?;
        let sets_dashboard = changes.sets_dashboard();
        let paces_news = params.news_minutes.is_some();
        let folders = match params.folders {
            Some(folders) => Some(self.checked_folders(folders).await?),
            None => None,
        };
        let read_folders = match params.member_read_folders {
            Some(read) => Some(
                self.checked_read_folders(&params.project, read, folders.as_deref())
                    .await?,
            ),
            None => None,
        };
        let capacities: Option<Vec<CrewCapacity>> =
            params.capacities.map(validate::capacities).transpose()?;
        let name = match params.name.as_deref().map(str::trim) {
            None => None,
            Some("") => Some(None),
            Some(name) => Some(Some(validate::project_name(name)?)),
        };
        self.change_project(&params.project, |project| {
            if let Some(name) = name {
                project.view.name = name;
            }
            if let Some(folders) = folders {
                project.view.folders = folders;
            }
            if let Some(read) = read_folders {
                project.view.member_read_folders = read;
            }
            if let Some(capacities) = capacities {
                project.view.capacities = capacities;
            }
            if let Some(ask) = params.ask_before_landing {
                project.view.ask_before_landing = ask;
            }
            changes.apply(&mut project.view)
        })
        .await
        .inspect(|changed| {
            if sets_dashboard {
                self.dashboard_changed(&changed.id);
            }
            if paces_news {
                self.news_paced(&changed.id);
            }
        })
    }

    /// Refused while a task of it works; branches, conversations and the worktrees of tasks that
    /// were not closed stay.
    pub(crate) async fn delete_project(self: &Arc<Self>, project: &str) -> Result<(), ApiError> {
        let _writing = self.writing.lock().await;
        let goals: Vec<String> = {
            let state = self.state();
            state
                .project(project)
                .ok_or_else(|| project_not_found(project))?;
            if let Some(task) = state
                .tasks
                .values()
                .find(|task| task.project == project && task.state == CrewTaskState::Working)
            {
                return Err(ApiError::invalid_request(format!(
                    "{} works on a task of the project; stop it first",
                    task.member_name
                ))
                .with_param("reason", "working")
                .with_param("task", &task.id));
            }
            state
                .goals
                .values()
                .filter(|goal| goal.project == project)
                .map(|goal| goal.id.clone())
                .collect()
        };
        for goal in &goals {
            self.grants.revoke_goal(goal);
            if let Some(lead) = self.lead() {
                lead.end(goal).await;
            }
        }
        let ended: Vec<String> = {
            let state = self.state();
            state
                .tasks
                .values()
                .filter(|task| task.project == project && task.live.run.is_some())
                .map(|task| task.id.clone())
                .collect()
        };
        for task in &ended {
            self.end_run(task).await;
        }
        // Nothing the tasks' jobs left running goes on without them.
        let tasks: Vec<String> = {
            let state = self.state();
            state
                .tasks
                .values()
                .filter(|task| task.project == project)
                .map(|task| task.id.clone())
                .collect()
        };
        for task in &tasks {
            self.stop_task_jobs(task).await;
        }
        let left = self.left_by_project(project).await;
        self.remove_pictures(project).await;
        self.remove_transcripts(project).await;
        let id = project.to_owned();
        self.store
            .call(move |store| store.delete_crew_project(&id))
            .await?;
        let gone: Vec<String> = {
            let mut state = self.state();
            let gone = state
                .tasks
                .values()
                .filter(|task| task.project == project)
                .map(|task| task.id.clone())
                .collect();
            state.projects.retain(|found| found.view.id != project);
            state.goals.retain(|_, goal| goal.project != project);
            state.tasks.retain(|_, task| task.project != project);
            gone
        };
        // From here no command starts for them; those running end.
        self.end_hand_ins(&gone);
        self.forget_dashboard(project).await;
        for goal in &goals {
            self.stops.forget(goal);
        }
        self.events.publish(Event::CrewProjectRemoved(Removed {
            id: project.to_owned(),
        }));
        self.tell_workers();
        self.sweep_left(left);
        tracing::info!(project, "deleted a project of the crew");
        Ok(())
    }

    pub(crate) async fn add_member(
        self: &Arc<Self>,
        params: AddCrewMember,
    ) -> Result<CrewProject, ApiError> {
        let id = self.new_member_id().await?;
        self.check_worker(&params.member.worker).await?;
        self.change_project(&params.project, |project| {
            let others: Vec<&CrewMember> = project.view.members.iter().collect();
            let member = self.card_from(params.member, id, None, &others)?;
            project.view.members.push(member);
            Ok(())
        })
        .await
    }

    pub(crate) async fn update_member(
        self: &Arc<Self>,
        params: UpdateCrewMember,
    ) -> Result<CrewProject, ApiError> {
        self.check_worker(&params.member.worker).await?;
        self.change_project(&params.project, |project| {
            let at = position(project, &params.id)?;
            let before = project.view.members[at].clone();
            let others: Vec<&CrewMember> = project
                .view
                .members
                .iter()
                .filter(|member| member.id != params.id)
                .collect();
            if before.is_lead
                && (!params.member.is_lead || params.member.worker.account().is_none())
            {
                keeps_a_lead(project, &before)?;
            }
            let member = self.card_from(params.member, params.id, Some(&before), &others)?;
            project.view.members[at] = member;
            Ok(())
        })
        .await
    }

    /// Its tasks stay, for 駕駛員 to move; refused while it works on one.
    pub(crate) async fn remove_member(
        self: &Arc<Self>,
        params: CrewMemberTarget,
    ) -> Result<CrewProject, ApiError> {
        let changed = self
            .change_project(&params.project, |project| {
                let at = position(project, &params.member)?;
                if let Some(task) = self.state().tasks.values().find(|task| {
                    task.member.as_deref() == Some(params.member.as_str())
                        && task.state == CrewTaskState::Working
                }) {
                    return Err(ApiError::invalid_request(format!(
                        "{} works on a task; stop it first",
                        project.view.members[at].name
                    ))
                    .with_param("reason", "working")
                    .with_param("task", &task.id));
                }
                keeps_a_lead(project, &project.view.members[at])?;
                project.view.members.remove(at);
                Ok(())
            })
            .await?;
        self.remove_picture(&params.project, &params.member).await;
        self.publish_tasks_of_member(&params.member);
        Ok(changed)
    }

    /// Puts a card before another, or last; leads stay ahead of the others.
    pub(crate) async fn move_member(
        self: &Arc<Self>,
        params: MoveCrewMember,
    ) -> Result<CrewProject, ApiError> {
        self.change_project(&params.project, |project| {
            let at = position(project, &params.member)?;
            let member = project.view.members.remove(at);
            let to = match &params.before {
                Some(before) => position(project, before)?,
                None => project.view.members.len(),
            };
            project.view.members.insert(to, member);
            Ok(())
        })
        .await
    }

    pub(crate) async fn hold_member(
        self: &Arc<Self>,
        params: HoldCrewMember,
    ) -> Result<CrewProject, ApiError> {
        self.hold_member_by(params, &crate::crew::actions::By::You)
            .await
    }

    /// [`Self::hold_member`] as `by` asked. A plugin holds only a card that does tasks (a pilot
    /// card held would hand its goals to another pilot, which only the person decides), keeps
    /// to a hold already there, and lets go only of a card it held itself.
    pub(in crate::crew) async fn hold_member_by(
        self: &Arc<Self>,
        params: HoldCrewMember,
        by: &crate::crew::actions::By,
    ) -> Result<CrewProject, ApiError> {
        let plugin = by.plugin().cloned();
        let changed = self
            .change_project(&params.project, |project| {
                let at = position(project, &params.member)?;
                let card = &mut project.view.members[at];
                match plugin {
                    None => {
                        card.is_held = params.is_held;
                        card.held_by = None;
                    }
                    Some(_) if card.is_lead && params.is_held => {
                        return Err(crate::crew::asker::only_the_persons(
                            "holds a pilot card: its goals would go to another pilot",
                        ));
                    }
                    Some(plugin) if params.is_held => {
                        if !card.is_held {
                            card.is_held = true;
                            card.held_by = Some(plugin);
                        }
                    }
                    Some(plugin) => {
                        let is_its_own = card
                            .held_by
                            .as_ref()
                            .is_some_and(|held_by| held_by.id == plugin.id);
                        if card.is_held && !is_its_own {
                            return Err(ApiError::invalid_request(
                                "only who held the card lets it work again: the person, or the \
                                 plugin that did",
                            )
                            .with_param("reason", "not_its_hold"));
                        }
                        card.is_held = false;
                        card.held_by = None;
                    }
                }
                Ok(())
            })
            .await?;
        self.publish_tasks_of_member(&params.member);
        Ok(changed)
    }

    /// Reads the project, lets `edit` change it, keeps it and tells everyone.
    pub(in crate::crew) async fn change_project(
        self: &Arc<Self>,
        project: &str,
        edit: impl FnOnce(&mut Project) -> Result<(), ApiError> + Send,
    ) -> Result<CrewProject, ApiError> {
        if !cm_proto::is_crew_project_id(project) {
            return Err(invalid("project", "invalid", "not a project id"));
        }
        let _writing = self.writing.lock().await;
        let mut changed = self.project(project)?;
        edit(&mut changed)?;
        // A default verifier is a verifier card of the project, or none.
        let view = &mut changed.view;
        let is_verifier = |id: &String| {
            view.members
                .iter()
                .any(|member| member.id == *id && member.is_verifier && !member.is_lead)
        };
        if !view.default_verifier.as_ref().is_none_or(is_verifier) {
            view.default_verifier = None;
        }
        // Leads first; the order among them, and among the others, stays.
        changed.view.members.sort_by_key(|member| !member.is_lead);
        changed.view.updated_at = Timestamp::now();
        self.keep_project(changed).await?;
        Ok(self.project(project)?.view)
    }

    /// The caller holds `writing`.
    async fn keep_project(self: &Arc<Self>, project: Project) -> Result<(), ApiError> {
        let record = convert::record(&project);
        self.store
            .call(move |store| store.save_crew_project(&record))
            .await?;
        self.reload_projects().await?;
        self.members_changed();
        Ok(())
    }

    pub(in crate::crew) async fn new_member_id(&self) -> Result<String, ApiError> {
        let taken = self.store.call(|store| store.crew_ids()).await?;
        ids::short(b'm', |id| taken.contains(id))
    }

    /// A card as written ([`validate::member`]), its model and effort as its agent's CLI
    /// takes them.
    pub(in crate::crew) fn card_from(
        &self,
        new: NewCrewMember,
        id: String,
        before: Option<&CrewMember>,
        others: &[&CrewMember],
    ) -> Result<CrewMember, ApiError> {
        let card = validate::member(new, id, before, others)?;
        self.state().card_as_taken(card, before)
    }

    /// Which of `account`'s two leads a new project: the one asked for, else whom its new
    /// conversations are with.
    async fn lead_of(
        &self,
        account: InstanceId,
        provider: Option<Provider>,
    ) -> Result<TeamMemberRef, ApiError> {
        let provider = match provider {
            Some(provider) => provider,
            None => self
                .store
                .call(move |store| store.instance(account))
                .await?
                .map_or_else(Provider::default, |account| account.default_provider()),
        };
        Ok(TeamMemberRef::of(account, provider))
    }

    async fn check_workers(&self, members: &[CrewMember]) -> Result<(), ApiError> {
        for member in members {
            self.check_worker(&member.worker).await?;
        }
        Ok(())
    }

    /// The account or agent is on this computer.
    pub(in crate::crew) async fn check_worker(
        &self,
        worker: &TeamMemberRef,
    ) -> Result<(), ApiError> {
        let wanted = worker.clone();
        let is_there = self
            .store
            .call(move |store| {
                let has = |id: InstanceId, provider| {
                    let account = store.instance(id)?;
                    Ok(account.is_some_and(|account| account.has(provider)))
                };
                match &wanted {
                    TeamMemberRef::Account(id) => has(*id, Provider::Claude),
                    TeamMemberRef::Codex(id) => has(*id, Provider::Codex),
                    TeamMemberRef::Agent(id) => Ok(store.host_agent(id)?.is_some()),
                    TeamMemberRef::Unknown => Ok(false),
                }
            })
            .await?;
        if is_there {
            Ok(())
        } else {
            Err(ApiError::not_found("worker", worker.key()).with_param("reason", "worker_gone"))
        }
    }

    async fn checked_folders(&self, folders: Vec<String>) -> Result<Vec<String>, ApiError> {
        if folders.is_empty() {
            return Ok(folders);
        }
        let shared = self.store.call(|store| store.list_folders()).await?;
        tokio::task::spawn_blocking(move || crate::teams::validate::folders(folders, &shared))
            .await
            .map_err(|_| ApiError::internal("the folders could not be checked"))?
    }

    /// Folders members may read, against the project's folders as they are about to be.
    async fn checked_read_folders(
        &self,
        project: &str,
        read: Vec<String>,
        folders: Option<&[String]>,
    ) -> Result<Vec<String>, ApiError> {
        let own = match folders {
            Some(folders) => folders.to_vec(),
            None => self
                .state()
                .project(project)
                .map(|project| project.view.folders.clone())
                .ok_or_else(|| project_not_found(project))?,
        };
        let shared = self.store.call(|store| store.list_folders()).await?;
        tokio::task::spawn_blocking(move || read_folders::checked(&read, &own, &shared))
            .await
            .map_err(|_| ApiError::internal("the folders could not be checked"))?
    }

    /// One of the project's folders, the first when `asked` is none.
    pub(in crate::crew) fn goal_folder(
        project: &Project,
        asked: Option<&str>,
    ) -> Result<String, ApiError> {
        let folders = &project.view.folders;
        match asked {
            None => folders.first().cloned().ok_or_else(|| {
                invalid(
                    "folder",
                    "no_folder",
                    "the project has no folder yet; add one first",
                )
            }),
            Some(asked) => folders
                .iter()
                .find(|folder| Path::new(folder) == Path::new(asked))
                .cloned()
                .ok_or_else(|| {
                    invalid(
                        "folder",
                        "not_in_project",
                        "that is not one of the project's folders",
                    )
                }),
        }
    }
}

/// Refuses to leave the project without a card that leads.
fn keeps_a_lead(project: &Project, going: &CrewMember) -> Result<(), ApiError> {
    let has_another = project
        .view
        .members
        .iter()
        .any(|member| member.is_lead && member.id != going.id);
    if !going.is_lead || has_another {
        return Ok(());
    }
    Err(invalid(
        "member",
        "last_lead",
        format!(
            "{} is the project's only pilot; make another member a pilot first",
            going.name
        ),
    ))
}

fn position(project: &Project, member: &str) -> Result<usize, ApiError> {
    project
        .view
        .members
        .iter()
        .position(|found| found.id == member)
        .ok_or_else(|| member_not_found(member))
}
