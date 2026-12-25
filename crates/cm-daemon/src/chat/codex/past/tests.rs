use std::collections::BTreeMap;
use std::sync::Arc;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_proto::ViewerPlace;
use cm_proto::chat::limits::MAX_PAGE_ITEMS;
use cm_proto::chat::{
    CannotResume, ChatImageQuery, ChatItemsQuery, ChatOpened, ImageType, ItemBody, OpenChat,
};
use cm_proto::chat_desktop::{AskChat, ChatQuestion};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::testing::{Account, THREAD, Trouble, said, service, turns, words};
use super::*;
use crate::chat::viewers::Viewer;
use crate::codex::official::{answered, ran, turn};

/// The conversation of one account, which nobody has open, and those who look at it.
struct Given {
    account: Arc<Account>,
    chats: Arc<ChatService>,
    _hosts: tempfile::TempDir,
}

fn chat() -> ChatRef {
    ChatRef {
        instance: cm_proto::chat::InstanceId::from(uuid::Uuid::nil()),
        session: THREAD.to_owned(),
    }
}

fn window() -> Viewer {
    let capabilities = [Capability::V1, Capability::DESKTOP].concat();
    Viewer::window("window-1", ViewerPlace::Tab, 1, capabilities)
}

fn phone(more: &[Capability]) -> Viewer {
    Viewer::phone("phone-1", None, [Capability::V1, more].concat())
}

impl Given {
    fn with(turns: Vec<Value>) -> Self {
        let account = Account::with(turns);
        let hosts = tempfile::tempdir().unwrap();
        let chats = service(&account, hosts.path());
        Self {
            account,
            chats,
            _hosts: hosts,
        }
    }

    async fn open(&self) -> Result<ChatSnapshot, ApiError> {
        let request = OpenChat {
            chat: chat(),
            epoch: None,
            after: None,
        };
        let watch = self.chats.open(window(), request).await?;
        match watch.opened {
            ChatOpened::Snapshot(snapshot) => Ok(*snapshot),
            other => panic!("not a snapshot: {other:?}"),
        }
    }

    async fn page(&self, cursor: &str, limit: u32) -> Result<ChatItemsPage, ApiError> {
        let query = ChatItemsQuery {
            chat: chat(),
            cursor: cursor.to_owned(),
            limit: Some(limit),
        };
        self.chats.items(&window(), query).await
    }

    /// Image `id` from `offset` on, with what kind it is.
    async fn image(&self, id: &str, offset: u32) -> Result<(ImageType, Vec<u8>), ErrorCode> {
        let query = ChatImageQuery {
            chat: chat(),
            image: id.to_owned(),
            offset,
        };
        let read = self.chats.image(query).await.map_err(|error| error.code)?;
        assert_eq!(read.next, None);
        Ok((read.media_type, STANDARD.decode(read.data).unwrap()))
    }

    /// What the subagent did that `item` started, as `viewer` is told.
    async fn subagent(&self, viewer: &Viewer, item: &str) -> Result<Value, ApiError> {
        let ask = AskChat {
            chat: chat(),
            question: ChatQuestion::ReadSubagent { item: item.into() },
        };
        let mut replies = self.chats.ask(viewer, ask).await?.replies;
        assert_eq!(replies.len(), 1);
        let reply = replies.remove(0);
        assert_eq!(reply["type"], "subagent");
        Ok(reply["task"].clone())
    }

    /// The whole text of `item`, piece by piece, as `viewer` is given it.
    async fn text(&self, viewer: &Viewer, item: &ChatItem) -> Result<String, ApiError> {
        let mut whole = String::new();
        let mut offset = 0;
        loop {
            let query = ItemTextQuery {
                chat: chat(),
                item: item.id.clone(),
                offset,
            };
            let page = self.chats.item_text(viewer, query).await?;
            whole.push_str(&page.text);
            match page.next {
                Some(next) => offset = next,
                None => return Ok(whole),
            }
        }
    }
}

