mod computer;
mod terminal;

use std::time::Instant;

use cm_chat_proto::ChatRef;

use super::capability::{CHAT_TERMINAL, PhoneCapabilities, PhoneCapability, SEND};
use super::codec::EncodeError;
use super::computer::{ComputerInfo, GetComputer};
use super::conversation::Done;
use super::crew::CrewImageFor;
use super::error::ApiError;
use super::event::{PartingReason, SessionEvent};
use super::granted::Granted;
use super::limits::fit_command_result;
use super::method::{ApiRequest, ApiResponse, Method};
use super::rate::{RateClass, RateLimits};
use super::streams::{EndedTerminal, Streams};
use super::terminal::TerminalEndReason;
use super::uploads::Uploads;
use crate::channel::{Body, Message, RemoteError, Request};

pub use computer::{Computer, NOT_YET};

/// The computer's side of one session: it reads each request, checks it against the phone's
/// switches and rates, calls the [`Computer`] and writes the answer. `image.part` and
/// `image.cancel` it serves itself, and it numbers every stream's events. Put a
/// [`Serving`](crate::Serving) of [`MAX_CONCURRENT_REQUESTS`](super::limits::MAX_CONCURRENT_REQUESTS)
/// in front of it.
#[derive(Debug)]
pub struct Dispatcher {
    capabilities: PhoneCapabilities,
    streams: Streams,
    uploads: Uploads,
    /// What the last `computer.get` asked for beyond the first version.
    asked: Option<GetComputer>,
    granted: Granted,
}

/// What new switches for the phone stopped.
#[derive(Debug)]
pub struct CapabilitiesApplied {
    /// The session event that tells the phone; send it.
    pub event: Message,
    /// Conversations whose viewer registration to drop, when the phone may no longer view.
    pub closed: Vec<ChatRef>,
    /// Terminals whose following to stop, once the phone may no longer use one: send each
    /// one's `ended{switchOff}` after `event`.
    pub ended_terminals: Vec<EndedTerminal>,
}

impl Dispatcher {
    pub fn new(capabilities: PhoneCapabilities) -> Self {
        Self {
            capabilities,
            streams: Streams::new(),
            uploads: Uploads::new(),
            asked: None,
            granted: Granted::none(),
        }
    }

    pub fn capabilities(&self) -> &PhoneCapabilities {
        &self.capabilities
    }

    /// What the last `computer.get` gave this session beyond the first version.
    pub fn granted(&self) -> &Granted {
        &self.granted
    }

    /// `computer.get`'s answer as the phone gets it, from the computer's [`Computer::describe`]:
    /// the methods `serves` lets through, this phone's switches (the terminal's only when it was
    /// given the terminal), no accounts for a phone that may not view, and of the chat
    /// capabilities and features beyond the first version only those the phone asked for. From
    /// now on its requests are read with what it was given. A computer that answers
    /// `computer.get` later calls this with its answer.
    pub fn complete_description(
        &mut self,
        mut info: ComputerInfo,
        serves: impl Fn(Method) -> bool,
    ) -> ComputerInfo {
        if !self.capabilities.contains(PhoneCapability::View) {
            info.accounts.clear();
        }
        let (asked_chat, asked_features) = self
            .asked
            .as_ref()
            .map(|asked| {
                (
                    asked.chat.capabilities.as_slice(),
                    asked.features.as_slice(),
                )
            })
            .unwrap_or_default();
        self.granted = Granted::new(
            asked_chat,
            &info.chat.capabilities,
            asked_features,
            &info.features,
        );
        // A method of a feature is listed only to a phone given it, so that every other reads
        // the list it read before.
        info.methods = Method::ALL
            .iter()
            .filter(|method| serves(**method))
            .filter(|method| {
                method
                    .feature()
                    .is_none_or(|feature| self.granted.has_feature(feature))
            })
            .map(|method| method.name().to_owned())
            .collect();
        self.granted.tell(&mut info);
        info.capabilities = self.told(&self.capabilities);
        info
    }

    /// Where events for this session are numbered and written.
    pub fn streams(&mut self) -> &mut Streams {
        &mut self.streams
    }

