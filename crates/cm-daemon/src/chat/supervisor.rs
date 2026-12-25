//! One conversation's runners, one after another (stage2.md, 執行者當掉後的重建). The handle
//! reaches whichever runs it now; when one ends though nobody let it go (it panicked, stopped
//! by itself, or a program ended under it), the supervisor stops what is left of its programs,
//! keeps the host meanwhile, and starts the next from what the host kept (`conversation.json`,
//! as [繼續] does), each rebuild in a row later than the one before. Past the limit the next
//! runner only ends the conversation: it stays readable, and the host ends for [繼續].

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_proto::ApiError;
use cm_proto::chat::PermissionModeId;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinError;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::answered::{Answer, Answered};
use super::earlier_texts::EarlierTexts;
use super::handle::{RunnerStart, RunnerStatus};
use super::recovery::{self, Breakage, Recovery};
use super::runner::config::{Rebuild, RunnerConfig};
use super::runner::{Generation, Message, RoleOpener, RunnerExit};
use crate::chat_host::{Host, HostHold};

/// How long a runner that ended gets to write what it kept.
const FLUSH_WAIT: Duration = Duration::from_secs(5);

/// How a conversation's runners are made, the first and each that follows one: `runner::spawn`
/// and what it takes, for conversations with Claude.
pub(crate) type Spawn = Arc<
    dyn Fn(
            RunnerStart,
            Arc<Recovery>,
            Option<HostHold>,
            Option<Arc<watch::Sender<RunnerStatus>>>,
        ) -> Result<Generation, ApiError>
        + Send
        + Sync,
>;

/// The runner now, by its number from 0; none between two.
type Current = Option<(u32, mpsc::Sender<Message>)>;

/// What every handle of one conversation shares.
pub(crate) struct Shared {
    current: watch::Receiver<Current>,
    pub(crate) status: watch::Receiver<RunnerStatus>,
    finished: CancellationToken,
    closing: CancellationToken,
    answered: Mutex<Answered>,
    answered_desktop: Mutex<Answered>,
    /// Held while a switch is on its way to the runner: the later of two is taken last, also
    /// where both had to wait for the next runner.
    pub(crate) switching: tokio::sync::Mutex<()>,
    /// What the runners before the one now let go of their whole texts.
    pub(crate) earlier: Arc<EarlierTexts>,
}

/// The runner a call goes to.
pub(crate) struct Reached {
    pub(crate) generation: u32,
    pub(crate) inbox: mpsc::Sender<Message>,
}

impl Shared {
    /// The runner now, waiting while one is rebuilt; with `after`, one later than that.
    pub(crate) async fn current(&self, after: Option<u32>) -> Option<Reached> {
        let mut current = self.current.clone();
        loop {
            if let Some((generation, inbox)) = current.borrow_and_update().clone()
                && after.is_none_or(|after| generation > after)
            {
                return Some(Reached { generation, inbox });
            }
            if self.finished.is_cancelled() {
                return None;
            }
            tokio::select! {
                changed = current.changed() => changed.ok()?,
                () = self.finished.cancelled() => return None,
            }
        }
    }

    pub(crate) fn finished(&self) -> &CancellationToken {
        &self.finished
    }

    /// The service lets go: the runner now ends, and so does any rebuild.
    pub(crate) fn close(&self) {
        self.closing.cancel();
    }

    /// Whether it let go, though the runner may have yet to end.
    pub(crate) fn is_closing(&self) -> bool {
        self.closing.is_cancelled()
    }

    fn keys(&self, is_desktop: bool) -> MutexGuard<'_, Answered> {
        let keys = if is_desktop {
            &self.answered_desktop
        } else {
            &self.answered
        };
        keys.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What a runner before `generation` answered `key`.
    pub(crate) fn answered(&self, is_desktop: bool, key: &str, generation: u32) -> Option<Answer> {
        self.keys(is_desktop)
            .before(key, generation, Instant::now())
    }

    pub(crate) fn remember(&self, is_desktop: bool, key: &str, generation: u32, answer: Answer) {
        self.keys(is_desktop)
            .put(key, generation, answer, Instant::now());
    }
}

