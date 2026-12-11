//! What a call needs and counts beyond its method's, by what its body asks.

use cm_chat_proto::{ChatAction, is_slash_command};

use crate::api::crew::CrewBatchAction;

use super::{ANYONE, ApiRequest, SEND_MESSAGE, UNCOUNTED, VIEW};
use crate::api::capability::{PhoneCapability, SEND, SEND_AND_ANSWER_WITH_FULL_ACCESS};
use crate::api::needs::{action_capabilities, mode_capabilities};
use crate::api::rate::RateClass;

/// Starting a conversation in a worktree, or with a slash command: all four switches.
const FULL_ACCESS: &[PhoneCapability] = SEND_AND_ANSWER_WITH_FULL_ACCESS;
/// Letting a member go on starts what waits for it.
const COMMAND_CREW: &[PhoneCapability] = SEND_AND_ANSWER_WITH_FULL_ACCESS;

impl ApiRequest {
    /// What this call needs: its method's, and what its body adds. Every request is named, so
    /// that a new one is decided here.
    pub fn capabilities(&self) -> Vec<PhoneCapability> {
        let added = match self {
            Self::Command(command) => action_capabilities(&command.command.action),
            Self::StartChat(start) if start.worktree.is_some() || is_slash_command(&start.text) => {
                FULL_ACCESS
            }
            Self::StartChat(start) => mode_capabilities(start.mode),
            Self::StartInProject(start)
                if start.worktree.is_some() || is_slash_command(&start.text) =>
            {
                FULL_ACCESS
            }
            Self::StartInProject(start) => mode_capabilities(start.mode),
            Self::ResumeChat(resume) if is_slash_command(&resume.text) => FULL_ACCESS,
            // Holding tasks back is as stopping one; whatever else a batch does makes 協作 move.
            Self::CrewBatch(batch) if batch.action != CrewBatchAction::Stop => COMMAND_CREW,
            // Showing a conversation keeps its notifications from every phone.
            Self::SetVisible(visible) if !visible.is_nothing() => VIEW,
            // Letting a member go on starts what waits for it.
            Self::HoldCrewMember(hold) if !hold.is_held => COMMAND_CREW,
            // Has the dashboard command run sooner, as reading the machines may run theirs.
            Self::CrewDashboard(query) if query.refresh => SEND,
            Self::GetComputer(_)
            | Self::WatchComputer(_)
            | Self::StartAccount(_)
            | Self::ListFolders(_)
            | Self::ListChats(_)
            | Self::OpenChat(_)
            | Self::CloseChat(_)
            | Self::ChatItems(_)
            | Self::ItemText(_)
            | Self::ChatImage(_)
            | Self::BeginImage(_)
            | Self::ImagePart(_)
            | Self::FinishImage(_)
            | Self::CancelImage(_)
            | Self::SetVisible(_)
            | Self::SetNotifications(_)
            | Self::Forget(_)
            | Self::AccountOptions(_)
            | Self::MarkSeen(_)
            | Self::AccountsOverview(_)
            | Self::WatchAccounts(_)
            | Self::UnwatchAccounts(_)
            | Self::AccountDetail(_)
            | Self::StopAccount(_)
            | Self::AccountAvatar(_)
            | Self::CrewOverview(_)
            | Self::WatchCrew(_)
            | Self::UnwatchCrew(_)
            | Self::CrewGoals(_)
            | Self::CrewGoal(_)
            | Self::CrewTasks(_)
            | Self::CrewTaskDetail(_)
            | Self::CrewTaskText(_)
            | Self::CrewTranscript(_)
            | Self::FollowCrewTask(_)
            | Self::UnfollowCrewTask(_)
            | Self::CrewHandbook(_)
            | Self::CrewMemberImage(_)
            | Self::CrewHostUsage(_)
            | Self::CrewLineups(_)
            | Self::CrewFolders(_)
            | Self::CrewChoices(_)
            | Self::StopCrewTask(_)
            | Self::StopCrewGoal(_)
            | Self::PauseCrew(_)
            | Self::HoldCrewMember(_)
            | Self::ResumeCrew(_)
            | Self::StartCrewGoal(_)
            | Self::OpenCrewGoal(_)
            | Self::SendCrewGoal(_)
            | Self::UpdateCrewGoal(_)
            | Self::LandCrewGoal(_)
            | Self::SendCrewTask(_)
            | Self::AnswerCrewTask(_)
            | Self::MoveCrewTask(_)
            | Self::MergeCrewTasks(_)
            | Self::CloseCrewTask(_)
            | Self::CreateCrewProject(_)
            | Self::UpdateCrewProject(_)
            | Self::DeleteCrewProject(_)
            | Self::AddCrewMember(_)
            | Self::UpdateCrewMember(_)
            | Self::RemoveCrewMember(_)
            | Self::MoveCrewMember(_)
            | Self::SetCrewMemberImage(_)
            | Self::SetCrewHandbook(_)
            | Self::GiveCrewFolder(_)
            | Self::EndCrewRest(_)
            | Self::ApplyCrewLineup(_)
            | Self::DismissCrewLineup(_)
            | Self::BeginCrewImage(_)
            | Self::FinishCrewImage(_)
            | Self::GetList(_)
            | Self::ListRows(_)
            | Self::WatchList(_)
            | Self::UnwatchList(_)
            | Self::ListPath(_)
            | Self::RenameChat(_)
            | Self::PinChat(_)
            | Self::MoveProject(_)
            | Self::ResetProjectOrder(_)
            | Self::DeleteChat(_)
            | Self::ToolDetail(_)
            | Self::ChatPanel(_)
            | Self::WatchPanel(_)
            | Self::UnwatchPanel(_)
            | Self::RefreshPanel(_)
            | Self::ChatSetting(_)
            | Self::StopChatTask(_)
            | Self::TaskOutput(_)
            | Self::ChatFiles(_)
            | Self::BranchChat(_)
            | Self::EndChat(_)
            | Self::ListWorktrees(_)
            | Self::WorktreeStatus(_)
            | Self::RemoveWorktree(_)
            | Self::CrewInbox(_)
            | Self::AnswerCrewAsk(_)
            | Self::DismissCrewAsk(_)
            | Self::CrewReviewComments(_)
            | Self::SendBackCrewReview(_)
            | Self::ForkCrewTask(_)
            | Self::CrewBatch(_)
            | Self::CrewDigest(_)
            | Self::HandInCrewTask(_)
            | Self::CrewWatches(_)
            | Self::CancelCrewWatch(_)
            | Self::CrewJobs(_)
            | Self::StopCrewJob(_)
            | Self::CrewMachines(_)
            | Self::OpenCrewGoalAnew(_)
            | Self::CrewTaskDiff(_)
            | Self::ApproveCrewCommand(_)
            | Self::CrewWorktrees(_)
            | Self::RemoveCrewWorktree(_)
            | Self::CrewAgents(_)
            | Self::SetCrewAgentChoice(_)
            | Self::CrewOldWorktrees(_)
            | Self::CleanCrewOldWorktrees(_)
            | Self::OpenChatTerminal(_)
            | Self::CloseChatTerminal(_)
            | Self::PressTerminalKeys(_)
            | Self::SendToTerminal(_)
            | Self::ResyncChatTerminal(_)
            | Self::SizeChatTerminal(_)
            | Self::ReleaseChatTerminal(_)
            | Self::CrewHandover(_)
            | Self::CrewFlow(_)
            | Self::CrewDashboard(_)
            | Self::CrewDecisions(_)
            // The mode is the conversation's, which only the computer knows: it checks it
            // with `resume_mode` and starts in `default` where this phone may not.
            | Self::ResumeChat(_) => ANYONE,
        };
        let mut needed = self.method().capabilities().to_vec();
        for capability in added {
            if !needed.contains(capability) {
                needed.push(*capability);
            }
        }
        needed
    }

