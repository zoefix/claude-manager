//! Sub-sessions: conversations Claude starts itself under the one it works in
//! (`mcp__cm__start_session`), which the daemon runs by the rules the app's `subSession/` had
//! (`docs/daemon-chat/remote.md`, 子對話). Claude asks through the plugin to start one, to
//! message one, to list them, or to switch their model and effort (`switching.rs`, which the
//! person's own model menu asks too). A start is a card in the conversation (`CardAsk::SubSession`)
//! that waits for Start or Skip from any viewer that may answer it, unless the person's own
//! message asked for it (`consent.rs`); the daemon opens the sub-session in a host of its own
//! (which a window of the app may take up as a tab), hands in its brief with the group's shared
//! notes folder named, and tells the parent each time a sub-session ends a turn (`delivery.rs`).
//! What came of a card goes to the bridge in its answer's label, so the card says it after a
//! rebuild too. Conversations are named by their host here: a `/clear` keeps the host.

mod agents;
mod answers;
mod calls;
mod checks;
mod consent;
mod delivery;
mod exchange_card;
mod exchanges;
mod family;
mod gone;
mod model;
mod outbox;
mod pairs;
mod refusal;
mod replies;
mod start;
mod switch_words;
mod switching;
mod told;

use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use cm_chat::translate::card_item_id;
use cm_chat::wire::BridgeCommand;
use cm_chat_proto::{
    CardAnswer, ChatAction, ChatCommand, ChatCommandResult, ChatEndReason, ChatEvent,
    ChatEventBody, ItemBody, TurnEndReason, notice,
};
use cm_model::Provider;
use cm_proto::ApiError;
use cm_proto::chat::desktop::{AppRequestKind, ChatAppRequest};
use serde_json::Value;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::Instant;

use self::answers::{Came, answer_card, report_turn};
use self::consent::Consent;
use self::model::{StartRequest, TurnOutcome};
use super::runners::RunnerStatus;
use super::service::{ChatService, Live};
use super::viewers::Viewer;
use crate::chat_host::Host;

pub(crate) use self::agents::{NearLimit, codex_problem};
pub(crate) use self::calls::Calls;
pub(crate) use self::start::is_made_for_sub_session;
pub(crate) use self::switching::{compare, switch_to_own};

/// A start card waiting for the person.
struct Asked {
    /// The bridge's id for the request, which the answer names.
    bridge: String,
    request: StartRequest,
}

/// What the daemon follows of one conversation for its sub-session rules.
#[derive(Default)]
struct Followed {
    /// Claude's last words since the last message, once they are whole: its item, its text, and
    /// whether the item holds only the start of it.
    reply: Option<(String, String, bool)>,
    /// A message went in, here or before it was taken up again: a sub-session's brief did.
    has_said: bool,
    /// A turn of it runs.
    is_at_work: bool,
    /// What it runs on ended under that turn: nobody stopped it.
    is_interrupted: bool,
    /// The answer to the request that started it has yet to say whether it came up, and tells of
    /// its end till then.
    is_coming_up: bool,
    /// How it ended was told to its parent already.
    is_end_told: bool,
    /// Its parent has yet to hear of it should it wait for the person before it can begin.
    tells_wait: bool,
    /// The group whose notes folder it is to be named to once its plugin is up.
    member_of: Option<String>,
    /// It is to be kept as a sub-session under the id its own server gives it.
    unlinked: Option<Unlinked>,
    /// The last report of it on the way to its parent. The next one goes after it: of two that
    /// wait there, the one that came last counts.
    reporting: Option<JoinHandle<()>>,
}

/// A sub-session that went by a stand-in's id when it was told to have started.
struct Unlinked {
    /// The session of the conversation it was started from.
    parent: String,
    title: String,
}