/// Starts the conversation's first runner and its supervisor.
pub(crate) fn start(start: RunnerStart, spawn: Spawn) -> Result<Arc<Shared>, ApiError> {
    let recovery = Arc::new(Recovery::new(start.config.recovery));
    let host = Arc::clone(&start.host);
    let opener = Arc::clone(&start.opener);
    let config = start.config.clone();
    let first = spawn(start, Arc::clone(&recovery), None, None)?;
    let (current_sender, current) = watch::channel(Some((0, first.inbox.clone())));
    let shared = Arc::new(Shared {
        current,
        status: first.status.subscribe(),
        finished: CancellationToken::new(),
        closing: CancellationToken::new(),
        answered: Mutex::default(),
        answered_desktop: Mutex::default(),
        switching: tokio::sync::Mutex::default(),
        earlier: Arc::default(),
    });
    let supervisor = Supervisor {
        host,
        opener,
        spawn,
        recovery,
        config,
        current: current_sender,
        status: Arc::clone(&first.status),
        finished: shared.finished.clone(),
        closing: shared.closing.clone(),
        earlier: Arc::clone(&shared.earlier),
    };
    tokio::spawn(supervisor.run(first));
    Ok(shared)
}

struct Supervisor {
    host: Arc<Host>,
    opener: Arc<dyn RoleOpener>,
    spawn: Spawn,
    recovery: Arc<Recovery>,
    /// What the runner now was started with.
    config: RunnerConfig,
    current: watch::Sender<Current>,
    /// The conversation's status, kept by the runner now.
    status: Arc<watch::Sender<RunnerStatus>>,
    finished: CancellationToken,
    closing: CancellationToken,
    /// Not the handles' [`Shared`]: the runner ends once no handle is left.
    earlier: Arc<EarlierTexts>,
}

impl Supervisor {
    async fn run(mut self, mut generation: Generation) {
        let mut number = 0;
        loop {
            let mut exit = self.follow(&mut generation).await;
            if let Ok(RunnerExit::Broken { texts, .. }) = &mut exit {
                self.earlier.keep(std::mem::take(texts));
            }
            self.current.send_replace(None);
            let _ = tokio::time::timeout(FLUSH_WAIT, generation.flushed.cancelled()).await;
            let Some((cause, hold)) = broken(exit) else {
                break;
            };
            let is_given_up = self
                .config
                .rebuild
                .as_ref()
                .is_some_and(|rebuild| rebuild.is_given_up);
            if is_given_up || self.closing.is_cancelled() || self.recovery.is_off() {
                break;
            }
            number += 1;
            match self.rebuild(cause, hold, number).await {
                Some(next) => generation = next,
                None => break,
            }
        }
        self.current.send_replace(None);
        self.finished.cancel();
    }

    /// Waits for the runner's task to end; asks it to end once the service lets go or no
    /// handle is left.
    async fn follow(&mut self, generation: &mut Generation) -> Result<RunnerExit, JoinError> {
        let mut is_closing = false;
        loop {
            tokio::select! {
                exit = &mut generation.task => return exit,
                () = self.closing.cancelled(), if !is_closing => {
                    is_closing = true;
                    ask_to_close(&generation.inbox);
                }
                () = self.current.closed(), if !is_closing => {
                    is_closing = true;
                    ask_to_close(&generation.inbox);
                }
            }
        }
    }

    /// Starts the next runner after `cause`; none when there is nothing to rebuild.
    async fn rebuild(
        &mut self,
        cause: Breakage,
        hold: Option<HostHold>,
        number: u32,
    ) -> Option<Generation> {
        // A conversation that had ended is not started again: its log was all there was.
        if self.status.borrow().ended.is_some() {
            return None;
        }
        let Some(hold) = hold.or_else(|| self.host.hold()) else {
            tracing::info!(host = %self.host.id, cause = cause.word(), "a conversation broke as its host ended; nothing to rebuild");
            return None;
        };
        if matches!(cause, Breakage::RunnerPanicked | Breakage::RunnerStopped) {
            tracing::error!(host = %self.host.id, cause = cause.word(), "a conversation's runner failed");
        }
        let attempt = self.recovery.claim(Instant::now());
        self.host.stop_programs();
        self.until_quiet().await;
        if self.closing.is_cancelled() || !self.host.is_steady() {
            return None;
        }
        let previous = self.status.borrow().clone();
        let mut config = super::resume::kept_here(&self.host)
            .await
            .unwrap_or_else(|| self.config.clone());
        go_on_as(&mut config, &previous, &self.config);
        config.recovery = self.config.recovery;
        config.rebuild = Some(Rebuild {
            cause,
            delay: attempt.map_or(Duration::ZERO, |attempt| attempt.delay),
            stand_in: stand_in(&config, &previous),
            was_answering: was_answering(&previous, &self.config),
            is_given_up: attempt.is_none(),
        });
        match attempt {
            Some(attempt) => {
                tracing::warn!(host = %self.host.id, cause = cause.word(), attempt = attempt.number, delay_ms = attempt.delay.as_millis() as u64, "rebuilding a conversation");
                self.host
                    .set_recovery(Some(recovery::rebuilding(cause, attempt.number)));
            }
            None => {
                let count = self.recovery.count(Instant::now());
                tracing::warn!(host = %self.host.id, cause = cause.word(), rebuilds = count, "a conversation broke too often; it stays ended until it is continued");
            }
        }
        let start = RunnerStart {
            host: Arc::clone(&self.host),
            opener: Arc::clone(&self.opener),
            config: config.clone(),
        };
        let status = Some(Arc::clone(&self.status));
        match (self.spawn)(start, Arc::clone(&self.recovery), Some(hold), status) {
            Ok(generation) => {
                self.config = config;
                self.current
                    .send_replace(Some((number, generation.inbox.clone())));
                Some(generation)
            }
            Err(error) => {
                tracing::warn!(host = %self.host.id, code = %error.code, "could not rebuild a conversation");
                None
            }
        }
    }

