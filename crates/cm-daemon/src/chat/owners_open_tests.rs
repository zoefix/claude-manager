//! Which accounts are asked whether their Linux has a conversation open, and what comes of
//! their answers; and that nobody else's start waits for a Linux or a disk that is slow.

use std::pin::pin;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use cm_model::{InstanceId, Preferences};
use cm_proto::chat::{ChatRef, PermissionModeId, StartChat};
use cm_proto::{ApiError, ChatRecord, ClientKind, ErrorCode};
use pretty_assertions::assert_eq;
use tokio::sync::watch;
use tokio::time::Instant;

use super::{HOLDS_FOR, HeldElsewhere, InDesktop, Sharing, chat_id};
use crate::chat::archive::{Archive, Location, RecentPage, RecordPlace};
use crate::chat::claims;
use crate::chat::handlers::offered;
use crate::chat::service::{ChatService, Surroundings};
use crate::chat::take_up::PhoneTakeUp;
use crate::chat::viewers::Viewer;
use crate::chat_host::ChatHosts;
use crate::events::EventBus;

const SESSION: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
/// How long an account's Linux that says nothing is waited for.
const SLOW: Duration = Duration::from_millis(1500);
/// How often the lock is looked at: never just as a wait here ends, when a start holds it for a
/// moment to read or write its own small files.
const LOOK_EVERY: Duration = Duration::from_millis(101);
const FOLDER: &str = "/work/app";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Linux {
    HasNothing,
    /// And it takes its time to say so.
    HasNothingAfterAWhile,
    ClaudeDesktopHasIt,
    TerminalHasIt,
    SaysNothing,
}

/// An account whose Claude Desktop runs.
#[derive(Debug, Clone, Copy)]
struct Account {
    id: InstanceId,
    /// Whether its records here hold the conversation; none when they cannot be read.
    sees: Option<bool>,
    linux: Linux,
    /// How long its disk takes to answer.
    disk: Duration,
}

fn account(sees: Option<bool>, linux: Linux) -> Account {
    Account {
        id: InstanceId::generate(),
        sees,
        linux,
        disk: Duration::ZERO,
    }
}

/// One whose disk sleeps: by the time it answered, what else was asked no longer holds.
fn with_a_sleeping_disk(linux: Linux) -> Account {
    Account {
        disk: HOLDS_FOR,
        ..account(Some(true), linux)
    }
}

struct Accounts {
    all: Vec<Account>,
    asked: Mutex<Vec<InstanceId>>,
    /// Those whose disk was asked.
    disks: Mutex<Vec<InstanceId>>,
    /// Whose the conversation is, each time that is looked up; the last one stays.
    owners: Mutex<Vec<InstanceId>>,
}

impl Accounts {
    fn get(&self, id: InstanceId) -> Account {
        *self.all.iter().find(|account| account.id == id).unwrap()
    }

    async fn ask(&self, id: InstanceId, by: &[Linux]) -> Result<bool, ApiError> {
        self.asked.lock().unwrap().push(id);
        let linux = self.get(id).linux;
        if linux == Linux::SaysNothing {
            tokio::time::sleep(SLOW).await;
            return Err(ApiError::internal("it did not say in time"));
        }
        if linux == Linux::HasNothingAfterAWhile {
            tokio::time::sleep(SLOW / 2).await;
        }
        Ok(by.contains(&linux))
    }
}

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
    async fn check_ready(&self, id: InstanceId) -> Result<(), ApiError> {
        self.disks.lock().unwrap().push(id);
        let disk = self.get(id).disk;
        if !disk.is_zero() {
            tokio::time::sleep(disk).await;
        }
        Ok(())
    }
    async fn start_folder(&self, _: InstanceId, folder: &str) -> Result<String, ApiError> {
        Ok(folder.to_owned())
    }
    async fn sharing(&self, _: &str) -> Result<Sharing, ApiError> {
        let mut owners = self.owners.lock().unwrap();
        let owner = if owners.len() > 1 {
            Some(owners.remove(0))
        } else {
            owners.first().copied()
        };
        Ok(Sharing {
            accounts: self.all.iter().map(|account| chat_id(account.id)).collect(),
            started_by: owner.map(chat_id),
            up: Vec::new(),
        })
    }
    async fn sees(&self, id: InstanceId, _: &str) -> Result<bool, ApiError> {
        let sees = self.get(id).sees;
        sees.ok_or_else(|| ApiError::internal("the records cannot be read"))
    }
    async fn record_place(&self, _: InstanceId, _: &str) -> Result<Option<RecordPlace>, ApiError> {
        Ok(Some(RecordPlace {
            cwd: FOLDER.to_owned(),
            project: FOLDER.to_owned(),
            worktree: None,
        }))
    }
    async fn is_open_in(&self, id: InstanceId, _: &str) -> Result<bool, ApiError> {
        self.ask(id, &[Linux::ClaudeDesktopHasIt, Linux::TerminalHasIt])
            .await
    }
    async fn is_open_in_desktop(&self, id: InstanceId, _: &str) -> Result<bool, ApiError> {
        self.ask(id, &[Linux::ClaudeDesktopHasIt]).await
    }
    fn with_claude_desktop(&self) -> Vec<InstanceId> {
        self.all.iter().map(|account| account.id).collect()
    }
}