#[tokio::test]
async fn it_is_read_from_codex_while_its_linux_runs() {
    let given = Given::with(turns(3));
    given.account.keep();
    let snapshot = given.open().await.unwrap();
    assert_eq!(said(&snapshot.items), words(1..=3));
    assert_eq!(snapshot.provider, Provider::Codex);
    assert_eq!(snapshot.title, "Login");
    // As this computer names it.
    assert_eq!(snapshot.cwd, r"C:\Users\me\app");
    assert_eq!(
        snapshot.status.cannot_send,
        Some(CannotSend::NotRunning),
        "it goes on once somebody takes it up"
    );
    assert_eq!(snapshot.status.cannot_resume, None);
    assert_eq!((snapshot.earlier, snapshot.kept), (None, None));
    let asked = given.account.asked();
    assert!(asked.iter().all(|method| method.ends_with("/list")));
}

#[tokio::test]
async fn while_its_linux_is_off_what_was_kept_reads_the_same() {
    let given = Given::with(turns(3));
    let official = given.open().await.unwrap();
    given.account.keep();
    given.account.stop();
    given.account.asked();
    let kept = given.open().await.unwrap();
    assert_eq!(kept.items, official.items);
    assert_eq!((&kept.title, &kept.cwd), (&official.title, &official.cwd));
    assert_eq!(kept.status, official.status);
    let copy = kept.kept.expect("it says that it is a copy");
    assert!(!copy.is_cut);
    assert_eq!(given.account.asked(), [""; 0], "nothing is started");
}

#[tokio::test]
async fn where_nothing_was_kept_it_says_what_keeps_it_away() {
    let given = Given::with(turns(3));
    for code in [
        ErrorCode::CodexServerFailed,
        ErrorCode::CodexConversationMissing,
    ] {
        given.account.has(Trouble::Refuses(code));
        assert_eq!(given.open().await.unwrap_err().code, code);
    }
    given.account.stop();
    let error = given.open().await.unwrap_err();
    assert_eq!(error.code, ErrorCode::InstanceNotRunning);
    let account = chat().instance.to_string();
    assert_eq!(error.param("account"), Some(account.as_str()));
}

#[tokio::test]
async fn a_page_of_the_copy_goes_on_where_one_from_codex_ended() {
    let given = Given::with(turns(12));
    given.account.keep();
    let newest = given.page("hn", 5).await.unwrap();
    let cursor = newest.earlier.clone().unwrap();
    let official = given.page(&cursor, 5).await.unwrap();
    given.account.stop();
    let mut kept = given.page(&cursor, 5).await.unwrap();
    assert_eq!(kept.items, official.items);
    assert_eq!(kept.earlier, official.earlier);
    assert_eq!(
        (official.kept.is_some(), kept.kept.is_some()),
        (false, true)
    );

    let mut read = newest.items;
    loop {
        read.splice(0..0, kept.items);
        match kept.earlier {
            Some(cursor) => kept = given.page(&cursor, 5).await.unwrap(),
            None => break,
        }
    }
    assert_eq!(said(&read), words(1..=12));
}

#[tokio::test]
async fn what_there_was_no_room_for_is_away_until_codex_can_be_asked() {
    let given = Given::with(turns(4));
    given.account.keep_within(1);
    given.account.stop();
    let newest = given.open().await.unwrap();
    assert_eq!(said(&newest.items), words([4]));
    assert!(newest.kept.unwrap().is_cut);
    let cursor = newest.earlier.unwrap();
    let error = given.page(&cursor, 50).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::InstanceNotRunning);
    assert!(error.param("account").is_some());
}

