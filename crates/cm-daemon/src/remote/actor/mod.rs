//! The one task that owns phone remote control: the relay socket, every phone's sessions, the
//! pairing under way, and keeping the computer awake. Everything reaches it as a message, so
//! nothing is locked; slow work (connecting, the server's HTTP calls) runs in tasks of its own
//! and reports back.

mod answer;
mod commands;
mod confirm;
mod connect;
mod crew;
mod frames;
mod inputs;
mod link;
mod live;
mod notices;
mod pairing;
mod phones;
mod push;
mod push_keys;
mod push_prefs;
mod quota;
mod removals;
mod sleep;
mod switches;
mod transmit;
mod turn;

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use cm_model::Preferences;
use cm_proto::{PairingView, RemoteLinkState, RemoteStatus};
use cm_store::RemotePhoneRecord;
use jiff::Timestamp;
use tokio::sync::{Notify, mpsc, oneshot, watch};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use self::inputs::{
    changed, next_chat_change, next_crew_news, next_power_signal, next_socket_event, sleep_until,
};
use super::Command;
use super::api::{ChatChange, Shared};
use super::awake::{AwakeRule, Turns};
use super::limits::SessionLimits;
use super::link::LinkView;
use super::pace::Budget;
use super::pairing::{Late, Pairing};
use super::peer::Peer;
use super::power::{Power, SleepHold};
use super::presence::Binding;
use super::push::{Desk, Pushes};
use super::relay::{Backoff, SocketEvent, SocketHandle, Transport};
use super::removals::{Outcome, Removals};
use super::secrets::{Pairings, PhoneId};
use super::server::{Member, MemberDevice, MemberServer};
use super::service::PhoneServices;
use super::store::Keep;
use crate::events::EventBus;

pub(crate) use confirm::Target;
pub(crate) use notices::Notice;
pub(crate) use phones::VoidReason;
pub(crate) use transmit::Queued;

const MINUTE: Duration = Duration::from_secs(60);
const RECONCILE_EVERY: Duration = Duration::from_secs(10 * 60);
const HELLO_TIMEOUT: Duration = Duration::from_secs(10);

/// What the subsystem is built from; tests put fakes in.
pub(crate) struct Parts {
    pub(crate) server: Arc<dyn MemberServer>,
    pub(crate) transport: Arc<dyn Transport>,
    pub(crate) keep: Keep,
    pub(crate) events: EventBus,
    pub(crate) preferences: watch::Receiver<Preferences>,
    pub(crate) turns: watch::Receiver<Turns>,
    pub(crate) power: Box<dyn Power>,
    pub(crate) services: Box<dyn PhoneServices>,
    pub(crate) shared: Arc<Shared>,
    pub(crate) desk: Arc<dyn Desk>,
    pub(crate) backoff: Backoff,
    pub(crate) shutdown: CancellationToken,
}

/// What the keychain said about the pairings.
pub(super) enum Secrets {
    /// Not read yet: nothing needed them.
    Unread,
    Read(Option<Pairings>),
    Failed,
}

pub(super) struct Socket {
    pub(super) outgoing: mpsc::Sender<super::relay::Outgoing>,
    pub(super) incoming: mpsc::Receiver<SocketEvent>,
    pub(super) opened: Instant,
    pub(super) hello: Option<link::RelayHello>,
    pub(super) has_presence: bool,
    pub(super) sequence: u32,
    pub(super) sent: VecDeque<transmit::Sent>,
}

pub(super) enum Internal {
    Connected {
        generation: u64,
        result: Result<(SocketHandle, Zeroizing<String>), link::Failure>,
    },
    Devices(Result<Vec<MemberDevice>, cm_proto::ApiError>),
    Pushed {
        phone: PhoneId,
        /// The collapse tag of a notification that was not a withdrawal.
        alert: Option<String>,
        result: Result<(), super::push::send::PushRefusal>,
    },
    /// Where a conversation stands, read for a notification to `phone`.
    Stood {
        phone: PhoneId,
        pending: super::push::Pending,
        state: Option<Box<super::api::ChatState>>,
    },
    /// What 駕駛員 answered last, read for a notification of 協作 to `phone`.
    CrewStood {
        phone: PhoneId,
        pending: super::push::CrewPending,
        line: Option<String>,
    },
    /// How a try to remove a phone that did not pair went.
    Removed {
        device: cm_remote::DeviceId,
        outcome: Outcome,
    },
    /// Where the conversations a Live Activity summary lists stand.
    LiveRead {
        inputs: Box<crate::remote::live::inputs::LiveInputs>,
        states: Vec<Option<super::api::ChatState>>,
        said: crate::remote::live::pace::Said,
        always: bool,
    },
    LiveSent(Result<crate::remote::live::send::LiveAnswer, crate::remote::live::send::LiveRefusal>),
}