struct Lab {
    _dir: tempfile::TempDir,
    accounts: Arc<Accounts>,
    chat: Arc<ChatService>,
}

impl Lab {
    fn new(all: &[Account]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let (_, preferences) = watch::channel(Preferences::default());
        let hosts = ChatHosts::new(
            &dir.path().join("data"),
            &dir.path().join("run"),
            EventBus::new(),
            preferences,
            Duration::from_secs(60),
        );
        let accounts = Arc::new(Accounts {
            all: all.to_vec(),
            asked: Mutex::default(),
            disks: Mutex::default(),
            owners: Mutex::default(),
        });
        let chat = ChatService::new(Surroundings {
            hosts,
            accounts: Arc::new(|_| true),
            archive: Arc::clone(&accounts) as Arc<dyn Archive>,
            engines: Arc::new(crate::chat::engines::testing::Memory::default()),
        });
        Self {
            _dir: dir,
            accounts,
            chat,
        }
    }

    /// The conversation, as asked for under `account`.
    fn of(account: Account) -> ChatRef {
        ChatRef {
            instance: chat_id(account.id),
            session: SESSION.to_owned(),
        }
    }

    async fn held(&self, account: Account) -> Option<HeldElsewhere> {
        self.chat.held_elsewhere(&Self::of(account)).await
    }

    async fn in_desktop(&self, account: Account) -> Option<InDesktop> {
        self.chat.open_in_desktop(&Self::of(account)).await
    }

    /// [繼續] in a tab whose host is `host`.
    async fn goes_on_in_a_tab(&self, account: Account, host: &str) -> ApiError {
        let window = Viewer::desktop(7, None, offered(ClientKind::Gui)).unwrap();
        let start: StartChat = serde_json::from_value(serde_json::json!({
            "instance": chat_id(account.id),
            "folder": FOLDER,
            "key": "k1",
            "host": host,
            "resume": {"session": SESSION},
        }))
        .unwrap();
        self.chat.start(&window, start).await.unwrap_err()
    }

    async fn goes_on_on_a_phone(&self, account: Account) -> ApiError {
        let phone = Viewer::phone("ph1", None, offered(ClientKind::Cli));
        let take_up = PhoneTakeUp {
            chat: Self::of(account),
            key: "k2".to_owned(),
            text: "Go on".to_owned(),
            images: Vec::new(),
        };
        let taken_up =
            self.chat
                .take_up_for_phone(&phone, take_up, Box::new(|_| PermissionModeId::Default));
        taken_up.await.err().unwrap()
    }

    /// Does `work`, and tells whether the lock every start waits for was free all the while. The
    /// clock only moves on while everything waits, so whoever holds the lock then waits with it.
    async fn leaves_the_lock_free<T>(&self, work: impl Future<Output = T>) -> (T, bool) {
        let mut work = pin!(work);
        let mut is_free = true;
        loop {
            tokio::select! {
                biased;
                done = &mut work => return (done, is_free),
                () = tokio::time::sleep(LOOK_EVERY) => {
                    is_free &= self.chat.starts.try_lock().is_ok();
                }
            }
        }
    }
}

/// Nothing here runs a `claude`: what gets that far was refused for nothing else.
fn got_as_far_as_the_runner(refused: &ApiError) -> bool {
    refused.param("reason") == Some("unsupported")
}

