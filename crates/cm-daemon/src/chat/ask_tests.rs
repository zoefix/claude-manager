use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use cm_chat::conversation::{
    CommandOutcome, HistoryBoundary, ItemText, ViewerCommand, ViewerDesktopCommand,
};
use cm_chat::wire::BridgeMessage;
use cm_proto::ErrorCode;
use cm_proto::chat::desktop::{ChatAppRequest, ChatDesktop};
use cm_proto::chat::{ChatItem, ChatItemsPage, ChatItemsQuery, ItemTextQuery, OpenChat};
use tokio::sync::{mpsc, watch};

use super::*;
use crate::chat::runners::{Answers, DeliveredImage, Opened, Question, RunnerGone, RunnerStatus};

/// A bridge that never answers: every question it was put waits.
#[derive(Default)]
struct Silent {
    asked: Mutex<Vec<mpsc::UnboundedSender<BridgeMessage>>>,
}

impl Silent {
    fn count(&self) -> usize {
        self.asked.lock().unwrap().len()
    }
}

#[async_trait]
impl Runner for Silent {
    fn status(&self) -> watch::Receiver<RunnerStatus> {
        unreachable!("only asked")
    }
    async fn open(&self, _: OpenChat) -> Result<Opened, RunnerGone> {
        unreachable!("only asked")
    }
    async fn command(
        &self,
        _: ViewerCommand,
        _: Vec<DeliveredImage>,
    ) -> Result<CommandOutcome, RunnerGone> {
        unreachable!("only asked")
    }
    async fn next_step(
        &self,
        _: ViewerCommand,
        _: Vec<DeliveredImage>,
    ) -> Result<CommandOutcome, RunnerGone> {
        unreachable!("only asked")
    }
    async fn desktop_command(&self, _: ViewerDesktopCommand) -> Result<CommandOutcome, RunnerGone> {
        unreachable!("only asked")
    }
    async fn items(&self, _: ChatItemsQuery) -> Result<ChatItemsPage, RunnerGone> {
        unreachable!("only asked")
    }
    async fn item_text(&self, _: ItemTextQuery) -> Result<Option<ItemText>, RunnerGone> {
        unreachable!("only asked")
    }
    async fn item(&self, _: String) -> Result<Option<ChatItem>, RunnerGone> {
        unreachable!("only asked")
    }
    async fn reference_of(&self, _: String) -> Result<Option<String>, RunnerGone> {
        unreachable!("only asked")
    }
    async fn desktop(&self) -> Result<ChatDesktop, RunnerGone> {
        unreachable!("only asked")
    }
    async fn history_boundary(&self) -> Result<HistoryBoundary, RunnerGone> {
        unreachable!("only asked")
    }
    async fn app_requests(&self) -> Result<Vec<ChatAppRequest>, RunnerGone> {
        unreachable!("only asked")
    }
    async fn ask(&self, question: Question) -> Result<Answers, AskRefused> {
        let _ = question("q-1".to_owned());
        let (answers, receiver) = mpsc::unbounded_channel();
        self.asked.lock().unwrap().push(answers);
        Ok(receiver)
    }
    async fn seen(&self) -> Result<(), RunnerGone> {
        unreachable!("only asked")
    }
    async fn send_state(
        &self,
        _: String,
    ) -> Result<(cm_chat::conversation::SendState, String), RunnerGone> {
        unreachable!("only asked")
    }
    async fn waiting(&self) -> Result<Vec<cm_chat::conversation::WaitingMessage>, RunnerGone> {
        unreachable!("only asked")
    }
    async fn approx_bytes(&self) -> Result<usize, RunnerGone> {
        unreachable!("only asked")
    }
    async fn drop_full_texts(&self) -> Result<usize, RunnerGone> {
        unreachable!("only asked")
    }
    async fn close(&self) {}
    async fn finished(&self) {}
}

fn files() -> ChatQuestion {
    ChatQuestion::ListFiles {
        query: "main".into(),
        root: None,
        limit: 5,
    }
}

