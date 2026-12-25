//! What a phone has 協作 do: the same steps as the app's (`crew::person`), with folders named by
//! the ids this computer gave and its words held to what a conversation takes (`said`).

use std::sync::Arc;

use cm_proto as local;
use cm_remote::api::{ApiError, ApiRequest, ApiResponse, CrewMerges, CrewWorker, Done, Missing};

use super::errors::to_phone;
use super::fit;
use super::said::{said, said_to_lead};
use crate::crew::asker::{Asker, asking};
use crate::crew::person;
use crate::remote::crew::Crews;
use crate::remote::crew::view::folder;
use crate::remote::crew::view::{Sight, View, account_from, new_member, pause, words, worker_from};

fn local_error(error: local::ApiError) -> ApiError {
    to_phone(&error)
}

/// A phone is the person's: what it has 協作 do is theirs (`crew::asker`).
pub(super) async fn carry_out(
    crews: &Arc<dyn Crews>,
    request: ApiRequest,
    sight: Sight,
) -> Result<ApiResponse, ApiError> {
    asking(Asker::Person, carry_out_for_person(crews, request, sight)).await
}

async fn carry_out_for_person(
    crews: &Arc<dyn Crews>,
    request: ApiRequest,
    sight: Sight,
) -> Result<ApiResponse, ApiError> {
    let view = crews.view().map_err(local_error)?.for_phone(sight);
    match request {
        ApiRequest::StartCrewGoal(_)
        | ApiRequest::OpenCrewGoal(_)
        | ApiRequest::SendCrewGoal(_)
        | ApiRequest::UpdateCrewGoal(_)
        | ApiRequest::StopCrewGoal(_)
        | ApiRequest::LandCrewGoal(_) => goal(&view, request).await,
        ApiRequest::SendCrewTask(_)
        | ApiRequest::AnswerCrewTask(_)
        | ApiRequest::StopCrewTask(_)
        | ApiRequest::MoveCrewTask(_)
        | ApiRequest::MergeCrewTasks(_)
        | ApiRequest::CloseCrewTask(_) => task(&view, request).await,
        ApiRequest::AddCrewMember(_)
        | ApiRequest::UpdateCrewMember(_)
        | ApiRequest::RemoveCrewMember(_)
        | ApiRequest::MoveCrewMember(_)
        | ApiRequest::HoldCrewMember(_) => member(&view, request).await,
        ApiRequest::AnswerCrewAsk(_)
        | ApiRequest::DismissCrewAsk(_)
        | ApiRequest::SendBackCrewReview(_)
        | ApiRequest::ForkCrewTask(_)
        | ApiRequest::CrewBatch(_)
        | ApiRequest::HandInCrewTask(_)
        | ApiRequest::CancelCrewWatch(_)
        | ApiRequest::StopCrewJob(_)
        | ApiRequest::OpenCrewGoalAnew(_)
        | ApiRequest::ApproveCrewCommand(_)
        | ApiRequest::RemoveCrewWorktree(_)
        | ApiRequest::CleanCrewOldWorktrees(_)
        | ApiRequest::SetCrewAgentChoice(_) => super::steer::carry_out(crews, &view, request)
            .await
            .unwrap_or_else(|| Err(unexpected())),
        // A read that has the command run sooner.
        ApiRequest::CrewDashboard(query) => super::third::dashboard(&view, query).await,
        ApiRequest::PostCrewBoard(_)
        | ApiRequest::SettleCrewThread(_)
        | ApiRequest::WakeCrewThread(_) => super::fourth::carry_out(&view, request)
            .await
            .unwrap_or_else(|| Err(unexpected())),
        _ => project(crews, &view, request).await,
    }
}