    /// Waits for the programs that are left to end, a while at most.
    async fn until_quiet(&self) {
        let mut tap = self.host.tap.subscribe();
        let deadline = Instant::now() + self.recovery.policy().settle;
        while self.host.has_programs() {
            tokio::select! {
                changed = tap.changed() => if changed.is_err() {
                    return;
                },
                () = tokio::time::sleep_until(deadline) => {
                    tracing::warn!(host = %self.host.id, "a conversation's programs did not end in time; rebuilding it anyway");
                    return;
                }
                () = self.closing.cancelled() => return,
            }
        }
    }
}

/// What a runner's end calls for: what ended under it, and the host's hold when it kept one.
fn broken(exit: Result<RunnerExit, JoinError>) -> Option<(Breakage, Option<HostHold>)> {
    match exit {
        Ok(RunnerExit::Done) => None,
        Ok(RunnerExit::Broken { cause, hold, .. }) => Some((cause, Some(hold))),
        Ok(RunnerExit::Stopped) => Some((Breakage::RunnerStopped, None)),
        Err(error) if error.is_panic() => Some((Breakage::RunnerPanicked, None)),
        // Cancelled: the runtime itself is going.
        Err(_) => None,
    }
}

fn ask_to_close(inbox: &mpsc::Sender<Message>) {
    let inbox = inbox.clone();
    tokio::spawn(async move {
        let (reply, _answer) = oneshot::channel();
        let _ = inbox.send(Message::Close { reply }).await;
    });
}

/// `claude` starts again with what it ran with last, never with more rights than the person
/// chose afresh: full access, which only a confirmed relaunch gives, comes back as the default.
/// A 駕駛員 and a member always run with full access (owner decision of 2026-11-30), so theirs stays.
fn go_on_as(config: &mut RunnerConfig, previous: &RunnerStatus, before: &RunnerConfig) {
    let running = &previous.running;
    config.launch.mode = match running.mode.or(config.launch.mode) {
        Some(PermissionModeId::Bypass) if before.owned.is_none() => Some(PermissionModeId::Default),
        mode => mode,
    };
    if running.model.is_some() {
        config.launch.model.clone_from(&running.model);
    }
    if running.last_engine.is_some() {
        config.launch.last_engine = running.last_engine;
    }
    if running.effort.is_some() {
        config.launch.effort.clone_from(&running.effort);
    }
    if running.tier.is_some() {
        config.launch.tier.clone_from(&running.tier);
    }
    // No size of its own: `claude` starts at the size the host's terminal had last.
    config.size = None;
    config.parent = config.parent.clone().or_else(|| before.parent.clone());
    config.is_sub_session |= before.is_sub_session;
    config.tells_trust |= before.tells_trust;
    // Its tools and instructions are never kept on disk: they come from the run before.
    config.owned.clone_from(&before.owned);
}

/// Whether a turn ran as it broke, or before an earlier break since which no `claude` got going.
/// What becomes of a 駕駛員's or a member's turn is the crew's to say.
fn was_answering(previous: &RunnerStatus, before: &RunnerConfig) -> bool {
    let is_told_of = || {
        let earlier = before.rebuild.as_ref();
        !previous.is_linked && earlier.is_some_and(|rebuild| rebuild.was_answering)
    };
    before.owned.is_none() && (previous.status.turn_started_at.is_some() || is_told_of())
}

