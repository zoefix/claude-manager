//! The `crew.*` methods.

use std::sync::Arc;

use cm_proto::{
    AddCrewMember, AddTeamImage, AnswerCrewAsk, AnswerCrewTask, ApiError, ApplyCrewLineup,
    ApproveCrewCommand, ChangeCrewHandIn, CloseCrewTask, CrewAskTarget, CrewBatch,
    CrewBatchOutcome, CrewDigest, CrewDigestQuery, CrewGoal, CrewGoalTarget, CrewHandbook,
    CrewHandover, CrewInbox, CrewJob, CrewJobTarget, CrewLineup, CrewLineupQuery, CrewLineupTarget,
    CrewMachines, CrewMemberTarget, CrewMerge, CrewOldWorktrees, CrewProject, CrewProjectTarget,
    CrewSent, CrewTask, CrewTaskDetail, CrewTaskDiff, CrewTaskDiffQuery, CrewTaskPage,
    CrewTaskTarget, CrewTasksQuery, CrewWatch, CrewWatchTarget, CrewWorker, CrewWorktrees,
    EndTeamRest, FolderView, ForkCrewTask, GiveCrewFolder, HoldCrewMember, HostUsage,
    MergeCrewTasks, MoveCrewMember, MoveCrewTask, NewCrewProject, OpenCrewGoal, RemoveCrewWorktree,
    SendBackCrewReview, SendCrewGoal, SendCrewTask, SetCrewHandbook, SetCrewMemberImage,
    StartCrewGoal, TeamImageAdded, TeamRoleImage, TeamTranscript, TeamTranscriptQuery,
    TeamsPauseState, UpdateCrewGoal, UpdateCrewMember, UpdateCrewProject,
};

use super::person;
use super::report_for_person;
use crate::daemon::Daemon;

/// This computer's usage, with the crew's agents and what waits for memory.
pub(crate) async fn host_usage(daemon: &Arc<Daemon>) -> Result<HostUsage, ApiError> {
    let usage = daemon.team.host_usage().await?;
    let (agents, waiting) = daemon.crew.host_load();
    Ok(HostUsage {
        agents_running: usage.agents_running.saturating_add(agents),
        tasks_waiting_for_memory: usage.tasks_waiting_for_memory.saturating_add(waiting),
        ..usage
    })
}

/// The crew, unless what the store keeps of it could not be read.
fn crew(daemon: &Arc<Daemon>) -> Result<&Arc<super::Crew>, ApiError> {
    daemon.crew.check()?;
    Ok(&daemon.crew)
}

pub(crate) async fn projects(daemon: &Arc<Daemon>) -> Result<Vec<CrewProject>, ApiError> {
    Ok(crew(daemon)?.projects())
}

pub(crate) async fn create_project(
    daemon: &Arc<Daemon>,
    params: NewCrewProject,
) -> Result<CrewProject, ApiError> {
    crew(daemon)?.create_project(params).await
}

pub(crate) async fn update_project(
    daemon: &Arc<Daemon>,
    params: UpdateCrewProject,
) -> Result<CrewProject, ApiError> {
    crew(daemon)?.update_project(params).await
}

pub(crate) async fn delete_project(
    daemon: &Arc<Daemon>,
    params: CrewProjectTarget,
) -> Result<(), ApiError> {
    crew(daemon)?.delete_project(&params.project).await
}

pub(crate) async fn add_member(
    daemon: &Arc<Daemon>,
    params: AddCrewMember,
) -> Result<CrewProject, ApiError> {
    crew(daemon)?.add_member(params).await
}

pub(crate) async fn update_member(
    daemon: &Arc<Daemon>,
    params: UpdateCrewMember,
) -> Result<CrewProject, ApiError> {
    crew(daemon)?.update_member(params).await
}

pub(crate) async fn remove_member(
    daemon: &Arc<Daemon>,
    params: CrewMemberTarget,
) -> Result<CrewProject, ApiError> {
    crew(daemon)?.remove_member(params).await
}

pub(crate) async fn move_member(
    daemon: &Arc<Daemon>,
    params: MoveCrewMember,
) -> Result<CrewProject, ApiError> {
    crew(daemon)?.move_member(params).await
}

pub(crate) async fn hold_member(
    daemon: &Arc<Daemon>,
    params: HoldCrewMember,
) -> Result<CrewProject, ApiError> {
    crew(daemon)?.hold_member(params).await
}

pub(crate) async fn set_member_image(
    daemon: &Arc<Daemon>,
    params: SetCrewMemberImage,
) -> Result<CrewProject, ApiError> {
    crew(daemon)?.set_member_image(params).await
}

