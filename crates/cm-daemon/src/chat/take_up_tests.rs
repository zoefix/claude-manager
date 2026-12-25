//! A phone takes up a conversation whose `claude` is on its way out: it waits for that one to be
//! gone while other starts go on, and hears that it is in use when it does not go in time.

use std::pin::pin;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use cm_model::{InstanceId, Preferences};
use cm_proto::chat::{ChatRef, PermissionModeId};
use cm_proto::{ApiError, ChatRecord, ClientKind, ErrorCode};
use serde_json::json;
use tokio::sync::watch;
use tokio::time::Instant;

use super::{LEAVES_WITHIN, PhoneTakeUp, TakenUp, chat_id};
use crate::chat::archive::{Archive, Location, RecentPage, RecordPlace};
use crate::chat::handlers::offered;
use crate::chat::owners::Sharing;
use crate::chat::service::{ChatService, Surroundings};
use crate::chat::viewers::Viewer;
use crate::chat_host::{ChatHosts, Host, fixture};
use crate::events::EventBus;

const SESSION: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const FOLDER: &str = "/work/app";
const LOOK_EVERY: Duration = Duration::from_millis(101);
/// How long the `claude` of a closed tab takes to go.
const GOES_AFTER: Duration = Duration::from_secs(2);

/// The accounts that see every conversation here.
struct Accounts(Vec<InstanceId>);

#[async_trait]
impl Archive for Accounts {
    async fn recent(
        &self,
        _: Option<cm_proto::chat::InstanceId>,
        _: Option<&str>,
        _: Option<u32>,
    ) -> Result<RecentPage, ApiError> {
        Ok(RecentPage::default())
    }
    async fn locate(&self, _: &ChatRef) -> Result<Location, ApiError> {
        Ok(Location::Nowhere)
    }
    async fn start_folder(&self, _: InstanceId, folder: &str) -> Result<String, ApiError> {
        Ok(folder.to_owned())
    }
    async fn sharing(&self, _: &str) -> Result<Sharing, ApiError> {
        Ok(Sharing {
            accounts: self.0.iter().copied().map(chat_id).collect(),
            started_by: None,
            up: Vec::new(),
        })
    }
    async fn record_place(&self, _: InstanceId, _: &str) -> Result<Option<RecordPlace>, ApiError> {
        Ok(Some(RecordPlace {
            cwd: FOLDER.to_owned(),
            project: FOLDER.to_owned(),
            worktree: None,
        }))
    }
    async fn is_open_in(&self, _: InstanceId, _: &str) -> Result<bool, ApiError> {
        Ok(false)
    }
}

struct Lab {
    _dir: tempfile::TempDir,
    _preferences: watch::Sender<Preferences>,
    chat: Arc<ChatService>,
    account: InstanceId,
}

impl Lab {
    /// A computer whose accounts are `accounts`; the phone asks under the first.
    fn new(accounts: &[InstanceId]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (sender, preferences) = watch::channel(Preferences::default());
        let hosts = ChatHosts::new(
            &dir.path().join("data"),
            &dir.path().join("run"),
            EventBus::new(),
            preferences,
            Duration::from_secs(60),
        );
        let chat = ChatService::new(Surroundings {
            hosts,
            accounts: Arc::new(|_| true),
            archive: Arc::new(Accounts(accounts.to_vec())),
            engines: Arc::new(crate::chat::engines::testing::Memory::default()),
        });
        Self {
            _dir: dir,
            _preferences: sender,
            chat,
            account: accounts[0],
        }
    }

    /// The host of a tab of `account` that was just closed, its `claude` still running, and that
    /// one's terminal session.
    async fn closed_tab(&self, account: InstanceId) -> (Arc<Host>, u64) {
        let hosts = &self.chat.surroundings.hosts;
        let record = ChatRecord(json!({"v": 2}));
        let made = hosts
            .create(
                account,
                cm_model::Provider::Claude,
                FOLDER.to_owned(),
                record,
                "0.1.0".to_owned(),
            )
            .await
            .unwrap();
        let host = hosts.get(&made.id, |_| true).await.unwrap();
        host.adopt(ChatRef {
            instance: chat_id(account),
            session: SESSION.to_owned(),
        })
        .unwrap();
        let claude = fixture::terminal(&host, 80, 24);
        hosts.remove(&host).await;
        (host, claude)
    }