/// One that begins under a stand-in's id, and never said anything, goes on under the name its
/// viewers know.
fn stand_in(config: &RunnerConfig, previous: &RunnerStatus) -> Option<String> {
    config.has_stand_in().then(|| previous.chat.session.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::runner::config::{LaunchChoice, LaunchStart};

    fn status(running: LaunchChoice) -> RunnerStatus {
        RunnerStatus {
            host: "h".into(),
            is_linked: false,
            stuck: None,
            last_words: None,
            is_compacting: false,
            is_cleared: false,
            chat: cm_proto::chat::ChatRef {
                instance: "0194e3a0-0000-7000-8000-000000000001".parse().unwrap(),
                session: "33333333-2222-4333-8444-555555555555".into(),
            },
            chain: Vec::new(),
            epoch: "e".into(),
            status: cm_proto::chat::ChatStatus {
                state: cm_proto::chat::ConversationState::Idle,
                need: None,
                is_live: true,
                turn_started_at: None,
                turn_tokens: 0,
                cannot_send: None,
                cannot_resume: None,
                is_unseen: false,
                engine_block: None,
                cannot_start: None,
                codex_block: None,
            },
            but_for_own_card: None,
            title: String::new(),
            cwd: "/p".into(),
            worktree: None,
            parent: None,
            origin: None,
            is_resumed: false,
            is_unseen: false,
            ended: None,
            running,
            refused: None,
            kept: None,
            tasks: Vec::new(),
            updated_at: cm_proto::chat::Timestamp::UNIX_EPOCH,
        }
    }

    fn resumed(mode: Option<PermissionModeId>) -> RunnerConfig {
        RunnerConfig::new(
            LaunchStart::Resume {
                session: "33333333-2222-4333-8444-555555555555".into(),
            },
            LaunchChoice {
                mode,
                model: Some("sonnet".into()),
                ..LaunchChoice::default()
            },
        )
    }

    #[test]
    fn goes_on_as_it_ran_last_but_never_with_full_access() {
        let mut config = resumed(Some(PermissionModeId::AcceptEdits));
        let running = LaunchChoice {
            mode: Some(PermissionModeId::Plan),
            effort: Some("high".into()),
            ..LaunchChoice::default()
        };
        go_on_as(&mut config, &status(running), &resumed(None));
        assert_eq!(config.launch.mode, Some(PermissionModeId::Plan));
        assert_eq!(config.launch.model.as_deref(), Some("sonnet"), "kept");
        assert_eq!(config.launch.effort.as_deref(), Some("high"));

        let mut config = resumed(Some(PermissionModeId::Default));
        let running = LaunchChoice {
            mode: Some(PermissionModeId::Bypass),
            ..LaunchChoice::default()
        };
        go_on_as(&mut config, &status(running), &resumed(None));
        assert_eq!(config.launch.mode, Some(PermissionModeId::Default));
    }

    #[test]
    fn a_turn_it_broke_in_is_told_of_once_a_claude_gets_going() {
        let broke = |is_linked, had_turn: bool| {
            let mut status = status(LaunchChoice::default());
            status.is_linked = is_linked;
            let started = had_turn.then_some(cm_proto::chat::Timestamp::UNIX_EPOCH);
            status.status.turn_started_at = started;
            status
        };
        let mut before = resumed(None);
        assert!(was_answering(&broke(true, true), &before));
        assert!(!was_answering(&broke(true, false), &before));
        before.rebuild = Some(Rebuild {
            cause: Breakage::ClaudeEnded,
            delay: Duration::ZERO,
            stand_in: None,
            was_answering: true,
            is_given_up: false,
        });
        assert!(was_answering(&broke(false, false), &before), "broke again");
        assert!(!was_answering(&broke(true, false), &before), "idle since");
    }

    #[test]
    fn a_lead_goes_on_with_full_access() {
        let mut before = resumed(Some(PermissionModeId::Bypass));
        before.owned = Some(crate::chat::runner::config::OwnedLaunch {
            server: crate::chat::runner::config::OwnServer::Lead(
                "builtin:crew/lead/otest1/k0123456789ab".into(),
            ),
            instructions: "Lead.".into(),
            env: Vec::new(),
            person: Default::default(),
            ready_within: std::time::Duration::from_secs(90),
            fallback_mode: Some(PermissionModeId::AcceptEdits),
        });
        let mut config = resumed(None);
        let running = LaunchChoice {
            mode: Some(PermissionModeId::Bypass),
            ..LaunchChoice::default()
        };
        go_on_as(&mut config, &status(running), &before);
        assert_eq!(config.launch.mode, Some(PermissionModeId::Bypass));
        assert_eq!(
            config.owned.and_then(|lead| lead.fallback_mode),
            Some(PermissionModeId::AcceptEdits)
        );
    }
}