pub(super) struct Actor {
    pub(super) server: Arc<dyn MemberServer>,
    pub(super) transport: Arc<dyn Transport>,
    pub(super) keep: Keep,
    pub(super) events: EventBus,
    pub(super) services: Box<dyn PhoneServices>,
    pub(super) shared: Arc<Shared>,
    pub(super) desk: Arc<dyn Desk>,
    pub(super) chat_changes: Option<tokio::sync::broadcast::Receiver<ChatChange>>,
    /// The usage limits the accounts' overview decided to tell.
    pub(super) quota_alerts:
        Option<tokio::sync::broadcast::Receiver<crate::remote::accounts::QuotaAlert>>,
    /// The crew's news, and its conversations the person saw.
    pub(super) crew_news: Option<mpsc::UnboundedReceiver<super::push::crew::News>>,
    pub(super) crew_seen: Option<tokio::sync::broadcast::Receiver<cm_chat_proto::ChatRef>>,
    /// Keeps what was told of goals.
    pub(super) crew_told: mpsc::UnboundedSender<super::push::crew::Told>,
    pub(super) pushes: Pushes,
    pub(super) live: crate::remote::live::Live,
    pub(super) power: Box<dyn Power>,
    pub(super) internal: mpsc::UnboundedSender<Internal>,
    pub(super) wake: Arc<Notify>,

    pub(super) is_enabled: bool,
    pub(super) member: Member,
    pub(super) secrets: Secrets,
    pub(super) rows: BTreeMap<PhoneId, RemotePhoneRecord>,
    /// Pairings no first session confirmed yet, and when they are dropped.
    pub(super) unconfirmed: HashMap<PhoneId, Instant>,
    pub(super) online: HashSet<PhoneId>,
    /// Every phone the relay reports online, paired here or not.
    pub(super) present: HashSet<cm_remote::DeviceId>,
    pub(super) seen: HashMap<PhoneId, Timestamp>,
    pub(super) peers: HashMap<PhoneId, Peer>,
    pub(super) pairing: Option<Pairing>,
    /// The offer of a pairing that ended and went, for requests still on their way.
    pub(super) late: Option<Late>,
    /// Phones that signed in with a QR code here and never paired, to remove from the member.
    pub(super) removals: Removals,
    /// `remote.pairBegin` is asking the server for a code.
    pub(super) is_beginning: bool,
    pub(super) begin_generation: u64,
    pub(super) notices: VecDeque<Notice>,
    /// New-phone notices that came while this computer's own pairing was open.
    pub(super) parked: Vec<Notice>,
    /// The last ticket handed out for the system's verification.
    pub(super) next_ticket: u64,
    /// The verification for the QR code `remote.pairBegin` is about to show.
    pub(super) begin_binding: Option<Binding>,
    pub(super) raise_binding: Option<confirm::RaiseBinding>,

    pub(super) link: LinkView,
    pub(super) backoff: Backoff,
    pub(super) socket: Option<Socket>,
    pub(super) connecting: Option<u64>,
    pub(super) generation: u64,
    /// The next attempt, and whether it renews the token first.
    pub(super) retry: Option<(Instant, bool)>,
    pub(super) last_token: Option<Zeroizing<String>>,

    pub(super) limits: SessionLimits,
    pub(super) budget: Budget,
    pub(super) control: VecDeque<Queued>,
    pub(super) stash: Option<Queued>,
    pub(super) cursor: usize,
    pub(super) transmit_at: Option<Instant>,
    pub(super) flush_token: u64,
    pub(super) flush_waiters: Vec<(u64, Instant, oneshot::Sender<()>)>,

    pub(super) turns: watch::Receiver<Turns>,
    pub(super) awake: AwakeRule,
    pub(super) awake_at: Option<Instant>,
    pub(super) is_keeping_awake: bool,
    pub(super) power_events: Option<mpsc::Receiver<super::power::PowerSignal>>,
    pub(super) sleeping: Option<(u64, Instant, SleepHold)>,

    pub(super) seen_flush_at: Instant,
    pub(super) reconcile_at: Option<Instant>,
    pub(super) published: Option<RemoteStatus>,
    pub(super) published_pairing: Option<PairingView>,
    pub(super) audits: Vec<cm_store::RemoteAuditRecord>,
}

