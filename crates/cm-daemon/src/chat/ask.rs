//! `chat.ask` (desktop only): one question for a live conversation's bridge, as the desktop's
//! history, worktree, mention and MCP code asked their own bridge in stage 1. The answer is the
//! bridge's lines for it, as the wire checked them, until the one that ends it. At most four
//! questions of a conversation wait at once; one waits at most 30 seconds (removing a worktree
//! 180), its answer at most 12 MiB.

use cm_chat::wire::{
    BridgeCommand, BridgeEvent, BridgeMessage, CopyMode, HistoryMessage, WorktreeMessage,
};
use cm_model::Provider;
use cm_proto::chat::ChatRef;
use cm_proto::chat::limits::encoded_len;
use cm_proto::chat_desktop::{AskChat, ChatAskAnswer, ChatQuestion, CopySessionMode};
use cm_proto::{ApiError, ErrorCode, MAX_ASK_ANSWER_BYTES};
use serde_json::json;

use tokio::sync::Semaphore;

use super::handlers::check;
use super::runners::{AskRefused, Runner};
use super::service::ChatService;
use super::viewers::Viewer;

impl ChatService {
    pub(crate) async fn ask(
        &self,
        viewer: &Viewer,
        ask: AskChat,
    ) -> Result<ChatAskAnswer, ApiError> {
        if !viewer.is_desktop() {
            return Err(super::unsupported());
        }
        check(ask.validate())?;
        if let ChatQuestion::ReadSubagent { item } = &ask.question {
            return self.subagent(&ask.chat, item).await;
        }
        let live = self.live(&ask.chat)?;
        // An account's list of its conversations leaves the teams' out, as `chat.list` does.
        let hidden = self.hidden.all();
        let own = ask.chat.session.as_str();
        let hides = |session: &str| session != own && hidden.contains(session);
        // What the daemon knows more of than the bridge.
        let list = match &ask.question {
            ChatQuestion::ListSessions {} => match live.host.provider {
                Provider::Claude => None,
                Provider::Codex => Some(self.codex_sessions(&live).await?),
            },
            ChatQuestion::ListWorktrees { .. } => {
                Some(self.ask_live(&live, ask.question.clone()).await?)
            }
            _ => None,
        };
        let Some(list) = list else {
            return put(&live.asks, live.runner.as_ref(), ask.question, &hides).await;
        };
        let list =
            serde_json::to_value(without_hidden(list, &hides)).map_err(crate::errors::api)?;
        Ok(ChatAskAnswer {
            replies: vec![list],
        })
    }

    /// What the subagent did that item `item` started: read as the past is, so that nobody has
    /// to have the conversation open.
    async fn subagent(&self, chat: &ChatRef, item: &str) -> Result<ChatAskAnswer, ApiError> {
        let chat = self.resolve(chat);
        let found = self.find(&chat);
        let task = match self.whose(&chat, &found).await {
            Provider::Codex => self.codex_subagent(&chat, item).await?,
            // Claude Code's are in its record, which has no tasks.
            Provider::Claude => return Err(super::unsupported()),
        };
        Ok(ChatAskAnswer {
            replies: vec![json!({ "type": "subagent", "task": task })],
        })
    }
}

/// `question` for `runner`'s bridge, while one of the conversation's `asks` is free: every wait
/// within the question's own timeout. A list of conversations leaves out those `hides` names.
pub(super) async fn put(
    asks: &Semaphore,
    runner: &dyn Runner,
    question: ChatQuestion,
    hides: &(dyn Fn(&str) -> bool + Sync),
) -> Result<ChatAskAnswer, ApiError> {
    let mut replies = Vec::new();
    let mut bytes = 0;
    put_each(asks, runner, question, |line| {
        let line = without_hidden(line, hides);
        let reply = serde_json::to_value(&line).map_err(crate::errors::api)?;
        bytes += encoded_len(&reply).unwrap_or(MAX_ASK_ANSWER_BYTES);
        if bytes > MAX_ASK_ANSWER_BYTES {
            return Err(ApiError::invalid_request("the answer is too large"));
        }
        replies.push(reply);
        Ok(())
    })
    .await?;
    Ok(ChatAskAnswer { replies })
}

