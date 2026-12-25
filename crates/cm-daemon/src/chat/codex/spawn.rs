//! How a runner begins: the host is taken for the daemon's engine (again, for a rebuild), the
//! conversation made from the start it was given (a new one and a fork under a name of the
//! daemon's until the server names them), and the task spawned with its first events.

use std::collections::VecDeque;
use std::sync::Arc;

use cm_chat::codex::{CodexConfig, CodexConversation, CodexStart};
use cm_proto::ApiError;
use cm_proto::chat::{ChatRef, Timestamp};
use tokio::sync::{broadcast, mpsc, watch};
use tokio::time::Instant;

use super::ask::Asking;
use super::lifecycle::Relay;
use super::lines::Title;
use super::runner::CodexRunner;
use super::settings;
use crate::chat::effects::images::SendImages;
use crate::chat::handle::{RunnerStart, RunnerStatus};
use crate::chat::launch::random_hex;
use crate::chat::persist::Persister;
use crate::chat::recovery::Recovery;
use crate::chat::runner::config::{LaunchStart, RunnerConfig};
use crate::chat::runner::timers::Timers;
use crate::chat::runner::{Counters, EVENT_DEPTH, Generation, INBOX_DEPTH};
use crate::chat::worktree_paths::guest_folder;
use crate::chat_host::HostHold;
use crate::codex::CodexAccounts;
use crate::mcp::codex::ConversationServers;