    /// The answer to `request`, for [`Serving::finish`](crate::Serving::finish). `limits` are
    /// the phone's, kept across its sessions.
    pub fn handle<C: Computer>(
        &mut self,
        computer: &mut C,
        limits: &mut RateLimits,
        request: &Request,
        now: Instant,
    ) -> Result<Body, RemoteError> {
        let response = self
            .serve(computer, limits, request, now)
            .map_err(|error| error.to_remote())?;
        response.encode().map_err(|error| {
            match error {
                EncodeError::TooLarge { limit, .. } => ApiError::too_large("response", limit),
                EncodeError::Json(_) => ApiError::Internal,
            }
            .to_remote()
        })
    }

    fn serve<C: Computer>(
        &mut self,
        computer: &mut C,
        limits: &mut RateLimits,
        request: &Request,
        now: Instant,
    ) -> Result<ApiResponse, ApiError> {
        let method = Method::from_name(&request.method).ok_or_else(|| ApiError::UnknownMethod {
            method: request.method.clone(),
        })?;
        if !computer.serves(method) {
            return Err(ApiError::unsupported(NOT_YET));
        }
        for class in method.rate_classes() {
            limits.take(*class, now)?;
        }
        self.require(method.capabilities())?;
        let decoded = ApiRequest::decode_granted(method, &request.body, &self.granted)
            .map_err(|error| error.to_api_error())?;
        self.require(&decoded.capabilities())?;
        if decoded.is_wheel_only() {
            // Wheel steps alone count only as such: a phone scrolls with several a second.
            for class in method.rate_classes() {
                limits.give_back(*class);
            }
        }
        for class in decoded.rate_classes() {
            limits.take(*class, now)?;
        }
        limits.take_many(RateClass::TerminalKey, decoded.key_presses(), now)?;
        limits.take_many(RateClass::TerminalWheel, decoded.wheel_steps(), now)?;
        self.call(computer, decoded, now)
    }

    fn require(&self, needed: &[PhoneCapability]) -> Result<(), ApiError> {
        self.capabilities.require(needed)
    }