pub(crate) fn spawn(parts: Parts, commands: mpsc::Receiver<Command>) {
    let Parts {
        server,
        transport,
        keep,
        events,
        mut preferences,
        turns,
        power,
        services,
        shared,
        desk,
        backoff,
        shutdown,
    } = parts;
    let (internal, internal_events) = mpsc::unbounded_channel();
    let now = Instant::now();
    let is_enabled = preferences.borrow_and_update().phone_remote;
    let member = server.member();
    let mut changes = server.changes();
    if let Some(changes) = &mut changes {
        changes.borrow_and_update();
    }
    let chat_changes = Some(shared.chats.subscribe());
    let quota_alerts = Some(shared.accounts.alerts());
    let crew_news = Some(super::push::crew_follow::follow(
        &shared.crews,
        shutdown.child_token(),
    ));
    let crew_seen = shared.chats.subscribe_crews_seen();
    let crew_told = super::push::crew_follow::keeper(&shared.crews, shutdown.child_token());
    let actor = Actor {
        server,
        transport,
        keep,
        events,
        services,
        shared,
        desk,
        chat_changes,
        quota_alerts,
        crew_news,
        crew_seen,
        crew_told,
        pushes: Pushes::default(),
        live: crate::remote::live::Live::default(),
        power,
        internal,
        wake: Arc::new(Notify::new()),
        is_enabled,
        member,
        secrets: Secrets::Unread,
        rows: BTreeMap::new(),
        unconfirmed: HashMap::new(),
        online: HashSet::new(),
        present: HashSet::new(),
        seen: HashMap::new(),
        peers: HashMap::new(),
        pairing: None,
        late: None,
        removals: Removals::default(),
        is_beginning: false,
        begin_generation: 0,
        notices: VecDeque::new(),
        parked: Vec::new(),
        next_ticket: 0,
        begin_binding: None,
        raise_binding: None,
        link: LinkView::new(RemoteLinkState::Off),
        backoff,
        socket: None,
        connecting: None,
        generation: 0,
        retry: None,
        last_token: None,
        limits: SessionLimits::default(),
        budget: Budget::new(now),
        control: VecDeque::new(),
        stash: None,
        cursor: 0,
        transmit_at: None,
        flush_token: 0,
        flush_waiters: Vec::new(),
        turns,
        awake: AwakeRule::default(),
        awake_at: None,
        is_keeping_awake: false,
        power_events: None,
        sleeping: None,
        seen_flush_at: now + MINUTE,
        reconcile_at: None,
        published: None,
        published_pairing: None,
        audits: Vec::new(),
    };
    tokio::spawn(actor.run(commands, internal_events, preferences, changes, shutdown));
}

impl Actor {
    async fn run(
        mut self,
        mut commands: mpsc::Receiver<Command>,
        mut internal: mpsc::UnboundedReceiver<Internal>,
        mut preferences: watch::Receiver<Preferences>,
        mut changes: Option<watch::Receiver<u64>>,
        shutdown: CancellationToken,
    ) {
        self.start().await;
        loop {
            let deadline = self.next_deadline();
            let wake = Arc::clone(&self.wake);
            tokio::select! {
                () = shutdown.cancelled() => break,
                command = commands.recv() => match command {
                    Some(command) => self.on_command(command).await,
                    None => break,
                },
                Some(event) = internal.recv() => self.on_internal(event).await,
                event = next_socket_event(&mut self.socket) => self.on_socket_event(event).await,
                Ok(()) = preferences.changed() => {
                    let is_enabled = preferences.borrow_and_update().phone_remote;
                    // Turning on this way needs the keychain not to say it was turned off.
                    let _ = self.set_enabled(is_enabled, None).await;
                }
                Ok(()) = changed(&mut changes) => self.on_member_changed().await,
                Ok(()) = self.turns.changed() => self.decide_awake(),
                change = next_chat_change(&mut self.chat_changes) => self.on_chat_change(change),
                alert = quota::next_quota_alert(&mut self.quota_alerts) => self.on_quota_alert(alert),
                news = next_crew_news(&mut self.crew_news) => match news {
                    Some(news) => self.on_crew_news(news),
                    None => self.crew_news = None,
                },
                seen = next_chat_change(&mut self.crew_seen) => match seen {
                    Ok(chat) => self.on_crew_seen(&chat),
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => self.crew_seen = None,
                },
                signal = next_power_signal(&mut self.power_events) => self.on_power(signal),
                () = wake.notified() => self.collect_events(),
                () = sleep_until(deadline) => self.on_tick().await,
            }
            self.settle_pairing().await;
            self.transmit();
            self.decide_awake();
            self.save_prefs().await;
            self.settle_notices();
            self.write_audits().await;
            self.publish();
        }
        self.stop().await;
    }

