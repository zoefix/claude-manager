//! Everything phone remote control's tests stand on: the subsystem started on fakes, a relay
//! in memory, an account server in memory and phones built from `cm_remote`.

pub(crate) mod accounts;
pub(crate) mod chats;
pub(crate) mod crew;
pub(crate) mod desktop;
pub(crate) mod doing;
pub(crate) mod leaky;
pub(crate) mod lists;
pub(crate) mod machine;
pub(crate) mod phone;
pub(crate) mod presence;
pub(crate) mod relay;
pub(crate) mod secrets;
pub(crate) mod server;

use std::sync::Arc;
use std::time::Duration;

use cm_model::Preferences;
use cm_platform::{MemoryStore, SecretStore};
use cm_proto::{Event, PairingView, RemoteStatus};
use cm_remote::Received;
use cm_store::Store;
use tokio::sync::{broadcast, watch};
use tokio_util::sync::CancellationToken;

use self::phone::FakePhone;
use self::presence::ScriptedPresence;
use self::relay::{FakeRelay, RelayConn};
use self::server::{COMPUTER, FakeServer, SERVER};
use super::api::{NoChats, Notes, Shared};
use super::awake::{TurnSource, Turns};
use super::power::Simulated;
use super::relay::Backoff;
use super::secrets::PhoneId;
use super::service::{PhoneServices, Unsupported};
use super::{Remote, Setup};
use crate::connection::ConnectionId;
use crate::events::EventBus;
use crate::remote::presence::Confirmed;
use crate::store_handle::StoreHandle;

/// The app's one connection to the daemon.
pub(crate) const APP: ConnectionId = ConnectionId::for_tests(0);
/// Some other program's.
pub(crate) const OTHER: ConnectionId = ConnectionId::for_tests(1);
/// What `remote.setEnabled` hands the subsystem once the system verified the person.
pub(crate) const VERIFIED: Option<Confirmed> = Some(Confirmed::BySystem);

/// `remote.pairAnswer` allowing the phone that asks.
pub(crate) fn allow() -> cm_proto::AnswerPairing {
    cm_proto::AnswerPairing {
        allow: true,
        can_use_full_access: false,
    }
}

/// `remote.pairAnswer` refusing it.
pub(crate) fn refuse() -> cm_proto::AnswerPairing {
    cm_proto::AnswerPairing {
        allow: false,
        can_use_full_access: false,
    }
}

struct TestTurns(watch::Sender<Turns>);

impl TurnSource for TestTurns {
    fn turns(&self) -> watch::Receiver<Turns> {
        self.0.subscribe()
    }
}

pub(crate) struct Harness {
    pub(crate) remote: Remote,
    pub(crate) server: Arc<FakeServer>,
    pub(crate) relay: FakeRelay,
    pub(crate) secrets: Arc<dyn SecretStore>,
    pub(crate) store: StoreHandle,
    pub(crate) events: broadcast::Receiver<Event>,
    pub(crate) preferences: watch::Sender<Preferences>,
    pub(crate) turns: watch::Sender<Turns>,
    pub(crate) power: Simulated,
    /// Says yes unless a test scripts something else.
    pub(crate) presence: ScriptedPresence,
    pub(crate) shutdown: CancellationToken,
}

pub(crate) struct Options {
    pub(crate) is_enabled: bool,
    pub(crate) secrets: Arc<dyn SecretStore>,
    pub(crate) store: StoreHandle,
    pub(crate) server: Arc<FakeServer>,
    pub(crate) services: Box<dyn PhoneServices>,
    pub(crate) shared: Arc<Shared>,
    pub(crate) desk: Arc<dyn super::push::Desk>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            is_enabled: true,
            secrets: Arc::new(MemoryStore::new()),
            store: StoreHandle::new(Store::open_in_memory().expect("a database")),
            server: Arc::new(FakeServer::signed_in()),
            services: Box::new(Unsupported::new("Studio".to_owned())),
            shared: Arc::new(Shared {
                chats: Arc::new(NoChats::new()),
                machine: Arc::new(chats::FakeMachine::default()),
                notes: Arc::new(Notes::default()),
                accounts: Arc::new(crate::remote::accounts::NoAccounts::default()),
                crews: Arc::new(crate::remote::crew::NoCrews::default()),
                lists: Arc::new(lists::FakeLists::default()).feeds(),
                answers: crate::remote::api::Answers::default(),
                terminals: std::sync::Arc::default(),
            }),
            desk: Arc::new(super::push::Away),
        }
    }
}

impl Harness {
    pub(crate) async fn start() -> Self {
        Self::with(Options::default()).await
    }