fn in_desktop_of(account: Account, is_unsure: bool) -> Option<InDesktop> {
    Some(InDesktop {
        account: account.id,
        is_unsure,
    })
}

fn held_by(account: Account) -> Option<HeldElsewhere> {
    Some(HeldElsewhere {
        account: Some(chat_id(account.id)),
    })
}

#[tokio::test(start_paused = true)]
async fn an_account_that_does_not_see_the_conversation_is_not_asked() {
    let own = account(Some(true), Linux::HasNothing);
    let slow = account(Some(false), Linux::SaysNothing);
    let lab = Lab::new(&[slow, own]);
    let from = Instant::now();
    assert_eq!(lab.held(own).await, None);
    assert_eq!(lab.in_desktop(own).await, None);
    assert!(from.elapsed() < SLOW, "nor waited for");
    assert_eq!(*lab.accounts.asked.lock().unwrap(), [own.id, own.id]);
}

#[tokio::test(start_paused = true)]
async fn one_that_sees_it_and_says_nothing_counts_as_having_it() {
    let own = account(Some(true), Linux::HasNothing);
    for sees in [Some(true), None] {
        let slow = account(sees, Linux::SaysNothing);
        let lab = Lab::new(&[slow, own]);
        assert_eq!(
            lab.held(own).await,
            Some(HeldElsewhere { account: None }),
            "{sees:?}"
        );
        let found = lab.in_desktop(own).await;
        assert_eq!(found, in_desktop_of(slow, true), "{sees:?}");
        let refused = claims::open_in_desktop(found.unwrap());
        assert_eq!(refused.param("place"), Some("openInDesktop"));
        assert_eq!(refused.param("unsure"), Some("true"));
    }
}

#[tokio::test(start_paused = true)]
async fn the_account_it_is_asked_for_under_is_asked_whatever_its_records_say() {
    let own = account(Some(false), Linux::ClaudeDesktopHasIt);
    let lab = Lab::new(&[own]);
    assert_eq!(lab.held(own).await, held_by(own));
    let found = lab.in_desktop(own).await;
    assert_eq!(found, in_desktop_of(own, false));
    let refused = claims::open_in_desktop(found.unwrap());
    assert_eq!(refused.param("unsure"), None);
}

#[tokio::test(start_paused = true)]
async fn all_are_asked_at_once_and_the_one_that_has_it_is_told_before_a_slow_one() {
    let own = account(Some(true), Linux::SaysNothing);
    let other = account(Some(true), Linux::SaysNothing);
    let has = account(Some(true), Linux::ClaudeDesktopHasIt);
    let lab = Lab::new(&[own, other, has]);
    let from = Instant::now();
    assert_eq!(lab.held(own).await, held_by(has));
    assert_eq!(lab.in_desktop(own).await, in_desktop_of(has, false));
    assert!(from.elapsed() < SLOW);

    let lab = Lab::new(&[own, other]);
    let from = Instant::now();
    assert_eq!(lab.held(own).await, Some(HeldElsewhere { account: None }));
    assert!(from.elapsed() < SLOW * 2, "one after another");
}

#[tokio::test(start_paused = true)]
async fn what_a_terminal_has_open_claude_desktop_has_not() {
    let own = account(Some(true), Linux::TerminalHasIt);
    let lab = Lab::new(&[own]);
    assert_eq!(lab.held(own).await, held_by(own));
    assert_eq!(lab.in_desktop(own).await, None);
}

#[tokio::test(start_paused = true)]
async fn a_linux_that_says_nothing_keeps_no_other_start_waiting() {
    let slow = account(Some(true), Linux::SaysNothing);
    let lab = Lab::new(&[slow]);
    // Its host is not there, which is only looked at under the lock.
    let no_host = "11111111-2222-4333-8444-555555555555";
    let both = async {
        tokio::join!(
            lab.goes_on_in_a_tab(slow, no_host),
            lab.goes_on_on_a_phone(slow),
        )
    };
    let ((in_a_tab, on_a_phone), is_free) = lab.leaves_the_lock_free(both).await;
    assert!(is_free);
    assert_eq!(in_a_tab.code, ErrorCode::NotFound);
    assert_eq!(on_a_phone.code, ErrorCode::Busy);
    assert_eq!(lab.accounts.asked.lock().unwrap().len(), 2, "once each");
}