    fn call<C: Computer>(
        &mut self,
        computer: &mut C,
        request: ApiRequest,
        now: Instant,
    ) -> Result<ApiResponse, ApiError> {
        Ok(match request {
            ApiRequest::GetComputer(request) => {
                let described = computer.describe(&request.chat);
                self.asked = Some(request);
                let info = described?;
                let info = self.complete_description(info, |method| computer.serves(method));
                computer.granted(&self.granted);
                ApiResponse::GetComputer(info)
            }
            ApiRequest::WatchComputer(_) => {
                computer.watch_computer()?;
                ApiResponse::WatchComputer(self.streams.watch_computer())
            }
            ApiRequest::StartAccount(request) => {
                ApiResponse::StartAccount(computer.start_account(request)?)
            }
            ApiRequest::ListFolders(request) => {
                ApiResponse::ListFolders(computer.list_folders(request)?)
            }
            ApiRequest::ListChats(query) => ApiResponse::ListChats(computer.list_chats(query)?),
            ApiRequest::OpenChat(request) => {
                self.streams.check_open(&request.chat)?;
                let chat = request.chat.clone();
                let opened = computer.open_chat(request)?;
                ApiResponse::OpenChat(self.streams.open_chat(chat, opened)?)
            }
            ApiRequest::CloseChat(request) => {
                let chat = request.chat.clone();
                computer.close_chat(request)?;
                self.streams.close_chat(&chat);
                ApiResponse::CloseChat(Done {})
            }
            ApiRequest::ChatItems(query) => ApiResponse::ChatItems(computer.chat_items(query)?),
            ApiRequest::ItemText(query) => ApiResponse::ItemText(computer.item_text(query)?),
            ApiRequest::ChatImage(query) => ApiResponse::ChatImage(computer.chat_image(query)?),
            ApiRequest::Command(command) => {
                ApiResponse::Command(fit_command_result(computer.command(command)?))
            }
            ApiRequest::StartChat(request) => ApiResponse::StartChat(computer.start_chat(request)?),
            ApiRequest::BeginImage(request) => {
                let upload = self.uploads.begin(&request, now)?;
                if let Err(error) = computer.begin_image(&request) {
                    self.uploads.cancel(&upload.upload);
                    return Err(error);
                }
                ApiResponse::BeginImage(upload)
            }
            ApiRequest::ImagePart(part) => ApiResponse::ImagePart(self.uploads.part(&part, now)?),
            ApiRequest::FinishImage(request) => {
                let image = self.uploads.finish(&request)?;
                ApiResponse::FinishImage(computer.add_image(image)?)
            }
            ApiRequest::CancelImage(request) => {
                self.uploads.cancel(&request.upload);
                ApiResponse::CancelImage(Done {})
            }
            ApiRequest::SetVisible(request) => {
                computer.set_visible(request)?;
                ApiResponse::SetVisible(Done {})
            }
            ApiRequest::SetNotifications(prefs) => {
                computer.set_notifications(prefs)?;
                ApiResponse::SetNotifications(Done {})
            }
            ApiRequest::Forget(_) => {
                computer.forget()?;
                ApiResponse::Forget(Done {})
            }
            ApiRequest::AccountOptions(request) => ApiResponse::AccountOptions(
                computer
                    .account_options(request)?
                    .for_phone(&self.capabilities),
            ),
            ApiRequest::MarkSeen(request) => {
                computer.mark_seen(request)?;
                ApiResponse::MarkSeen(Done {})
            }
            ApiRequest::AccountsOverview(_) => {
                ApiResponse::AccountsOverview(computer.accounts_overview()?)
            }
            ApiRequest::WatchAccounts(_) => {
                computer.watch_accounts()?;
                ApiResponse::WatchAccounts(self.streams.watch_accounts())
            }
            ApiRequest::UnwatchAccounts(_) => {
                self.streams.unwatch_accounts();
                computer.unwatch_accounts();
                ApiResponse::UnwatchAccounts(Done {})
            }
            ApiRequest::AccountDetail(request) => {
                ApiResponse::AccountDetail(computer.account_detail(request)?)
            }
            ApiRequest::StopAccount(request) => {
                ApiResponse::StopAccount(computer.stop_account(request)?)
            }
            ApiRequest::AccountAvatar(request) => {
                ApiResponse::AccountAvatar(computer.account_avatar(request)?)
            }
            ApiRequest::ResumeChat(request) => {
                ApiResponse::ResumeChat(computer.resume_chat(request)?)
            }
            ApiRequest::WatchCrew(_) => {
                computer.watch_crew()?;
                ApiResponse::WatchCrew(self.streams.watch_crew())
            }
            ApiRequest::UnwatchCrew(_) => {
                self.streams.unwatch_crew();
                computer.unwatch_crew();
                ApiResponse::UnwatchCrew(Done {})
            }
            ApiRequest::FollowCrewTask(request) => {
                let following = self.streams.follow_task(&request.task)?;
                if let Err(error) = computer.follow_task(&request) {
                    self.streams.unfollow_task(&request.task);
                    return Err(error);
                }
                ApiResponse::FollowCrewTask(following)
            }
            ApiRequest::UnfollowCrewTask(request) => {
                self.streams.unfollow_task(&request.task);
                computer.unfollow_task(&request.task);
                ApiResponse::UnfollowCrewTask(Done {})
            }
            ApiRequest::BeginCrewImage(request) => {
                let upload = self.uploads.begin_crew(&request, now)?;
                if let Err(error) = computer.begin_crew_image(&request) {
                    self.uploads.cancel(&upload.upload);
                    return Err(error);
                }
                ApiResponse::BeginCrewImage(upload)
            }
            ApiRequest::FinishCrewImage(request) => {
                let image = self.uploads.finish_crew(&request.upload, |owner| {
                    !matches!(owner, CrewImageFor::Member { .. })
                })?;
                ApiResponse::FinishCrewImage(computer.add_crew_image(image)?)
            }
            ApiRequest::SetCrewMemberImage(request) => {
                let picture = match &request.upload {
                    None => None,
                    Some(upload) => Some(self.uploads.finish_crew(upload, |owner| {
                        *owner
                            == CrewImageFor::Member {
                                project: request.project.clone(),
                                member: request.member.clone(),
                            }
                    })?),
                };
                ApiResponse::SetCrewMemberImage(computer.set_member_image(request, picture)?)
            }
            ApiRequest::WatchList(request) => {
                computer.watch_list(&request)?;
                ApiResponse::WatchList(self.streams.watch_list())
            }
            ApiRequest::UnwatchList(_) => {
                self.streams.unwatch_list();
                computer.unwatch_list();
                ApiResponse::UnwatchList(Done {})
            }
            ApiRequest::WatchPanel(request) => {
                computer.watch_panel(&request)?;
                ApiResponse::WatchPanel(self.streams.watch_panel())
            }
            ApiRequest::UnwatchPanel(_) => {
                self.streams.unwatch_panel();
                computer.unwatch_panel();
                ApiResponse::UnwatchPanel(Done {})
            }
            request @ (ApiRequest::OpenChatTerminal(_)
            | ApiRequest::CloseChatTerminal(_)
            | ApiRequest::ResyncChatTerminal(_)
            | ApiRequest::PressTerminalKeys(_)
            | ApiRequest::SendToTerminal(_)
            | ApiRequest::SizeChatTerminal(_)
            | ApiRequest::ReleaseChatTerminal(_)) => self.terminal(computer, request)?,
            request @ (ApiRequest::ToolDetail(_)
            | ApiRequest::ChatPanel(_)
            | ApiRequest::RefreshPanel(_)
            | ApiRequest::ChatSetting(_)
            | ApiRequest::StopChatTask(_)
            | ApiRequest::TaskOutput(_)
            | ApiRequest::ChatFiles(_)
            | ApiRequest::BranchChat(_)
            | ApiRequest::EndChat(_)
            | ApiRequest::ListWorktrees(_)
            | ApiRequest::WorktreeStatus(_)
            | ApiRequest::RemoveWorktree(_)) => {
                let method = request.method();
                let response = computer.chat(request)?;
                if response.method() != method {
                    return Err(ApiError::Internal);
                }
                response
            }
            request @ (ApiRequest::GetList(_)
            | ApiRequest::ListRows(_)
            | ApiRequest::ListPath(_)
            | ApiRequest::RenameChat(_)
            | ApiRequest::PinChat(_)
            | ApiRequest::MoveProject(_)
            | ApiRequest::ResetProjectOrder(_)
            | ApiRequest::DeleteChat(_)
            | ApiRequest::StartInProject(_)) => {
                let method = request.method();
                let response = computer.list(request)?;
                if response.method() != method {
                    return Err(ApiError::Internal);
                }
                response
            }
            request @ (ApiRequest::CrewOverview(_)
            | ApiRequest::CrewGoals(_)
            | ApiRequest::CrewGoal(_)
            | ApiRequest::CrewTasks(_)
            | ApiRequest::CrewTaskDetail(_)
            | ApiRequest::CrewTaskText(_)
            | ApiRequest::CrewTranscript(_)
            | ApiRequest::CrewHandbook(_)
            | ApiRequest::CrewMemberImage(_)
            | ApiRequest::CrewHostUsage(_)
            | ApiRequest::CrewLineups(_)
            | ApiRequest::CrewFolders(_)
            | ApiRequest::CrewChoices(_)
            | ApiRequest::StopCrewTask(_)
            | ApiRequest::StopCrewGoal(_)
            | ApiRequest::PauseCrew(_)
            | ApiRequest::HoldCrewMember(_)
            | ApiRequest::ResumeCrew(_)
            | ApiRequest::StartCrewGoal(_)
            | ApiRequest::OpenCrewGoal(_)
            | ApiRequest::SendCrewGoal(_)
            | ApiRequest::UpdateCrewGoal(_)
            | ApiRequest::LandCrewGoal(_)
            | ApiRequest::SendCrewTask(_)
            | ApiRequest::AnswerCrewTask(_)
            | ApiRequest::MoveCrewTask(_)
            | ApiRequest::MergeCrewTasks(_)
            | ApiRequest::CloseCrewTask(_)
            | ApiRequest::CreateCrewProject(_)
            | ApiRequest::UpdateCrewProject(_)
            | ApiRequest::DeleteCrewProject(_)
            | ApiRequest::AddCrewMember(_)
            | ApiRequest::UpdateCrewMember(_)
            | ApiRequest::RemoveCrewMember(_)
            | ApiRequest::MoveCrewMember(_)
            | ApiRequest::SetCrewHandbook(_)
            | ApiRequest::GiveCrewFolder(_)
            | ApiRequest::EndCrewRest(_)
            | ApiRequest::ApplyCrewLineup(_)
            | ApiRequest::DismissCrewLineup(_)
            | ApiRequest::CrewInbox(_)
            | ApiRequest::AnswerCrewAsk(_)
            | ApiRequest::DismissCrewAsk(_)
            | ApiRequest::CrewReviewComments(_)
            | ApiRequest::SendBackCrewReview(_)
            | ApiRequest::ForkCrewTask(_)
            | ApiRequest::CrewBatch(_)
            | ApiRequest::CrewDigest(_)
            | ApiRequest::HandInCrewTask(_)
            | ApiRequest::CrewWatches(_)
            | ApiRequest::CancelCrewWatch(_)
            | ApiRequest::CrewJobs(_)
            | ApiRequest::StopCrewJob(_)
            | ApiRequest::CrewMachines(_)
            | ApiRequest::OpenCrewGoalAnew(_)
            | ApiRequest::CrewTaskDiff(_)
            | ApiRequest::ApproveCrewCommand(_)
            | ApiRequest::CrewWorktrees(_)
            | ApiRequest::RemoveCrewWorktree(_)
            | ApiRequest::CrewAgents(_)
            | ApiRequest::SetCrewAgentChoice(_)
            | ApiRequest::CrewOldWorktrees(_)
            | ApiRequest::CleanCrewOldWorktrees(_)
            | ApiRequest::CrewHandover(_)
            | ApiRequest::CrewFlow(_)
            | ApiRequest::CrewDashboard(_)
            | ApiRequest::CrewDecisions(_)) => {
                let method = request.method();
                let response = computer.crew(request)?;
                if response.method() != method {
                    return Err(ApiError::Internal);
                }
                response
            }
        })
    }