#[derive(Default)]
struct State {
    /// Start cards waiting for the person, by host and card item.
    asked: HashMap<(String, String), Asked>,
    /// Start cards answered here, by host and card item: a later answer hears so.
    decided: HashSet<(String, String)>,
    /// Requests already taken, by host: a resubscription brings every one not answered again.
    taken: HashMap<String, HashSet<String>>,
    consent: Consent,
    /// When starts were asked for in each account.
    starts: HashMap<cm_model::InstanceId, Vec<Instant>>,
    /// When each sub-session was sent its parent's messages lately.
    messaged: HashMap<String, Vec<Instant>>,
    followed: HashMap<String, Followed>,
    /// Waiting deliveries by host, read back the first time (`delivery::load`).
    outboxes: HashMap<String, delivery::Outbox>,
    /// What each conversation and its sub-sessions with other agents say to each other, by host.
    exchanges: HashMap<String, exchanges::Exchanges>,
    /// Each conversation's cards about them, put up one after another.
    cards: HashMap<String, mpsc::UnboundedSender<exchanges::Put>>,
    /// Each conversation's requests, taken one at a time.
    queues: HashMap<String, mpsc::UnboundedSender<Job>>,
    told: told::Told,
}

impl State {
    fn follow(&mut self, live: &Live) -> &mut Followed {
        self.followed.entry(live.host.id.clone()).or_default()
    }
}

/// A change of what waits, or of what is kept of two conversations, under way.
type Turn<'a> = MutexGuard<'a, ()>;

/// The item of the card that request `id` put up in `live`'s conversation.
fn card_of(live: &Live, id: &str) -> String {
    match live.host.provider {
        Provider::Claude => card_item_id(id),
        // The conversation draws it from the call itself, by whose row the request goes.
        Provider::Codex => id.to_owned(),
    }
}

/// A request of Claude's, to take in its turn.
enum Job {
    Request {
        id: String,
        kind: AppRequestKind,
        input: Option<Value>,
    },
    /// The person pressed Start on a card.
    Start {
        bridge: String,
        request: StartRequest,
    },
    /// The person pressed Skip on a card.
    Skip { bridge: String },
}

/// Takes `live`'s requests one at a time until the conversation is forgotten.
async fn take_in_turn(
    service: Weak<ChatService>,
    live: Arc<Live>,
    mut jobs: mpsc::UnboundedReceiver<Job>,
) {
    while let Some(job) = jobs.recv().await {
        let Some(service) = service.upgrade() else {
            return;
        };
        let rules = &service.sub_sessions;
        match job {
            Job::Request { id, kind, input } => match kind {
                AppRequestKind::StartSession => start::take(rules, &live, &id, input).await,
                AppRequestKind::Sessions => replies::list(rules, &live, &id).await,
                AppRequestKind::SessionMessage => {
                    replies::message(rules, &live, &id, input.as_ref()).await;
                }
                AppRequestKind::SessionModel => {
                    switching::take(rules, &live, &id, input.as_ref()).await;
                }
                AppRequestKind::Unknown => {}
            },
            Job::Start { bridge, request } => start::start(rules, &live, &bridge, request).await,
            Job::Skip { bridge } => answer_card(&live, &bridge, Came::Skipped).await,
        }
    }
}

/// The service's sub-session rules, for every conversation it runs but a team's.
pub(crate) struct SubSessions {
    service: Weak<ChatService>,
    state: Mutex<State>,
    /// Held over a change of what waits for a conversation and its writing to disk, so that the
    /// newest list is the last one written. Taken before `state`.
    keeping: Mutex<()>,
    is_delivering: AtomicBool,
    is_following_agents: AtomicBool,
}