    /// What this call counts against beyond its method's: a message, sent or sent again, and
    /// a change of effort count as the conversation's changes.
    pub fn rate_classes(&self) -> &'static [RateClass] {
        match self {
            Self::Command(command)
                if matches!(
                    command.command.action,
                    ChatAction::Send { .. } | ChatAction::Retry | ChatAction::SetEffort { .. }
                ) =>
            {
                SEND_MESSAGE
            }
            // Words to every task of the batch.
            Self::CrewBatch(batch) if batch.action == CrewBatchAction::Send => SEND_MESSAGE,
            _ => UNCOUNTED,
        }
    }

    /// The keys this call presses but the wheel's, each of which counts against
    /// [`RateClass::TerminalKey`].
    pub fn key_presses(&self) -> usize {
        match self {
            Self::PressTerminalKeys(press) => {
                press.keys.iter().filter(|key| !key.is_wheel()).count()
            }
            _ => 0,
        }
    }

    /// The wheel steps this call sends, each of which counts against
    /// [`RateClass::TerminalWheel`].
    pub fn wheel_steps(&self) -> usize {
        match self {
            Self::PressTerminalKeys(press) => {
                press.keys.iter().filter(|key| key.is_wheel()).count()
            }
            _ => 0,
        }
    }

    /// Whether this call sends wheel steps and nothing else: it does not count as a request.
    pub fn is_wheel_only(&self) -> bool {
        match self {
            Self::PressTerminalKeys(press) => {
                !press.keys.is_empty() && press.keys.iter().all(|key| key.is_wheel())
            }
            _ => false,
        }
    }
}
