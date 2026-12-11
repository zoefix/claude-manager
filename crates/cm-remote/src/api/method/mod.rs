//! The one table of methods: each method's name, its request and response, what the phone needs
//! to call it and what the call counts against. Both ends build on it, so they cannot drift.
//!
//! Every request in it is read strictly on the computer but `computer.get`'s; every response is
//! read leniently on the phone.

#[macro_use]
mod macros;
mod body;

use std::fmt;

use cm_chat_proto::{
    ChatCommandResult, ChatImageAdded, ChatImageChunk, ChatImageQuery, ChatItemsPage,
    ChatItemsQuery, ChatListPage, ChatListQuery, ChatStarted, CloseChat, ItemTextPage,
    ItemTextQuery, MarkChatSeen, OpenChat,
};

use super::accounts::{
    AccountDetail, AccountStop, AccountsOverview, GetAccountDetail, GetOverview, StopAccount,
    UnwatchAccounts, WatchAccounts,
};
use super::avatar::{AccountAvatar, AccountAvatarQuery};
use super::capability::{
    CHAT_TERMINAL, PhoneCapability, SEND, SEND_AND_ANSWER_WITH_FULL_ACCESS, START_STOP,
};
use super::chat::{
    BranchChat, ChangeChatSetting, ChatBranched, ChatFiles, ChatFilesQuery, ChatPanel, EndChat,
    GetChatPanel, ListWorktrees, RefreshChatPanel, RemoveWorktree, StopChatTask, TaskOutputPage,
    TaskOutputQuery, ToolDetailPage, ToolDetailQuery, UnwatchChatPanel, WatchChatPanel,
    WorktreeList, WorktreeRemoval, WorktreeStatus, WorktreeStatusQuery,
};
use super::codec::{self, DecodeError, EncodeError, PhoneRequest};
use super::command::PhoneCommand;
use super::computer::{Account, ComputerInfo, GetComputer, StartAccount, WatchComputer};
use super::conversation::{
    ChatResumed, ChatWatch, Done, FolderList, Forget, ListFolders, ResumeConversation,
    StartConversation, Visible,
};
use super::crew::{
    AddCrewMember, AnswerCrewAsk, ApproveCrewCommand, CancelCrewWatch, CleanCrewOldWorktrees,
    CrewAgent, CrewAgents, CrewAgentsQuery, CrewBatch, CrewBatchResult, CrewDashboard,
    CrewDashboardQuery, CrewDecisions, CrewDecisionsQuery, CrewDigest, CrewDigestQuery, CrewFlow,
    CrewHandover, CrewInbox, CrewJob, CrewJobs, CrewJobsQuery, CrewMachines, CrewMachinesQuery,
    CrewOldWorktrees, CrewOldWorktreesQuery, CrewReviewComments, CrewReviewCommentsQuery,
    CrewTaskDiff, CrewTaskDiffQuery, CrewWatch, CrewWatches, CrewWatchesQuery, CrewWorktrees,
    CrewWorktreesQuery, DismissCrewAsk, ForkCrewTask, GetCrewFlow, GetCrewHandover, GetCrewInbox,
    HandInCrewTask, OpenCrewGoalAnew, RemoveCrewWorktree, SendBackCrewReview, SetCrewAgentChoice,
    StopCrewJob,
};
use super::crew::{
    AnswerCrewTask, ApplyCrewLineup, BeginCrewImage, CloseCrewTask, CreateCrewProject, CrewChoices,
    CrewChoicesQuery, CrewFolders, CrewFollowing, CrewGoal, CrewGoalPage, CrewGoalsQuery,
    CrewHandbook, CrewHostUsage, CrewImageAdded, CrewLineup, CrewLineups, CrewLineupsQuery,
    CrewMemberImageQuery, CrewMerges, CrewOverview, CrewPause, CrewProject, CrewSent, CrewTask,
    CrewTaskDetail, CrewTaskPage, CrewTaskTextQuery, CrewTasksQuery, CrewTranscript,
    CrewTranscriptQuery, CrewWorker, DeleteCrewProject, DismissCrewLineup, EndCrewRest,
    FinishCrewImage, FollowCrewTask, GetCrewGoal, GetCrewHandbook, GetCrewHostUsage,
    GetCrewOverview, GetCrewTask, GiveCrewFolder, HoldCrewMember, LandCrewGoal, ListCrewFolders,
    MergeCrewTasks, MoveCrewMember, MoveCrewTask, OpenCrewGoal, PauseCrew, RemoveCrewMember,
    ResumeCrew, SendCrewGoal, SendCrewTask, SetCrewHandbook, SetCrewMemberImage, StartCrewGoal,
    StopCrewGoal, StopCrewTask, UnfollowCrewTask, UnwatchCrew, UpdateCrewGoal, UpdateCrewMember,
    UpdateCrewProject, WatchCrew,
};
use super::crew::{
    CrewBoard, CrewBoardQuery, CrewThread, GetCrewThread, PostCrewBoard, SettleCrewThread,
    WakeCrewThread,
};
use super::event::Watching;
use super::granted::Granted;
use super::list::{
    AccountList, ChatDeleted, DeleteChat, GetList, ListPath, ListPathQuery, ListRows,
    ListRowsQuery, MoveProject, PinChat, RenameChat, ResetProjectOrder, StartInProject,
    UnwatchList, WatchList,
};
use super::notification::NotificationPrefs;
use super::options::{AccountOptions, AccountOptionsQuery};
use super::rate::RateClass;
use super::terminal::{
    CloseChatTerminal, OpenChatTerminal, PressTerminalKeys, ResyncChatTerminal, SendToTerminal,
    TerminalOpened,
};
use super::upload::{BeginImage, CancelImage, FinishImage, ImagePart, ImageUpload, PartReceived};
use crate::channel::Body;