/// Ten thousand messages: its newest page takes no longer for all that came before.
#[tokio::test]
async fn the_newest_page_of_a_very_long_one_is_soon_there() {
    let given = Given::with(turns(5_000));
    given.account.keep();
    for is_off in [false, true] {
        if is_off {
            given.account.stop();
        }
        let mut soonest = Duration::MAX;
        // One of them, whatever else the computer does meanwhile.
        for _ in 0..5 {
            let began = Instant::now();
            let newest = given.open().await.unwrap();
            soonest = soonest.min(began.elapsed());
            assert!(said(&newest.items).ends_with(&words([4_999, 5_000])));
            assert!(newest.earlier.is_some());
            // A full page, for which five turns are read, then ten, then twenty at a time.
            assert_eq!(newest.items.len(), MAX_PAGE_ITEMS as usize);
            assert_eq!(newest.kept.is_some(), is_off);
            let asked = given.account.asked();
            assert!(asked.len() <= 5, "{asked:?}");
        }
        assert!(soonest < Duration::from_secs(1), "{soonest:?}");
    }
}

#[tokio::test]
async fn no_cursor_of_another_kind_leads_anywhere() {
    let given = Given::with(turns(2));
    for cursor in ["h1.0.0", "o7"] {
        let error = given.page(cursor, 5).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest, "{cursor}");
    }
    // One of a turn that was taken back since, and others came after it.
    let gone = given.page("hb.u-01a2a5b1-0001-7fff-8000-000000000000", 5);
    assert_eq!(gone.await.unwrap(), empty());
}

#[tokio::test]
async fn one_that_codex_has_no_more_is_read_and_not_taken_up() {
    let given = Given::with(turns(2));
    given.account.keep();
    let missing = Trouble::Refuses(ErrorCode::CodexConversationMissing);
    given.account.has(missing);
    let snapshot = given.open().await.unwrap();
    assert_eq!(said(&snapshot.items), words(1..=2));
    let blocked = Some(CannotResume::Missing);
    assert_eq!(snapshot.status.cannot_resume, blocked);

    // It stays so while nobody can be asked.
    given.account.unlist();
    given.account.stop();
    let snapshot = given.open().await.unwrap();
    assert_eq!(snapshot.status.cannot_resume, blocked);
    assert_eq!(snapshot.title, "Login");
    assert_eq!(given.chats.resume_block(&chat()).await, blocked);
}

#[tokio::test]
async fn one_in_the_archive_is_read_and_says_so() {
    let given = Given::with(turns(2));
    given.account.keep();
    if let Some(row) = &mut *given.account.row.lock().unwrap() {
        row.is_archived = true;
        row.title = Some("Sign-in page".to_owned());
    }
    for is_off in [false, true] {
        if is_off {
            given.account.stop();
        }
        let snapshot = given.open().await.unwrap();
        assert_eq!(said(&snapshot.items), words(1..=2));
        assert_eq!(snapshot.status.cannot_resume, Some(CannotResume::Archived));
        // It was named after the copy was made.
        assert_eq!(snapshot.title, "Sign-in page");
    }
    let blocked = Some(CannotResume::Archived);
    assert_eq!(given.chats.resume_block(&chat()).await, blocked);
}

#[tokio::test]
async fn it_is_taken_up_in_its_own_account_and_folder() {
    let given = Given::with(turns(1));
    let plan = given.chats.plan(&chat(), None).await.unwrap();
    assert_eq!(plan.owner, model_id(chat().instance));
    assert_eq!(plan.cwd, r"C:\Users\me\app");
    assert_eq!(plan.last.provider, cm_model::Provider::Codex);
    assert_eq!(given.chats.resume_block(&chat()).await, None);
    // No Claude Code is asked whether it has it open.
    assert_eq!(given.chats.held_elsewhere(&chat()).await, None);
}