/// `question` for `runner`'s bridge as [`put`] asks it, each line of the answer handed to `take`
/// as the wire read it, the one that ends it last; an error from `take` ends the wait.
pub(super) async fn put_each(
    asks: &Semaphore,
    runner: &dyn Runner,
    question: ChatQuestion,
    mut take: impl FnMut(BridgeMessage) -> Result<(), ApiError>,
) -> Result<(), ApiError> {
    let deadline = tokio::time::Instant::now() + question.timeout();
    let _turn = tokio::time::timeout_at(deadline, asks.acquire())
        .await
        .map_err(|_| busy("too many questions wait for the bridge"))?
        .map_err(|_| busy("the conversation has ended"))?;
    if matches!(question, ChatQuestion::NotesMember { .. }) {
        runner.ask(command_of(question)).await.map_err(asked)?;
        return Ok(());
    }
    let kind = question.clone();
    let mut answers = runner.ask(command_of(question)).await.map_err(asked)?;
    loop {
        let line = tokio::time::timeout_at(deadline, answers.recv())
            .await
            .map_err(|_| busy("the bridge did not answer in time"))?
            .ok_or_else(|| busy("the bridge went away"))?;
        let is_last = ends(&kind, &line);
        take(line)?;
        if is_last {
            return Ok(());
        }
    }
}

/// A list of the account's conversations without the ones `hides` names.
fn without_hidden(line: BridgeMessage, hides: &dyn Fn(&str) -> bool) -> BridgeMessage {
    match line {
        BridgeMessage::History(HistoryMessage::HistoryList {
            request_id,
            mut sessions,
            is_partial,
        }) => {
            sessions.retain(|session| !hides(&session.id));
            BridgeMessage::History(HistoryMessage::HistoryList {
                request_id,
                sessions,
                is_partial,
            })
        }
        line => line,
    }
}

fn busy(message: &str) -> ApiError {
    ApiError::new(ErrorCode::Busy, message.to_owned())
}

fn asked(refusal: AskRefused) -> ApiError {
    match refusal {
        AskRefused::NotRunning => {
            busy("the conversation's bridge is not running").with_param("reason", "notReady")
        }
        AskRefused::Busy => busy("too many questions wait for the bridge"),
        AskRefused::Unsupported => super::unsupported(),
        AskRefused::Gone(_) => super::service::ended(),
    }
}

/// The bridge command a question is, under the request id the runner gives it.
fn command_of(question: ChatQuestion) -> super::runners::Question {
    Box::new(move |request_id| command(question, request_id))
}

