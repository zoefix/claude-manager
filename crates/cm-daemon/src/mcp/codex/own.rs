//! The servers a conversation with Codex has for itself: the crew's, and the one for its
//! sub-sessions. Its settings name the crew's without the run they are for, since the server may
//! keep those settings over several runs: the token the program shows says which conversation it
//! is, and that is in one run at a time. One of a person's is in none, and has the other.

use std::sync::{Arc, Weak};

use cm_model::InstanceId;

use super::{ConversationToken, Conversations};
use crate::chat::runners::OwnServer;
use crate::mcp::{McpHost, Target};

/// The `task` server of the conversation's own run.
pub(super) const TASK: &str = "builtin:own/task";
/// The `crew` server of the conversation's own goal.
pub(super) const LEAD: &str = "builtin:own/crew";

/// The tools for the sub-sessions of a person's conversation.
pub(super) const SESSIONS: &str = "builtin:own/cm";

const CLOSED: &str = "these tools are not open to this conversation";

/// The run a conversation with Codex is in, whenever that is asked.
#[derive(Debug, Clone)]
pub(crate) struct OwnRun {
    conversations: Arc<Conversations>,
    account: InstanceId,
    token: ConversationToken,
}

impl OwnRun {
    pub(crate) fn new(
        conversations: Arc<Conversations>,
        account: InstanceId,
        token: ConversationToken,
    ) -> Self {
        Self {
            conversations,
            account,
            token,
        }
    }

    pub(crate) fn account(&self) -> InstanceId {
        self.account
    }

    /// None once a person has the conversation.
    pub(crate) fn now(&self) -> Option<OwnServer> {
        self.conversations.own(self.account, &self.token)
    }

    /// What the conversation goes by, its newest name first.
    pub(crate) fn sessions(&self) -> Vec<String> {
        let mut sessions = self.conversations.sessions(self.account, &self.token);
        sessions.reverse();
        sessions
    }
}

impl McpHost {
    /// [`McpHost::target`] for a connection of `conversation`'s, a conversation with Codex.
    pub(in crate::mcp) async fn target_of(
        &self,
        instance: InstanceId,
        conversation: Option<&ConversationToken>,
        server: &str,
        cwd: Option<&str>,
    ) -> Result<Target, String> {
        let is_lead = match server {
            TASK => false,
            LEAD => true,
            SESSIONS => return self.sessions_target(instance, conversation),
            _ => return self.target(instance, server, cwd).await,
        };
        let token = conversation.ok_or(CLOSED)?.clone();
        let run = OwnRun::new(Arc::clone(&self.conversations), instance, token);
        let is_open = match run.now() {
            Some(OwnServer::Lead(_)) => is_lead,
            Some(OwnServer::Member(_)) => !is_lead,
            None => false,
        };
        if !is_open {
            return Err(CLOSED.to_owned());
        }
        let crew = self.crew.get().ok_or("the crew is unavailable")?;
        Ok(Target::CrewOwn {
            crew: Arc::clone(crew),
            run,
            is_lead,
        })
    }

    fn sessions_target(
        &self,
        instance: InstanceId,
        conversation: Option<&ConversationToken>,
    ) -> Result<Target, String> {
        let token = conversation.ok_or(CLOSED)?.clone();
        let run = OwnRun::new(Arc::clone(&self.conversations), instance, token);
        if run.now().is_some() {
            return Err(CLOSED.to_owned());
        }
        let chats = self.chats.get().ok_or("sub-sessions are unavailable")?;
        Ok(Target::Sessions {
            chats: Weak::clone(chats),
            run,
        })
    }
}