pub(crate) async fn member_image(
    daemon: &Arc<Daemon>,
    params: CrewMemberTarget,
) -> Result<Option<TeamRoleImage>, ApiError> {
    crew(daemon)?.member_image(params).await
}

pub(crate) async fn handbook(
    daemon: &Arc<Daemon>,
    params: CrewProjectTarget,
) -> Result<CrewHandbook, ApiError> {
    crew(daemon)?.handbook(&params.project)
}

pub(crate) async fn set_handbook(
    daemon: &Arc<Daemon>,
    params: SetCrewHandbook,
) -> Result<CrewHandbook, ApiError> {
    person::set_handbook(crew(daemon)?, params).await
}

/// The person lets a member's account use a shared folder that holds one of the project's.
pub(crate) async fn give_folder(
    daemon: &Arc<Daemon>,
    params: GiveCrewFolder,
) -> Result<FolderView, ApiError> {
    let crew = crew(daemon)?;
    let record = person::folder_to_give(crew, &params).await?;
    let view = crate::handlers::folders::give(daemon, record, params.account).await?;
    crew.members_changed();
    Ok(view)
}

pub(crate) async fn workers(daemon: &Arc<Daemon>) -> Result<Vec<CrewWorker>, ApiError> {
    crew(daemon)?.workers().await
}

pub(crate) async fn end_rest(
    daemon: &Arc<Daemon>,
    params: EndTeamRest,
) -> Result<Vec<CrewWorker>, ApiError> {
    crew(daemon)?.end_rest(params).await
}

pub(crate) async fn goals(
    daemon: &Arc<Daemon>,
    params: CrewProjectTarget,
) -> Result<Vec<CrewGoal>, ApiError> {
    crew(daemon)?.goals(&params.project)
}

pub(crate) async fn start_goal(
    daemon: &Arc<Daemon>,
    params: StartCrewGoal,
) -> Result<CrewGoal, ApiError> {
    crew(daemon)?.start_goal(params).await
}

pub(crate) async fn open_goal(
    daemon: &Arc<Daemon>,
    params: OpenCrewGoal,
) -> Result<CrewGoal, ApiError> {
    let crew = crew(daemon)?;
    if params.anew {
        crew.open_goal_anew(&params.goal).await
    } else {
        crew.open_goal(&params.goal).await
    }
}

pub(crate) async fn send_goal(
    daemon: &Arc<Daemon>,
    params: SendCrewGoal,
) -> Result<CrewGoal, ApiError> {
    crew(daemon)?.send_goal(params).await
}

pub(crate) async fn update_goal(
    daemon: &Arc<Daemon>,
    params: UpdateCrewGoal,
) -> Result<CrewGoal, ApiError> {
    crew(daemon)?.update_goal(params).await
}

pub(crate) async fn stop_goal(
    daemon: &Arc<Daemon>,
    params: CrewGoalTarget,
) -> Result<CrewGoal, ApiError> {
    crew(daemon)?.stop_goal(&params.goal).await
}

pub(crate) async fn land_goal(
    daemon: &Arc<Daemon>,
    params: CrewGoalTarget,
) -> Result<CrewGoal, ApiError> {
    person::land_goal(crew(daemon)?, params).await
}

pub(crate) async fn tasks(
    daemon: &Arc<Daemon>,
    params: CrewTasksQuery,
) -> Result<CrewTaskPage, ApiError> {
    crew(daemon)?.tasks(params).await
}

pub(crate) async fn task_detail(
    daemon: &Arc<Daemon>,
    params: CrewTaskTarget,
) -> Result<CrewTaskDetail, ApiError> {
    let mut detail = crew(daemon)?.task_detail(&params.task).await?;
    detail.report = detail.report.map(report_for_person);
    Ok(detail)
}

pub(crate) async fn old_worktrees(
    daemon: &Arc<Daemon>,
    params: CrewProjectTarget,
) -> Result<CrewOldWorktrees, ApiError> {
    crew(daemon)?.old_worktrees(&params.project).await
}

pub(crate) async fn clean_old_worktrees(
    daemon: &Arc<Daemon>,
    params: CrewProjectTarget,
) -> Result<CrewOldWorktrees, ApiError> {
    crew(daemon)?.clean_old_worktrees(&params.project).await
}

pub(crate) async fn transcript(
    daemon: &Arc<Daemon>,
    params: TeamTranscriptQuery,
) -> Result<TeamTranscript, ApiError> {
    crew(daemon)?.transcript(params).await
}