pub(super) fn command(question: ChatQuestion, request_id: String) -> BridgeCommand {
    match question {
        ChatQuestion::ListFiles { query, root, limit } => BridgeCommand::ListFiles {
            request_id,
            query,
            root,
            limit,
        },
        ChatQuestion::NotesFolder { group } => BridgeCommand::NotesFolder { request_id, group },
        ChatQuestion::NotesMember { group, session } => {
            BridgeCommand::NotesMember { group, session }
        }
        ChatQuestion::ReadMcp {} => BridgeCommand::ReadMcp,
        ChatQuestion::ListSessions {} => BridgeCommand::ListSessions { request_id },
        ChatQuestion::ReadSession { id } => BridgeCommand::ReadSession { request_id, id },
        ChatQuestion::ReadTitle { id } => BridgeCommand::ReadTitle { request_id, id },
        ChatQuestion::ReadImage {
            id,
            reference,
            index,
        } => BridgeCommand::ReadImage {
            request_id,
            id,
            reference,
            index,
        },
        ChatQuestion::ReadTaskOutput { task } => BridgeCommand::ReadTaskOutput { task },
        // Never put to a bridge (`ChatService::ask`).
        ChatQuestion::ReadSubagent { item } => BridgeCommand::ReadTaskOutput { task: item },
        ChatQuestion::CopySession { id, at, mode } => BridgeCommand::CopySession {
            request_id,
            id,
            at,
            mode: match mode {
                CopySessionMode::Before => CopyMode::Before,
                CopySessionMode::All => CopyMode::All,
            },
        },
        ChatQuestion::RepoInfo {} => BridgeCommand::RepoInfo { request_id },
        ChatQuestion::ListWorktrees { detail } => {
            BridgeCommand::ListWorktrees { request_id, detail }
        }
        ChatQuestion::WorktreeStatus { path, detail } => BridgeCommand::WorktreeStatus {
            request_id,
            path,
            detail,
        },
        ChatQuestion::WorktreeRemove { path, force, wait } => BridgeCommand::WorktreeRemove {
            request_id,
            path,
            force,
            wait,
        },
        ChatQuestion::WorktreeIgnore {} => BridgeCommand::WorktreeIgnore { request_id },
        ChatQuestion::WorktreeRelease { path, wait } => BridgeCommand::WorktreeRelease {
            request_id,
            path,
            wait,
        },
    }
}

/// Whether `line` is the last the bridge says to `question`.
pub(super) fn ends(question: &ChatQuestion, line: &BridgeMessage) -> bool {
    use HistoryMessage as H;
    use WorktreeMessage as W;
    match (question, line) {
        (_, BridgeMessage::History(H::HistoryFailed { .. })) => true,
        (_, BridgeMessage::Worktree(W::WorktreeFailed { .. })) => true,
        (ChatQuestion::ListFiles { .. }, BridgeMessage::Files { .. })
        | (ChatQuestion::ListFiles { .. }, BridgeMessage::FilesFailed { .. })
        | (ChatQuestion::NotesFolder { .. }, BridgeMessage::NotesFolder { .. })
        | (ChatQuestion::NotesFolder { .. }, BridgeMessage::NotesFailed { .. }) => true,
        (ChatQuestion::ReadMcp {}, BridgeMessage::Event { event }) => {
            matches!(event, BridgeEvent::Mcp { .. })
        }
        (ChatQuestion::ReadTaskOutput { .. }, BridgeMessage::Event { event }) => {
            matches!(event, BridgeEvent::TaskOutput { .. })
        }
        (ChatQuestion::ListSessions {}, BridgeMessage::History(H::HistoryList { .. }))
        | (ChatQuestion::ReadSession { .. }, BridgeMessage::History(H::HistoryEnd { .. }))
        | (ChatQuestion::ReadTitle { .. }, BridgeMessage::History(H::SessionTitle { .. }))
        | (ChatQuestion::ReadImage { .. }, BridgeMessage::History(H::HistoryImageEnd { .. }))
        | (ChatQuestion::CopySession { .. }, BridgeMessage::History(H::SessionCopied { .. })) => {
            true
        }
        (ChatQuestion::RepoInfo {}, BridgeMessage::Worktree(W::RepoInfo { .. }))
        | (ChatQuestion::ListWorktrees { .. }, BridgeMessage::Worktree(W::WorktreeList { .. }))
        | (
            ChatQuestion::WorktreeStatus { .. },
            BridgeMessage::Worktree(W::WorktreeStatus { .. }),
        )
        | (
            ChatQuestion::WorktreeRemove { .. },
            BridgeMessage::Worktree(W::WorktreeRemoved { .. }),
        )
        | (ChatQuestion::WorktreeIgnore {}, BridgeMessage::Worktree(W::WorktreeIgnored { .. }))
        | (
            ChatQuestion::WorktreeRelease { .. },
            BridgeMessage::Worktree(W::WorktreeReleased { .. }),
        ) => true,
        _ => false,
    }
}

#[cfg(test)]
#[path = "ask_tests.rs"]
mod tests;
