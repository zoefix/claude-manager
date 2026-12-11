//! What a request of 協作's is: how the log keeps it, and which lane its work runs in.

use cm_remote::api::ApiRequest;

use crate::remote::api::gate::Action;

/// What the log keeps of a request: the kind of action and the id it is about.
pub(super) fn logged(request: &ApiRequest) -> Option<(Action, Option<String>)> {
    let (action, subject) = match request {
        ApiRequest::StartCrewGoal(start) => (Action::CrewStartGoal, &start.project),
        ApiRequest::SendCrewGoal(send) => (Action::CrewSend, &send.goal),
        ApiRequest::SendCrewTask(send) => (Action::CrewSend, &send.task),
        ApiRequest::AnswerCrewTask(answer) => (Action::CrewAnswer, &answer.task),
        ApiRequest::StopCrewTask(stop) => (Action::CrewStop, &stop.task),
        ApiRequest::StopCrewGoal(stop) => (Action::CrewStop, &stop.goal),
        ApiRequest::PauseCrew(_) => return Some((Action::CrewPause, None)),
        ApiRequest::ResumeCrew(_) => return Some((Action::CrewResume, None)),
        ApiRequest::HoldCrewMember(hold) => (Action::CrewHold, &hold.member),
        ApiRequest::OpenCrewGoal(open) => (Action::CrewGoal, &open.goal),
        ApiRequest::UpdateCrewGoal(update) => (Action::CrewGoal, &update.goal),
        ApiRequest::LandCrewGoal(land) => (Action::CrewLand, &land.goal),
        ApiRequest::MoveCrewTask(moved) => (Action::CrewMove, &moved.task),
        ApiRequest::MergeCrewTasks(merge) => {
            return Some((Action::CrewMerge, merge.tasks.first().cloned()));
        }
        ApiRequest::CloseCrewTask(close) => (Action::CrewClose, &close.task),
        ApiRequest::CreateCrewProject(_) => return Some((Action::CrewProject, None)),
        ApiRequest::UpdateCrewProject(update) => (Action::CrewProject, &update.project),
        ApiRequest::DeleteCrewProject(delete) => (Action::CrewProject, &delete.project),
        ApiRequest::SetCrewHandbook(set) => (Action::CrewProject, &set.project),
        ApiRequest::GiveCrewFolder(give) => (Action::CrewFolder, &give.project),
        ApiRequest::AddCrewMember(add) => (Action::CrewMember, &add.project),
        ApiRequest::UpdateCrewMember(update) => (Action::CrewMember, &update.id),
        ApiRequest::RemoveCrewMember(remove) => (Action::CrewMember, &remove.member),
        ApiRequest::MoveCrewMember(moved) => (Action::CrewMember, &moved.member),
        ApiRequest::SetCrewMemberImage(set) => (Action::CrewMember, &set.member),
        ApiRequest::EndCrewRest(_) => return Some((Action::CrewRest, None)),
        ApiRequest::ApplyCrewLineup(apply) => (Action::CrewLineup, &apply.lineup),
        ApiRequest::DismissCrewLineup(dismiss) => (Action::CrewLineup, &dismiss.lineup),
        ApiRequest::AnswerCrewAsk(answer) => (Action::CrewAsk, &answer.goal),
        ApiRequest::DismissCrewAsk(dismiss) => (Action::CrewAsk, &dismiss.goal),
        ApiRequest::SendBackCrewReview(send) => (Action::CrewReview, &send.task),
        ApiRequest::ForkCrewTask(fork) => (Action::CrewFork, &fork.task),
        ApiRequest::CrewBatch(batch) => {
            return Some((Action::CrewBatch, batch.tasks.first().cloned()));
        }
        ApiRequest::HandInCrewTask(hand_in) => (Action::CrewHandIn, &hand_in.task),
        ApiRequest::CancelCrewWatch(cancel) => (Action::CrewWatch, &cancel.watch),
        ApiRequest::StopCrewJob(stop) => (Action::CrewJob, &stop.project),
        ApiRequest::OpenCrewGoalAnew(open) => (Action::CrewGoal, &open.goal),
        ApiRequest::ApproveCrewCommand(approve) if approve.always => {
            (Action::CrewApproveAlways, &approve.task)
        }
        ApiRequest::ApproveCrewCommand(approve) => (Action::CrewApprove, &approve.task),
        ApiRequest::CrewDashboard(query) if query.refresh => {
            (Action::CrewDashboard, &query.project)
        }
        ApiRequest::RemoveCrewWorktree(remove) => (Action::CrewWorktree, &remove.project),
        ApiRequest::CleanCrewOldWorktrees(clean) => (Action::CrewWorktree, &clean.project),
        ApiRequest::SetCrewAgentChoice(set) => (Action::CrewAgent, &set.project),
        ApiRequest::PostCrewBoard(post) => (Action::CrewBoardPost, &post.goal),
        ApiRequest::SettleCrewThread(settle) => (Action::CrewBoardSettle, &settle.thread),
        ApiRequest::WakeCrewThread(wake) => (Action::CrewBoardWake, &wake.thread),
        _ => return None,
    };
    Some((action, Some(subject.clone())))
}

/// Words that go to a conversation, one after the other in the order they came.
pub(super) fn is_speech(request: &ApiRequest) -> bool {
    match request {
        ApiRequest::SendCrewGoal(_)
        | ApiRequest::SendCrewTask(_)
        | ApiRequest::AnswerCrewTask(_)
        | ApiRequest::AnswerCrewAsk(_)
        | ApiRequest::SendBackCrewReview(_)
        | ApiRequest::ApproveCrewCommand(_)
        | ApiRequest::PostCrewBoard(_)
        | ApiRequest::SettleCrewThread(_) => true,
        ApiRequest::CrewBatch(batch) => batch.action == cm_remote::api::CrewBatchAction::Send,
        _ => false,
    }
}

/// Work in git, of which a phone has few under way at once.
pub(super) fn is_git(request: &ApiRequest) -> bool {
    match request {
        ApiRequest::MergeCrewTasks(_)
        | ApiRequest::CloseCrewTask(_)
        | ApiRequest::LandCrewGoal(_)
        | ApiRequest::ForkCrewTask(_)
        | ApiRequest::HandInCrewTask(_)
        | ApiRequest::RemoveCrewWorktree(_)
        | ApiRequest::CleanCrewOldWorktrees(_) => true,
        ApiRequest::CrewBatch(batch) => batch.action == cm_remote::api::CrewBatchAction::Close,
        _ => false,
    }
}

/// Reads that run a program of their own: what a task changed is git's to say, and what an agent
/// offers the agent's.
pub(super) fn runs_a_program(request: &ApiRequest) -> bool {
    matches!(
        request,
        ApiRequest::CrewTaskDetail(_)
            | ApiRequest::CrewChoices(_)
            | ApiRequest::CrewReviewComments(_)
            | ApiRequest::CrewTaskDiff(_)
            | ApiRequest::CrewWorktrees(_)
            | ApiRequest::CrewMachines(_)
    )
}