async fn goal(view: &View, request: ApiRequest) -> Result<ApiResponse, ApiError> {
    let crew = &view.crew;
    match request {
        ApiRequest::StartCrewGoal(start) => {
            let text = said_to_lead(&start.text)?;
            let folder = match &start.folder {
                None => None,
                Some(id) => {
                    let folders = project_folders(view, &start.project)?;
                    let paths = folders.iter().map(String::as_str);
                    Some(folder::find(id, paths)?.to_owned())
                }
            };
            let started = crew
                .start_goal(local::StartCrewGoal {
                    project: start.project,
                    text,
                    images: start.images,
                    folder,
                    lead: start.lead,
                    base: None,
                })
                .await
                .map_err(local_error)?;
            Ok(ApiResponse::StartCrewGoal(view.goal(&started)))
        }
        ApiRequest::OpenCrewGoal(open) => {
            let opened = crew.open_goal(&open.goal).await.map_err(local_error)?;
            Ok(ApiResponse::OpenCrewGoal(view.goal(&opened)))
        }
        ApiRequest::SendCrewGoal(send) => {
            let goal = crew
                .send_goal(local::SendCrewGoal {
                    goal: send.goal,
                    key: send.key,
                    text: said_to_lead(&send.text)?,
                    images: send.images,
                })
                .await
                .map_err(local_error)?;
            Ok(ApiResponse::SendCrewGoal(view.goal(&goal)))
        }
        ApiRequest::UpdateCrewGoal(update) => {
            let goal = crew
                .update_goal(local::UpdateCrewGoal {
                    goal: update.goal,
                    title: update.title,
                    is_archived: update.is_archived,
                    base: None,
                })
                .await
                .map_err(local_error)?;
            Ok(ApiResponse::UpdateCrewGoal(view.goal(&goal)))
        }
        ApiRequest::StopCrewGoal(stop) => {
            let goal = crew.stop_goal(&stop.goal).await.map_err(local_error)?;
            Ok(ApiResponse::StopCrewGoal(view.goal(&goal)))
        }
        ApiRequest::LandCrewGoal(land) => {
            let target = local::CrewGoalTarget { goal: land.goal };
            let goal = person::land_goal(crew, target).await.map_err(local_error)?;
            Ok(ApiResponse::LandCrewGoal(view.goal(&goal)))
        }
        _ => Err(unexpected()),
    }
}

async fn task(view: &View, request: ApiRequest) -> Result<ApiResponse, ApiError> {
    let crew = &view.crew;
    match request {
        ApiRequest::SendCrewTask(send) => {
            let sent = person::send(
                crew,
                local::SendCrewTask {
                    task: send.task,
                    text: said("text", &send.text)?,
                    images: send.images,
                    interrupt: send.interrupt,
                },
            )
            .await
            .map_err(local_error)?;
            Ok(ApiResponse::SendCrewTask(view.sent(&sent)))
        }
        ApiRequest::AnswerCrewTask(answer) => {
            let answered = person::answer(
                crew,
                local::AnswerCrewTask {
                    task: answer.task,
                    question: answer.question,
                    answer: said("answer", &answer.answer)?,
                },
            )
            .await
            .map_err(local_error)?;
            Ok(ApiResponse::AnswerCrewTask(view.task(&answered)))
        }
        ApiRequest::StopCrewTask(stop) => {
            let target = local::CrewTaskTarget { task: stop.task };
            let stopped = person::stop_task(crew, target).await.map_err(local_error)?;
            Ok(ApiResponse::StopCrewTask(view.task(&stopped)))
        }
        ApiRequest::MoveCrewTask(moved) => {
            let moved = local::MoveCrewTask {
                task: moved.task,
                member: moved.member,
            };
            let task = person::move_task(crew, moved).await.map_err(local_error)?;
            Ok(ApiResponse::MoveCrewTask(view.task(&task)))
        }
        ApiRequest::MergeCrewTasks(merge) => {
            let merge = local::MergeCrewTasks { tasks: merge.tasks };
            let merges = person::merge_tasks(crew, merge)
                .await
                .map_err(local_error)?;
            let merges = merges.iter().map(|merge| view.merge(merge)).collect();
            Ok(ApiResponse::MergeCrewTasks(fit::merges(CrewMerges {
                merges,
            })))
        }
        ApiRequest::CloseCrewTask(close) => {
            let how = words::closed_from(close.how).ok_or_else(unexpected)?;
            let close = local::CloseCrewTask {
                task: close.task,
                how,
                keep_worktree: false,
            };
            let closed = person::close_task(crew, close).await.map_err(local_error)?;
            Ok(ApiResponse::CloseCrewTask(view.task(&closed)))
        }
        _ => Err(unexpected()),
    }
}