pub(crate) async fn add_image(
    daemon: &Arc<Daemon>,
    params: AddTeamImage,
) -> Result<TeamImageAdded, ApiError> {
    crew(daemon)?.add_image(params).await
}

pub(crate) async fn send(daemon: &Arc<Daemon>, params: SendCrewTask) -> Result<CrewSent, ApiError> {
    person::send(crew(daemon)?, params).await
}

pub(crate) async fn answer(
    daemon: &Arc<Daemon>,
    params: AnswerCrewTask,
) -> Result<CrewTask, ApiError> {
    person::answer(crew(daemon)?, params).await
}

pub(crate) async fn stop_task(
    daemon: &Arc<Daemon>,
    params: CrewTaskTarget,
) -> Result<CrewTask, ApiError> {
    person::stop_task(crew(daemon)?, params).await
}

pub(crate) async fn move_task(
    daemon: &Arc<Daemon>,
    params: MoveCrewTask,
) -> Result<CrewTask, ApiError> {
    person::move_task(crew(daemon)?, params).await
}

pub(crate) async fn merge_tasks(
    daemon: &Arc<Daemon>,
    params: MergeCrewTasks,
) -> Result<Vec<CrewMerge>, ApiError> {
    person::merge_tasks(crew(daemon)?, params).await
}

pub(crate) async fn close_task(
    daemon: &Arc<Daemon>,
    params: CloseCrewTask,
) -> Result<CrewTask, ApiError> {
    person::close_task(crew(daemon)?, params).await
}

pub(crate) async fn lineups(
    daemon: &Arc<Daemon>,
    params: CrewLineupQuery,
) -> Result<Vec<CrewLineup>, ApiError> {
    crew(daemon)?.lineups(&params.project).await
}

pub(crate) async fn apply_lineup(
    daemon: &Arc<Daemon>,
    params: ApplyCrewLineup,
) -> Result<CrewLineup, ApiError> {
    person::apply_lineup(crew(daemon)?, params).await
}

pub(crate) async fn dismiss_lineup(
    daemon: &Arc<Daemon>,
    params: CrewLineupTarget,
) -> Result<CrewLineup, ApiError> {
    person::dismiss_lineup(crew(daemon)?, params).await
}

pub(crate) async fn pause_all(daemon: &Arc<Daemon>) -> Result<TeamsPauseState, ApiError> {
    crew(daemon)?.pause_all().await
}

pub(crate) async fn resume_all(daemon: &Arc<Daemon>) -> Result<TeamsPauseState, ApiError> {
    crew(daemon)?.resume_all().await
}

pub(crate) async fn pause_state(daemon: &Arc<Daemon>) -> Result<TeamsPauseState, ApiError> {
    Ok(crew(daemon)?.pause_state())
}

pub(crate) async fn inbox(
    daemon: &Arc<Daemon>,
    params: CrewProjectTarget,
) -> Result<CrewInbox, ApiError> {
    crew(daemon)?.inbox(&params.project).await
}

pub(crate) async fn digest(
    daemon: &Arc<Daemon>,
    params: CrewDigestQuery,
) -> Result<CrewDigest, ApiError> {
    crew(daemon)?.day_digest(&params).await
}

pub(crate) async fn flow(
    daemon: &Arc<Daemon>,
    params: CrewGoalTarget,
) -> Result<cm_proto::CrewFlow, ApiError> {
    crew(daemon)?.flow(&params.goal).await
}

pub(crate) async fn batch(
    daemon: &Arc<Daemon>,
    params: CrewBatch,
) -> Result<Vec<CrewBatchOutcome>, ApiError> {
    person::batch(crew(daemon)?, params).await
}

pub(crate) async fn fork_task(
    daemon: &Arc<Daemon>,
    params: ForkCrewTask,
) -> Result<CrewTask, ApiError> {
    person::fork_task(crew(daemon)?, params).await
}

pub(crate) async fn task_diff(
    daemon: &Arc<Daemon>,
    params: CrewTaskDiffQuery,
) -> Result<CrewTaskDiff, ApiError> {
    crew(daemon)?.task_diff(&params).await
}

pub(crate) async fn change_hand_in(
    daemon: &Arc<Daemon>,
    params: ChangeCrewHandIn,
) -> Result<CrewTask, ApiError> {
    person::change_hand_in(crew(daemon)?, params).await
}

pub(crate) async fn worktrees(
    daemon: &Arc<Daemon>,
    params: CrewProjectTarget,
) -> Result<CrewWorktrees, ApiError> {
    crew(daemon)?.worktrees(&params.project).await
}