impl SubSessions {
    pub(crate) fn new(service: Weak<ChatService>) -> Self {
        Self {
            service,
            state: Mutex::default(),
            keeping: Mutex::default(),
            is_delivering: AtomicBool::new(false),
            is_following_agents: AtomicBool::new(false),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// One change of what waits at a time, until it is on disk.
    fn keep_in_turn(&self) -> Turn<'_> {
        self.keeping.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn service(&self) -> Option<Arc<ChatService>> {
        self.service.upgrade()
    }

    /// What the plugin of a conversation starting in `host` is told of the account's agents;
    /// nothing where it has one alone.
    pub(crate) async fn greeting(&self, host: &Host) -> Option<BridgeCommand> {
        told::greeting(self, host).await
    }

    /// The runner of `live` is followed from now on: what waits for its conversation is read
    /// back, and every request of Claude's not answered yet is taken.
    pub(crate) async fn watch(&self, live: &Arc<Live>) {
        if !live.is_teams() {
            // As it was first started: a rebuild may take up a session nothing was said in.
            let (is_resumed, is_at_work) = {
                let status = live.runner.status();
                let status = status.borrow();
                (
                    status.is_resumed,
                    replies::status_of(&status).is_in_a_turn(),
                )
            };
            self.lock()
                .followed
                .entry(live.host.id.clone())
                .or_insert_with(|| Followed {
                    has_said: is_resumed,
                    ..Followed::default()
                })
                .is_at_work = is_at_work;
            delivery::load(self, live);
            exchanges::opened(self, live);
        }
        if let Ok(pending) = live.runner.app_requests().await {
            for request in pending {
                self.request(live, request);
            }
        }
    }

    /// Claude asked the app something about its sub-sessions: taken once, answered apart from
    /// the conversation's own events. False where it was taken before: nothing answers it again.
    pub(crate) fn request(&self, live: &Arc<Live>, request: ChatAppRequest) -> bool {
        if live.is_teams() {
            if !request.is_withdrawn {
                let live = Arc::clone(live);
                tokio::spawn(async move { replies::refuse_crews(&live, &request).await });
            }
            return true;
        }
        let ChatAppRequest {
            id,
            kind,
            input,
            is_withdrawn,
        } = request;
        let mut state = self.lock();
        let host = live.host.id.clone();
        if is_withdrawn {
            state.asked.remove(&(host, card_of(live, &id)));
            return true;
        }
        if !state
            .taken
            .entry(host.clone())
            .or_default()
            .insert(id.clone())
        {
            return false;
        }
        // A start card may be answered as soon as it shows; its rules decide in their turn.
        if kind == AppRequestKind::StartSession
            && let Some(request) = model::parse_start(input.as_ref())
        {
            let asked = Asked {
                bridge: id.clone(),
                request,
            };
            state.asked.insert((host, card_of(live, &id)), asked);
        }
        self.enqueue(&mut state, live, Job::Request { id, kind, input });
        true
    }

    /// The daemon is about to hand `live`'s conversation `text`, which is not the person's. Codex
    /// says of a message under which key it was sent, so its conversation tells by itself.
    fn expect_relayed(&self, live: &Live, text: &str) {
        match live.host.provider {
            Provider::Claude => {
                let consent = &mut self.lock().consent;
                consent.expect_relayed(&live.host.id, text, Instant::now());
            }
            Provider::Codex => {}
        }
    }

    /// One conversation's requests and answers are carried out in the order they came.
    fn enqueue(&self, state: &mut State, live: &Arc<Live>, job: Job) {
        let queue = state.queues.entry(live.host.id.clone()).or_insert_with(|| {
            let (queue, jobs) = mpsc::unbounded_channel();
            tokio::spawn(take_in_turn(self.service.clone(), Arc::clone(live), jobs));
            queue
        });
        if queue.send(job).is_err() {
            tracing::warn!(host = %live.host.id, "a sub-session request found its queue gone");
        }
    }

    /// What a conversation's events mean for sub-sessions: each message in it, Claude's words,
    /// and each turn's end and its own, which a sub-session's parent hears of.
    pub(crate) fn saw(&self, live: &Arc<Live>, events: &[ChatEvent]) {
        if live.is_teams() {
            return;
        }
        let host = &live.host.id;
        for event in events {
            let (item, is_added) = match &event.body {
                ChatEventBody::ItemAdded { item } => (item, true),
                ChatEventBody::ItemChanged { item } => (item, false),
                // The log's last word: the status may have told it before the last turn's end came.
                ChatEventBody::Ended { reason } => {
                    let is_with_another = exchanges::is_of_another(self, live);
                    let mut state = self.lock();
                    let followed = state.followed.entry(host.clone()).or_default();
                    let is_cut = std::mem::take(&mut followed.is_at_work) && is_with_another;
                    self.tell_end(followed, live, *reason, is_cut);
                    continue;
                }
                _ => continue,
            };
            match &item.body {
                ItemBody::User {
                    text, is_automatic, ..
                } if is_added => {
                    let mut state = self.lock();
                    let now = Instant::now();
                    let is_persons = state.consent.note_prompt(host, text, *is_automatic, now);
                    let followed = state.followed.entry(host.clone()).or_default();
                    followed.has_said = true;
                    followed.is_at_work = true;
                    followed.is_interrupted = false;
                    followed.reply = None;
                    drop(state);
                    if is_persons {
                        exchanges::spoke(self, live);
                    }
                }
                ItemBody::Assistant {
                    text,
                    text_total,
                    is_streaming: false,
                } if !text.trim().is_empty() => {
                    self.lock().followed.entry(host.clone()).or_default().reply =
                        Some((item.id.clone(), text.clone(), text_total.is_some()));
                }
                ItemBody::Notice { code, .. } if is_added && code == notice::TURN_INTERRUPTED => {
                    let mut state = self.lock();
                    let followed = state.followed.entry(host.clone()).or_default();
                    followed.is_interrupted = true;
                }
                ItemBody::TurnEnd { reason, .. } if is_added => {
                    let is_with_another = exchanges::is_of_another(self, live);
                    let mut state = self.lock();
                    state.consent.note_turn_end(host);
                    let followed = state.followed.entry(host.clone()).or_default();
                    followed.is_at_work = false;
                    let is_interrupted = std::mem::take(&mut followed.is_interrupted);
                    let outcome = match reason {
                        TurnEndReason::Done => TurnOutcome::Answer,
                        TurnEndReason::Stopped if is_with_another && !is_interrupted => {
                            TurnOutcome::ByPerson
                        }
                        TurnEndReason::Stopped => TurnOutcome::Aborted,
                        TurnEndReason::Error => TurnOutcome::Error,
                        TurnEndReason::Unknown => TurnOutcome::Other,
                    };
                    self.tell_parent(followed, live, outcome);
                }
                _ => {}
            }
        }
    }

    /// The conversation's status changed: a sub-session's end is told to its parent, unless its
    /// events came first and said so, and so is that it waits for the person before it can begin;
    /// one whose plugin came up is named its group's notes folder.
    pub(crate) fn changed(&self, live: &Arc<Live>, now: &RunnerStatus) {
        if live.is_teams() {
            return;
        }
        exchanges::changed(self, live, now);
        if now.parent.is_none() {
            return;
        }
        let (member, unlinked) = {
            let mut state = self.lock();
            let followed = state.followed.entry(live.host.id.clone()).or_default();
            if let Some(reason) = now.ended
                && !followed.is_end_told
            {
                // Whether its turn was over its events say, which come in order.
                self.tell_end(followed, live, reason, false);
            }
            if start::waits_to_begin(now) && std::mem::take(&mut followed.tells_wait) {
                self.tell_parent(followed, live, start::wait_of(now));
            }
            let is_named = !live.is_stand_in(&now.chat);
            let is_up = now.is_linked && is_named;
            (
                is_up.then(|| followed.member_of.take()).flatten(),
                is_named.then(|| followed.unlinked.take()).flatten(),
            )
        };
        if let (Some(Unlinked { parent, title }), Some(service)) = (unlinked, self.service()) {
            let (instance, session) = (live.host.instance, now.chat.session.clone());
            tokio::spawn(async move {
                let archive = &service.surroundings.archive;
                archive.link(instance, &session, &parent, &title).await;
            });
        }
        if let Some(group) = member {
            let (runner, session) = (Arc::clone(&live.runner), now.chat.session.clone());
            tokio::spawn(async move {
                let named = runner
                    .ask(Box::new(move |_| BridgeCommand::NotesMember {
                        group,
                        session,
                    }))
                    .await;
                if named.is_err() {
                    tracing::info!("a sub-session's notes folder could not be named to it");
                }
            });
        }
    }

    /// Tells the parent that `live` ended before its task went in, or that it can no longer run
    /// here; and, with `is_cut`, that it ended in the middle of a turn, which only one with another
    /// agent is told. Any other end is no news after its last turn's.
    fn tell_end(
        &self,
        followed: &mut Followed,
        live: &Arc<Live>,
        reason: ChatEndReason,
        is_cut: bool,
    ) {
        if followed.is_coming_up {
            return;
        }
        let outcome = match reason {
            ChatEndReason::Failed => TurnOutcome::of_failure(live.host.provider, followed.has_said),
            _ if !followed.has_said => TurnOutcome::Unstarted,
            _ if is_cut => TurnOutcome::Cut,
            _ => return,
        };
        followed.is_end_told = true;
        self.tell_parent(followed, live, outcome);
    }

    /// Reports `outcome` to the parent of `live` with Claude's last words, once what is on its
    /// way there already has arrived.
    fn tell_parent(&self, followed: &mut Followed, live: &Arc<Live>, outcome: TurnOutcome) {
        let Some(service) = self.service() else {
            return;
        };
        let live = Arc::clone(live);
        let reply = followed.reply.clone();
        let before = followed.reporting.take();
        followed.reporting = Some(tokio::spawn(async move {
            if let Some(before) = before {
                let _ = before.await;
            }
            let rules = &service.sub_sessions;
            // Let go of meanwhile, the conversation may run again in another host.
            if outcome.is_broken() && !rules.lock().followed.contains_key(&live.host.id) {
                return;
            }
            report_turn(rules, &live, outcome, reply).await;
        }));
    }

    /// The conversation's runner is gone: what waited on its cards goes with it. What waits to
    /// go into it stays kept under its session, for the conversation taken up again.
    pub(crate) fn forget(&self, host: &str) {
        let _turn = self.keep_in_turn();
        let mut state = self.lock();
        state.asked.retain(|(of, _), _| of != host);
        state.decided.retain(|(of, _)| of != host);
        state.taken.remove(host);
        state.messaged.remove(host);
        state.followed.remove(host);
        state.outboxes.remove(host);
        state.exchanges.remove(host);
        state.cards.remove(host);
        state.queues.remove(host);
        state.told.forget(host);
        state.consent.forget(host);
    }

    /// `chat.command`'s answer to a card of these rules, which carry it out: one to start a
    /// sub-session, or whether it goes on (`exchanges.rs`). `None` when the card is none of
    /// theirs, for the conversation to answer as any other.
    pub(crate) async fn answer(
        &self,
        live: &Arc<Live>,
        viewer: &Viewer,
        command: &ChatCommand,
    ) -> Option<Result<ChatCommandResult, ApiError>> {
        let ChatAction::Answer { card, answer } = &command.action else {
            return None;
        };
        if exchange_card::is_one(card) {
            let answered = exchanges::answer(self, live, viewer, command, (card, answer)).await;
            return Some(answered);
        }
        let CardAnswer::SubSession { is_started } = answer else {
            return None;
        };
        let key = (live.host.id.clone(), card.clone());
        let waiting = {
            let mut state = self.lock();
            let waiting = state.asked.remove(&key);
            if waiting.is_none() && !state.decided.contains(&key) {
                return None;
            }
            state.decided.insert(key);
            waiting
        };
        let Some(waiting) = waiting else {
            // Answered here already: as it stands now, as the conversation tells a late answer.
            return Some(match live.runner.item(card.clone()).await {
                Ok(Some(item)) => Ok(ChatCommandResult::AlreadyAnswered { item }),
                Ok(None) | Err(_) => Ok(ChatCommandResult::Done),
            });
        };
        let job = if *is_started {
            Job::Start {
                bridge: waiting.bridge,
                request: waiting.request,
            }
        } else {
            Job::Skip {
                bridge: waiting.bridge,
            }
        };
        self.enqueue(&mut self.lock(), live, job);
        Some(Ok(ChatCommandResult::Done))
    }

    /// Whether a start card waits in the conversation of `host`: nothing goes into it meanwhile.
    fn has_waiting_card(&self, host: &str) -> bool {
        self.lock().asked.keys().any(|(of, _)| of == host)
    }
}

/// On scripted runners that no monitor follows: what is seen of a sub-session, and in which
/// order, is the test's to say.
#[cfg(all(test, feature = "fake", unix))]
mod tests {
    mod between_agents;
    mod followed;

    use std::time::Duration;

    use cm_chat_proto::OpenChat;
    use cm_model::{InstanceId, Preferences};
    use cm_proto::ChatRecord;
    use serde_json::json;
    use tokio::sync::{broadcast, watch};

    use super::model::Report;
    use super::outbox::Parcel;
    use super::*;
    use crate::chat::engines::testing::Memory;
    use crate::chat::recovery::Breakage;
    use crate::chat::runner::config::Rebuild;
    use crate::chat::runners::{LaunchChoice, LaunchStart, RunnerConfig, RunnerEvent, Starter};
    use crate::chat::{DaemonArchive, Surroundings};
    use crate::chat_host::{ChatHosts, Host};
    use crate::events::EventBus;
    use crate::testing::{ScriptedConversation, ScriptedRunners, ready_and_hello};

    const PARENT: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
    const CHILD: &str = "1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

    /// A conversation, and what its runner says of it.
    struct Chat {
        live: Arc<Live>,
        script: ScriptedConversation,
        events: broadcast::Receiver<RunnerEvent>,
    }

    impl Chat {
        /// The events that came since this was asked last.
        fn new_events(&mut self) -> Vec<ChatEvent> {
            let mut new = Vec::new();
            while let Ok(event) = self.events.try_recv() {
                if let RunnerEvent::Events { events, .. } = event {
                    new.extend_from_slice(&events);
                }
            }
            new
        }

        /// A whole turn that ends with `reply`, which is streamed in two pieces.
        fn takes_a_turn(&mut self, reply: &str) -> Vec<ChatEvent> {
            let (start, rest) = reply.split_at(2);
            let piece =
                |text: &str| json!({"kind": "text", "turn": "t1", "block": "b1", "text": text});
            let events = [
                json!({"kind": "turn_start", "turn": "t1"}),
                json!({"kind": "user", "text": "Go on", "origin": "composer", "images": 0}),
                piece(start),
                piece(rest),
                json!({"kind": "turn_end", "turn": "t1", "reason": "end_turn", "detail": ""}),
            ];
            self.script
                .lines(events.map(|event| json!({"type": "event", "event": event})));
            self.new_events()
        }

        /// Its `claude` ends with an error.
        fn breaks(&mut self) -> Vec<ChatEvent> {
            self.script.ended();
            self.new_events()
        }

        /// Its `claude` ends with its account.
        fn closes(&mut self) -> Vec<ChatEvent> {
            self.script.account_stopping();
            self.new_events()
        }

        fn status(&self) -> RunnerStatus {
            self.live.runner.status().borrow().clone()
        }
    }

    struct Lab {
        _dir: tempfile::TempDir,
        service: Arc<ChatService>,
        runners: ScriptedRunners,
        account: InstanceId,
    }

    impl Lab {
        /// The parent is open; its plugin never says `hello`, so what it is told waits.
        async fn new() -> Self {
            let dir = tempfile::tempdir().expect("a folder");
            let (_, preferences) = watch::channel(Preferences::default());
            let hosts = ChatHosts::new(
                &dir.path().join("data"),
                &dir.path().join("run"),
                EventBus::new(),
                preferences,
                Duration::from_secs(60),
            );
            let service = ChatService::new(Surroundings {
                hosts,
                accounts: Arc::new(|_| true),
                archive: Arc::new(DaemonArchive::default()),
                engines: Arc::new(Memory::default()),
            });
            let lab = Self {
                _dir: dir,
                service,
                runners: ScriptedRunners::default(),
                account: InstanceId::generate(),
            };
            lab.open(started(PARENT), None).await;
            lab
        }

        async fn open(&self, start: LaunchStart, parent: Option<&str>) -> Chat {
            let hosts = &self.service.surroundings.hosts;
            let (cwd, version) = ("/work/app".to_owned(), "1.0.0".to_owned());
            let record = ChatRecord(json!({}));
            let made = hosts.create(self.account, Provider::Claude, cwd, record, version);
            let id = made.await.expect("a host").id;
            let host = hosts.get(&id, |_| true).await.expect("the host");
            let mut config = RunnerConfig::new(start, LaunchChoice::default());
            config.parent = parent.map(str::to_owned);
            self.run(host, config).await
        }

        /// It runs in `host`, and is followed from there as its monitor does.
        async fn run(&self, host: Arc<Host>, config: RunnerConfig) -> Chat {
            let id = host.id.clone();
            let runner = self.runners.start(Arc::clone(&host), config);
            let live = Arc::new(Live::new(runner.expect("a runner"), host, false));
            self.service.add(Arc::clone(&live));
            let open = OpenChat {
                chat: live.chat(),
                epoch: None,
                after: None,
            };
            let opened = live.runner.open(open).await.expect("it runs");
            self.rules().watch(&live).await;
            Chat {
                live,
                script: self.runners.conversation(&id).expect("its script"),
                events: opened.events,
            }
        }

        async fn child(&self) -> Chat {
            let child = self.open(started(CHILD), Some(PARENT)).await;
            child.script.lines(ready_and_hello());
            child
        }

        /// The sub-session, taken up again from the list.
        async fn child_again(&self) -> Chat {
            let child = self.open(resumed(CHILD), Some(PARENT)).await;
            child.script.lines(ready_and_hello());
            child
        }

        /// `child` broke and runs again in its host, on the session its `claude` had made.
        async fn rebuilt(&self, child: &Chat) -> Chat {
            let mut config = RunnerConfig::new(resumed(CHILD), LaunchChoice::default());
            config.parent = Some(PARENT.to_owned());
            config.rebuild = Some(Rebuild {
                cause: Breakage::ClaudeEnded,
                delay: Duration::ZERO,
                stand_in: None,
                was_answering: false,
                is_given_up: false,
            });
            self.run(Arc::clone(&child.live.host), config).await
        }

        fn rules(&self) -> &SubSessions {
            &self.service.sub_sessions
        }

        fn on_its_way(&self, child: &Chat) -> Option<JoinHandle<()>> {
            let mut state = self.rules().lock();
            state
                .followed
                .get_mut(&child.live.host.id)?
                .reporting
                .take()
        }

        fn parent(&self) -> Arc<Live> {
            let parent = self.service.live_session(self.account, PARENT);
            parent.expect("the parent")
        }

        /// What waits for the parent.
        fn waiting(&self) -> Vec<Parcel> {
            let parent = self.parent().host.id.clone();
            let state = self.rules().lock();
            let outbox = state.outboxes.get(&parent);
            outbox.map_or_else(Vec::new, |outbox| outbox.parcels.clone())
        }

        /// What the parent is to hear, once all that is on its way there has arrived.
        async fn told(&self, child: &Chat) -> Vec<(TurnOutcome, String)> {
            if let Some(on_its_way) = self.on_its_way(child) {
                on_its_way.await.expect("it arrives");
            }
            let waiting = self.waiting().into_iter();
            waiting
                .filter_map(|parcel| match parcel {
                    Parcel::Report { report } => Some((report.outcome, report.reply)),
                    Parcel::Message { .. } => None,
                })
                .collect()
        }
    }

    fn started(session: &str) -> LaunchStart {
        LaunchStart::New {
            session: session.to_owned(),
        }
    }

    fn resumed(session: &str) -> LaunchStart {
        LaunchStart::Resume {
            session: session.to_owned(),
        }
    }

    fn only(outcome: TurnOutcome, reply: &str) -> [(TurnOutcome, String); 1] {
        [(outcome, reply.to_owned())]
    }

    /// Reports that come together, while those of the turn before are taken off as delivered.
    #[tokio::test]
    async fn what_a_restart_reads_back_is_what_waited_however_many_changed_it_at_once() {
        let lab = Lab::new().await;
        let (rules, parent) = (lab.rules(), lab.parent());
        let runtime = tokio::runtime::Handle::current();
        for turn in 0..20 {
            let delivered = lab.waiting();
            std::thread::scope(|scope| {
                for id in 0..4 {
                    let report = Report {
                        id: format!("child {id}"),
                        title: "Fix the login".to_owned(),
                        outcome: TurnOutcome::Answer,
                        reply: format!("Turn {turn} is done."),
                        switch: None,
                        agent: None,
                    };
                    let (parent, runtime) = (&parent, &runtime);
                    scope.spawn(move || {
                        let _entered = runtime.enter();
                        assert!(delivery::post(rules, parent, Parcel::Report { report }));
                    });
                }
                scope.spawn(|| {
                    delivery::change(rules, &parent, |parcels| {
                        parcels.retain(|parcel| !delivered.contains(parcel));
                        true
                    })
                });
            });
            let waiting = lab.waiting();
            assert_eq!(waiting.len(), 4, "{waiting:?}");
            rules.forget(&parent.host.id);
            assert!(lab.waiting().is_empty());
            delivery::load(rules, &parent);
            assert_eq!(lab.waiting(), waiting, "turn {turn}");
        }
    }

    #[tokio::test]
    async fn that_it_broke_is_told_after_the_turn_still_on_its_way() {
        let lab = Lab::new().await;
        let mut child = lab.child().await;
        let turn = child.takes_a_turn("Done.");
        lab.rules().saw(&child.live, &turn);
        child.breaks();
        lab.rules().changed(&child.live, &child.status());
        assert_eq!(lab.told(&child).await, only(TurnOutcome::Plain, "Done."));
    }

    /// The status goes ahead of the events that led to it: any number of them may be seen by then.
    #[tokio::test]
    async fn a_turn_seen_to_end_only_after_it_broke_does_not_hide_that() {
        for seen in 0.. {
            let lab = Lab::new().await;
            let mut child = lab.child().await;
            let mut events = child.takes_a_turn("Done.");
            events.extend(child.breaks());
            let Some((before, after)) = events.split_at_checked(seen) else {
                break;
            };
            lab.rules().saw(&child.live, before);
            lab.rules().changed(&child.live, &child.status());
            for (_, reply) in lab.told(&child).await {
                assert!(
                    ["", "Done."].contains(&reply.as_str()),
                    "half of it: {reply}"
                );
            }
            lab.rules().saw(&child.live, after);
            let told = lab.told(&child).await;
            assert_eq!(
                told,
                only(TurnOutcome::Plain, "Done."),
                "{seen} seen before"
            );
        }
    }

    #[tokio::test]
    async fn one_let_go_of_is_told_by_its_turns_alone_also_once_it_is_open_again() {
        let lab = Lab::new().await;
        let mut child = lab.child().await;
        let mut events = child.takes_a_turn("Done.");
        events.extend(child.breaks());
        lab.rules().saw(&child.live, &events);
        let on_its_way = lab.on_its_way(&child).expect("its end");
        lab.rules().forget(&child.live.host.id);
        on_its_way.await.expect("it arrives");
        assert_eq!(lab.told(&child).await, only(TurnOutcome::Answer, "Done."));

        let mut again = lab.child().await;
        let turn = again.takes_a_turn("More.");
        lab.rules().saw(&again.live, &turn);
        assert_eq!(lab.told(&again).await, only(TurnOutcome::Answer, "More."));
    }

    /// Its end may be seen before any change of its status.
    #[tokio::test]
    async fn one_taken_up_again_and_closed_without_a_word_is_no_news() {
        let lab = Lab::new().await;
        let mut child = lab.child_again().await;
        let end = child.closes();
        lab.rules().saw(&child.live, &end);
        lab.rules().changed(&child.live, &child.status());
        assert!(lab.told(&child).await.is_empty());
    }

    #[tokio::test]
    async fn one_taken_up_again_that_breaks_without_a_word_had_worked_on_its_task() {
        let lab = Lab::new().await;
        let mut child = lab.child_again().await;
        let end = child.breaks();
        lab.rules().saw(&child.live, &end);
        assert_eq!(lab.told(&child).await, only(TurnOutcome::Plain, ""));
    }

    #[tokio::test]
    async fn one_rebuilt_before_its_task_went_in_did_not_work_on_it() {
        let lab = Lab::new().await;
        let child = lab.child().await;
        let mut rebuilt = lab.rebuilt(&child).await;
        lab.rules().changed(&rebuilt.live, &rebuilt.status());
        let end = rebuilt.closes();
        lab.rules().saw(&rebuilt.live, &end);
        assert_eq!(lab.told(&rebuilt).await, only(TurnOutcome::Unstarted, ""));
    }
}