    async fn resume(&self, chat: ChatRef) -> Result<TakenUp, ApiError> {
        let phone = Viewer::phone("ph1", None, offered(ClientKind::Cli));
        let take_up = PhoneTakeUp {
            chat,
            key: "k1".to_owned(),
            text: "Go on".to_owned(),
            images: Vec::new(),
        };
        self.chat
            .take_up_for_phone(&phone, take_up, Box::new(|_| PermissionModeId::Default))
            .await
    }

    async fn refused(&self) -> ApiError {
        let chat = ChatRef {
            instance: chat_id(self.account),
            session: SESSION.to_owned(),
        };
        self.resume(chat).await.err().unwrap()
    }

    /// As [`refused`](Self::refused), with how long it took.
    async fn refused_after(&self) -> (ApiError, Duration) {
        let from = Instant::now();
        let refused = self.refused().await;
        (refused, from.elapsed())
    }
}

async fn goes(host: &Host, claude: u64) {
    tokio::time::sleep(GOES_AFTER).await;
    host.claude_left(claude);
}

/// Nothing runs a `claude` in these labs: what gets that far was refused for nothing else.
fn got_as_far_as_the_runner(refused: &ApiError) -> bool {
    refused.param("reason") == Some("unsupported")
}

fn is_in_use(refused: &ApiError) -> bool {
    refused.code == ErrorCode::Busy && refused.param("reason") == Some("inUse")
}

#[tokio::test(start_paused = true)]
async fn a_claude_that_does_not_go_in_time_is_in_use_and_keeps_no_other_start_waiting() {
    let lab = Lab::new(&[InstanceId::generate()]);
    let (_host, _) = lab.closed_tab(lab.account).await;
    let from = Instant::now();
    let mut resuming = pin!(lab.refused());
    let mut is_free = true;
    let refused = loop {
        tokio::select! {
            biased;
            refused = &mut resuming => break refused,
            () = tokio::time::sleep(LOOK_EVERY) => is_free &= lab.chat.starts.try_lock().is_ok(),
        }
    };
    assert!(is_in_use(&refused), "{refused:?}");
    assert!(is_free, "the lock is let go meanwhile");
    assert!(from.elapsed() >= LEAVES_WITHIN);
    assert!(from.elapsed() < LEAVES_WITHIN + Duration::from_secs(1));
}

#[tokio::test(start_paused = true)]
async fn a_phone_goes_on_once_the_claude_of_the_closed_tab_is_gone() {
    let lab = Lab::new(&[InstanceId::generate()]);
    let (host, claude) = lab.closed_tab(lab.account).await;
    let ((refused, after), ()) = tokio::join!(lab.refused_after(), goes(&host, claude));
    assert!(got_as_far_as_the_runner(&refused), "{refused:?}");
    assert!(after >= GOES_AFTER, "not beside it: {after:?}");
}

#[tokio::test(start_paused = true)]
async fn the_claude_of_another_account_that_shares_the_folder_is_waited_for_too() {
    let (asked, other) = (InstanceId::generate(), InstanceId::generate());
    let lab = Lab::new(&[asked, other]);
    let (host, claude) = lab.closed_tab(other).await;
    let ((refused, after), ()) = tokio::join!(lab.refused_after(), goes(&host, claude));
    assert!(got_as_far_as_the_runner(&refused), "{refused:?}");
    assert!(after >= GOES_AFTER, "not beside it: {after:?}");
}

/// With runners a test plays, whose conversations are in the service's table.
#[cfg(all(feature = "fake", unix))]
mod played {
    use super::*;
    use crate::chat::Live;
    use crate::testing::{ScriptedConversation, ScriptedRunners};

    fn phone() -> Viewer {
        Viewer::phone("ph1", None, offered(ClientKind::Cli))
    }