async fn member(view: &View, request: ApiRequest) -> Result<ApiResponse, ApiError> {
    let crew = &view.crew;
    match request {
        ApiRequest::AddCrewMember(add) => {
            let member = new_member(add.member, view.crew4).ok_or_else(unexpected)?;
            let add = local::AddCrewMember {
                project: add.project,
                member,
            };
            let project = crew.add_member(add).await.map_err(local_error)?;
            Ok(ApiResponse::AddCrewMember(view.project(&project)))
        }
        ApiRequest::UpdateCrewMember(update) => {
            let mut member = new_member(update.member, view.crew4).ok_or_else(unexpected)?;
            let kept = note_of(view, &update.project, &update.id);
            member.note = member
                .note
                .map(|note| view.as_kept(note, kept.as_deref().unwrap_or_default()));
            let update = local::UpdateCrewMember {
                project: update.project,
                id: update.id,
                member,
            };
            let project = crew.update_member(update).await.map_err(local_error)?;
            Ok(ApiResponse::UpdateCrewMember(view.project(&project)))
        }
        ApiRequest::RemoveCrewMember(remove) => {
            let target = local::CrewMemberTarget {
                project: remove.project,
                member: remove.member,
            };
            let project = crew.remove_member(target).await.map_err(local_error)?;
            Ok(ApiResponse::RemoveCrewMember(view.project(&project)))
        }
        ApiRequest::MoveCrewMember(moved) => {
            let moved = local::MoveCrewMember {
                project: moved.project,
                member: moved.member,
                before: moved.before,
            };
            let project = crew.move_member(moved).await.map_err(local_error)?;
            Ok(ApiResponse::MoveCrewMember(view.project(&project)))
        }
        ApiRequest::HoldCrewMember(hold) => {
            let hold = local::HoldCrewMember {
                project: hold.project,
                member: hold.member,
                is_held: hold.is_held,
            };
            let project = crew.hold_member(hold).await.map_err(local_error)?;
            Ok(ApiResponse::HoldCrewMember(view.project(&project)))
        }
        _ => Err(unexpected()),
    }
}

