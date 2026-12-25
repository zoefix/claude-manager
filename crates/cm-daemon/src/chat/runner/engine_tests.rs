//! A change of sign-in in a conversation where the daemon itself asks the person something.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use cm_chat::conversation::{OwnCard, ViewerDesktopCommand};
use cm_proto::chat::desktop::{ChatDesktopCommand, DesktopAction};
use cm_proto::chat::{
    Capability, Card, CardAsk, CardState, ChatCommandResult, ClaudeEngine, ConversationState,
    Question, ViewerRef,
};
use cm_proto::{ApiError, ChatHostRole, NoticeCode};
use tokio::sync::oneshot;
use tokio::time::{sleep, timeout};
use tokio_util::sync::CancellationToken;

use super::super::config::{LaunchChoice, LaunchStart, RunnerConfig};
use super::super::{Message, RoleOpener, RoleSpec, spawn};
use crate::chat::handle::RunnerStart;
use crate::chat::recovery::{Recovery, RecoveryPolicy};
use crate::chat_host::{Host, Owned, fixture};
use crate::engines::SessionEngine;

const SESSION: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const READY: &str = r#"{"type":"ready","pluginDir":"/p","rendezvous":"/r.json","cli":"2.1.325","marketplace":null}"#;
const HELLO: &str = r#"{"type":"hello","protocol":2,"cli":"2.1.325","model":null,"effort":null,"session":null,"plugin":"0.1.3","tier":"user","managed":null,"baseRef":null}"#;
/// Longer than anything the test waits for.
const PATIENCE: Duration = Duration::from_secs(120);

/// A program that was opened for the conversation.
struct Opened {
    role: ChatHostRole,
    generation: u64,
    stop: CancellationToken,
    /// The sign-in it was to start with.
    engine: Option<ClaudeEngine>,
}

#[derive(Default)]
struct Account {
    opened: Mutex<Vec<Arc<Opened>>>,
}

impl Account {
    /// The program that was opened after `before` others of its role.
    async fn opened(&self, role: ChatHostRole, before: usize) -> Arc<Opened> {
        let found = || {
            let opened = self.opened.lock().unwrap();
            let mut of_role = opened.iter().filter(|opened| opened.role == role);
            of_role.nth(before).cloned()
        };
        let looks = async {
            loop {
                match found() {
                    Some(opened) => return opened,
                    None => sleep(Duration::from_millis(10)).await,
                }
            }
        };
        timeout(PATIENCE, looks).await.expect("it is opened")
    }
}

#[async_trait]
impl RoleOpener for Account {
    async fn open(
        &self,
        host: &Arc<Host>,
        role: ChatHostRole,
        spec: RoleSpec,
    ) -> Result<Owned, ApiError> {
        let owned = match role {
            ChatHostRole::Bridge => fixture::owned_bridge(host).0,
            ChatHostRole::Terminal => fixture::owned_terminal(host),
        };
        let engine = match spec.engine {
            SessionEngine::Conversation { choice, .. } => choice,
            SessionEngine::Terminal => None,
        };
        self.opened.lock().unwrap().push(Arc::new(Opened {
            role,
            generation: owned.generation,
            stop: owned.stop.clone(),
            engine,
        }));
        Ok(owned)
    }

    fn account_down(&self, _: &Host) -> Option<NoticeCode> {
        None
    }
}

fn asks_the_person() -> OwnCard {
    let question = Question {
        text: "Shall the two go on?".to_owned(),
        header: None,
        options: Vec::new(),
        is_multi: false,
        is_secret: false,
    };
    OwnCard {
        id: "own-1".to_owned(),
        card: Card {
            ask: CardAsk::Question {
                questions: vec![question],
                is_in_passing: false,
            },
            state: CardState::Pending,
            words: Vec::new(),
        },
    }
}

/// Nothing of `claude`'s waits for that card, so it starts again at once.
#[tokio::test(start_paused = true)]
async fn a_card_of_the_daemons_own_keeps_no_change_of_sign_in_waiting() {
    let fixture = fixture::empty();
    let host = &fixture.host;
    let account = Arc::new(Account::default());
    let new = LaunchStart::New {
        session: SESSION.to_owned(),
    };
    let start = RunnerStart {
        host: Arc::clone(host),
        opener: Arc::clone(&account) as Arc<dyn RoleOpener>,
        config: RunnerConfig::new(new, LaunchChoice::default()),
    };
    let recovery = Arc::new(Recovery::new(RecoveryPolicy::default()));
    let runner = spawn(start, recovery, None, None).unwrap();
    let bridge = account.opened(ChatHostRole::Bridge, 0).await;
    fixture::print_lines(host, bridge.generation, &[READY.to_owned()]);
    let first = account.opened(ChatHostRole::Terminal, 0).await;
    fixture::print_lines(host, bridge.generation, &[HELLO.to_owned()]);
    let mut status = runner.status.subscribe();
    let is_idle = status.wait_for(|status| status.status.state == ConversationState::Idle);
    timeout(PATIENCE, is_idle).await.expect("in time").unwrap();

    let (reply, told) = oneshot::channel();
    let card = Box::new(asks_the_person());
    let sent = runner.inbox.send(Message::OwnCard { card, reply }).await;
    assert!(sent.is_ok());
    told.await.unwrap();
    let chat = {
        let status = runner.status.borrow();
        assert_eq!(status.status.state, ConversationState::NeedsAnswer);
        status.chat.clone()
    };

    let (reply, told) = oneshot::channel();
    let command = Box::new(ViewerDesktopCommand {
        viewer: ViewerRef {
            id: "window-1".to_owned(),
            name: None,
        },
        capabilities: [Capability::V1, Capability::DESKTOP].concat(),
        command: ChatDesktopCommand {
            chat,
            key: "k1".to_owned(),
            action: DesktopAction::SetEngine {
                engine: Some(ClaudeEngine::Desktop),
            },
        },
    });
    let sent = runner.inbox.send(Message::Desktop { command, reply }).await;
    assert!(sent.is_ok());
    let answer = told.await.unwrap();
    assert!(matches!(answer, Ok(ChatCommandResult::Done)), "{answer:?}");
    let makes_way = timeout(PATIENCE, first.stop.cancelled()).await;
    makes_way.expect("its `claude` ends for another one");
    fixture::end_terminal(host, first.generation);
    let second = account.opened(ChatHostRole::Terminal, 1).await;
    let asked_for = (first.engine, second.engine);
    assert_eq!(asked_for, (None, Some(ClaudeEngine::Desktop)));
}
