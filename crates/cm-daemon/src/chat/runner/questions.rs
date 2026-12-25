//! Questions the service puts to the bridge (`chat.ask`): each under a request id of the
//! runner's, its answers sent back by that id until the service stops listening. Two kinds the
//! plugin answers with an event that names no request (`read_mcp` with `mcp`, `read_task_output`
//! with that task's `task_output`): each such event goes to every question of its kind that
//! waits. `notes_member` is not answered at all.

use std::collections::HashMap;

use cm_chat::wire::{BridgeCommand, BridgeEvent, BridgeMessage, HistoryMessage, WorktreeMessage};
use tokio::sync::mpsc;

/// Questions waiting at once; the service allows fewer.
pub(crate) const MAX_OPEN: usize = 16;

/// What answers a question that names no request.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Unnamed {
    Mcp,
    TaskOutput(String),
}

impl Unnamed {
    fn of_command(command: &BridgeCommand) -> Option<Self> {
        match command {
            BridgeCommand::ReadMcp => Some(Self::Mcp),
            BridgeCommand::ReadTaskOutput { task } => Some(Self::TaskOutput(task.clone())),
            _ => None,
        }
    }

    fn answered_by(&self, message: &BridgeMessage) -> bool {
        match (self, message) {
            (Self::Mcp, BridgeMessage::Event { event }) => {
                matches!(event, BridgeEvent::Mcp { .. })
            }
            (Self::TaskOutput(asked), BridgeMessage::Event { event }) => {
                matches!(event, BridgeEvent::TaskOutput { task, .. } if task == asked)
            }
            _ => false,
        }
    }
}

#[derive(Default)]
pub(crate) struct Questions {
    open: HashMap<String, mpsc::UnboundedSender<BridgeMessage>>,
    /// Questions answered by an event, by the request id each was listened under.
    unnamed: Vec<(String, Unnamed)>,
}

impl Questions {
    pub(crate) fn is_full(&mut self) -> bool {
        self.open.retain(|_, answers| !answers.is_closed());
        let open = &self.open;
        self.unnamed.retain(|(id, _)| open.contains_key(id));
        self.open.len() >= MAX_OPEN
    }

    /// Listens for the answers to `command`, sent under request id `id`.
    pub(crate) fn listen(
        &mut self,
        id: String,
        command: &BridgeCommand,
    ) -> mpsc::UnboundedReceiver<BridgeMessage> {
        let (answers, receiver) = mpsc::unbounded_channel();
        if let Some(unnamed) = Unnamed::of_command(command) {
            self.unnamed.push((id.clone(), unnamed));
        }
        self.open.insert(id, answers);
        receiver
    }

    /// Hands a line on to the questions it answers; true when it was one's.
    pub(crate) fn route(&mut self, message: &BridgeMessage) -> bool {
        let Some(id) = request_id(message) else {
            return self.route_unnamed(message);
        };
        let Some(answers) = self.open.get(id) else {
            return false;
        };
        if answers.send(message.clone()).is_err() {
            self.open.remove(id);
        }
        true
    }

    /// An event that answers questions naming no request: it ends each of them.
    fn route_unnamed(&mut self, message: &BridgeMessage) -> bool {
        let (answered, waiting): (Vec<_>, Vec<_>) = std::mem::take(&mut self.unnamed)
            .into_iter()
            .partition(|(_, unnamed)| unnamed.answered_by(message));
        self.unnamed = waiting;
        for (id, _) in &answered {
            if let Some(answers) = self.open.remove(id) {
                let _ = answers.send(message.clone());
            }
        }
        !answered.is_empty()
    }
}

/// The request a line answers, if it answers one.
pub(crate) fn request_id(message: &BridgeMessage) -> Option<&str> {
    match message {
        BridgeMessage::Files { request_id, .. }
        | BridgeMessage::FilesFailed { request_id }
        | BridgeMessage::NotesFolder { request_id, .. }
        | BridgeMessage::NotesFailed { request_id } => Some(request_id),
        BridgeMessage::History(history) => Some(match history {
            HistoryMessage::HistoryList { request_id, .. }
            | HistoryMessage::HistoryChunk { request_id, .. }
            | HistoryMessage::HistoryEnd { request_id, .. }
            | HistoryMessage::HistoryImageChunk { request_id, .. }
            | HistoryMessage::HistoryImageEnd { request_id, .. }
            | HistoryMessage::SessionCopied { request_id, .. }
            | HistoryMessage::SessionTitle { request_id, .. }
            | HistoryMessage::HistoryFailed { request_id } => request_id,
        }),
        BridgeMessage::Worktree(worktree) => Some(match worktree {
            WorktreeMessage::RepoInfo { request_id, .. }
            | WorktreeMessage::WorktreeList { request_id, .. }
            | WorktreeMessage::WorktreeStatus { request_id, .. }
            | WorktreeMessage::WorktreeRemoved { request_id, .. }
            | WorktreeMessage::WorktreeIgnored { request_id, .. }
            | WorktreeMessage::WorktreeReleased { request_id, .. }
            | WorktreeMessage::WorktreeFailed { request_id } => request_id,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn failed(id: &str) -> BridgeMessage {
        BridgeMessage::FilesFailed {
            request_id: id.into(),
        }
    }

    #[test]
    fn answers_go_to_their_question_until_it_is_dropped() {
        let mut questions = Questions::default();
        let mut answers = questions.listen(
            "q-1".into(),
            &BridgeCommand::ListSessions {
                request_id: "q-1".into(),
            },
        );
        assert!(questions.route(&failed("q-1")));
        assert!(!questions.route(&failed("q-2")), "nobody asked");
        assert_eq!(answers.try_recv().unwrap(), failed("q-1"));
        drop(answers);
        assert!(questions.route(&failed("q-1")));
        assert!(!questions.route(&failed("q-1")), "forgotten once dropped");
        for index in 0..MAX_OPEN {
            std::mem::forget(questions.listen(format!("q-{index}"), &BridgeCommand::Usage));
        }
        assert!(questions.is_full());
    }

    fn event(event: BridgeEvent) -> BridgeMessage {
        BridgeMessage::Event { event }
    }

    fn output(task: &str) -> BridgeMessage {
        event(BridgeEvent::TaskOutput {
            task: task.into(),
            text: "done".into(),
            is_unreadable: false,
        })
    }

    #[test]
    fn an_event_answers_every_question_of_its_kind_that_names_no_request() {
        let mut questions = Questions::default();
        let mut first = questions.listen("q-1".into(), &BridgeCommand::ReadMcp);
        let mut second = questions.listen("q-2".into(), &BridgeCommand::ReadMcp);
        let mut task = questions.listen(
            "q-3".into(),
            &BridgeCommand::ReadTaskOutput { task: "b7".into() },
        );
        let mcp = event(BridgeEvent::Mcp {
            servers: Vec::new(),
        });
        assert!(!questions.route(&output("b8")), "another task's");
        assert!(questions.route(&mcp));
        assert_eq!(first.try_recv().unwrap(), mcp);
        assert_eq!(second.try_recv().unwrap(), mcp);
        assert!(!questions.route(&mcp), "each is answered once");
        assert!(questions.route(&output("b7")));
        assert_eq!(task.try_recv().unwrap(), output("b7"));
        assert!(task.try_recv().is_err());
    }
}