#[tokio::test(start_paused = true)]
async fn nor_does_a_disk_that_sleeps() {
    let slow = with_a_sleeping_disk(Linux::HasNothingAfterAWhile);
    let lab = Lab::new(&[slow]);
    let hosts = &lab.chat.surroundings.hosts;
    let record = ChatRecord(serde_json::json!({"v": 1}));
    let host = hosts
        .create(
            slow.id,
            cm_model::Provider::Claude,
            FOLDER.to_owned(),
            record,
            "0.1.0".to_owned(),
        )
        .await
        .unwrap();

    let in_a_tab = lab.goes_on_in_a_tab(slow, &host.id);
    let (refused, is_free) = lab.leaves_the_lock_free(in_a_tab).await;
    assert!(got_as_far_as_the_runner(&refused), "{refused:?}");
    assert!(is_free, "the start of a tab");
    let (refused, is_free) = lab.leaves_the_lock_free(lab.goes_on_on_a_phone(slow)).await;
    assert!(got_as_far_as_the_runner(&refused), "{refused:?}");
    assert!(is_free, "a phone's");
    assert_eq!(*lab.accounts.asked.lock().unwrap(), [slow.id; 2]);
}

#[tokio::test(start_paused = true)]
async fn another_accounts_disk_is_asked_with_the_lock_let_go() {
    let named = account(Some(true), Linux::HasNothing);
    let first = with_a_sleeping_disk(Linux::HasNothing);
    let second = with_a_sleeping_disk(Linux::HasNothing);
    let lab = Lab::new(&[named, first, second]);
    // While a disk is asked it turns out to be the other's, and then the first one's again.
    *lab.accounts.owners.lock().unwrap() = vec![first.id, second.id, first.id];
    let on_a_phone = lab.goes_on_on_a_phone(named);
    let (refused, is_free) = lab.leaves_the_lock_free(on_a_phone).await;
    assert!(got_as_far_as_the_runner(&refused), "{refused:?}");
    assert!(is_free);
    let asked = lab.accounts.disks.lock().unwrap().clone();
    assert_eq!(asked, [named.id, first.id, second.id], "each once");
}

#[tokio::test(start_paused = true)]
async fn what_was_asked_before_the_lock_is_asked_again_only_when_it_may_have_changed() {
    let own = account(Some(true), Linux::HasNothing);
    let lab = Lab::new(&[own]);
    let chat = Lab::of(own);
    let ask = || lab.chat.open_in_desktop(&chat);
    let asked = || lab.accounts.asked.lock().unwrap().len();

    let ahead = lab.chat.ahead(&chat, ask()).await;
    assert_eq!(lab.chat.still(ahead, ask()).await, None);
    assert_eq!(asked(), 1, "it holds");

    let ahead = lab.chat.ahead(&chat, ask()).await;
    drop(lab.chat.claim_for_desktop(own.id, SESSION).await);
    assert_eq!(lab.chat.still(ahead, ask()).await, None);
    assert_eq!(asked(), 3, "handed to a Claude Desktop meanwhile");

    let claim = lab.chat.claim_for_desktop(own.id, SESSION).await;
    let ahead = lab.chat.ahead(&chat, ask()).await;
    drop(claim);
    assert_eq!(lab.chat.still(ahead, ask()).await, None);
    assert_eq!(asked(), 5, "a Claude Desktop took it up meanwhile");

    let ahead = lab.chat.ahead(&chat, ask()).await;
    tokio::time::sleep(HOLDS_FOR).await;
    assert_eq!(lab.chat.still(ahead, ask()).await, None);
    assert_eq!(asked(), 7, "a long wait for the lock");

    let has = account(Some(true), Linux::ClaudeDesktopHasIt);
    let lab = Lab::new(&[has]);
    let chat = Lab::of(has);
    let ahead = lab.chat.ahead(&chat, lab.chat.open_in_desktop(&chat)).await;
    tokio::time::sleep(HOLDS_FOR).await;
    let still = lab.chat.still(ahead, lab.chat.open_in_desktop(&chat)).await;
    assert_eq!(still, in_desktop_of(has, false));
    assert_eq!(
        lab.accounts.asked.lock().unwrap().len(),
        1,
        "found is found"
    );
}