/// Starts a runner; one that follows another keeps the status its viewers already watch. With
/// `closing_until` it only stops what the server runs of the conversation, and has until then.
pub(super) fn spawn(
    start: RunnerStart,
    accounts: Arc<dyn CodexAccounts>,
    servers: Arc<dyn ConversationServers>,
    recovery: Arc<Recovery>,
    hold: Option<HostHold>,
    status: Option<Arc<watch::Sender<RunnerStatus>>>,
    closing_until: Option<Instant>,
) -> Result<Generation, ApiError> {
    let RunnerStart {
        host,
        opener,
        mut config,
    } = start;
    let session = config.start.session().to_ascii_lowercase();
    if !cm_proto::chat::is_session_id(&session) {
        return Err(ApiError::invalid_request("not a session id"));
    }
    let chat = ChatRef {
        instance: cm_proto::chat::InstanceId::from(host.instance.as_uuid()),
        session: name_of(&config, &session),
    };
    match &config.rebuild {
        Some(_) => host.adopt_again(chat.clone())?,
        None => host.adopt(chat.clone())?,
    }
    if closing_until.is_none() {
        let kept = config.mcp_token.as_ref();
        config.mcp_token = Some(servers.token(host.instance, &chat.session, kept));
    }
    // One taken up before anything was heard in it may go by the name the server gave it.
    let is_stand_in = match &config.start {
        LaunchStart::New { .. } => chat.session == session,
        LaunchStart::Fork { .. } => true,
        LaunchStart::Resume { .. } => false,
    };
    let tap = host.tap.subscribe();
    let seat = host.seat_runner();
    let offers = accounts.changes();
    let models = accounts.models(host.instance).models;
    let request_prefix = random_hex(4);
    let folder = guest_folder(&host.cwd);
    let (conversation, first) = CodexConversation::new(
        Timestamp::now(),
        CodexConfig {
            chat: chat.clone(),
            epoch: random_hex(8),
            // Without a name in Linux nothing is opened, so this computer's never goes there.
            cwd: folder.clone().unwrap_or_else(|| host.cwd.clone()),
            title: config.title.clone(),
            start: codex_start(&config, session),
            mode: config.launch.mode,
            model: config.launch.model.clone(),
            effort: config.launch.effort.clone(),
            tier: config.launch.tier.clone(),
            request_prefix: request_prefix.clone(),
            person: config
                .owned
                .as_ref()
                .map_or_else(Default::default, |owned| owned.person),
            models: models.clone(),
            // Known once its servers are (`lifecycle.rs`).
            settings: serde_json::Map::new(),
            instructions: settings::instructions(&config),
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
    let shown_status = conversation.snapshot().status;
    let first_status = RunnerStatus {
        host: host.id.clone(),
        is_linked: false,
        stuck: None,
        last_words: None,
        is_compacting: false,
        is_cleared: false,
        chat: chat.clone(),
        chain: Vec::new(),
        epoch: conversation.log().epoch().to_owned(),
        status: shown_status.clone(),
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
    let (inbox, messages) = mpsc::channel(INBOX_DEPTH);
    let (events, _) = broadcast::channel(EVENT_DEPTH);
    let (persister, flushed) = Persister::start(Arc::clone(&host));
    let runner = CodexRunner {
        tap,
        seat: Some(seat),
        hold,
        open_at: None,
        opening: None,
        relay: Relay::default(),
        has_been_ready: false,
        strange_version: None,
        is_linked: false,
        open_request: None,
        lacks_tools: false,
        has_items: false,
        last_asked: None,
        timers: Timers::default(),
        asking: Asking::new(&request_prefix),
        images: SendImages::default(),
        known_as: chat,
        is_stand_in,
        chain,
        title: Title::default(),
        shown_status,
        mode: config.launch.mode,
        picked_model: config.launch.model.clone(),
        effort: config.launch.effort.clone(),
        ended: None,
        refused: None,
        switch_waiters: Vec::new(),
        desktop_shown: None,
        tasks_shown: None,
        models,
        offers: Some(offers),
        persisted: None,
        persister,
        events,
        status: Arc::clone(&status),
        pending: VecDeque::new(),
        counters: Counters::default(),
        is_account_told: false,
        closing_until,
        is_closing_told: false,
        last_words: None,
        gives_way: false,
        leaves_running: false,
        is_close_asked: false,
        closers: Vec::new(),
        is_done: false,
        exit: None,
        recovery,
        host,
        folder,
        opener,
        accounts,
        servers,
        conversation,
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

/// The name a conversation begins under: its own where it has one, else the one its viewers
/// know from the runner before, else one the daemon makes.
fn name_of(config: &RunnerConfig, session: &str) -> String {
    let rebuild = config.rebuild.as_ref();
    let kept = || rebuild.and_then(|rebuild| rebuild.stand_in.clone());
    match &config.start {
        LaunchStart::Resume { .. } => session.to_owned(),
        LaunchStart::New { .. } => {
            let named = config.named.clone().or_else(kept);
            named.unwrap_or_else(|| session.to_owned())
        }
        LaunchStart::Fork { .. } => kept().unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
    }
}

/// A new conversation is named by the server alone: the id its start has is a stand-in. Named and
/// not heard of since, it may have begun there.
fn codex_start(config: &RunnerConfig, session: String) -> CodexStart {
    match &config.start {
        LaunchStart::New { .. } => match &config.named {
            Some(thread) => CodexStart::Unheard {
                thread: thread.clone(),
            },
            None => CodexStart::New,
        },
        LaunchStart::Resume { .. } => CodexStart::Resume { thread: session },
        LaunchStart::Fork { .. } => CodexStart::Fork {
            thread: session,
            before_turn: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::chat::recovery::Breakage;
    use crate::chat::runner::config::{LaunchChoice, Rebuild};

    const SAVED: &str = "0f4e2c1a-7b3d-7e5f-8a9b-1c2d3e4f5a6b";
    const SHOWN: &str = "1f4e2c1a-7b3d-7e5f-8a9b-1c2d3e4f5a6b";

    fn config(start: LaunchStart, stand_in: Option<&str>) -> RunnerConfig {
        let mut config = RunnerConfig::new(start, LaunchChoice::default());
        config.rebuild = stand_in.map(|stand_in| Rebuild {
            cause: Breakage::BridgeEnded,
            delay: Duration::ZERO,
            stand_in: Some(stand_in.to_owned()),
            was_answering: false,
            is_given_up: false,
        });
        config
    }

    #[test]
    fn begins_under_the_name_its_viewers_know() {
        let session = || SAVED.to_owned();
        let new = LaunchStart::New { session: session() };
        assert_eq!(name_of(&config(new.clone(), None), SAVED), SAVED);
        assert_eq!(name_of(&config(new.clone(), Some(SHOWN)), SAVED), SHOWN);
        let mut named = config(new, None);
        named.named = Some(SHOWN.to_owned());
        assert_eq!(name_of(&named, SAVED), SHOWN);
        let fork = LaunchStart::Fork { session: session() };
        let made = name_of(&config(fork.clone(), None), SAVED);
        assert_ne!(made, SAVED, "never the one it is forked from");
        assert!(cm_proto::chat::is_session_id(&made));
        assert_eq!(name_of(&config(fork, Some(SHOWN)), SAVED), SHOWN);
        let resume = LaunchStart::Resume { session: session() };
        assert_eq!(name_of(&config(resume, Some(SHOWN)), SAVED), SAVED);
    }
}
