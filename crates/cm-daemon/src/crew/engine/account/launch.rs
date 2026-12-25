//! Starting a member's conversation: the account's Linux, then Claude Code or Codex in the
//! task's worktree with full access, its instructions and its `task` server. Only the CLI's
//! public flags, as for a goal's 駕駛員.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use cm_chat::conversation::PersonMessages;
use cm_model::{InstanceId, Provider};
use cm_proto::chat::PermissionModeId;
use cm_proto::{ApiError, CrewProblem, ErrorCode};
use tokio::sync::mpsc;

use super::super::{End, Input, Message, Output, RunSpec, Start, ends};
use super::hosted::Hosted;
use super::{Accounts, codex};
use crate::chat::runners::{LaunchChoice, LaunchStart, OwnServer, OwnedLaunch, RunnerConfig};
use crate::chat::{ChatService, Live, OwnedStart, record_size};
use crate::chat_host::{ChatViewerSeat, team_owned};
use crate::crew::TASK_SERVER_PREFIX;
use crate::crew::lead::code_mode::CodeMode;
use crate::team::agents::command;
use crate::team::linux::LinuxCapacity;
use crate::team::models::CLAUDE_DEFAULT;

/// Claude Code that is not ready this long after its terminal opened (an install of Claude Code
/// comes before that) is stuck.
pub(in crate::crew) const READY: Duration = Duration::from_secs(90);
/// Where many programs wait for a processor, it may only be slow: starting it over is no faster.
const BUSY_READY: Duration = Duration::from_mins(5);
const MAX_TITLE_CHARS: usize = 200;
const TOO_LARGE: &str = "its conversation grew too large to take up again; it goes on in a new \
                         one from what was done";
const OTHER_SIGN_IN: &str = "its conversation is another Claude sign-in's than the one the account \
                             runs as now; it goes on in a new one from what was done";

/// How long it may take in a Linux that is as `now` says; one that says nothing is taken for
/// busy.
pub(in crate::crew) fn ready_wait(now: Option<LinuxCapacity>) -> Duration {
    match now {
        Some(now) if !now.is_busy() => READY,
        _ => BUSY_READY,
    }
}

pub(super) struct Launched {
    pub(super) chat: Arc<ChatService>,
    pub(super) live: Arc<Live>,
    pub(super) hosted: Hosted,
    /// A new conversation's with Codex is a stand-in's until Codex names it.
    pub(super) session: String,
    /// Keeps the host's own idle stop away: between turns the run waits for a message.
    pub(super) _seat: ChatViewerSeat,
    pub(super) code_mode: CodeMode,
    /// Messages that came meanwhile.
    pub(super) waiting: VecDeque<Message>,
}

pub(super) async fn launch(
    accounts: &dyn Accounts,
    account: InstanceId,
    spec: &RunSpec,
    input: &mut mpsc::Receiver<Input>,
    output: &mpsc::Sender<Output>,
) -> Result<Launched, End> {
    let starting = Output::Activity {
        kind: cm_proto::CrewActivityKind::Starting,
        text: None,
    };
    let _ = output.send(starting).await;
    if !accounts.is_there(account) {
        return Err(End::Unavailable {
            problem: CrewProblem::ProgramMissing,
            detail: "the account no longer exists".into(),
        });
    }
    let provider = spec.worker.provider().unwrap_or_default();
    let mut waiting = VecDeque::new();
    match provider {
        Provider::Claude => claude_ready(accounts, account, spec, input, &mut waiting).await?,
        Provider::Codex => {
            heeding(codex::ready(accounts, account), input, &mut waiting).await??;
        }
    }
    let chat = accounts.chat().ok_or_else(|| End::CannotStart {
        detail: "Claude Manager is stopping".into(),
    })?;
    let (session, start) = match &spec.start {
        Start::Fresh { .. } => {
            let session = uuid::Uuid::new_v4().hyphenated().to_string();
            (session.clone(), LaunchStart::New { session })
        }
        Start::Resume { session, .. } => {
            let session = session.to_ascii_lowercase();
            (session.clone(), LaunchStart::Resume { session })
        }
    };
    let (ready_within, code_mode) = match provider {
        Provider::Claude => {
            let within = heeding(accounts.ready_wait(account), input, &mut waiting).await?;
            let is_option = accounts.has_code_mode(account).await;
            let code_mode = accounts.code_modes().of(&spec.task, account, is_option);
            (within, code_mode)
        }
        // Neither is known there.
        Provider::Codex => (READY, CodeMode::of(None, false)),
    };
    let config = config(
        &chat,
        account,
        provider,
        spec,
        start,
        code_mode,
        ready_within,
    );
    // Hidden before it starts, so that no list ever shows it, also once the daemon starts again.
    // A stand-in's id is no record's: the run keeps the one it goes by, once it has it.
    if !config.has_stand_in() {
        accounts
            .keep_session(&spec.task, &session)
            .await
            .map_err(|detail| End::CannotStart { detail })?;
    }
    chat.hidden.add_member(&session);
    let mut starting = Hosted::start(
        Arc::clone(&chat),
        OwnedStart {
            instance: account,
            folder: spec.worktree.display().to_string(),
            record: team_owned::member_record(&spec.project, &spec.goal, &spec.task),
            config,
        },
    );
    let started = match heeding(&mut starting, input, &mut waiting).await {
        Ok(started) => started,
        Err(end) => {
            Hosted::call_off(starting).await;
            return Err(end);
        }
    };
    let (hosted, live) = started
        .map_err(|_| ends::of_start("its conversation failed to start inside Claude Manager"))?
        .map_err(|error| {
            if team_owned::is_members_full(&error) {
                End::ChatsFull
            } else {
                ends::of_start(&error.message)
            }
        })?;
    tracing::info!(host = %live.host.id, instance = %account, task = spec.task, "started a member's conversation");
    let seat = live.host.chat_viewer();
    Ok(Launched {
        chat,
        live,
        hosted,
        session,
        code_mode,
        _seat: seat,
        waiting,
    })
}

