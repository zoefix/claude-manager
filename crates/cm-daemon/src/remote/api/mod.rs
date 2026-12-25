//! The remote methods (remote.md, 遠端方法): what a paired phone may ask of this computer's
//! conversations, served over its session. The chat service ([`Chats`]) and the computer's
//! accounts and folders ([`Machine`]) do the work; this layer checks again what only the
//! computer can check, records every action and never lets a path, a command or terminal
//! bytes in from a phone.

mod accounts;
mod acts;
mod avatar;
mod branch;
mod chat_service;
mod chats;
mod command;
pub(crate) mod crew;
mod deferred;
mod detail;
mod errors;
mod events;
pub(crate) mod gate;
mod given;
mod kept;
mod list;
pub(crate) mod machine;
mod model_names;
#[cfg(test)]
mod no_chats;
mod not_running;
mod notes;
pub(crate) mod options;
mod panel;
mod reads;
pub(crate) mod resumable;
pub(crate) mod served;
mod session;
pub(crate) mod shown;
mod slash;
pub(crate) mod terminal;
pub(crate) mod text;
mod watch_feed;
pub(crate) mod whose;
mod work;
mod worktrees;

use std::sync::Arc;

pub(crate) use chat_service::ServiceChats;
#[cfg(test)]
pub(crate) use chats::DesktopFeed;
#[cfg(test)]
pub(crate) use chats::{
    BranchWay, Branched, BranchedDraft, BridgeMessage, CARD_CHANGED, ChatPush, ChatQuestion,
    Checked, MODE_CHANGED, ModeFor, PhoneBranch, PhoneViewer, QueuedWhole, WaitingCard,
    WorktreeLaunch,
};
pub(crate) use chats::{ChatChange, ChatFeed, ChatState, Chats};
pub(crate) use machine::Machine;
#[cfg(test)]
pub(crate) use machine::OfferedFolder;
#[cfg(test)]
pub(crate) use no_chats::NoChats;
pub(crate) use notes::{Notes, Notified};

use super::secrets::PhoneId;
use super::service::{PhoneServices, PhoneSession, SessionContext, Wake};

/// What every session of every phone shares.
pub(crate) struct Shared {
    pub(crate) chats: Arc<dyn Chats>,
    pub(crate) machine: Arc<dyn Machine>,
    pub(crate) notes: Arc<Notes>,
    /// The accounts' overview.
    pub(crate) accounts: Arc<dyn crate::remote::accounts::Accounts>,
    /// 協作.
    pub(crate) crews: Arc<dyn crate::remote::crew::Crews>,
    /// The accounts' lists as phones read them.
    pub(crate) lists: Arc<crate::remote::list::feed::ListFeeds>,
    /// The first answers to keyed requests, across a phone's sessions.
    pub(crate) answers: Answers,
    /// How many terminals phones have open, and for how long one lasts.
    pub(crate) terminals: Arc<terminal::Room>,
}

impl Shared {
    /// The language `phone` said it uses, for the words the computer puts in a title.
    pub(crate) fn language(&self, phone: PhoneId) -> crate::remote::list::words::Language {
        let language = self.notes.prefs(phone).map(|prefs| prefs.language);
        crate::remote::list::words::Language::of(language.as_deref())
    }
}

/// A phone's keys of the requests whose first answer a resend gets back.
#[derive(Default)]
pub(crate) struct Answers {
    /// `chat.resume`, by phone, session and key.
    resumed: kept::KeptAnswers<(PhoneId, String, String), cm_remote::api::ChatResumed>,
    /// `account.stop`, by phone, account and key.
    stopped: kept::KeptAnswers<
        (PhoneId, cm_chat_proto::InstanceId, String),
        cm_remote::api::AccountStop,
    >,
    /// What a phone had 協作 make or say, by phone, method and key.
    crew: kept::KeptAnswers<(PhoneId, cm_remote::api::Method, String), cm_remote::api::ApiResponse>,
    /// `chat.branch`, by phone, session and key.
    branched: kept::KeptAnswers<(PhoneId, String, String), cm_remote::api::ChatBranched>,
    /// `worktree.remove`, by phone, account and key.
    removed: kept::KeptAnswers<
        (PhoneId, cm_chat_proto::InstanceId, String),
        cm_remote::api::WorktreeRemoval,
    >,
    /// `chatTerminal.send`, by phone and key.
    terminal_sent: kept::KeptAnswers<(PhoneId, String), ()>,
}

/// Opens the remote methods for each established session.
pub(crate) struct PhoneApi {
    shared: Arc<Shared>,
}

impl PhoneApi {
    pub(crate) fn new(shared: Arc<Shared>) -> Self {
        Self { shared }
    }
}

impl PhoneServices for PhoneApi {
    fn open(&mut self, context: &SessionContext, wake: Wake) -> Box<dyn PhoneSession> {
        Box::new(session::Session::new(
            Arc::clone(&self.shared),
            context,
            wake,
        ))
    }
}
