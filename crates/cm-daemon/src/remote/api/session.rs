//! One phone's session as the remote methods serve it. `cm_remote`'s dispatcher has read each
//! request strictly and checked the phone's switches and rates before a method here runs;
//! what waits on the chat service or the daemon is left as a [`Job`], and every check that
//! needs the conversation as it stands runs in that job, just before the service is asked.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cm_chat_proto::{
    AddChatImage, CHAT_PROTOCOL, Capability, ChatCommandResult, ChatHello, ChatHelloReply,
    ChatImageAdded, ChatImageChunk, ChatImageQuery, ChatItemsPage, ChatItemsQuery, ChatListPage,
    ChatListQuery, ChatOpened, ChatRef, ChatStarted, CloseChat, ItemTextPage, ItemTextQuery,
    MIN_CHAT_PROTOCOL, MarkChatSeen, OpenChat,
};
use cm_proto::RemoteOutcome;
use cm_remote::RequestId;
use cm_remote::api::{
    Account, AccountAvatar, AccountAvatarQuery, AccountDetail, AccountOptions, AccountOptionsQuery,
    AccountStop, AccountsOverview, ApiError, ApiRequest, ApiResponse, BeginCrewImage, BeginImage,
    ChatResumed, Computer, ComputerInfo, ComputerPlatform, CrewImageAdded, CrewProject, Folder,
    FolderList, FollowCrewTask, GetAccountDetail, Granted, ListFolders, Method, NotificationPrefs,
    PhoneCapabilities, PhoneCapability, PhoneCommand, PhoneFeature, ResumeConversation,
    SetCrewMemberImage, StartAccount, StartConversation, StopAccount, UploadedCrewImage,
    UploadedImage, Visible, WatchChatPanel, WatchList, limits, mode_needs_full_access,
};
use tokio::task::AbortHandle;

use super::Shared;
use super::chats::{PhoneViewer, viewer_capabilities};
use super::command::Commander;
use super::deferred::{StartIn, audited, start};
use super::errors::to_phone;
use super::gate::{self, Action};
use super::reads;
use super::served;
use super::shown;
use super::whose::{self, Ears};
use super::work::{Job, Work};
use crate::remote::audit;
use crate::remote::secrets::PhoneId;
use crate::remote::service::{Answer, Finished, SessionContext, Wake};
use crate::remote::store::Keep;

/// The phone's switches as they stand, for work that runs after its request was read.
pub(crate) type Allowed = Arc<Mutex<PhoneCapabilities>>;
/// What `computer.get` gave the session beyond the first version, likewise.
pub(crate) type Given = Arc<Mutex<Granted>>;

