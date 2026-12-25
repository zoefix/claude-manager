//! How a runner begins: the host is taken for the daemon's engine (again, for a rebuild), the
//! conversation made from the start it was given (a fork under a name of the daemon's until its
//! plugin names it), and the task spawned with the conversation's first events.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use cm_chat::conversation::{Config, Conversation};
use cm_proto::ApiError;
use cm_proto::chat::{ChatRef, Timestamp};
use tokio::sync::{broadcast, mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::config::LaunchStart;
use super::offered::Offered;
use super::questions::Questions;
use super::timers::Timers;
use super::{Counters, Message, Runner, RunnerExit};
use crate::chat::effects::images::SendImages;
use crate::chat::follow::ByteFollower;
use crate::chat::handle::{RunnerStart, RunnerStatus};
use crate::chat::launch::random_hex;
use crate::chat::persist::Persister;
use crate::chat::recovery::Recovery;
use crate::chat::worktree::WorktreeFollow;
use crate::chat_host::HostHold;

/// Messages the mailbox holds before a caller waits for room.
pub(crate) const INBOX_DEPTH: usize = 64;
/// Batches of events a subscriber may fall behind by before it lags.
pub(crate) const EVENT_DEPTH: usize = 1024;

/// One runner of a conversation, as its supervisor follows it.
pub(crate) struct Generation {
    pub(crate) inbox: mpsc::Sender<Message>,
    /// The conversation's status, which the runner keeps while it runs.
    pub(crate) status: Arc<watch::Sender<RunnerStatus>>,
    pub(crate) task: JoinHandle<RunnerExit>,
    /// Cancelled once what the runner kept of the conversation is written.
    pub(crate) flushed: CancellationToken,
}

/// Starts a runner; one that follows another keeps the status its viewers already watch.
pub(crate) fn spawn(
    start: RunnerStart,
    recovery: Arc<Recovery>,
    hold: Option<HostHold>,
    status: Option<Arc<watch::Sender<RunnerStatus>>>,
) -> Result<Generation, ApiError> {
    let RunnerStart {
        host,
        opener,
        config,
    } = start;
    let session = config.start.session().to_ascii_lowercase();
    if !cm_proto::chat::is_session_id(&session) {
        return Err(ApiError::invalid_request("not a session id"));
    }
    let is_fork = matches!(config.start, LaunchStart::Fork { .. });
    let kept_stand_in = config
        .rebuild
        .as_ref()
        .and_then(|rebuild| rebuild.stand_in.clone());
    let chat = ChatRef {
        instance: cm_proto::chat::InstanceId::from(host.instance.as_uuid()),
        session: match (is_fork, kept_stand_in) {
            (true, Some(stand_in)) => stand_in,
            (true, None) => uuid::Uuid::new_v4().to_string(),
            (false, _) => session,
        },
    };
    match &config.rebuild {
        Some(_) => host.adopt_again(chat.clone())?,
        None => host.adopt(chat.clone())?,
    }
    let bridge_at = config
        .rebuild
        .as_ref()
        .filter(|rebuild| !rebuild.is_given_up)
        .map(|rebuild| Instant::now() + rebuild.delay);
    let request_prefix = random_hex(4);
    let offered = Offered::new(&*opener, &host, &config.launch);
    let (conversation, first) = Conversation::new(
        Timestamp::now(),
        Config {
            chat: chat.clone(),
            epoch: random_hex(8),
            cwd: host.cwd.clone(),
            title: config.title.clone(),
            mode: config.launch.mode,
            model: config.launch.model.clone(),
            effort: config.launch.effort.clone(),
            is_resumed: config.start.is_resumed(),
            is_fork,
            request_prefix: request_prefix.clone(),
            person: config
                .owned
                .as_ref()
                .map_or_else(Default::default, |owned| owned.person),
            models: offered.models.clone(),
        },
    );
    let chain = config
        .chain
        .iter()
        .map(|session| ChatRef {
            instance: chat.instance,
            session: session.clone(),
        })
        .collect();
    let stand_in = is_fork.then(|| chat.clone());
    let (inbox, messages) = mpsc::channel(INBOX_DEPTH);
    let (events, _) = broadcast::channel(EVENT_DEPTH);
    let first_status = RunnerStatus {
        host: host.id.clone(),
        is_linked: false,
        stuck: None,
        last_words: None,
        is_compacting: false,
        is_cleared: false,
        chat,
        chain: Vec::new(),
        epoch: conversation.log().epoch().to_owned(),
        status: conversation.snapshot().status,
        but_for_own_card: None,
        title: config.title.clone(),
        cwd: host.cwd.clone(),
        worktree: None,
        parent: config.parent.clone(),
        origin: config.start.origin().map(str::to_owned),
        is_resumed: config.start.is_resumed(),
        is_unseen: config.is_unseen,
        ended: None,
        running: config.launch.clone(),
        refused: None,
        kept: None,
        tasks: conversation.running_tasks(),
        updated_at: Timestamp::now(),
    };
    let status = match status {
        Some(status) => {
            status.send_replace(first_status);
            status
        }
        None => Arc::new(watch::Sender::new(first_status)),
    };
    let (persister, flushed) = Persister::start(Arc::clone(&host));
    let runner = Runner {
        tap: host.tap.subscribe(),
        persister,
        worktree: WorktreeFollow::new(&host.cwd, config.launch.worktree.clone()),
        taken: config.start.clone(),
        shown_status: conversation.snapshot().status,
        host,
        opener,
        conversation,
        request_prefix,
        chain,
        stand_in,
        lines: None,
        screen: ByteFollower::default(),
        timers: Timers::default(),
        bridge: None,
        terminal: None,
        is_greeted: false,
        is_bridge_told: false,
        is_account_told: false,
        is_hello: false,
        last_words: None,
        account_switch: super::account_switch::AccountSwitch::for_start(
            &config.start,
            crate::cross_account::ANSWERS,
        ),
        lead_start: config
            .owned
            .as_ref()
            .map(|lead| super::lead_start::LeadStart::new(lead.ready_within)),
        start_prompt: Default::default(),
        ready: None,
        own_session: match &config.start {
            LaunchStart::Resume { session } => Some(session.clone()),
            LaunchStart::New { .. } | LaunchStart::Fork { .. } => None,
        },
        reported_session: None,
        engine_use: Default::default(),
        engine: Default::default(),
        offered,
        refused: None,
        relaunch: None,
        images: SendImages::default(),
        questions: Questions::default(),
        app_requests: HashMap::new(),
        is_switching: false,
        switch_waiters: Vec::new(),
        mode: config.launch.mode,
        picked_model: config.launch.model.clone(),
        effort: config.launch.effort.clone(),
        first_words: None,
        ended: None,
        cli_title: None,
        desktop_shown: None,
        tasks_shown: None,
        persisted: None,
        events,
        status: Arc::clone(&status),
        pending: VecDeque::new(),
        counters: Counters::default(),
        next_request: 1,
        is_done: false,
        exit: None,
        recovery,
        hold,
        bridge_at,
        config,
    };
    let task = tokio::spawn(runner.run(messages, first));
    Ok(Generation {
        inbox,
        status,
        task,
        flushed,
    })
}