/// Has the account's Linux up with its Claude Code able to go on with the conversation.
async fn claude_ready(
    accounts: &dyn Accounts,
    account: InstanceId,
    spec: &RunSpec,
    input: &mut mpsc::Receiver<Input>,
    waiting: &mut VecDeque<Message>,
) -> Result<(), End> {
    if let Some(problem) = accounts.trouble(account, spec.engine) {
        return Err(unfit(Provider::Claude, problem));
    }
    heeding(accounts.prepare(account), input, waiting)
        .await?
        .map_err(|problem| ends::of_start(&problem))?;
    let Start::Resume { session, .. } = &spec.start else {
        return Ok(());
    };
    let session = session.to_ascii_lowercase();
    // Claude Code reads the whole record to take it up: one far too large never gets ready.
    let bytes = heeding(accounts.record_bytes(account, &session), input, waiting).await?;
    if bytes.is_some_and(|bytes| bytes >= record_size::LIMIT_BYTES) {
        return Err(End::Anew {
            detail: TOO_LARGE.into(),
        });
    }
    // Claude Code would ask whose it is, with nobody there to answer.
    let crossing = accounts.crossing(account, &session, spec.engine);
    if heeding(crossing, input, waiting).await?.is_anew() {
        return Err(End::Anew {
            detail: OTHER_SIGN_IN.into(),
        });
    }
    Ok(())
}

/// What `work` comes to, unless the run is told to end meanwhile; messages wait.
async fn heeding<T>(
    work: impl Future<Output = T>,
    input: &mut mpsc::Receiver<Input>,
    waiting: &mut VecDeque<Message>,
) -> Result<T, End> {
    tokio::pin!(work);
    loop {
        tokio::select! {
            done = &mut work => return Ok(done),
            given = input.recv() => match given {
                Some(Input::Message { message, .. }) => waiting.push_back(message),
                // Nothing holds a terminal that is not up yet.
                Some(Input::CloseMenu(_)) => {}
                Some(Input::PauseSoon { .. }) => return Err(End::Paused),
                Some(Input::Stop) | None => return Err(End::Stopped),
            },
        }
    }
}

fn config(
    chat: &ChatService,
    account: InstanceId,
    provider: Provider,
    spec: &RunSpec,
    start: LaunchStart,
    code_mode: CodeMode,
    ready_within: Duration,
) -> RunnerConfig {
    let instance = cm_proto::chat::InstanceId::from(account.as_uuid());
    let choice = LaunchChoice {
        provider,
        mode: Some(PermissionModeId::Bypass),
        // Claude Code's list's `default` is its own setting.
        model: command::value(spec.model.as_deref())
            .filter(|model| *model != CLAUDE_DEFAULT)
            .map(str::to_owned),
        effort: command::value(spec.effort.as_deref()).map(str::to_owned),
        tier: None,
        worktree: None,
        engine: spec.engine,
        last_engine: None,
        plugin: None,
    };
    let mut config = RunnerConfig::new(start, choice);
    config.title = crate::team::stream::clean(&spec.title, MAX_TITLE_CHARS);
    config.owned = Some(OwnedLaunch {
        server: OwnServer::Member(format!(
            "{TASK_SERVER_PREFIX}{}/{}",
            spec.task, spec.tools.token
        )),
        instructions: spec.instructions.clone(),
        env: spec.env.iter().cloned().chain(code_mode.env()).collect(),
        // The person may type to it too: read at its next step, and the crew alone interrupts.
        person: PersonMessages::NextStep,
        ready_within,
        fallback_mode: provider
            .is_claude()
            .then(|| fallback_mode(chat.known.of(instance).desktop_mode)),
    });
    // What ends under it ends the run: the crew says whether it goes on.
    config.recovery.max_rebuilds = 0;
    config
}

/// The mode Claude Code takes when the account's organization disables full access: the one the
/// account's own conversations start in, else one that edits without asking, as nobody sits at
/// a member's.
fn fallback_mode(desktop_mode: Option<PermissionModeId>) -> PermissionModeId {
    match desktop_mode {
        Some(mode @ (PermissionModeId::Auto | PermissionModeId::AcceptEdits)) => mode,
        _ => PermissionModeId::AcceptEdits,
    }
}

pub(super) fn unfit(provider: Provider, problem: CrewProblem) -> End {
    End::Unavailable {
        problem,
        detail: super::words(provider, problem).into(),
    }
}

/// `failure` is told where Linux itself kept the program back; else only that it did not start.
pub(super) fn did_not_start(failure: Option<ApiError>, words: &str) -> End {
    let kept_back = failure.filter(|error| {
        error.code == ErrorCode::ConversationsNotMounted || ends::of_disk(&error.message).is_some()
    });
    End::CannotStart {
        detail: kept_back.map_or_else(|| words.to_owned(), |error| error.message),
    }
}
