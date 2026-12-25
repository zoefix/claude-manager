//! The tools' turns and checks, with Linux played by a reader that sends a small page when let
//! through: one page at a time per account and two in all, a call waiting only a while for its
//! turn; a call checked again for the same person once it has its turn and before it sends;
//! the account going with the page under a name the server takes.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_model::{
    Environment as AccountEnvironment, InstanceId, InstanceName, Locale, Resources, Timezone,
};
use cm_store::{NewInstanceRecord, Store};
use futures::future::BoxFuture;
use jiff::Timestamp;
use serde_json::{Value, json};
use tokio::sync::{Semaphore, mpsc};
use tokio_util::sync::CancellationToken;

use crate::events::EventBus;
use crate::mcp::{GuestPipe, GuestProcess, Launcher};
use crate::share_pages::stand_in::StandIn;
use crate::share_pages::{SERVER_ID, SharePages, messages};
use crate::store_handle::StoreHandle;

const BODY: &[u8] = b"<h1>demo</h1>";

fn frame(tag: u8, payload: &[u8]) -> Vec<u8> {
    let mut bytes = vec![tag];
    bytes.extend_from_slice(&u32::try_from(payload.len()).unwrap().to_be_bytes());
    bytes.extend_from_slice(payload);
    bytes
}

/// What the reader writes for a folder with `index.html` and a skipped `.env`.
fn page() -> Vec<u8> {
    let mut file = (BODY.len() as u64).to_be_bytes().to_vec();
    file.extend_from_slice(b"index.html");
    [
        frame(b'K', b"dir"),
        frame(b'S', b".env"),
        frame(b'F', &file),
        frame(b'D', BODY),
        frame(b'Z', b""),
    ]
    .concat()
}

/// Linux running the reader: says when it starts, then sends the page once let through.
struct Reader {
    started: mpsc::UnboundedSender<()>,
    gate: Arc<Semaphore>,
}

impl Reader {
    /// A reader that sends at once.
    fn open() -> Self {
        let (started, _) = mpsc::unbounded_channel();
        Self {
            started,
            gate: Arc::new(Semaphore::new(1)),
        }
    }

    /// A reader that waits until its gate gets a permit, and how to see it start.
    fn held() -> (Arc<Self>, mpsc::UnboundedReceiver<()>) {
        let (started, starts) = mpsc::unbounded_channel();
        let reader = Self {
            started,
            gate: Arc::new(Semaphore::new(0)),
        };
        (Arc::new(reader), starts)
    }

    fn let_through(&self) {
        self.gate.add_permits(1);
    }
}

impl Launcher for Reader {
    fn launch(&self, _argv: Vec<String>) -> BoxFuture<'static, Result<GuestPipe, String>> {
        Box::pin(async { Err("only the reader runs here".to_owned()) })
    }

    fn spawn(&self, _argv: Vec<String>) -> BoxFuture<'static, Result<GuestProcess, String>> {
        let (input, _) = mpsc::channel(1);
        let (events, output) = mpsc::channel(8);
        let (started, gate) = (self.started.clone(), Arc::clone(&self.gate));
        tokio::spawn(async move {
            let _ = started.send(());
            if gate.acquire().await.is_err() {
                return;
            }
            let _ = events
                .send(cm_ssh::ProcessEvent::Stdout(Bytes::from(page())))
                .await;
            let _ = events
                .send(cm_ssh::ProcessEvent::Exit(cm_ssh::Exit::Code(0)))
                .await;
        });
        Box::pin(async move {
            Ok(GuestProcess {
                input,
                output,
                close: CancellationToken::new(),
            })
        })
    }
}

struct Setup {
    pages: Arc<SharePages>,
    server: Arc<StandIn>,
    store: StoreHandle,
    accounts: [InstanceId; 3],
}

async fn setup(wait: Duration) -> Setup {
    let mut store = Store::open_in_memory().unwrap();
    let accounts = ["Work\u{2028}Space", "Home", "Lab"].map(|name| {
        let id = InstanceId::generate();
        store
            .create_instance(NewInstanceRecord {
                id,
                name: InstanceName::parse(name).unwrap(),
                color: None,
                proxy_id: None,
                environment: AccountEnvironment {
                    timezone: Timezone::utc(),
                    locale: Locale::parse("en_US.UTF-8").unwrap(),
                },
                resources: Resources::DEFAULT,
                hardware: cm_model::HardwareProfile::default(),
                share_sessions: false,
                sync_host_sessions: false,
                claude_version: None,
                disk_location: None,
                has_claude: true,
                has_codex: false,
                created_at: Timestamp::UNIX_EPOCH,
            })
            .unwrap();
        id
    });
    let store = StoreHandle::new(store);
    let server = Arc::new(StandIn::new(64 * 1024));
    let pages = SharePages::waiting(
        store.clone(),
        EventBus::new(),
        Arc::<StandIn>::clone(&server),
        wait,
    );
    Setup {
        pages,
        server,
        store,
        accounts,
    }
}

fn demo() -> Value {
    json!({"title": "Demo", "path": "/srv/site"})
}