pub(crate) fn allowed_now(allowed: &Allowed) -> PhoneCapabilities {
    allowed
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

pub(crate) fn given_now(given: &Given) -> Granted {
    given.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

pub(crate) struct Session {
    pub(super) shared: Arc<Shared>,
    pub(super) phone: PhoneId,
    pub(super) name: String,
    pub(super) allowed: Allowed,
    pub(super) given: Given,
    pub(super) keep: Keep,
    pub(super) wake: Wake,
    pub(super) work: Work,
    deferred: Option<Job>,
    pub(super) feeds: HashMap<ChatRef, (String, AbortHandle)>,
    pub(super) pushes: super::events::Pushes,
    pub(super) computer: Option<super::events::ComputerFeed>,
    pub(super) accounts_feed: Option<super::accounts::AccountsFeed>,
    pub(super) crew: super::crew::CrewSession,
    pub(super) list: super::list::ListSession,
    pub(super) panel: super::panel::PanelSession,
    /// The terminals it follows (`chatTerminal.open`).
    pub(super) terminals: super::terminal::Openings,
    is_forgotten: bool,
}

/// The answer that stands in while the work goes on; nobody reads it.
fn later() -> ApiError {
    ApiError::Internal
}

impl Session {
    pub(crate) fn new(shared: Arc<Shared>, context: &SessionContext, wake: Wake) -> Self {
        Self {
            shared,
            phone: context.phone,
            name: context.name.clone(),
            allowed: Arc::new(Mutex::new(PhoneCapabilities::none())),
            given: Arc::new(Mutex::new(Granted::none())),
            keep: context.keep.clone(),
            work: Work::new(wake.clone()),
            wake,
            deferred: None,
            feeds: HashMap::new(),
            pushes: super::events::Pushes::new(),
            computer: None,
            accounts_feed: None,
            crew: super::crew::CrewSession::default(),
            list: super::list::ListSession::default(),
            panel: super::panel::PanelSession::default(),
            terminals: super::terminal::Openings::default(),
            is_forgotten: false,
        }
    }

    pub(super) fn viewer(&self) -> PhoneViewer {
        viewer_of(
            self.phone,
            &self.name,
            &allowed_now(&self.allowed),
            &given_now(&self.given),
        )
    }

    /// What this phone hears of the accounts.
    pub(super) fn ears(&self) -> Ears {
        Ears::new(Arc::clone(&self.shared.machine), Arc::clone(&self.given))
    }

    fn commander(&self) -> Commander {
        Commander {
            chats: Arc::clone(&self.shared.chats),
            notes: Arc::clone(&self.shared.notes),
            allowed: Arc::clone(&self.allowed),
            given: Arc::clone(&self.given),
            phone: self.phone,
            name: self.name.clone(),
        }
    }

    pub(super) fn later<T>(&mut self, job: Job) -> Result<T, ApiError> {
        self.deferred = Some(job);
        Err(later())
    }

    pub(super) fn take_deferred(&mut self) -> Option<Job> {
        self.deferred.take()
    }

    pub(super) fn run(&mut self, id: RequestId, job: Job) {
        self.work.run(id, job);
    }

    pub(super) fn finished_work(&mut self) -> Vec<Finished> {
        let finished = self.work.take();
        self.look_for_overviews(&finished);
        finished
    }

    pub(super) fn forgotten(&self) -> bool {
        self.is_forgotten
    }

    /// Records a refusal the dispatcher made, for the actions the log keeps.
    pub(super) fn audit_refusal(&mut self, request: &cm_remote::Request) {
        let Some(method) = Method::from_name(&request.method) else {
            return;
        };
        let given = given_now(&self.given);
        let decoded = ApiRequest::decode_granted(method, &request.body, &given);
        let (action, instance, conversation) = match decoded {
            Ok(ApiRequest::Command(PhoneCommand { command, .. })) => {
                match Action::of_command(&command.action) {
                    Some(action) => (
                        action,
                        Some(command.chat.instance),
                        Some(command.chat.session.clone()),
                    ),
                    None => return,
                }
            }
            Ok(ApiRequest::StartChat(start)) => (start_action(&start), Some(start.account), None),
            Ok(ApiRequest::ResumeChat(resume)) => (
                Action::ResumeChat,
                Some(resume.chat.instance),
                Some(resume.chat.session.clone()),
            ),
            Ok(ApiRequest::StartAccount(start)) => {
                (Action::StartAccount, Some(start.account), None)
            }
            Ok(ApiRequest::StopAccount(stop)) => (Action::StopAccount, Some(stop.account), None),
            Ok(ApiRequest::RenameChat(rename)) => (
                Action::RenameChat,
                Some(rename.chat.instance),
                Some(rename.chat.session),
            ),
            Ok(ApiRequest::PinChat(pin)) => (
                Action::PinChat,
                Some(pin.chat.instance),
                Some(pin.chat.session),
            ),
            Ok(ApiRequest::DeleteChat(delete)) => (
                Action::DeleteChat,
                Some(delete.chat.instance),
                Some(delete.chat.session),
            ),
            Ok(ApiRequest::MoveProject(moved)) => {
                (Action::ArrangeProjects, Some(moved.account), None)
            }
            Ok(ApiRequest::ResetProjectOrder(reset)) => {
                (Action::ArrangeProjects, Some(reset.account), None)
            }
            Ok(ApiRequest::StartInProject(start)) => {
                let action = if start.mode.is_some_and(mode_needs_full_access) {
                    Action::FullAccess
                } else {
                    Action::StartChat
                };
                (action, Some(start.account), None)
            }
            Ok(ApiRequest::ChatSetting(setting)) => (
                Action::Setting,
                Some(setting.chat.instance),
                Some(setting.chat.session),
            ),
            Ok(ApiRequest::StopChatTask(stop)) => (
                Action::StopTask,
                Some(stop.chat.instance),
                Some(stop.chat.session),
            ),
            Ok(ApiRequest::BranchChat(branch)) => (
                Action::Branch,
                Some(branch.chat.instance),
                Some(branch.chat.session),
            ),
            Ok(ApiRequest::EndChat(end)) => (
                Action::EndChat,
                Some(end.chat.instance),
                Some(end.chat.session),
            ),
            Ok(ApiRequest::RemoveWorktree(remove)) => {
                (Action::Worktree, Some(remove.account), None)
            }
            Ok(ApiRequest::OpenChatTerminal(open)) => (
                Action::TerminalOpen,
                Some(open.chat.instance),
                Some(open.chat.session),
            ),
            Ok(ApiRequest::PressTerminalKeys(_)) => (Action::TerminalKeys, None, None),
            Ok(ApiRequest::SendToTerminal(_)) => (Action::TerminalSend, None, None),
            Ok(request) => match super::crew::logged(&request) {
                Some((action, subject)) => (action, None, subject),
                None => return,
            },
            Err(_) => return,
        };
        let record = audit::action(
            action.code(),
            self.phone,
            instance,
            conversation,
            RemoteOutcome::Refused,
        );
        let keep = self.keep.clone();
        self.work.spawn(async move { keep.audit(record).await });
    }
}

/// This phone as the conversations' other viewers see it, with what version 1 gives it and what
/// its session was given beyond.
pub(super) fn viewer_of(
    phone: PhoneId,
    name: &str,
    allowed: &PhoneCapabilities,
    given: &Granted,
) -> PhoneViewer {
    let mut capabilities = viewer_capabilities(allowed.contains(PhoneCapability::FullAccess));
    capabilities.extend(given.chat().iter().copied());
    // Not asked for in its hello: it comes with what 協作 of the third version shows.
    if given.has_feature(PhoneFeature::Crew3) {
        capabilities.push(Capability::Crew3);
    }
    if whose::knows_codex(given) {
        capabilities.push(Capability::Codex);
    }
    PhoneViewer {
        phone,
        name: name.to_owned(),
        capabilities,
    }
}

pub(super) fn start_action(start: &StartConversation) -> Action {
    if start.mode.is_some_and(mode_needs_full_access) {
        Action::FullAccess
    } else {
        Action::StartChat
    }
}

fn platform() -> ComputerPlatform {
    if cfg!(windows) {
        ComputerPlatform::Windows
    } else {
        ComputerPlatform::Mac
    }
}

impl Computer for Session {
    fn serves(&self, method: Method) -> bool {
        served::serves(method)
    }

    fn granted(&mut self, granted: &Granted) {
        *self.given.lock().unwrap_or_else(PoisonError::into_inner) = granted.clone();
        let words = granted
            .features()
            .iter()
            .filter_map(|feature| serde_json::to_value(feature).ok())
            .filter_map(|word| word.as_str().map(str::to_owned))
            .collect();
        self.shared.notes.set_features(self.phone, words);
        self.wake.wake();
    }

    fn describe(&mut self, _hello: &ChatHello) -> Result<ComputerInfo, ApiError> {
        let machine = Arc::clone(&self.shared.machine);
        let allowed = Arc::clone(&self.allowed);
        let (phone, name) = (self.phone, self.name.clone());
        self.later(Job::Free(Box::pin(async move {
            let capabilities = allowed_now(&allowed);
            let accounts = if capabilities.contains(PhoneCapability::View) {
                machine.accounts().await.map_err(|error| to_phone(&error))?
            } else {
                Vec::new()
            };
            // What it serves beyond version 1 too: the dispatcher keeps what the phone asked for.
            let viewer = viewer_of(phone, &name, &capabilities, &Granted::none());
            let mut offered = viewer.capabilities.clone();
            offered.extend(served::CAPABILITIES);
            Ok(Answer::Described(ComputerInfo {
                name: machine.name(),
                platform: platform(),
                app_version: cm_proto::VERSION.to_owned(),
                chat: ChatHelloReply {
                    protocol: CHAT_PROTOCOL,
                    min_protocol: MIN_CHAT_PROTOCOL,
                    capabilities: offered,
                    viewer: Some(viewer.reference()),
                },
                methods: Vec::new(),
                capabilities: PhoneCapabilities::none(),
                accounts,
                features: served::FEATURES.to_vec(),
            }))
        })))
    }

    fn watch_computer(&mut self) -> Result<(), ApiError> {
        if self.computer.is_none() {
            self.computer = Some(super::events::ComputerFeed::start(
                &self.shared,
                self.phone,
                self.ears(),
                &mut self.work,
                self.wake.clone(),
            ));
        }
        Ok(())
    }

    fn start_account(&mut self, request: StartAccount) -> Result<Account, ApiError> {
        let ears = self.ears();
        ears.check(request.account)?;
        let machine = Arc::clone(&self.shared.machine);
        let (keep, phone) = (self.keep.clone(), self.phone);
        let allowed = Arc::clone(&self.allowed);
        self.later(Job::Free(Box::pin(async move {
            let account = request.account;
            let started = match gate::still_allowed(&allowed_now(&allowed), Method::StartAccount) {
                Ok(()) => machine
                    .start_account(account)
                    .await
                    .map_err(|error| to_phone(&error)),
                Err(refusal) => Err(refusal),
            };
            let started = audited(
                &keep,
                phone,
                Action::StartAccount,
                Some(account),
                None,
                started,
            )
            .await?;
            let started = ears.account(started).ok_or_else(whose::no_account)?;
            Ok(Answer::ready(ApiResponse::StartAccount(started)))
        })))
    }

    fn list_folders(&mut self, request: ListFolders) -> Result<FolderList, ApiError> {
        gate::still_allowed(&allowed_now(&self.allowed), Method::ListFolders)?;
        self.ears().check(request.account)?;
        let machine = Arc::clone(&self.shared.machine);
        let language = self
            .shared
            .notes
            .prefs(self.phone)
            .map(|prefs| prefs.language);
        self.later(Job::Free(Box::pin(async move {
            let offered = machine
                .folders(request.account)
                .await
                .map_err(|error| to_phone(&error))?;
            let folders = offered
                .into_iter()
                .take(limits::MAX_FOLDERS)
                .map(|folder| Folder {
                    id: folder.id,
                    name: if folder.is_account_folder {
                        super::machine::this_computer(language.as_deref()).to_owned()
                    } else {
                        folder.name
                    },
                    location: folder.location,
                    is_read_only: folder.is_read_only,
                })
                .collect();
            Ok(Answer::ready(ApiResponse::ListFolders(FolderList {
                folders,
            })))
        })))
    }

    fn list_chats(&mut self, query: ChatListQuery) -> Result<ChatListPage, ApiError> {
        let chats = Arc::clone(&self.shared.chats);
        let titles = Arc::clone(self.shared.lists.titles());
        let language = self.shared.language(self.phone);
        let ears = self.ears();
        self.later(Job::Free(Box::pin(async move {
            let mut page = chats.list(query).await.map_err(|error| to_phone(&error))?;
            ears.chats(&mut page);
            // Each goes by the title its row in the account's list has.
            titles.name_page(&mut page, language).await;
            Ok(Answer::ready(ApiResponse::ListChats(page)))
        })))
    }

    fn open_chat(&mut self, request: OpenChat) -> Result<ChatOpened, ApiError> {
        let job = reads::open(Arc::clone(&self.shared.chats), self.viewer(), request);
        self.later(job)
    }

    fn close_chat(&mut self, request: CloseChat) -> Result<(), ApiError> {
        if let Some((_, task)) = self.feeds.remove(&request.chat) {
            task.abort();
        }
        Ok(())
    }

    fn chat_items(&mut self, query: ChatItemsQuery) -> Result<ChatItemsPage, ApiError> {
        let job = reads::items(Arc::clone(&self.shared.chats), self.viewer(), query);
        self.later(job)
    }

    fn item_text(&mut self, query: ItemTextQuery) -> Result<ItemTextPage, ApiError> {
        let job = reads::item_text(Arc::clone(&self.shared.chats), self.viewer(), query);
        self.later(job)
    }

    fn chat_image(&mut self, query: ChatImageQuery) -> Result<ChatImageChunk, ApiError> {
        let job = reads::image(Arc::clone(&self.shared.chats), &self.viewer(), query)?;
        self.later(job)
    }

    fn command(&mut self, command: PhoneCommand) -> Result<ChatCommandResult, ApiError> {
        let commander = self.commander();
        let (keep, phone) = (self.keep.clone(), self.phone);
        let Some(action) = Action::of_command(&command.command.action) else {
            return Err(ApiError::Unsupported {
                what: "action".to_owned(),
            });
        };
        self.later(Job::Ordered(Box::pin(async move {
            let instance = Some(command.command.chat.instance);
            let conversation = Some(command.command.chat.session.clone());
            let result = commander.carry_out(command).await;
            let result = audited(&keep, phone, action, instance, conversation, result).await?;
            Ok(Answer::ready(ApiResponse::Command(result)))
        })))
    }

    fn mark_seen(&mut self, request: MarkChatSeen) -> Result<(), ApiError> {
        let job = reads::seen(Arc::clone(&self.shared.chats), request);
        self.later(job)
    }

    fn start_chat(&mut self, request: StartConversation) -> Result<ChatStarted, ApiError> {
        let (chats, machine) = (
            Arc::clone(&self.shared.chats),
            Arc::clone(&self.shared.machine),
        );
        let (allowed, given) = (Arc::clone(&self.allowed), Arc::clone(&self.given));
        let (keep, phone, name) = (self.keep.clone(), self.phone, self.name.clone());
        self.later(Job::Free(Box::pin(async move {
            let action = start_action(&request);
            let account = request.account;
            let started = start(
                chats,
                machine,
                (&allowed, &given),
                phone,
                &name,
                request,
                StartIn::Offered,
            )
            .await;
            let started = audited(&keep, phone, action, Some(account), None, started).await?;
            Ok(Answer::ready(ApiResponse::StartChat(started)))
        })))
    }

    /// Sent again with its key, it gets the first answer back, the mode it went on in among it,
    /// and is neither carried out nor recorded again.
    fn resume_chat(&mut self, request: ResumeConversation) -> Result<ChatResumed, ApiError> {
        let commander = self.commander();
        let chats = Arc::clone(&self.shared.chats);
        let shared = Arc::clone(&self.shared);
        let (keep, phone) = (self.keep.clone(), self.phone);
        let key = (
            phone,
            request.chat.session.to_ascii_lowercase(),
            request.key.clone(),
        );
        let work = async move {
            let account = request.chat.instance;
            let conversation = Some(request.chat.session.clone());
            let resumed = super::deferred::resume(chats, &commander, request).await;
            let action = match &resumed {
                Ok(resumed) if !resumed.is_joined && mode_needs_full_access(resumed.mode) => {
                    Action::FullAccess
                }
                _ => Action::ResumeChat,
            };
            audited(&keep, phone, action, Some(account), conversation, resumed).await
        };
        self.later(Job::Free(Box::pin(async move {
            let resumed = shared.answers.resumed.answer(key, work).await?;
            Ok(Answer::ready(ApiResponse::ResumeChat(resumed)))
        })))
    }

    fn begin_image(&mut self, request: &BeginImage) -> Result<(), ApiError> {
        gate::still_allowed(&allowed_now(&self.allowed), Method::BeginImage)?;
        self.check_account(request.account)
    }

    fn add_image(&mut self, image: UploadedImage) -> Result<ChatImageAdded, ApiError> {
        gate::still_allowed(&allowed_now(&self.allowed), Method::FinishImage)?;
        let viewer = self.viewer();
        let added = AddChatImage {
            instance: image.account,
            data: STANDARD.encode(&image.bytes),
            upload: None,
            offset: None,
            total: None,
        };
        self.shared
            .chats
            .add_image(&viewer, &added)
            .map_err(|error| to_phone(&error))
    }

    fn set_visible(&mut self, request: Visible) -> Result<(), ApiError> {
        self.shared.notes.set_visible(self.phone, request);
        Ok(())
    }

    fn set_notifications(&mut self, prefs: NotificationPrefs) -> Result<(), ApiError> {
        self.shared.notes.set_prefs(self.phone, prefs);
        self.wake.wake();
        Ok(())
    }

    fn forget(&mut self) -> Result<(), ApiError> {
        self.is_forgotten = true;
        Ok(())
    }

    /// The dispatcher marks which modes this phone may choose.
    fn account_options(
        &mut self,
        request: AccountOptionsQuery,
    ) -> Result<AccountOptions, ApiError> {
        gate::still_allowed(&allowed_now(&self.allowed), Method::AccountOptions)?;
        self.check_account(request.account)?;
        let machine = &self.shared.machine;
        let account = machine.account(request.account);
        let provider = whose::settle(account.as_ref(), request.provider);
        whose::check_has(account.as_ref(), provider)?;
        let mut options = machine.options(request.account, provider);
        options.mode = options.mode.map(shown::mode);
        Ok(options)
    }

    fn accounts_overview(&mut self) -> Result<AccountsOverview, ApiError> {
        self.serve_overview()
    }

    fn watch_accounts(&mut self) -> Result<(), ApiError> {
        self.serve_watch()
    }

    fn unwatch_accounts(&mut self) {
        self.serve_unwatch();
    }

    fn account_detail(&mut self, request: GetAccountDetail) -> Result<AccountDetail, ApiError> {
        self.serve_detail(request)
    }

    fn stop_account(&mut self, request: StopAccount) -> Result<AccountStop, ApiError> {
        self.serve_stop(request)
    }

    fn account_avatar(&mut self, request: AccountAvatarQuery) -> Result<AccountAvatar, ApiError> {
        self.check_account(request.account)?;
        let job = super::avatar::fetch(&self.shared, request);
        self.later(job)
    }

    fn crew(&mut self, request: ApiRequest) -> Result<ApiResponse, ApiError> {
        self.serve_crew(request)
    }

    fn watch_crew(&mut self) -> Result<(), ApiError> {
        self.serve_watch_crew()
    }

    fn unwatch_crew(&mut self) {
        self.serve_unwatch_crew();
    }

    fn follow_task(&mut self, request: &FollowCrewTask) -> Result<(), ApiError> {
        self.serve_follow_task(request)
    }

    fn unfollow_task(&mut self, task: &str) {
        self.serve_unfollow_task(task);
    }

    fn begin_crew_image(&mut self, request: &BeginCrewImage) -> Result<(), ApiError> {
        self.serve_begin_crew_image(request)
    }

    fn add_crew_image(&mut self, image: UploadedCrewImage) -> Result<CrewImageAdded, ApiError> {
        self.serve_add_crew_image(image)
    }

    fn set_member_image(
        &mut self,
        request: SetCrewMemberImage,
        picture: Option<UploadedCrewImage>,
    ) -> Result<CrewProject, ApiError> {
        self.serve_set_member_image(request, picture)
    }

    fn list(&mut self, request: ApiRequest) -> Result<ApiResponse, ApiError> {
        self.serve_list(request)
    }

    fn watch_list(&mut self, request: &WatchList) -> Result<(), ApiError> {
        self.serve_watch_list(request)
    }

    fn unwatch_list(&mut self) {
        self.serve_unwatch_list();
    }

    fn chat(&mut self, request: ApiRequest) -> Result<ApiResponse, ApiError> {
        match request {
            ApiRequest::ToolDetail(query) => {
                let job = super::detail::tool_detail(
                    Arc::clone(&self.shared.chats),
                    self.viewer(),
                    Arc::clone(&self.allowed),
                    query,
                );
                self.later(job)
            }
            ApiRequest::TaskOutput(query) => {
                let job = super::detail::task_output(
                    Arc::clone(&self.shared.chats),
                    Arc::clone(&self.allowed),
                    query,
                );
                self.later(job)
            }
            ApiRequest::ChatPanel(get) => self.serve_panel(get),
            ApiRequest::RefreshPanel(refresh) => self.serve_refresh_panel(refresh),
            // Doing more in a conversation (P2).
            ApiRequest::ChatSetting(change) => self.serve_setting(change),
            ApiRequest::StopChatTask(stop) => self.serve_stop_task(stop),
            ApiRequest::ChatFiles(query) => self.serve_files(query),
            ApiRequest::BranchChat(branch) => self.serve_branch(branch),
            ApiRequest::EndChat(end) => self.serve_end(end),
            ApiRequest::ListWorktrees(list) => self.serve_list_worktrees(list),
            ApiRequest::WorktreeStatus(query) => self.serve_worktree_status(query),
            ApiRequest::RemoveWorktree(remove) => self.serve_remove_worktree(remove),
            _ => Err(served::not_yet()),
        }
    }

    fn watch_panel(&mut self, request: &WatchChatPanel) -> Result<(), ApiError> {
        self.serve_watch_panel(request)
    }

    fn unwatch_panel(&mut self) {
        self.serve_unwatch_panel();
    }

    fn open_terminal(
        &mut self,
        request: cm_remote::api::OpenChatTerminal,
    ) -> Result<cm_remote::api::TerminalOpening, ApiError> {
        self.serve_open_terminal(request)
    }

    fn close_terminal(&mut self, terminal: &str) {
        self.serve_close_terminal(terminal);
    }

    fn resync_terminal(&mut self, terminal: &str) -> Result<(), ApiError> {
        self.serve_resync_terminal(terminal)
    }

    fn press_terminal_keys(
        &mut self,
        request: cm_remote::api::PressTerminalKeys,
    ) -> Result<(), ApiError> {
        self.serve_press_terminal_keys(request)
    }

    fn send_to_terminal(
        &mut self,
        request: cm_remote::api::SendToTerminal,
    ) -> Result<(), ApiError> {
        self.serve_send_to_terminal(request)
    }

    fn size_terminal(&mut self, request: cm_remote::api::SizeChatTerminal) -> Result<(), ApiError> {
        self.serve_size_terminal(&request)
    }

    fn release_terminal(&mut self, terminal: &str) {
        self.serve_release_terminal(terminal);
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shared.notes.session_ended(self.phone);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a call of 駕駛員's tools came to reads as the third version says only for a phone
    /// whose session was given `crew3`: no hello asks for it.
    #[test]
    fn a_phone_given_crew3_views_a_conversation_with_it() {
        let phone = PhoneId::new_v4();
        let allowed = PhoneCapabilities::all();
        let given = |features: &[PhoneFeature]| {
            let granted = Granted::new(&[], &[], features, served::FEATURES);
            viewer_of(phone, "Phone", &allowed, &granted).capabilities
        };
        assert!(given(&[PhoneFeature::Crew2, PhoneFeature::Crew3]).contains(&Capability::Crew3));
        assert!(!given(&[PhoneFeature::Crew2]).contains(&Capability::Crew3));
        assert!(!given(&[]).contains(&Capability::Crew3));
    }

    /// Whom a conversation is with comes with what the phone knows, as `crew3` does.
    #[test]
    fn a_phone_given_codex_views_a_conversation_with_it() {
        let allowed = PhoneCapabilities::all();
        let given = |asked: &[PhoneFeature]| {
            let granted = Granted::new(&[], &[], asked, &[PhoneFeature::Codex]);
            let viewer = viewer_of(PhoneId::new_v4(), "Phone", &allowed, &granted);
            viewer.capabilities.contains(&Capability::Codex)
        };
        assert!(given(&[PhoneFeature::Codex]));
        assert!(!given(&[PhoneFeature::Crew4]) && !given(&[]));
    }
}