    pub(crate) async fn with(options: Options) -> Self {
        // `RUST_LOG=cm_daemon::remote=debug` shows what the subsystem did.
        let _ = tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
            .with_test_writer()
            .try_init();
        let (transport, relay) = relay::pair();
        let events = EventBus::new();
        let subscribed = events.subscribe();
        let preferences = watch::Sender::new(Preferences {
            phone_remote: options.is_enabled,
            ..Preferences::default()
        });
        let turns = watch::Sender::new(Turns::default());
        let power = Simulated::default();
        let presence = ScriptedPresence::default();
        let shutdown = CancellationToken::new();
        let remote = Remote::start_with(
            Setup {
                server: Arc::clone(&options.server) as Arc<dyn super::server::MemberServer>,
                secrets: Arc::clone(&options.secrets),
                store: options.store.clone(),
                events,
                preferences: preferences.subscribe(),
                turns: Arc::new(TestTurns(turns.clone())),
                power: Box::new(power.clone()),
                services: options.services,
                shared: options.shared,
                desk: options.desk,
                presence: Arc::new(presence.clone()),
                shutdown: shutdown.clone(),
            },
            Arc::new(transport),
            // The longest wait each time, so tests know when the next attempt comes.
            Backoff::new(Box::new(|bound| bound)),
        );
        Self {
            remote,
            server: options.server,
            relay,
            secrets: options.secrets,
            store: options.store,
            events: subscribed,
            preferences,
            turns,
            power,
            presence,
            shutdown,
        }
    }

    pub(crate) async fn status(&self) -> RemoteStatus {
        self.remote.status().await.expect("the subsystem answers")
    }

    /// Waits until the status satisfies `wanted`, failing the test after a while.
    pub(crate) async fn until(&self, wanted: impl Fn(&RemoteStatus) -> bool) -> RemoteStatus {
        for _ in 0..500 {
            let status = self.status().await;
            if wanted(&status) {
                return status;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("the status never came: {:?}", self.status().await);
    }

    /// Starts adding a phone; returns the QR text and the relay socket it opened.
    pub(crate) async fn begin(&mut self) -> (String, RelayConn) {
        let qr = self.remote.begin_pairing(APP).await.expect("a QR code");
        let conn = self.relay.connected(COMPUTER).await;
        self.until(|status| status.link.state == cm_proto::RemoteLinkState::Connected)
            .await;
        (qr.qr.expose().to_owned(), conn)
    }

    /// A socket kept open by one paired phone, whatever happens to the pairing offer.
    pub(crate) async fn paired(&mut self) -> (RelayConn, FakePhone) {
        let (_, mut conn) = self.begin().await;
        let mut phone = FakePhone::new(1);
        self.pair(&mut conn, &mut phone).await;
        (conn, phone)
    }

    /// Pairs `phone` through `conn` and returns its id here.
    pub(crate) async fn pair(&mut self, conn: &mut RelayConn, phone: &mut FakePhone) -> PhoneId {
        let qr = self.remote.begin_pairing(APP).await.expect("a QR code");
        let request = phone.scan(qr.qr.expose(), SERVER);
        conn.deliver(phone.device, &request).await;
        Self::reply(conn, phone).await;
        self.until(|status| matches!(status.pairing, Some(PairingView::Requested { .. })))
            .await;
        let view = self
            .remote
            .answer_pairing(allow(), APP)
            .await
            .expect("paired");
        let PairingView::Paired { phone: id, .. } = view else {
            panic!("not paired: {view:?}");
        };
        let (to, answer) = conn.next_data().await;
        assert_eq!(to, phone.device);
        phone.finish_pairing(&answer);
        id.parse().expect("a phone id")
    }

    /// The computer's reply to `phone`'s pairing request, read by the phone; what went to other
    /// phones meanwhile, such as the refusal of an earlier request, is skipped.
    pub(crate) async fn reply(conn: &mut RelayConn, phone: &mut FakePhone) {
        loop {
            let (to, payload) = conn.next_data().await;
            if to == phone.device {
                phone.read_reply(&payload);
                return;
            }
        }
    }

    /// Opens an established session for a paired `phone`.
    pub(crate) async fn connect(&mut self, conn: &mut RelayConn, phone: &mut FakePhone) {
        conn.deliver(phone.device, &phone.open_session()).await;
        let (_, answer) = conn.next_data().await;
        let hello = phone.session_answer(&answer);
        conn.deliver(phone.device, &hello).await;
        let (_, agreement) = conn.next_data().await;
        assert!(matches!(
            phone.receive(&agreement),
            Some(Received::Established { .. })
        ));
    }

    /// Calls `method` and returns the response the phone read.
    pub(crate) async fn call(
        &mut self,
        conn: &mut RelayConn,
        phone: &mut FakePhone,
        method: &str,
        body: &str,
    ) -> cm_remote::Response {
        let frame = phone.request(method, body);
        conn.deliver(phone.device, &frame).await;
        loop {
            let (to, payload) = conn.next_data().await;
            if to != phone.device {
                continue;
            }
            if let Some(Received::Message(cm_remote::Message::Response(response))) =
                phone.receive(&payload)
            {
                return response;
            }
        }
    }

    /// The next `remote.pairing` event.
    pub(crate) async fn next_pairing(&mut self) -> PairingView {
        loop {
            match self.events.recv().await {
                Ok(Event::RemotePairing(view)) => return *view,
                Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => panic!("the events ended"),
            }
        }
    }
}

impl Drop for Harness {
    fn drop(&mut self) {
        self.shutdown.cancel();
    }
}