async fn publish(
    pages: &Arc<SharePages>,
    account: InstanceId,
    reader: &Reader,
) -> Result<Value, String> {
    pages.publish(account, "/", reader, demo()).await
}

fn publish_held(
    pages: &Arc<SharePages>,
    account: InstanceId,
    reader: &Arc<Reader>,
) -> tokio::task::JoinHandle<Result<Value, String>> {
    let (pages, reader) = (Arc::clone(pages), Arc::clone(reader));
    tokio::spawn(async move { publish(&pages, account, &reader).await })
}

#[tokio::test]
async fn each_account_publishes_one_page_at_a_time_and_two_go_at_once() {
    let Setup {
        pages,
        server,
        accounts: [work, home, lab],
        ..
    } = setup(Duration::from_millis(300)).await;
    let open = Reader::open();

    let (reader, mut started) = Reader::held();
    let first = publish_held(&pages, work, &reader);
    started.recv().await.unwrap();
    assert_eq!(
        publish(&pages, work, &open).await.unwrap_err(),
        messages::BUSY,
        "the same account waits a while, then is told to try again"
    );
    let published = publish(&pages, home, &open).await.unwrap();
    assert_eq!(published["skipped"], json!([".env"]));
    let id = published["id"].as_str().unwrap().to_owned();
    let new_content = json!({"page": id, "html": "<p>v2</p>"});
    assert_eq!(
        pages
            .update(work, "/", &open, new_content.clone())
            .await
            .unwrap_err(),
        messages::BUSY,
        "new content takes a turn too"
    );
    let renamed = pages
        .update(work, "/", &open, json!({"page": id, "title": "Renamed"}))
        .await
        .unwrap();
    assert_eq!(renamed["title"], "Renamed", "a new title needs no turn");

    let (other, mut other_started) = Reader::held();
    let second = publish_held(&pages, home, &other);
    other_started.recv().await.unwrap();
    assert_eq!(
        publish(&pages, lab, &open).await.unwrap_err(),
        messages::BUSY,
        "two pages at once in all"
    );

    reader.let_through();
    other.let_through();
    first.await.unwrap().unwrap();
    second.await.unwrap().unwrap();
    assert!(pages.update(home, "/", &open, new_content).await.is_ok());
    assert_eq!(server.pages().len(), 3);

    // A call cancelled while its page is read gives its turn back.
    let (reader, mut started) = Reader::held();
    let cancelled = publish_held(&pages, lab, &reader);
    started.recv().await.unwrap();
    cancelled.abort();
    assert!(cancelled.await.unwrap_err().is_cancelled());
    publish(&pages, lab, &open).await.unwrap();
}

#[tokio::test]
async fn a_call_is_checked_again_for_the_same_person_before_it_sends() {
    let Setup {
        pages,
        server,
        store,
        accounts: [work, ..],
    } = setup(Duration::from_secs(30)).await;
    for is_someone_else in [false, true] {
        let (reader, mut started) = Reader::held();
        let call = publish_held(&pages, work, &reader);
        started.recv().await.unwrap();
        let expected = if is_someone_else {
            server.sign_in_as("user-2");
            messages::SOMEONE_ELSE
        } else {
            server.sign_out();
            messages::SIGNED_OUT
        };
        reader.let_through();
        assert_eq!(call.await.unwrap().unwrap_err(), expected);
        assert_eq!(server.counts(), (0, 0, 0), "nothing was sent");
        server.sign_in_as("user-1");
    }

    let (reader, mut started) = Reader::held();
    let call = publish_held(&pages, work, &reader);
    started.recv().await.unwrap();
    store
        .call(move |store| store.set_mcp_enabled(SERVER_ID, work, false))
        .await
        .unwrap();
    reader.let_through();
    assert_eq!(call.await.unwrap().unwrap_err(), messages::TURNED_OFF);
    store
        .call(move |store| store.set_mcp_enabled(SERVER_ID, work, true))
        .await
        .unwrap();

    // Someone else signs in while a call waits for its turn: it never reads the page.
    let (reader, mut started) = Reader::held();
    let first = publish_held(&pages, work, &reader);
    started.recv().await.unwrap();
    let (waiting_reader, mut waiting_started) = Reader::held();
    let waiting = publish_held(&pages, work, &waiting_reader);
    while pages.slots.users(work) < 2 {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    server.sign_in_as("user-2");
    reader.let_through();
    assert_eq!(first.await.unwrap().unwrap_err(), messages::SOMEONE_ELSE);
    assert_eq!(waiting.await.unwrap().unwrap_err(), messages::SOMEONE_ELSE);
    assert!(waiting_started.try_recv().is_err(), "not read");
    assert_eq!(server.counts(), (0, 0, 0));

    // The same person all along: published, from the account under a name the server takes.
    let published = publish(&pages, work, &Reader::open()).await.unwrap();
    assert!(
        published["message"]
            .as_str()
            .unwrap()
            .contains("Left out 1 hidden entry"),
        "{published}"
    );
    let stored = server.pages();
    let account = stored[0].0.account.as_ref().unwrap();
    assert_eq!(
        (account.id.as_str(), account.name.as_str()),
        (work.to_string().as_str(), "WorkSpace")
    );
}