fn put_on(
    asks: &Arc<Semaphore>,
    runner: &Arc<Silent>,
    question: ChatQuestion,
) -> tokio::task::JoinHandle<Result<ChatAskAnswer, ApiError>> {
    let (asks, runner) = (Arc::clone(asks), Arc::clone(runner));
    tokio::spawn(async move { put(&asks, runner.as_ref(), question, &|_| false).await })
}

fn remove() -> ChatQuestion {
    ChatQuestion::WorktreeRemove {
        path: "/repo/.claude/worktrees/feat".into(),
        force: false,
        wait: true,
    }
}

#[tokio::test(start_paused = true)]
async fn four_wait_at_once_and_each_gives_up_after_its_timeout() {
    let asks = Arc::new(Semaphore::new(cm_proto::MAX_ASKS_PER_CHAT));
    let runner = Arc::new(Silent::default());
    let waiting: Vec<_> = (0..cm_proto::MAX_ASKS_PER_CHAT)
        .map(|_| put_on(&asks, &runner, remove()))
        .collect();
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    let fifth = put_on(&asks, &runner, files());
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    assert_eq!(runner.count(), 4, "the fifth waits for a turn");

    tokio::time::sleep(cm_proto::ASK_TIMEOUT).await;
    let refused = fifth.await.unwrap().unwrap_err();
    assert_eq!(refused.code, ErrorCode::Busy);
    assert!(refused.message.contains("too many"), "{}", refused.message);
    assert_eq!(runner.count(), 4, "never put to the bridge");
    assert!(waiting.iter().all(|asked| !asked.is_finished()));

    tokio::time::sleep(cm_proto::WORKTREE_REMOVE_TIMEOUT).await;
    for asked in waiting {
        let refused = asked.await.unwrap().unwrap_err();
        assert_eq!(refused.code, ErrorCode::Busy);
        assert!(refused.message.contains("in time"), "{}", refused.message);
    }
    assert_eq!(asks.available_permits(), cm_proto::MAX_ASKS_PER_CHAT);
}

#[tokio::test(start_paused = true)]
async fn removing_a_worktree_waits_longer() {
    let asks = Arc::new(Semaphore::new(cm_proto::MAX_ASKS_PER_CHAT));
    let runner = Arc::new(Silent::default());
    let removing = put_on(&asks, &runner, remove());
    tokio::time::sleep(cm_proto::ASK_TIMEOUT * 2).await;
    assert!(!removing.is_finished(), "180 seconds, not 30");
    tokio::time::sleep(cm_proto::WORKTREE_REMOVE_TIMEOUT).await;
    let refused = removing.await.unwrap().unwrap_err();
    assert_eq!(refused.code, ErrorCode::Busy);
}

#[tokio::test(start_paused = true)]
async fn a_question_its_bridge_answers_has_its_lines() {
    let asks = Arc::new(Semaphore::new(cm_proto::MAX_ASKS_PER_CHAT));
    let runner = Arc::new(Silent::default());
    let asked = put_on(&asks, &runner, files());
    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    let answer = BridgeMessage::FilesFailed {
        request_id: "q-1".into(),
    };
    runner.asked.lock().unwrap()[0].send(answer).unwrap();
    let replies = asked.await.unwrap().unwrap().replies;
    assert_eq!(replies.len(), 1);
    assert_eq!(
        asks.available_permits(),
        cm_proto::MAX_ASKS_PER_CHAT,
        "its turn is free again"
    );
}

#[test]
fn an_accounts_list_of_conversations_leaves_the_teams_out() {
    use cm_chat::wire::SessionSummary;
    let summary = |id: &str| SessionSummary {
        id: id.into(),
        title: id.into(),
        prompt: String::new(),
        updated_at: 0.0,
        is_headless: false,
        provider: cm_proto::chat::Provider::Claude,
    };
    let listed = BridgeMessage::History(HistoryMessage::HistoryList {
        request_id: "r1".into(),
        sessions: vec![summary("mine"), summary("goal"), summary("task")],
        is_partial: false,
    });
    let kept = without_hidden(listed, &|session| session == "goal" || session == "task");
    let BridgeMessage::History(HistoryMessage::HistoryList { sessions, .. }) = kept else {
        panic!("still the list");
    };
    let ids: Vec<&str> = sessions.iter().map(|session| session.id.as_str()).collect();
    assert_eq!(ids, ["mine"]);
}