    /// Applies new switches at once: without `view` every stream stops, once the phone may not
    /// send (without `send`, or without `view`, which sending needs too) every upload is
    /// dropped, and once it may not use the terminal (without it or a switch it builds on) every
    /// terminal ends.
    pub fn set_capabilities(
        &mut self,
        capabilities: PhoneCapabilities,
    ) -> Result<CapabilitiesApplied, EncodeError> {
        let ended_terminals = if capabilities.missing(CHAT_TERMINAL).is_some() {
            self.streams.end_terminals(TerminalEndReason::SwitchOff)?
        } else {
            Vec::new()
        };
        let closed = if capabilities.contains(PhoneCapability::View) {
            Vec::new()
        } else {
            self.streams.close_all()
        };
        if capabilities.missing(SEND).is_some() {
            self.uploads.abandon_all();
        }
        let told = self.told(&capabilities);
        self.capabilities = capabilities;
        let event = self
            .streams
            .session_event(&SessionEvent::CapabilitiesChanged { capabilities: told })?;
        Ok(CapabilitiesApplied {
            event,
            closed,
            ended_terminals,
        })
    }

    /// The computer's last word: send it, then end the session.
    pub fn part(&mut self, reason: PartingReason) -> Result<Message, EncodeError> {
        self.streams
            .session_event(&SessionEvent::Parting { reason })
    }

    /// Drops uploads left waiting; see [`Uploads::expire`].
    pub fn expire(&mut self, now: Instant) -> Vec<String> {
        self.uploads.expire(now)
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        self.uploads.next_deadline()
    }

    /// The terminals this session follows, by id: whose following to stop when it ends.
    pub fn open_terminals(&self) -> Vec<String> {
        self.streams.open_terminals().map(str::to_owned).collect()
    }

    /// The session is over: the conversations whose viewer registration to drop. Its
    /// terminals end without a word ([`Dispatcher::open_terminals`] names them first).
    pub fn end(&mut self) -> Vec<ChatRef> {
        self.uploads.abandon_all();
        self.streams.close_all()
    }
}