pub(crate) async fn remove_worktree(
    daemon: &Arc<Daemon>,
    params: RemoveCrewWorktree,
) -> Result<CrewWorktrees, ApiError> {
    person::remove_worktree(crew(daemon)?, params).await
}

pub(crate) async fn watches(
    daemon: &Arc<Daemon>,
    params: CrewProjectTarget,
) -> Result<Vec<CrewWatch>, ApiError> {
    crew(daemon)?.watches(&params.project).await
}

pub(crate) async fn cancel_watch(
    daemon: &Arc<Daemon>,
    params: CrewWatchTarget,
) -> Result<CrewWatch, ApiError> {
    crew(daemon)?.cancel_watch(&params.watch).await
}

pub(crate) async fn jobs(
    daemon: &Arc<Daemon>,
    params: CrewProjectTarget,
) -> Result<Vec<CrewJob>, ApiError> {
    crew(daemon)?.jobs(&params.project).await
}

pub(crate) async fn stop_job(
    daemon: &Arc<Daemon>,
    params: CrewJobTarget,
) -> Result<CrewJob, ApiError> {
    crew(daemon)?.stop_job(&params.project, &params.job).await
}

pub(crate) async fn machines(
    daemon: &Arc<Daemon>,
    params: CrewProjectTarget,
) -> Result<CrewMachines, ApiError> {
    crew(daemon)?.machines(&params.project).await
}

pub(crate) async fn dashboard(
    daemon: &Arc<Daemon>,
    params: cm_proto::CrewDashboardQuery,
) -> Result<cm_proto::CrewDashboard, ApiError> {
    crew(daemon)?.dashboard(params).await
}

pub(crate) async fn handover(
    daemon: &Arc<Daemon>,
    params: CrewGoalTarget,
) -> Result<CrewHandover, ApiError> {
    crew(daemon)?.handover(&params.goal).await
}

pub(crate) async fn answer_ask(
    daemon: &Arc<Daemon>,
    params: AnswerCrewAsk,
) -> Result<CrewGoal, ApiError> {
    person::answer_ask(crew(daemon)?, params).await
}

pub(crate) async fn dismiss_ask(
    daemon: &Arc<Daemon>,
    params: CrewAskTarget,
) -> Result<CrewGoal, ApiError> {
    crew(daemon)?.dismiss_ask(params).await
}

pub(crate) async fn decisions(
    daemon: &Arc<Daemon>,
    params: cm_proto::CrewDecisionsQuery,
) -> Result<cm_proto::CrewDecisionPage, ApiError> {
    crew(daemon)?.decisions(params).await
}

pub(crate) async fn approve(
    daemon: &Arc<Daemon>,
    params: ApproveCrewCommand,
) -> Result<CrewTask, ApiError> {
    person::approve(crew(daemon)?, params).await
}

pub(crate) async fn send_back(
    daemon: &Arc<Daemon>,
    params: SendBackCrewReview,
) -> Result<CrewTask, ApiError> {
    person::send_back(crew(daemon)?, params).await
}

/// A page of a goal's board (`docs/crew-board.md`).
pub(crate) async fn board(
    daemon: &Arc<Daemon>,
    params: cm_proto::CrewBoardQuery,
) -> Result<cm_proto::CrewBoard, ApiError> {
    let filter = params.filter.unwrap_or_default();
    crew(daemon)?
        .board_page(&params.goal, filter, params.after.as_deref())
        .await
}

pub(crate) async fn thread(
    daemon: &Arc<Daemon>,
    params: cm_proto::CrewThreadTarget,
) -> Result<cm_proto::CrewThread, ApiError> {
    crew(daemon)?.board_thread(&params.thread).await
}

pub(crate) async fn board_post(
    daemon: &Arc<Daemon>,
    params: cm_proto::PostCrewBoard,
) -> Result<cm_proto::CrewThread, ApiError> {
    crew(daemon)?.person_board_post(params).await
}

pub(crate) async fn board_settle(
    daemon: &Arc<Daemon>,
    params: cm_proto::SettleCrewThread,
) -> Result<cm_proto::CrewThread, ApiError> {
    let by = super::threads::Settler::Person;
    crew(daemon)?
        .board_settle(None, &params.thread, params.to, params.text, by)
        .await
}

pub(crate) async fn board_wake(
    daemon: &Arc<Daemon>,
    params: cm_proto::CrewThreadTarget,
) -> Result<cm_proto::CrewThread, ApiError> {
    crew(daemon)?.board_wake(&params.thread).await
}