const ANYONE: &[PhoneCapability] = &[];
const VIEW: &[PhoneCapability] = &[PhoneCapability::View];
/// What makes 駕駛員 or a member move, or changes a project: 駕駛員 works with full access, so it is
/// what sending a message into a conversation in `bypass` needs.
const COMMAND_CREW: &[PhoneCapability] = SEND_AND_ANSWER_WITH_FULL_ACCESS;
/// Deleting a conversation cannot be undone, and ends it in the account's Linux when the person
/// agrees: as much as the phone may ever do.
const DELETE_CHAT: &[PhoneCapability] = SEND_AND_ANSWER_WITH_FULL_ACCESS;
/// What changes a conversation beyond a message (its settings, a copy of it, a worktree): all
/// four switches (`remote.md`, 第二期契約).
const FULL_ACCESS: &[PhoneCapability] = SEND_AND_ANSWER_WITH_FULL_ACCESS;

const REQUEST: &[RateClass] = &[RateClass::Request];
const UNCOUNTED: &[RateClass] = &[];
const START_CHAT: &[RateClass] = &[RateClass::Request, RateClass::StartChat];
const ADD_IMAGE: &[RateClass] = &[RateClass::Request, RateClass::AddImage];
const START_ACCOUNT: &[RateClass] = &[RateClass::Request, RateClass::StartAccount];
const SEND_MESSAGE: &[RateClass] = &[RateClass::Send];
const SPEAK: &[RateClass] = &[RateClass::Request, RateClass::Send];

/// A request type and the method it is the body of.
pub trait Call: Sized {
    const METHOD: Method;
    type Response;
    fn into_request(self) -> ApiRequest;
    fn from_response(response: ApiResponse) -> Option<Self::Response>;
}

