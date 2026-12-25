//! What a window is shown of a conversation that is over before its past came: its account was
//! stopped, or no relay could be opened, while it was taken up or linked again. What was said in
//! it before is still there.

use std::sync::Arc;
use std::time::Duration;

use cm_proto::chat::limits::SNAPSHOT_ITEMS;
use cm_proto::chat::{Capability, ChatItemsQuery, ChatOpened, ChatSnapshot};
use cm_proto::{ApiError, ErrorCode, ViewerPlace};
use pretty_assertions::assert_eq;
use serde_json::json;
use tokio::time::timeout;

use super::super::past::testing::{Account, THREAD, Trouble, said, service, turns, words};
use super::replay::{LEFT, Recording, play};
use super::rig::{Rig, Talk, config, new};
use crate::chat::queue::ChatPush;
use crate::chat::runners::LaunchStart;
use crate::chat::service::{ChatService, Live, Watch};
use crate::chat::viewers::Viewer;
use crate::codex::official::{answered, turn};

fn window() -> Viewer {
    let capabilities = [Capability::V1, Capability::DESKTOP].concat();
    Viewer::window("window-1", ViewerPlace::Tab, 1, capabilities)
}

/// The conversation `talk` of `account`, and the service that shows it.
struct Given {
    rig: Rig,
    talk: Talk,
    account: Arc<Account>,
    chats: Arc<ChatService>,
    _hosts: tempfile::TempDir,
}

impl Given {
    fn new(rig: Rig, talk: Talk, account: Arc<Account>) -> Self {
        account.keep();
        let hosts = tempfile::tempdir().unwrap();
        let chats = service(&account, hosts.path());
        let live = Live::new(Arc::clone(&talk.runner), Arc::clone(rig.host()), false);
        chats.add(Arc::new(live));
        Self {
            rig,
            talk,
            account,
            chats,
            _hosts: hosts,
        }
    }

    /// One of so many turns that ended as it was taken up.
    async fn over(count: u32, does_account_stop: bool) -> Self {
        let mut rig = Rig::new();
        if !does_account_stop {
            let refused = ApiError::new(ErrorCode::GuestUnreachable, "no answer");
            rig.opener.refuse_next(refused);
        }
        let session = THREAD.to_owned();
        let talk = rig.start(config(LaunchStart::Resume { session }));
        let account = Account::with(turns(count));
        if does_account_stop {
            let relay = rig.relay().await;
            account.stop();
            relay.end_with_the_account();
        }
        talk.until(|status| status.ended.is_some()).await;
        let known = talk.snapshot().await.items;
        assert_eq!(known, [], "it was told nothing");
        Self::new(rig, talk, account)
    }

    async fn open(&self) -> Watch {
        let request = self.talk.request();
        self.chats.open(window(), request).await.unwrap()
    }
}

fn snapshot(opened: ChatOpened) -> ChatSnapshot {
    match opened {
        ChatOpened::Snapshot(snapshot) => *snapshot,
        other => panic!("not a snapshot: {other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn one_that_ended_as_it_was_taken_up_is_shown_with_its_past() {
    for does_account_stop in [false, true] {
        let given = Given::over(3, does_account_stop).await;
        let shown = snapshot(given.open().await.opened);
        assert_eq!(said(&shown.items), words(1..=3));
        assert!(!shown.status.is_live);
        assert_eq!(shown.earlier, None);
        // From Codex, unless its Linux is off.
        assert_eq!(shown.kept.is_some(), does_account_stop);
        let asked = given.account.asked();
        assert_eq!(asked.is_empty(), does_account_stop);
        let is_look = |method: &String| method.ends_with("/list");
        assert!(asked.iter().all(is_look), "nothing opens it: {asked:?}");
    }
}

/// As when the computer slept, say: its Linux runs, and nothing comes from it.
#[tokio::test]
async fn one_that_codex_says_nothing_of_is_shown_as_it_was_kept() {
    let given = Given::over(3, false).await;
    given.account.has(Trouble::IsSilent);
    let shown = snapshot(given.open().await.opened);
    assert_eq!(said(&shown.items), words(1..=3));
    assert!(shown.kept.is_some(), "it says that it is a copy");
}

#[tokio::test(start_paused = true)]
async fn a_long_one_goes_on_behind_what_is_shown_first() {
    let given = Given::over(80, true).await;
    let shown = snapshot(given.open().await.opened);
    assert_eq!(shown.items.len(), SNAPSHOT_ITEMS);
    let query = ChatItemsQuery {
        chat: given.talk.now().chat,
        cursor: shown.earlier.unwrap(),
        limit: None,
    };
    let before = given.chats.items(&window(), query).await.unwrap();
    assert_eq!(before.earlier, None);
    assert!(before.kept.is_some(), "it says that it is a copy");
    assert_eq!(said(&[before.items, shown.items].concat()), words(1..=80));
}

#[tokio::test(start_paused = true)]
async fn a_window_that_has_it_open_keeps_what_it_read() {
    let mut rig = Rig::new();
    let talk = rig.start(new());
    let recording = Recording::of(LEFT).breaking();
    let mut told = turn(1, "a long answer", &[answered("answer-1", "word0 word1")]);
    told["id"] = json!(recording.turn());
    let account = Account::of(&recording.thread(), vec![told]);
    let playing = tokio::spawn(play(rig.relay().await, recording));
    talk.is_open().await;
    let given = Given::new(rig, talk, account);
    let mut open = given.open().await;
    given.talk.say("k1", "a long answer").await;
    playing.await.unwrap().checked();

    // Somebody stops the account before another relay of it is opened.
    given.rig.accounts.go_down();
    given.account.stop();
    let shown = loop {
        let push = timeout(Duration::from_secs(120), open.next()).await;
        if let ChatPush::Opened(opened) = push.unwrap().expect("it is shown anew") {
            break snapshot(opened);
        }
    };
    assert!(!shown.status.is_live);
    assert_eq!(
        said(&shown.items),
        ["person: a long answer", "codex: word0 word1"]
    );
}