async fn project(
    crews: &Arc<dyn Crews>,
    view: &View,
    request: ApiRequest,
) -> Result<ApiResponse, ApiError> {
    let crew = &view.crew;
    match request {
        ApiRequest::CreateCrewProject(create) => {
            let shared = crews.shared_folders().await.map_err(local_error)?;
            let paths: Vec<String> = shared.into_iter().map(|folder| folder.path).collect();
            let made = crew
                .create_project(local::NewCrewProject {
                    name: create.name,
                    folders: found_all(&create.folders, &paths)?,
                    lead: create.lead.map(account_from),
                    lead_provider: create.lead_provider.and_then(cm_proto::provider::known),
                })
                .await
                .map_err(local_error)?;
            Ok(ApiResponse::CreateCrewProject(view.project(&made)))
        }
        ApiRequest::UpdateCrewProject(update) => {
            let folders = match &update.folders {
                None => None,
                Some(ids) => {
                    let shared = crews.shared_folders().await.map_err(local_error)?;
                    let mut paths = project_folders(view, &update.project)?;
                    paths.extend(shared.into_iter().map(|folder| folder.path));
                    Some(found_all(ids, &paths)?)
                }
            };
            let changed = crew
                .update_project(local::UpdateCrewProject {
                    project: update.project,
                    name: update.name,
                    folders,
                    capacities: update.capacities.map(|capacities| {
                        capacities
                            .into_iter()
                            .map(|capacity| local::CrewCapacity {
                                name: capacity.name,
                                limit: capacity.limit,
                            })
                            .collect()
                    }),
                    ask_before_landing: update.ask_before_landing,
                    keep_merged_worktrees: update.keep_merged_worktrees,
                    spare_worktrees: update.spare_worktrees,
                    // What runs on this computer is set only there.
                    hand_in: None,
                    member_commands: None,
                    member_read_folders: None,
                    machine_command: None,
                    dashboard_command: None,
                    // Switches and numbers, not commands: only a session given `crew3` sends them.
                    leads_open_goals: update.leads_open_goals,
                    max_open_goals: update.max_open_goals,
                    // The board's settings are the computer's only (`docs/crew-board.md`).
                    board: None,
                    board_ignored: None,
                    default_verifier: None,
                    // How often the pilots hear news is set only on this computer.
                    news_minutes: None,
                    max_watches: update.max_watches,
                    // The person reads what it means on this computer first.
                    switch_codex_accounts: None,
                })
                .await
                .map_err(local_error)?;
            Ok(ApiResponse::UpdateCrewProject(view.project(&changed)))
        }
        ApiRequest::DeleteCrewProject(delete) => {
            crew.delete_project(&delete.project)
                .await
                .map_err(local_error)?;
            Ok(ApiResponse::DeleteCrewProject(Done {}))
        }
        ApiRequest::SetCrewHandbook(set) => {
            let kept = crew.handbook(&set.project).map_err(local_error)?;
            let set = local::SetCrewHandbook {
                project: set.project,
                text: view.as_kept(set.text, &kept.text),
            };
            let handbook = person::set_handbook(crew, set).await.map_err(local_error)?;
            Ok(ApiResponse::SetCrewHandbook(view.handbook(handbook)))
        }
        ApiRequest::GiveCrewFolder(give) => {
            let shared = crews.shared_folders().await.map_err(local_error)?;
            let wanted = shared
                .iter()
                .find(|one| folder::id_of(&one.path) == give.folder)
                .ok_or(ApiError::NotFound {
                    what: Missing::Folder,
                })?;
            crews
                .give_folder(local::GiveCrewFolder {
                    project: give.project,
                    folder: wanted.id,
                    account: account_from(give.account),
                })
                .await
                .map_err(local_error)?;
            Ok(ApiResponse::GiveCrewFolder(Done {}))
        }
        ApiRequest::EndCrewRest(end) => end_rest(view, &end.worker).await,
        ApiRequest::ApplyCrewLineup(apply) => {
            let members = match apply.members {
                None => None,
                Some(cards) => Some(
                    cards
                        .into_iter()
                        .map(|card| new_member(card, view.crew4).ok_or_else(unexpected))
                        .collect::<Result<Vec<_>, _>>()?,
                ),
            };
            let apply = local::ApplyCrewLineup {
                lineup: apply.lineup,
                members,
            };
            let applied = person::apply_lineup(crew, apply)
                .await
                .map_err(local_error)?;
            Ok(ApiResponse::ApplyCrewLineup(view.lineup(&applied)))
        }
        ApiRequest::DismissCrewLineup(dismiss) => {
            let target = local::CrewLineupTarget {
                lineup: dismiss.lineup,
            };
            let dismissed = person::dismiss_lineup(crew, target)
                .await
                .map_err(local_error)?;
            Ok(ApiResponse::DismissCrewLineup(view.lineup(&dismissed)))
        }
        ApiRequest::PauseCrew(_) => {
            let state = crew.pause_all().await.map_err(local_error)?;
            Ok(ApiResponse::PauseCrew(pause(state)))
        }
        ApiRequest::ResumeCrew(_) => {
            let state = crew.resume_all().await.map_err(local_error)?;
            Ok(ApiResponse::ResumeCrew(pause(state)))
        }
        _ => Err(unexpected()),
    }
}

async fn end_rest(
    view: &View,
    worker: &cm_remote::api::CrewWorkerRef,
) -> Result<ApiResponse, ApiError> {
    let gone = || ApiError::NotFound {
        what: Missing::Worker,
    };
    let worker = worker_from(worker).ok_or_else(gone)?;
    let end = local::EndTeamRest::from(worker.clone());
    let workers = view.crew.end_rest(end).await.map_err(local_error)?;
    let found = workers
        .iter()
        .find(|one| one.worker == worker)
        .ok_or_else(gone)?;
    let found: CrewWorker = view.worker(found);
    Ok(ApiResponse::EndCrewRest(found))
}

fn project_folders(view: &View, project: &str) -> Result<Vec<String>, ApiError> {
    view.crew
        .projects()
        .into_iter()
        .find(|found| found.id == project)
        .map(|found| found.folders)
        .ok_or(ApiError::NotFound {
            what: Missing::Project,
        })
}

fn note_of(view: &View, project: &str, member: &str) -> Option<String> {
    let projects = view.crew.projects();
    let project = projects.iter().find(|found| found.id == project)?;
    let member = project.members.iter().find(|card| card.id == member)?;
    member.note.clone()
}

fn found_all(ids: &[String], paths: &[String]) -> Result<Vec<String>, ApiError> {
    ids.iter()
        .map(|id| folder::find(id, paths.iter().map(String::as_str)).map(str::to_owned))
        .collect()
}

/// A request no arm is for: nothing of the computer's own sends one.
fn unexpected() -> ApiError {
    ApiError::Internal
}