    /// A conversation in a tab, its `claude` running, and who plays its runner.
    async fn tab(lab: &Lab) -> (ScriptedConversation, Arc<Live>, u64) {
        let runners = ScriptedRunners::default();
        lab.chat.use_starter(Arc::new(runners.clone()));
        let start = json!({"instance": chat_id(lab.account), "folder": FOLDER, "key": "k0",
            "text": "Hello", "mode": "default"});
        let start = serde_json::from_value(start).unwrap();
        let chat = lab.chat.start(&phone(), start).await.unwrap().chat;
        let live = lab.chat.live(&chat).unwrap();
        let claude = fixture::terminal(&live.host, 80, 24);
        let runner = runners.conversation(&live.host.id).unwrap();
        (runner, live, claude)
    }

    /// As [`tab`], in one that says it closes.
    async fn closing_tab(lab: &Lab) -> (ChatRef, Arc<Live>, u64) {
        let (_, live, claude) = tab(lab).await;
        live.host.lock().record =
            ChatRecord(json!({"v": 2, "tab": {"id": "t1", "isClosing": true}}));
        (live.chat(), live, claude)
    }

    #[tokio::test(start_paused = true)]
    async fn a_tab_that_closes_takes_commands_until_its_host_is_ending() {
        let lab = Lab::new(&[InstanceId::generate()]);
        let (chat, live, _) = closing_tab(&lab).await;
        assert!(lab.chat.live(&chat).is_ok(), "its worktree goes through it");
        live.host.end_for_desktop();
        let refused = lab.chat.live(&chat).err().unwrap();
        assert_eq!(refused.param("reason"), Some("ended"));
    }

    #[tokio::test(start_paused = true)]
    async fn a_phone_starts_anew_once_the_closing_tab_is_gone() {
        let lab = Lab::new(&[InstanceId::generate()]);
        let (chat, live, claude) = closing_tab(&lab).await;
        let closes = async {
            tokio::time::sleep(Duration::from_secs(1)).await;
            lab.chat.surroundings.hosts.remove(&live.host).await;
            goes(&live.host, claude).await;
        };
        let from = Instant::now();
        let resuming = async { (lab.resume(chat.clone()).await, from.elapsed()) };
        let ((taken, after), ()) = tokio::join!(resuming, closes);
        let Ok(TakenUp::Started {
            chat: now, sent, ..
        }) = taken
        else {
            panic!("neither joined nor refused");
        };
        assert_eq!(now, chat);
        assert!(sent.is_ok(), "{sent:?}");
        assert!(after > GOES_AFTER, "not beside it: {after:?}");
        assert_ne!(lab.chat.live(&chat).unwrap().host.id, live.host.id);
    }

    #[tokio::test(start_paused = true)]
    async fn one_whose_window_ended_its_claude_is_over_before_its_runner_says_so() {
        let lab = Lab::new(&[InstanceId::generate()]);
        let (runner, live, claude) = tab(&lab).await;
        fixture::bridge(&live.host);
        live.host.close_claude();
        live.host.claude_left(claude);
        assert!(live.host.lock().is_live(), "its bridge goes on answering");
        let chat = live.chat();
        let send = json!({"chat": chat, "key": "k2", "action": {"kind": "send", "text": "Go on"}});
        let send = serde_json::from_value(send).unwrap();
        let refused = lab.chat.command(&phone(), send).await.err().unwrap();
        assert_eq!(refused.param("reason"), Some("ended"));
        let from = Instant::now();
        let resuming = async { (lab.resume(chat).await, from.elapsed()) };
        let says_so = async {
            tokio::time::sleep(GOES_AFTER).await;
            runner.ended();
        };
        let ((taken, after), ()) = tokio::join!(resuming, says_so);
        assert!(matches!(taken, Ok(TakenUp::Started { .. })), "not joined");
        assert!(after >= GOES_AFTER, "{after:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_tab_left_closing_is_joined_after_the_wait_unless_its_worktree_is_going() {
        let lab = Lab::new(&[InstanceId::generate()]);
        let (chat, live, _) = closing_tab(&lab).await;
        let removing = live.asks.acquire().await.unwrap();
        let refused = lab.resume(chat.clone()).await.err().unwrap();
        assert!(is_in_use(&refused), "{refused:?}");
        drop(removing);
        let from = Instant::now();
        let joined = lab.resume(chat).await;
        assert!(matches!(joined, Ok(TakenUp::Running { .. })));
        assert!(from.elapsed() >= LEAVES_WITHIN);
    }
}