    async fn start(&mut self) {
        let rows = match self.keep.phones().await {
            Ok(rows) => rows,
            Err(error) => {
                tracing::warn!(code = %error.code, "could not read the paired phones");
                Vec::new()
            }
        };
        self.rows = phones::rows_by_id(rows);
        if self.is_enabled || !self.rows.is_empty() {
            self.read_secrets().await;
        }
        self.keep_off_if_kept_off();
        self.watch_unconfirmed();
        self.load_removals().await;
        self.check_member().await;
        if self.is_enabled {
            self.power_events = self.power.watch(true);
        }
        self.reconcile_link();
        self.poke_live();
        self.publish();
    }

    async fn stop(&mut self) {
        self.flush_seen().await;
        if let Some(socket) = self.socket.take() {
            let _ = socket
                .outgoing
                .try_send(super::relay::Outgoing::Close(1001));
        }
        for peer in self.peers.values_mut() {
            peer.disconnect();
        }
        self.power.keep_awake(false);
        self.power.watch(false);
    }

    async fn on_internal(&mut self, event: Internal) {
        match event {
            Internal::Connected { generation, result } => self.on_connected(generation, result),
            Internal::Devices(result) => self.on_devices(result).await,
            Internal::Pushed {
                phone,
                alert,
                result,
            } => self.on_pushed(phone, alert, result).await,
            Internal::Stood {
                phone,
                pending,
                state,
            } => self.push_to(phone, &pending, state.as_deref()),
            Internal::CrewStood {
                phone,
                pending,
                line,
            } => self.push_crew(phone, &pending, line.as_deref()),
            Internal::Removed { device, outcome } => self.on_removed(device, outcome).await,
            Internal::LiveRead {
                inputs,
                states,
                said,
                always,
            } => self.on_live_read(*inputs, &states, said, always),
            Internal::LiveSent(result) => self.on_live_sent(result),
        }
    }

    async fn on_member_changed(&mut self) {
        let member = self.server.member();
        if member == self.member {
            return;
        }
        self.member = member;
        self.check_member().await;
        self.reconcile_link();
    }

    fn next_deadline(&self) -> Option<Instant> {
        let socket = self.socket.as_ref().and_then(|socket| {
            let hello = socket
                .hello
                .is_none()
                .then(|| socket.opened + HELLO_TIMEOUT);
            [hello, Some(self.seen_flush_at), self.reconcile_at]
                .into_iter()
                .flatten()
                .min()
        });
        let peers = self.peers.values().filter_map(Peer::next_deadline).min();
        let waiters = self.flush_waiters.iter().map(|(_, at, _)| *at).min();
        [
            self.retry.map(|(at, _)| at),
            self.pairing.as_ref().and_then(Pairing::next_deadline),
            self.transmit_at,
            self.awake_at,
            self.sleeping.as_ref().map(|(_, at, _)| *at),
            self.unconfirmed_deadline(),
            self.pushes.next_deadline(),
            self.live_deadline(),
            self.removals_deadline(),
            socket,
            peers,
            waiters,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    async fn on_tick(&mut self) {
        let now = Instant::now();
        if self.transmit_at.is_some_and(|at| at <= now) {
            self.transmit_at = None;
        }
        self.tick_link(now);
        self.tick_pairing(now);
        self.tick_peers(now).await;
        self.tick_sleep(now);
        self.tick_flushes(now);
        self.tick_phones(now).await;
        self.tick_pushes(now);
        self.tick_live(now);
        self.tick_removals(now).await;
    }

    pub(super) fn has_work(&self) -> bool {
        !self.rows.is_empty()
            || self.is_beginning
            || self.pairing.as_ref().is_some_and(Pairing::is_open)
    }

    pub(super) fn pairings(&self) -> Option<&Pairings> {
        match &self.secrets {
            Secrets::Read(Some(pairings)) => Some(pairings),
            _ => None,
        }
    }

    fn publish(&mut self) {
        let pairing = self.pairing.as_ref().map(|pairing| pairing.view().clone());
        if pairing != self.published_pairing {
            if let Some(view) = &pairing {
                self.events
                    .publish(cm_proto::Event::RemotePairing(Box::new(view.clone())));
            }
            self.published_pairing = pairing;
        }
        let status = self.status();
        if self.published.as_ref() != Some(&status) {
            self.events
                .publish(cm_proto::Event::RemoteChanged(Box::new(status.clone())));
            self.published = Some(status);
        }
    }
}