/// It ended before its past came, but for the last of it.
#[tokio::test]
async fn what_memory_has_too_is_in_the_snapshot_once() {
    let given = Given::with(turns(3));
    let whole = given.open().await.unwrap();
    let mut own = whole.items[whole.items.len() - 2..].to_vec();
    own.push(ChatItem {
        id: "n-1".to_owned(),
        body: ItemBody::Notice {
            code: "relinking".to_owned(),
            params: BTreeMap::new(),
        },
        ..own[1].clone()
    });
    for (item, order) in own.iter_mut().zip(70..) {
        item.order = order;
    }
    let mut snapshot = ChatSnapshot {
        items: own.clone(),
        earlier: Some("hn".to_owned()),
        ..whole.clone()
    };
    given.chats.give_past(&mut snapshot).await;
    let ids =
        |items: &[ChatItem]| -> Vec<String> { items.iter().map(|item| item.id.clone()).collect() };
    let expected = [ids(&whole.items), vec!["n-1".to_owned()]].concat();
    assert_eq!(ids(&snapshot.items), expected);
    assert!(snapshot.items.iter().map(|item| item.order).eq(0..10));
    assert_eq!(snapshot.earlier, None);

    // Nobody can read it: what memory has is better than nothing.
    given.account.stop();
    let mut snapshot = ChatSnapshot {
        items: own.clone(),
        earlier: Some("hn".to_owned()),
        ..whole
    };
    given.chats.give_past(&mut snapshot).await;
    assert_eq!(snapshot.items, own);
    assert_eq!(snapshot.earlier.as_deref(), Some("hn"));
}

#[tokio::test]
async fn a_long_text_is_there_in_full() {
    let answer = "What the build said.\n".repeat(15_000);
    let printed = "compiling\n".repeat(4_000);
    let items = [
        ran("call-1", "make", &printed),
        answered("answer-1", &answer),
    ];
    let given = Given::with(vec![turn(1, "Why does it fail?", &items)]);
    given.account.keep();
    for is_off in [false, true] {
        if is_off {
            given.account.stop();
        }
        let items = given.open().await.unwrap().items;
        let [_, call, reply, _] = &items[..] else {
            panic!("a question, a command, an answer and an end: {items:?}");
        };
        assert_eq!(given.text(&window(), call).await.unwrap(), printed);
        assert_eq!(given.text(&window(), reply).await.unwrap(), answer);
        assert_eq!(given.text(&phone(&[]), reply).await.unwrap(), answer);
        let barred = given.text(&phone(&[]), call).await.unwrap_err();
        assert_eq!(barred.param("what"), Some("item"));
        let full = phone(&[Capability::FullItems]);
        assert_eq!(given.text(&full, call).await.unwrap(), printed);
        let whole = given.chats.whole_item(&chat(), &call.id).await;
        assert_eq!(whole.map(|item| item.body), Some(call.body.clone()));
        // What of it a phone may read whole goes by what it is, which its id does not say.
        for item in [call, reply] {
            let known = given.chats.held_item(&chat(), &item.id).await;
            assert_eq!(known.map(|known| known.body), Some(item.body.clone()));
        }
    }
}

/// No conversation runs to ask: the account's relay reads it, by its own name or by its message.
#[tokio::test]
async fn a_picture_of_an_old_message_comes_through_its_account() {
    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nwhat the model was shown";
    const MESSAGE: &str = "01a2a5b0-0001-7000-8000-000000000001";
    let given = Given::with(turns(1));
    given.account.shows("img-0a", 0, PNG);
    given.account.shows(MESSAGE, 2, PNG);
    for id in ["img-0a", &format!("i-{MESSAGE}-2")] {
        assert_eq!(given.image(id, 0).await, Ok((ImageType::Png, PNG.to_vec())));
        assert_eq!(given.account.asked(), ["read_image"]);
        // As a viewer that asks for more of it does: it is not read again.
        let rest = given.image(id, 8).await;
        assert_eq!(rest, Ok((ImageType::Png, PNG[8..].to_vec())));
        assert!(given.account.asked().is_empty());
    }

    // One that it does not have, and one by a name that none can have.
    assert_eq!(given.image("img-0b", 0).await, Err(ErrorCode::NotFound));
    assert_eq!(given.account.asked(), ["read_image"]);
    let odd = given.image("i-/etc/passwd-0", 0).await;
    assert_eq!(odd, Err(ErrorCode::NotFound));
    assert!(given.account.asked().is_empty());
}