methods! {
    /// The computer's description. Read leniently: it is how two versions first meet.
    GetComputer = "computer.get": GetComputer => ComputerInfo, needs ANYONE, counts REQUEST;
    /// Follow the computer: its name, its accounts and the open conversations' entries.
    WatchComputer = "computer.watch": WatchComputer => Watching, needs VIEW, counts REQUEST;
    /// Start an account's Linux environment; progress follows on the computer's stream. Needs
    /// the switch to start and stop accounts; a message to a stopped account starts it anyway.
    StartAccount = "account.start": StartAccount => Account, needs START_STOP,
        counts START_ACCOUNT;
    /// The folders a new conversation of an account may start in.
    ListFolders = "folder.list": ListFolders => FolderList, needs SEND, counts REQUEST;
    /// Every open conversation, and a page of the recent ones.
    ListChats = "chat.list": ChatListQuery => ChatListPage, needs VIEW, counts REQUEST;
    /// A conversation's events after `after`, or a snapshot, and the stream of what follows.
    OpenChat = "chat.open": OpenChat => ChatWatch, needs VIEW, counts REQUEST;
    CloseChat = "chat.close": CloseChat => Done, needs ANYONE, counts REQUEST;
    /// History: the page of items before a cursor.
    ChatItems = "chat.items": ChatItemsQuery => ChatItemsPage, needs VIEW, counts REQUEST;
    /// More of an item's text than the item holds.
    ItemText = "chat.itemText": ItemTextQuery => ItemTextPage, needs VIEW, counts REQUEST;
    /// A piece of an image's original.
    ChatImage = "chat.image": ChatImageQuery => ChatImageChunk, needs VIEW, counts REQUEST;
    /// One thing asked of a conversation; what it needs depends on its action.
    Command = "chat.command": PhoneCommand => ChatCommandResult, needs ANYONE, counts REQUEST;
    StartChat = "chat.start": StartConversation => ChatStarted, needs SEND, counts START_CHAT;
    /// An image for a message, in parts.
    BeginImage = "image.begin": BeginImage => ImageUpload, needs SEND, counts ADD_IMAGE;
    ImagePart = "image.part": ImagePart => PartReceived, needs SEND, counts UNCOUNTED;
    FinishImage = "image.finish": FinishImage => ChatImageAdded, needs SEND, counts REQUEST;
    CancelImage = "image.cancel": CancelImage => Done, needs ANYONE, counts REQUEST;
    /// The conversation the phone shows, so that the computer does not notify about it.
    SetVisible = "viewer.visible": Visible => Done, needs ANYONE, counts REQUEST;
    SetNotifications = "push.setPrefs": NotificationPrefs => Done, needs ANYONE, counts REQUEST;
    /// This phone asks the computer to forget it.
    Forget = "phone.forget": Forget => Done, needs ANYONE, counts REQUEST;
    /// The models and modes a new conversation of an account may start with.
    AccountOptions = "account.options": AccountOptionsQuery => AccountOptions,
        needs SEND, counts REQUEST;
    /// The person saw how the conversation stands: it is no longer unseen anywhere, and what
    /// went out about its finished turn is taken down.
    MarkSeen = "chat.seen": MarkChatSeen => Done, needs VIEW, counts REQUEST;
    /// Every account at a glance: its usage, how it runs, what runs in it; and the computer.
    AccountsOverview = "accounts.overview": GetOverview => AccountsOverview,
        needs VIEW, counts REQUEST;
    /// Follow the overview, at most one event an account a second.
    WatchAccounts = "accounts.watch": WatchAccounts => Watching, needs VIEW, counts REQUEST;
    UnwatchAccounts = "accounts.unwatch": UnwatchAccounts => Done, needs ANYONE,
        counts REQUEST;
    /// One account, with what its Linux uses, measured for this request only.
    AccountDetail = "account.detail": GetAccountDetail => AccountDetail,
        needs VIEW, counts REQUEST;
    /// Stop an account once the phone confirmed what it ends. Counts with `account.start`.
    StopAccount = "account.stop": StopAccount => AccountStop, needs START_STOP,
        counts START_ACCOUNT;
    /// An account's picture, small, unless the phone already has its version.
    AccountAvatar = "account.avatar": AccountAvatarQuery => AccountAvatar,
        needs VIEW, counts REQUEST;
    /// Take up again a conversation that runs nowhere, with a message; counts with `chat.start`.
    /// What its mode needs the computer checks, once it knows the mode.
    ResumeChat = "chat.resume": ResumeConversation => ChatResumed, needs SEND,
        counts START_CHAT;
    /// All of 協作 at a glance, in pages.
    CrewOverview = "crew.overview": GetCrewOverview => CrewOverview, needs VIEW, counts REQUEST;
    /// Follow the overview.
    WatchCrew = "crew.watch": WatchCrew => Watching, needs VIEW, counts REQUEST;
    UnwatchCrew = "crew.unwatch": UnwatchCrew => Done, needs ANYONE, counts REQUEST;
    CrewGoals = "crew.goals": CrewGoalsQuery => CrewGoalPage, needs VIEW, counts REQUEST;
    CrewGoal = "crew.goal": GetCrewGoal => CrewGoal, needs VIEW, counts REQUEST;
    CrewTasks = "crew.tasks": CrewTasksQuery => CrewTaskPage, needs VIEW, counts REQUEST;
    CrewTaskDetail = "crew.taskDetail": GetCrewTask => CrewTaskDetail, needs VIEW,
        counts REQUEST;
    /// A page of one of a task's long texts.
    CrewTaskText = "crew.taskText": CrewTaskTextQuery => ItemTextPage, needs VIEW,
        counts REQUEST;
    /// What an agent on the computer did and said on a task.
    CrewTranscript = "crew.transcript": CrewTranscriptQuery => CrewTranscript, needs VIEW,
        counts REQUEST;
    /// Follow that transcript.
    FollowCrewTask = "crew.followTask": FollowCrewTask => CrewFollowing, needs VIEW,
        counts REQUEST;
    UnfollowCrewTask = "crew.unfollowTask": UnfollowCrewTask => Done, needs ANYONE,
        counts REQUEST;
    CrewHandbook = "crew.handbook": GetCrewHandbook => CrewHandbook, needs VIEW, counts REQUEST;
    CrewMemberImage = "crew.memberImage": CrewMemberImageQuery => AccountAvatar, needs VIEW,
        counts REQUEST;
    CrewHostUsage = "crew.hostUsage": GetCrewHostUsage => CrewHostUsage, needs VIEW,
        counts REQUEST;
    CrewLineups = "crew.lineups": CrewLineupsQuery => CrewLineups, needs VIEW, counts REQUEST;
    /// The folders a project may have, as `folder.list` for a conversation.
    CrewFolders = "crew.folders": ListCrewFolders => CrewFolders, needs SEND, counts REQUEST;
    /// What a card of one worker may choose, as `account.options` for a conversation.
    CrewChoices = "crew.memberChoices": CrewChoicesQuery => CrewChoices, needs SEND,
        counts REQUEST;
    StopCrewTask = "crew.stopTask": StopCrewTask => CrewTask, needs SEND, counts REQUEST;
    StopCrewGoal = "crew.stopGoal": StopCrewGoal => CrewGoal, needs SEND, counts REQUEST;
    PauseCrew = "crew.pauseAll": PauseCrew => CrewPause, needs SEND, counts REQUEST;
    /// Holding a member; letting it go on needs more.
    HoldCrewMember = "crew.holdMember": HoldCrewMember => CrewProject, needs SEND,
        counts REQUEST;
    ResumeCrew = "crew.resumeAll": ResumeCrew => CrewPause, needs COMMAND_CREW, counts REQUEST;
    StartCrewGoal = "crew.startGoal": StartCrewGoal => CrewGoal, needs COMMAND_CREW,
        counts START_CHAT;
    OpenCrewGoal = "crew.openGoal": OpenCrewGoal => CrewGoal, needs COMMAND_CREW,
        counts REQUEST;
    SendCrewGoal = "crew.sendGoal": SendCrewGoal => CrewGoal, needs COMMAND_CREW, counts SPEAK;
    UpdateCrewGoal = "crew.updateGoal": UpdateCrewGoal => CrewGoal, needs COMMAND_CREW,
        counts REQUEST;
    LandCrewGoal = "crew.landGoal": LandCrewGoal => CrewGoal, needs COMMAND_CREW,
        counts REQUEST;
    SendCrewTask = "crew.send": SendCrewTask => CrewSent, needs COMMAND_CREW, counts SPEAK;
    AnswerCrewTask = "crew.answer": AnswerCrewTask => CrewTask, needs COMMAND_CREW,
        counts SPEAK;
    MoveCrewTask = "crew.moveTask": MoveCrewTask => CrewTask, needs COMMAND_CREW,
        counts REQUEST;
    MergeCrewTasks = "crew.mergeTasks": MergeCrewTasks => CrewMerges, needs COMMAND_CREW,
        counts REQUEST;
    CloseCrewTask = "crew.closeTask": CloseCrewTask => CrewTask, needs COMMAND_CREW,
        counts REQUEST;
    CreateCrewProject = "crew.createProject": CreateCrewProject => CrewProject,
        needs COMMAND_CREW, counts REQUEST;
    UpdateCrewProject = "crew.updateProject": UpdateCrewProject => CrewProject,
        needs COMMAND_CREW, counts REQUEST;
    DeleteCrewProject = "crew.deleteProject": DeleteCrewProject => Done, needs COMMAND_CREW,
        counts REQUEST;
    AddCrewMember = "crew.addMember": AddCrewMember => CrewProject, needs COMMAND_CREW,
        counts REQUEST;
    UpdateCrewMember = "crew.updateMember": UpdateCrewMember => CrewProject, needs COMMAND_CREW,
        counts REQUEST;
    RemoveCrewMember = "crew.removeMember": RemoveCrewMember => CrewProject, needs COMMAND_CREW,
        counts REQUEST;
    MoveCrewMember = "crew.moveMember": MoveCrewMember => CrewProject, needs COMMAND_CREW,
        counts REQUEST;
    SetCrewMemberImage = "crew.setMemberImage": SetCrewMemberImage => CrewProject,
        needs COMMAND_CREW, counts REQUEST;
    SetCrewHandbook = "crew.setHandbook": SetCrewHandbook => CrewHandbook, needs COMMAND_CREW,
        counts REQUEST;
    GiveCrewFolder = "crew.giveFolder": GiveCrewFolder => Done, needs COMMAND_CREW,
        counts REQUEST;
    EndCrewRest = "crew.endRest": EndCrewRest => CrewWorker, needs COMMAND_CREW, counts REQUEST;
    ApplyCrewLineup = "crew.applyLineup": ApplyCrewLineup => CrewLineup, needs COMMAND_CREW,
        counts REQUEST;
    DismissCrewLineup = "crew.dismissLineup": DismissCrewLineup => CrewLineup,
        needs COMMAND_CREW, counts REQUEST;
    /// An image for 協作; its parts go up as any upload's.
    BeginCrewImage = "crew.beginImage": BeginCrewImage => ImageUpload, needs COMMAND_CREW,
        counts ADD_IMAGE;
    FinishCrewImage = "crew.finishImage": FinishCrewImage => CrewImageAdded,
        needs COMMAND_CREW, counts REQUEST;
    /// An account's list as the computer's sidebar shows it, in pages.
    GetList = "list.get": GetList => AccountList, needs VIEW, counts REQUEST;
    /// More top-level conversations of one project.
    ListRows = "list.rows": ListRowsQuery => ListRows, needs VIEW, counts REQUEST;
    /// Follow one account's list.
    WatchList = "list.watch": WatchList => Watching, needs VIEW, counts REQUEST;
    UnwatchList = "list.unwatch": UnwatchList => Done, needs ANYONE, counts REQUEST;
    /// A project's or a conversation's folder, to copy.
    ListPath = "list.path": ListPathQuery => ListPath, needs VIEW, counts REQUEST;
    RenameChat = "list.rename": RenameChat => Done, needs SEND, counts REQUEST;
    PinChat = "list.pin": PinChat => Done, needs SEND, counts REQUEST;
    MoveProject = "list.moveProject": MoveProject => Done, needs SEND, counts REQUEST;
    ResetProjectOrder = "list.resetOrder": ResetProjectOrder => Done, needs SEND,
        counts REQUEST;
    DeleteChat = "list.delete": DeleteChat => ChatDeleted, needs DELETE_CHAT, counts REQUEST;
    /// A new conversation in a project, as `chat.start` in a folder; counts with it.
    StartInProject = "list.start": StartInProject => ChatStarted, needs SEND,
        counts START_CHAT;
    /// A tool call whole, a page at a time; for a session given `fullItems`.
    ToolDetail = "chat.toolDetail": ToolDetailQuery => ToolDetailPage, needs VIEW,
        counts REQUEST;
    /// What the computer's app shows beside a conversation, whole.
    ChatPanel = "chat.panel": GetChatPanel => ChatPanel, needs VIEW, counts REQUEST;
    /// Follow one conversation's panel.
    WatchPanel = "chat.watchPanel": WatchChatPanel => Watching, needs VIEW, counts REQUEST;
    UnwatchPanel = "chat.unwatchPanel": UnwatchChatPanel => Done, needs ANYONE, counts REQUEST;
    /// Have the conversation say one part of its panel again.
    RefreshPanel = "chat.panelRefresh": RefreshChatPanel => Done, needs VIEW, counts REQUEST;
    /// Fast mode, the output style, Ultracode, the sign-in, an MCP server.
    ChatSetting = "chat.setting": ChangeChatSetting => Done, needs FULL_ACCESS, counts SPEAK;
    StopChatTask = "chat.stopTask": StopChatTask => Done, needs SEND, counts SPEAK;
    /// A background task's whole output; for a session given `fullItems`.
    TaskOutput = "chat.taskOutput": TaskOutputQuery => TaskOutputPage, needs VIEW,
        counts REQUEST;
    /// Files to mention with `@`.
    ChatFiles = "chat.files": ChatFilesQuery => ChatFiles, needs SEND, counts REQUEST;
    /// A new conversation from a copy of this one; counts with `chat.start`.
    BranchChat = "chat.branch": BranchChat => ChatBranched, needs FULL_ACCESS,
        counts START_CHAT;
    /// Ends a conversation the computer runs for phones.
    EndChat = "chat.end": EndChat => Done, needs SEND, counts SPEAK;
    ListWorktrees = "worktree.list": ListWorktrees => WorktreeList, needs VIEW, counts REQUEST;
    WorktreeStatus = "worktree.status": WorktreeStatusQuery => WorktreeStatus, needs VIEW,
        counts REQUEST;
    RemoveWorktree = "worktree.remove": RemoveWorktree => WorktreeRemoval, needs FULL_ACCESS,
        counts SPEAK;
    /// What of a project waits for the person, oldest first.
    CrewInbox = "crew.inbox": GetCrewInbox => CrewInbox, needs VIEW, counts REQUEST;
    /// Answer a question 駕駛員 asked the person, or let it go.
    AnswerCrewAsk = "crew.answerAsk": AnswerCrewAsk => CrewGoal, needs COMMAND_CREW,
        counts SPEAK;
    DismissCrewAsk = "crew.dismissAsk": DismissCrewAsk => CrewGoal, needs COMMAND_CREW,
        counts REQUEST;
    /// A review's comments, a page at a time.
    CrewReviewComments = "crew.reviewComments": CrewReviewCommentsQuery => CrewReviewComments,
        needs VIEW, counts REQUEST;
    SendBackCrewReview = "crew.sendBack": SendBackCrewReview => CrewTask, needs COMMAND_CREW,
        counts SPEAK;
    /// Another version of a task; counts with `chat.start`.
    ForkCrewTask = "crew.forkTask": ForkCrewTask => CrewTask, needs COMMAND_CREW,
        counts START_CHAT;
    /// One action on several tasks, each checked on its own; what it needs depends on the
    /// action.
    CrewBatch = "crew.batch": CrewBatch => CrewBatchResult, needs SEND, counts REQUEST;
    /// One day of a project on one page.
    CrewDigest = "crew.digest": CrewDigestQuery => CrewDigest, needs VIEW, counts REQUEST;
    /// Withdraw, let go of or mark a hand-in.
    HandInCrewTask = "crew.handIn": HandInCrewTask => CrewTask, needs COMMAND_CREW,
        counts REQUEST;
    CrewWatches = "crew.watches": CrewWatchesQuery => CrewWatches, needs VIEW, counts REQUEST;
    CancelCrewWatch = "crew.cancelWatch": CancelCrewWatch => CrewWatch, needs COMMAND_CREW,
        counts REQUEST;
    CrewJobs = "crew.jobs": CrewJobsQuery => CrewJobs, needs VIEW, counts REQUEST;
    StopCrewJob = "crew.stopJob": StopCrewJob => CrewJob, needs SEND, counts REQUEST;
    CrewMachines = "crew.machines": CrewMachinesQuery => CrewMachines, needs VIEW,
        counts REQUEST;
    /// 駕駛員 starts a new conversation from a brief; counts with `chat.start`.
    OpenCrewGoalAnew = "crew.openGoalAnew": OpenCrewGoalAnew => CrewGoal, needs COMMAND_CREW,
        counts START_CHAT;
    /// What a task changed in one file, a page at a time, or the files it changed.
    CrewTaskDiff = "crew.taskDiff": CrewTaskDiffQuery => CrewTaskDiff, needs VIEW,
        counts REQUEST;
    /// Decide on a command a member asked to run.
    ApproveCrewCommand = "crew.approve": ApproveCrewCommand => CrewTask, needs COMMAND_CREW,
        counts SPEAK;
    CrewWorktrees = "crew.worktrees": CrewWorktreesQuery => CrewWorktrees, needs VIEW,
        counts REQUEST;
    RemoveCrewWorktree = "crew.removeWorktree": RemoveCrewWorktree => CrewWorktrees,
        needs COMMAND_CREW, counts REQUEST;
    CrewAgents = "crew.agents": CrewAgentsQuery => CrewAgents, needs VIEW, counts REQUEST;
    SetCrewAgentChoice = "crew.setAgentChoice": SetCrewAgentChoice => CrewAgent,
        needs COMMAND_CREW, counts REQUEST;
    CrewOldWorktrees = "crew.oldWorktrees": CrewOldWorktreesQuery => CrewOldWorktrees,
        needs VIEW, counts REQUEST;
    CleanCrewOldWorktrees = "crew.cleanOldWorktrees": CleanCrewOldWorktrees => CrewOldWorktrees,
        needs COMMAND_CREW, counts REQUEST;
    /// A conversation's terminal, and the stream of its screen and output.
    OpenChatTerminal = "chatTerminal.open": OpenChatTerminal => TerminalOpened,
        needs CHAT_TERMINAL, counts REQUEST;
    CloseChatTerminal = "chatTerminal.close": CloseChatTerminal => Done, needs ANYONE,
        counts UNCOUNTED;
    /// Keys by name; each counts as a key besides.
    PressTerminalKeys = "chatTerminal.keys": PressTerminalKeys => Done, needs CHAT_TERMINAL,
        counts REQUEST;
    /// Text pasted whole; counts as a message sent.
    SendToTerminal = "chatTerminal.send": SendToTerminal => Done, needs CHAT_TERMINAL,
        counts SPEAK;
    /// A fresh screen, after a gap.
    ResyncChatTerminal = "chatTerminal.resync": ResyncChatTerminal => Watching,
        needs CHAT_TERMINAL, counts REQUEST;
    /// A goal's handover page; `crew3`.
    CrewHandover = "crew.handover": GetCrewHandover => CrewHandover, needs VIEW,
        counts REQUEST;
    /// How a goal's work flows into the work branch; `crew3`.
    CrewFlow = "crew.flow": GetCrewFlow => CrewFlow, needs VIEW, counts REQUEST;
    /// A project's dashboard; having its command run sooner needs more. `crew3`.
    CrewDashboard = "crew.dashboard": CrewDashboardQuery => CrewDashboard, needs VIEW,
        counts REQUEST;
    /// What the person decided of a project's, in pages; `crew3`.
    CrewDecisions = "crew.decisions": CrewDecisionsQuery => CrewDecisions, needs VIEW,
        counts REQUEST;
    /// A page of a goal's board; `crew4`.
    CrewBoard = "crew.board": CrewBoardQuery => CrewBoard, needs VIEW, counts REQUEST;
    /// A thread whole; what was on its way to the person in it is read. `crew4`.
    CrewThread = "crew.thread": GetCrewThread => CrewThread, needs VIEW, counts REQUEST;
    /// The person posts on a goal's board; `crew4`.
    PostCrewBoard = "crew.boardPost": PostCrewBoard => CrewThread, needs COMMAND_CREW,
        counts SPEAK;
    /// Decide, close, reopen or pass up a thread; `crew4`.
    SettleCrewThread = "crew.boardSettle": SettleCrewThread => CrewThread, needs COMMAND_CREW,
        counts SPEAK;
    /// Wake the task a thread waits on to answer it; `crew4`.
    WakeCrewThread = "crew.boardWake": WakeCrewThread => CrewThread, needs COMMAND_CREW,
        counts SPEAK;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_method_has_one_name_that_leads_back_to_it() {
        for method in Method::ALL {
            assert_eq!(Method::from_name(method.name()), Some(*method));
        }
        let mut names: Vec<&str> = Method::ALL.iter().map(|method| method.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), Method::ALL.len());
        assert_eq!(Method::from_name("terminal.attach"), None);
    }

    #[test]
    fn names_fit_the_channels_method_field() {
        for method in Method::ALL {
            let name = method.name();
            assert!(name.len() <= crate::MAX_METHOD_LEN);
            assert!(name.bytes().all(|byte| byte.is_ascii_graphic()));
        }
    }
}