/// A copy has none, and nobody starts Linux for one: the double would not let them.
#[tokio::test]
async fn a_picture_waits_for_its_linux() {
    let given = Given::with(turns(1));
    given.account.keep();
    given.account.shows("img-0a", 0, b"\x89PNG\r\n\x1a\n");
    given.account.stop();
    assert_eq!(
        given.image("img-0a", 0).await,
        Err(ErrorCode::InstanceNotRunning)
    );
}

/// One of a page that is read: nobody has the conversation open.
#[tokio::test]
async fn what_a_subagent_did_is_read_from_its_own_conversation() {
    let its = "01a2a5b0-0000-7000-8000-00000000000b";
    let starts = json!({
        "type": "subAgentActivity", "id": "call-1", "kind": "started", "agentThreadId": its,
        "agentPath": "/root/counter", "model": "gpt-6.2-sol", "reasoningEffort": "low",
    });
    let items = [starts, answered("answer-1", "Counting")];
    let given = Given::with(vec![turn(1, "Count the files", &items)]);
    given.account.keep();
    let printed = ran("call-1", "ls", "one\ntwo\n");
    let did = [printed, answered("answer-2", "Two files")];
    given
        .account
        .has_subagent(its, vec![turn(2, "Count", &did)]);

    let snapshot = given.open().await.unwrap();
    let is_tool = |item: &&ChatItem| matches!(item.body, ItemBody::Tool(_));
    let call = snapshot.items.iter().find(is_tool).unwrap().id.clone();
    let task = given.subagent(&window(), &call).await.unwrap();
    assert_eq!(
        (&task["id"], &task["title"]),
        (&json!(call), &json!("counter"))
    );
    assert_eq!(
        (&task["state"], &task["result"]),
        (&json!("done"), &json!("Two files"))
    );
    assert_eq!(task["steps"][0]["output"], "one\ntwo\n");
    let asked = given.account.asked();
    assert!(asked.iter().all(|method| method.ends_with("/list")));

    let answer = &snapshot
        .items
        .iter()
        .find(|item| !is_tool(item))
        .unwrap()
        .id;
    assert_eq!(
        given.subagent(&window(), answer).await.unwrap(),
        Value::Null
    );
    let refused = given.subagent(&phone(&[]), &call).await.unwrap_err();
    assert_eq!(refused.param("reason"), Some("unsupported"));
    // What was kept has nothing of it, and says so.
    given.account.stop();
    let error = given.subagent(&window(), &call).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::InstanceNotRunning);
}

fn reader(account: &Arc<Account>, is_open: bool, patience: Duration) -> Reader {
    Reader {
        source: account.source(),
        account: model_id(chat().instance),
        thread: THREAD.to_owned(),
        is_open,
        runtime: Handle::current(),
        patient_until: Instant::now() + patience,
    }
}

async fn newest(reader: Reader) -> Answer<Option<PastPage>> {
    let read = move || reader.read(&mut None, |past, ask| past.page(None, None, ask));
    tokio::task::spawn_blocking(read).await.unwrap().unwrap()
}

#[tokio::test]
async fn codex_is_not_waited_out_where_there_is_a_copy() {
    let account = Account::with(turns(2));
    account.keep();
    account.has(Trouble::IsSilent);
    let read = newest(reader(&account, false, Duration::from_millis(50))).await;
    let (_, why) = read.copy.unwrap();
    assert_eq!(why.code, ErrorCode::GuestUnreachable);
    assert_eq!(said(&read.found.unwrap().items), words(1..=2));
}

#[tokio::test]
async fn one_that_somebody_has_open_is_never_opened_to_be_read() {
    for is_open in [false, true] {
        let account = Account::with(Vec::new());
        newest(reader(&account, is_open, PATIENCE)).await;
        let asked = account.asked();
        // Codex may know nothing of one that it did not open since it was copied here.
        assert_eq!(asked.contains(&"thread/resume".to_owned()), !is_open);
        assert_eq!(asked.contains(&"thread/unsubscribe".to_owned()), !is_open);
    }
}
