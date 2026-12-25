//! Hooks for tests of the `fake` build, reaching what only an account's Linux reaches in a real
//! run. Not in release builds; Unix only, where the stand-in for Linux runs.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use cm_model::InstanceId;
use serde_json::Value;

use crate::chat::by_provider::ByProvider;
use crate::codex::CodexAccounts;
use crate::daemon::Daemon;
use crate::mcp::builtin_rpc::{Progress, Tools};

mod codex;
mod desktop_chats;
mod list_reads;
mod plugins;

pub use codex::{
    CodexPerson, CodexQuestion, CodexTroubles, CodexTurn, GuestCodex, TerminalCodex,
    bring_codex_thread_back, doubt_codex_sign_in, guest_codex, open_codex_crew_tools,
    read_list_on_a_phone,
};
pub use desktop_chats::{
    answer_in_linux, break_linux, give_to_the_crew, is_claude_desktop_running, open_in_linux,
    opened_in_linux, records_in_linux, slow_to_say_in_linux, start_for_plugin,
};
pub(crate) use list_reads::{ListRead, note as note_read};
pub use list_reads::{ListReads, list_reads};
pub use plugins::{PLUGIN, PLUGIN_PAGE, run_plugin, use_plugin_tool};

pub use crate::chat::Records;
pub use crate::chat::current::{ChatNow, QueuedWhole, WaitingCard};
pub use crate::chat::probe::{
    BRIDGE_LOADER, BridgeProgram, ChatFault, ChatProbe, ProbeEvent, ProbeLaunch, ProbeStart,
    ProbeStatus, RebuildTiming,
};
pub use crate::runtime::ToolsStanding;

pub use crate::crew::lead::testing::{CrewLeads, FakeCore, FakeGoal, start_crew_leads};
pub use crate::disk_move::{
    FlushFault, Impatience, MoveGate, MovePoint, copy_in_full, fail_flushes_of, give_up_soon,
    stop_moves_at,
};

static DAEMONS: Mutex<Vec<Weak<Daemon>>> = Mutex::new(Vec::new());

/// What the daemon that starts next on `data` starts its conversations on.
struct NextChats {
    data: PathBuf,
    runners: ScriptedRunners,
    /// Those with Codex run on the daemon's own runners.
    is_claude_alone: bool,
    kept: Duration,
    tick: Duration,
}

static NEXT_CHATS: Mutex<Vec<NextChats>> = Mutex::new(Vec::new());

pub(crate) fn register(daemon: &Arc<Daemon>) {
    let data = daemon.paths.data_dir();
    let mut next = NEXT_CHATS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(at) = next.iter().position(|next| next.data == data) {
        let next = next.swap_remove(at);
        follow_accounts(daemon, next.runners.clone());
        let scripted = Arc::new(next.runners);
        daemon.chat.use_starter(if next.is_claude_alone {
            Arc::new(ByProvider::new(scripted, daemon.chat.starter()))
        } else {
            scripted
        });
        daemon.chat.set_timing(next.kept, next.tick);
    }
    drop(next);
    let mut daemons = DAEMONS.lock().unwrap_or_else(PoisonError::into_inner);
    daemons.retain(|daemon| daemon.strong_count() > 0);
    daemons.push(Arc::downgrade(daemon));
}

static IS_MEMORY_UNKNOWN: AtomicBool = AtomicBool::new(false);

/// From now on no daemon of this process can read this computer's memory, so that nothing waits
/// for what else runs on it.
pub fn forget_memory() {
    IS_MEMORY_UNKNOWN.store(true, Ordering::Relaxed);
}

pub(crate) fn is_memory_unknown() -> bool {
    IS_MEMORY_UNKNOWN.load(Ordering::Relaxed)
}

/// The newest daemon on `data`: one that stopped may linger a while after another started.
pub(crate) fn daemon(data: &Path) -> Option<Arc<Daemon>> {
    DAEMONS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .rev()
        .filter_map(Weak::upgrade)
        .find(|daemon| daemon.paths.data_dir() == data)
}

/// The TCP forwarding rules that have a listener (running, or waiting for its account), on the
/// daemon whose data folder is `data`; `None` without such a daemon. Unlike `port.list`, asking
/// makes none.
pub async fn forwarding_listeners(data: &Path) -> Option<Vec<String>> {
    Some(daemon(data)?.ports.listener_rules().await)
}

/// How many sub-sessions Claude opened in `instance` still count toward its task limit, on the
/// daemon whose data folder is `data`.
pub fn sub_sessions(data: &Path, instance: InstanceId) -> Option<usize> {
    Some(daemon(data)?.team.sub_session_count(instance))
}

/// Gives `account` the shared folder `folder` as a task would (`docs/crew.md`〈git〉), named by
/// its lead's account, its id and its title, on the daemon whose data folder is `data`; why it
/// could not.
pub async fn share_for_task(
    data: &Path,
    folder: cm_model::FolderId,
    account: InstanceId,
    leader: InstanceId,
    job: &str,
    label: &str,
) -> Option<Result<(), String>> {
    let daemon = daemon(data)?;
    let task = cm_store::TaskShare {
        leader,
        job: job.to_owned(),
        label: label.to_owned(),
    };
    let shared = crate::sharing::share_for_task(&daemon, folder, account, task).await;
    Some(shared.map(|_| ()))
}

/// Makes what `instance`'s Claude Code was last heard to offer as old as can be, on the daemon
/// whose data folder is `data`: whoever looks at it next has it read again.
pub fn age_claude_models(data: &Path, instance: InstanceId) -> Option<()> {
    daemon(data)?.claude_models.age(instance);
    Some(())
}

/// What `instance`'s last `desktop.open` would have put in its Linux and started, on the
/// daemon whose data folder is `data`: `{argv, plugin, chat}`, the launcher's command line,
/// Claude Manager's plugin files by path (`null` without one) and the Chat tab's entries.
/// `None` before any opening, or without such a daemon.
pub fn desktop_launch(data: &Path, instance: InstanceId) -> Option<Value> {
    let handle = daemon(data)?.instances.get(instance)?;
    match handle.account()? {
        crate::runtime::Account::Fake(account) => account.desktop_launch(),
        crate::runtime::Account::Real(_) => None,
    }
}

fn simulated(data: &Path, instance: InstanceId) -> Option<Arc<crate::runtime::FakeAccount>> {
    match daemon(data)?.instances.get(instance)?.account()? {
        crate::runtime::Account::Fake(account) => Some(Arc::clone(account)),
        crate::runtime::Account::Real(_) => None,
    }
}

/// The files attached to chat messages that `instance`'s Linux holds, oldest first, each with
/// its path there.
pub fn attachments(data: &Path, instance: InstanceId) -> Option<Vec<(String, Vec<u8>)>> {
    let held = simulated(data, instance)?.attachments();
    Some(
        held.into_iter()
            .map(|(path, content)| (path, content.to_vec()))
            .collect(),
    )
}

/// Leaves the disk of `instance`'s Linux with `bytes` free for attached files.
pub fn set_free_space(data: &Path, instance: InstanceId, bytes: u64) -> Option<()> {
    simulated(data, instance)?.set_free_space(bytes);
    Some(())
}

/// From now on every start of `instance` fails with `error`, once it is under way.
pub fn refuse_starts(data: &Path, instance: InstanceId, error: cm_proto::ApiError) -> Option<()> {
    simulated(data, instance)?.refuse_starts(error);
    Some(())
}

/// From now on `instance`'s sessions get as far with Claude Manager's tools as `standing` says.
pub fn tools_stand(data: &Path, instance: InstanceId, standing: ToolsStanding) -> Option<()> {
    simulated(data, instance)?.tools_stand(standing);
    Some(())
}

/// From now on `instance` takes `takes` over each change of its settings.
pub fn slow_changes(data: &Path, instance: InstanceId, takes: Duration) -> Option<()> {
    simulated(data, instance)?.slow_changes(takes);
    Some(())
}

/// Makes installing Google Chrome fail in `instance`'s Linux, or work again.
pub fn break_chrome(data: &Path, instance: InstanceId, is_broken: bool) -> Option<()> {
    simulated(data, instance)?.break_chrome(is_broken);
    Some(())
}

/// Makes `instance`'s Linux fail the next `times` times that it is given a time zone, which a
/// start does once and tries again before it fails.
pub fn refuse_timezone(data: &Path, instance: InstanceId, times: u32) -> Option<()> {
    simulated(data, instance)?.refuse_timezone(times);
    Some(())
}

/// Whether `instance`'s Linux has Google Chrome.
pub fn has_chrome(data: &Path, instance: InstanceId) -> Option<bool> {
    Some(simulated(data, instance)?.desktop_installed(cm_proto::DesktopApp::Chrome))
}

/// The command line of `instance`'s last Google Chrome session.
pub fn chrome_launch(data: &Path, instance: InstanceId) -> Option<Vec<String>> {
    simulated(data, instance)?.chrome_launch()
}

/// Whether `instance`'s Linux holds Claude Code.
pub fn has_claude_code(data: &Path, instance: InstanceId) -> Option<bool> {
    Some(simulated(data, instance)?.has_claude_code())
}

/// From now on Claude cannot be taken out of `instance`'s Linux, or can again.
pub fn keep_claude(data: &Path, instance: InstanceId, is_kept: bool) -> Option<()> {
    simulated(data, instance)?.keep_claude(is_kept);
    Some(())
}

/// Whether `instance` had Codex when its Linux last started; `false` before its first start.
pub fn has_codex(data: &Path, instance: InstanceId) -> Option<bool> {
    Some(simulated(data, instance)?.has_codex())
}

/// From now on `instance`'s Codex cannot be used for `trouble`, or can again. One that is
/// installed already stays so.
pub fn break_codex(
    data: &Path,
    instance: InstanceId,
    trouble: Option<cm_instance::CodexError>,
) -> Option<()> {
    simulated(data, instance)?.break_codex(trouble);
    Some(())
}

/// Brings `instance` to where a conversation with its Codex can begin, as one that opens does, on
/// the daemon whose data folder is `data`.
pub async fn codex_ready(
    data: &Path,
    instance: InstanceId,
) -> Option<Result<(), cm_proto::ApiError>> {
    let codex = Arc::clone(&daemon(data)?.codex);
    Some(codex.ready(instance).await)
}

/// A program in a terminal session of `instance` asks to open `url`, as a real session's does:
/// whether it became a pending sign-in.
pub fn open_from_terminal(data: &Path, instance: InstanceId, url: &str) -> Option<bool> {
    let url = url::Url::parse(url).ok()?;
    let session = cm_model::SessionId::generate();
    let browser = &daemon(data)?.guest_browser;
    Some(browser.terminal_link(instance, session, &url, true, false))
}

/// A sign-in asked for in a terminal session of `instance` whose Linux has no Google Chrome yet.
pub struct HeldSignIn {
    logins: Arc<crate::login::Logins>,
    session: cm_model::SessionId,
}

impl HeldSignIn {
    /// Its terminal closes, and Claude Code with it.
    pub fn end(&self) {
        self.logins.session_ended(self.session);
    }
}

/// [`open_from_terminal`] of a sign-in while Linux has no Google Chrome; `is_persons` when the
/// person was typing there. `None` if it did not become a pending one.
pub fn sign_in_without_chrome(
    data: &Path,
    instance: InstanceId,
    url: &str,
    is_persons: bool,
) -> Option<HeldSignIn> {
    let url = url::Url::parse(url).ok()?;
    let session = cm_model::SessionId::generate();
    let daemon = daemon(data)?;
    daemon
        .guest_browser
        .terminal_link(instance, session, &url, false, is_persons)
        .then(|| HeldSignIn {
            logins: Arc::clone(&daemon.logins),
            session,
        })
}

/// A program in `instance`'s Linux asks the account's hub to open `link`, as `cm-mcp open-url`
/// does there.
pub fn browse_from_linux(data: &Path, instance: InstanceId, link: &str) -> Option<()> {
    daemon(data)?.guest_browser.from_guest(instance, link);
    Some(())
}

/// Claude Desktop's session in an account's Linux; ends when dropped.
pub struct OpenDesktop {
    io: crate::runtime::SessionIo,
}

impl Drop for OpenDesktop {
    fn drop(&mut self) {
        self.io.terminate.cancel();
    }
}

/// Opens Claude Desktop's session in `instance`'s Linux as `desktop.open` does once it is
/// installed, on the daemon whose data folder is `data`; `None` without such a daemon or account.
pub async fn open_desktop(data: &Path, instance: InstanceId) -> Option<OpenDesktop> {
    let handle = daemon(data)?.instances.get(instance)?;
    let account = handle.account()?;
    let io = account
        .open_desktop(
            cm_proto::DesktopApp::Claude,
            cm_instance::DesktopButtons::Hidden,
        )
        .await
        .ok()?;
    Some(OpenDesktop { io })
}

/// `tools/list` of the built-in `cm-feedback` server.
pub fn claude_feedback_tools() -> Value {
    crate::feedback::claude::definitions()
}

/// Calls the built-in `cm-feedback` tool `name` as `instance`'s Claude would, working in `cwd`,
/// on the daemon whose data folder is `data`; programs the tool runs in Linux run on this
/// computer instead. Answers the `tools/call` result, or `None` without such a daemon.
pub async fn claude_feedback(
    data: &Path,
    instance: InstanceId,
    cwd: &str,
    name: &str,
    arguments: Value,
) -> Option<Value> {
    let daemon = daemon(data)?;
    let session = crate::feedback::claude::Session {
        reports: Arc::clone(&daemon.claude_reports),
        instance,
        cwd: cwd.to_owned(),
        launcher: Arc::new(crate::mcp::host_linux::HostLinux),
    };
    Some(
        session
            .call(name.to_owned(), arguments, Progress::none())
            .await,
    )
}

/// `tools/list` of the built-in `cm-pages` server.
pub fn share_pages_tools() -> Value {
    crate::share_pages::definitions()
}

/// Calls the built-in `cm-pages` tool `name` as `instance`'s Claude would, working in `cwd`, on
/// the daemon whose data folder is `data`; the files a page is read from are read on this
/// computer instead of Linux. Answers the `tools/call` result, or `None` without such a daemon.
pub async fn share_pages_tool(
    data: &Path,
    instance: InstanceId,
    cwd: &str,
    name: &str,
    arguments: Value,
) -> Option<Value> {
    let daemon = daemon(data)?;
    let session = crate::share_pages::Session {
        pages: Arc::clone(&daemon.share_pages),
        instance,
        cwd: cwd.to_owned(),
        launcher: Arc::new(crate::mcp::host_linux::HostLinux),
    };
    Some(
        session
            .call(name.to_owned(), arguments, Progress::none())
            .await,
    )
}

/// Says how the simulated account is signed in to Claude Code from now on.
pub fn sign_ins(data: &Path, instance: InstanceId, sign_ins: cm_instance::SignIns) -> Option<()> {
    let handle = daemon(data)?.instances.get(instance)?;
    match handle.account()? {
        crate::runtime::Account::Fake(account) => account.set_sign_ins(sign_ins),
        crate::runtime::Account::Real(_) => return None,
    }
    Some(())
}

/// Makes the daemon whose data folder is `data` read `open` of `limit` files as this Mac's
/// open files from now on, with `programs` (name, process id, open files) as the programs
/// holding the most, and takes a reading at once as the minute's would. `false` without such a
/// daemon.
pub async fn set_open_files(
    data: &Path,
    open: u64,
    limit: u64,
    programs: &[(&str, u32, u64)],
) -> bool {
    use crate::open_files::source::{Fixed, Holder, Reading};
    let Some(daemon) = daemon(data) else {
        return false;
    };
    let holders = programs
        .iter()
        .map(|(name, pid, open)| Holder {
            name: (*name).to_owned(),
            pid: *pid,
            open: *open,
        })
        .collect();
    daemon.open_files.replace_source(Arc::new(Fixed {
        reading: Reading { open, limit },
        holders,
    }));
    crate::open_files::read(&daemon).await;
    true
}

/// Starts the daemon's own runner of a conversation on chat host `setup.host`, on the daemon
/// whose data folder is `data`, as the chat service will (`chat.start` with `host`).
pub async fn start_chat(
    data: &Path,
    setup: ProbeStart,
) -> Option<Result<ChatProbe, cm_proto::ApiError>> {
    Some(crate::chat::probe::start(daemon(data)?, setup).await)
}

pub use crate::chat::scripted::{ScriptedConversation, ScriptedRunners, ready_and_hello};

/// From now on the daemon whose data folder is `data` starts its conversations on scripted
/// runners (`chat.start`), which a test drives; an ended conversation is kept for `kept` after
/// its last viewer, and the service looks things over every `tick`.
pub fn script_chats(
    data: &Path,
    kept: std::time::Duration,
    tick: std::time::Duration,
) -> Option<ScriptedRunners> {
    let daemon = daemon(data)?;
    let runners = ScriptedRunners::default();
    follow_accounts(&daemon, runners.clone());
    daemon.chat.use_starter(Arc::new(runners.clone()));
    daemon.chat.set_timing(kept, tick);
    Some(runners)
}

/// Scripted runners run nothing in an account's Linux, so its stopping does not end them as it
/// ends the daemon's runners: this ends them as it does, when an account that was up goes down,
/// until the daemon stops.
fn follow_accounts(daemon: &Arc<Daemon>, runners: ScriptedRunners) {
    use cm_proto::InstanceState;
    let is_up = |state: &InstanceState| {
        matches!(
            state,
            InstanceState::Running | InstanceState::Starting { .. }
        )
    };
    let mut events = daemon.events.subscribe();
    let mut up: std::collections::HashSet<InstanceId> = daemon
        .instances
        .all_with_ids()
        .into_iter()
        .filter(|(_, handle)| handle.with_status(|status| is_up(&status.state)))
        .map(|(id, _)| id)
        .collect();
    let shutdown = daemon.shutdown.clone();
    tokio::spawn(async move {
        loop {
            let event = tokio::select! {
                () = shutdown.cancelled() => return,
                event = events.recv() => event,
            };
            match event {
                Ok(cm_proto::Event::InstanceStatus(change)) => {
                    if is_up(&change.status.state) {
                        up.insert(change.instance);
                    } else if up.remove(&change.instance) {
                        runners.account_stopped(change.instance);
                    }
                }
                Ok(_) | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
            }
        }
    });
}

/// Like [`script_chats`] for the daemon that starts next on `data`, from its start.
pub fn script_next_chats(data: &Path, kept: Duration, tick: Duration) -> ScriptedRunners {
    script_next(data, false, kept, tick)
}

/// The same for its conversations with Claude alone: those with Codex run on the daemon's own
/// runners, and the simulated accounts answer them ([`GuestCodex::turn`]).
pub fn script_next_claude_chats(data: &Path, kept: Duration, tick: Duration) -> ScriptedRunners {
    script_next(data, true, kept, tick)
}

fn script_next(
    data: &Path,
    is_claude_alone: bool,
    kept: Duration,
    tick: Duration,
) -> ScriptedRunners {
    let runners = ScriptedRunners::default();
    let next = NextChats {
        data: data.to_owned(),
        runners: runners.clone(),
        is_claude_alone,
        kept,
        tick,
    };
    let mut waiting = NEXT_CHATS.lock().unwrap_or_else(PoisonError::into_inner);
    waiting.push(next);
    runners
}

/// From now on `chat.start` on the daemon whose data folder is `data` runs its conversations on
/// the daemon's own runners, as a real one does, with each host's bridge running `bridge(host)`
/// instead of `python3 -I -c …`; an ended conversation is kept for `kept` after its last viewer,
/// and the service looks things over every `tick`.
pub fn run_chats(
    data: &Path,
    bridge: BridgeProgram,
    kept: std::time::Duration,
    tick: std::time::Duration,
) -> Option<()> {
    let daemon = daemon(data)?;
    crate::chat::probe::run_on_own_runners(&daemon, bridge);
    daemon.chat.set_timing(kept, tick);
    Some(())
}

/// From now on a phone's opening of a conversation's terminal, on the daemon whose data folder
/// is `data`, lasts `lasts` at most rather than half an hour.
pub fn phone_terminals_last(data: &Path, lasts: std::time::Duration) -> Option<()> {
    daemon(data)?.phone_terminals.set_open_limit(lasts);
    Some(())
}

/// From now on conversations started on the daemon whose data folder is `data` are rebuilt as
/// `timing` says when something ends under them.
pub fn rebuild_chats_within(data: &Path, timing: RebuildTiming) -> Option<()> {
    daemon(data)?.chat.set_recovery(timing.policy());
    Some(())
}

/// Makes the runner of the live conversation `chat` fail as `fault` says.
pub async fn break_chat(
    data: &Path,
    chat: &cm_proto::chat::ChatRef,
    fault: ChatFault,
) -> Option<Result<(), cm_proto::ApiError>> {
    let daemon = daemon(data)?;
    let live = match daemon.chat.live(chat) {
        Ok(live) => live,
        Err(error) => return Some(Err(error)),
    };
    live.runner.fault(fault).await;
    Some(Ok(()))
}

/// Makes the live conversation `chat` let go of its whole texts, as the service does with a
/// large one nobody watches; the bytes it freed, none once it is not live.
pub async fn let_go_of_texts(data: &Path, chat: &cm_proto::chat::ChatRef) -> Option<Option<usize>> {
    let live = daemon(data)?.chat.live(chat).ok();
    let Some(live) = live else {
        return Some(None);
    };
    Some(live.runner.drop_full_texts().await.ok())
}

/// Where the live conversation `chat` stands now, as this computer's remote control reads it.
pub async fn chat_now(
    data: &Path,
    chat: &cm_proto::chat::ChatRef,
) -> Option<Result<ChatNow, cm_proto::ApiError>> {
    Some(daemon(data)?.chat.current(chat).await)
}

/// Someone uses the keyboard or mouse of the computer the daemon whose data folder is `data`
/// runs on, just now (`true`), or nobody has (`false`), as the simulated runtime counts it for
/// notifications.
pub fn touch_the_computer(data: &Path, is_touched: bool) -> Option<()> {
    daemon(data)?
        .desk_input
        .simulate(is_touched.then(std::time::Instant::now));
    Some(())
}

/// `instance`'s usage as one of its conversations would report it (Claude Code's window, the
/// share used from 0 to 100, when it resets), on the daemon whose data folder is `data`: the
/// phones' overview, the scheduler and the usage notifications hear of it as of any other.
pub async fn report_usage(
    data: &Path,
    instance: InstanceId,
    limits: &[(&str, f64, Option<&str>)],
) -> Option<()> {
    let daemon = daemon(data)?;
    let limits: Vec<(String, f64, Option<String>)> = limits
        .iter()
        .map(|(kind, percent, resets)| ((*kind).to_owned(), *percent, resets.map(str::to_owned)))
        .collect();
    crate::remote::accounts::fake::report(&daemon, instance, &limits).await;
    Some(())
}

/// Who `instance`'s Linux is signed in as for the phones' overview, in place of what the
/// simulated runtime says (`Some(None)`: signed out); `None` gives the runtime's back.
pub fn sign_in_as(data: &Path, instance: InstanceId, email: Option<Option<&str>>) -> Option<()> {
    let daemon = daemon(data)?;
    daemon
        .remote_accounts
        .fake
        .sign_in(instance, email.map(|email| email.map(str::to_owned)));
    daemon.remote_accounts.stir();
    Some(())
}

/// `instance`'s Claude Code asks to sign in, as when it opens Claude's sign-in page in a
/// session of its own, on the daemon whose data folder is `data`: whether that became a pending
/// request (`login.requested`), which ends as any other does.
pub fn ask_to_sign_in(data: &Path, instance: InstanceId) -> Option<bool> {
    let daemon = daemon(data)?;
    let page = url::Url::parse("https://claude.ai/oauth/authorize?code=true&state=test").ok()?;
    Some(
        daemon
            .logins
            .opened(instance, cm_model::SessionId::generate(), &page),
    )
}

/// A window place watching a conversation in-process, as `chat.watch` would, without reading
/// what it is pushed until asked: for what a slow viewer gets.
pub struct ChatWatchProbe(crate::chat::Watch);

impl ChatWatchProbe {
    /// What it was given on opening, as the stream's first frame.
    pub fn opened(&self) -> Value {
        serde_json::to_value(cm_proto::ChatWatchEvent::Opened(self.0.opened.clone()))
            .unwrap_or_default()
    }

    /// The next push as the stream's frame; `None` once the viewer was let go.
    pub async fn next(&mut self) -> Option<Value> {
        let push = self.0.next().await?;
        let frame = crate::chat::stream::frame(push);
        Some(serde_json::to_value(frame).unwrap_or_default())
    }
}

/// Opens `chat` as window `window`'s tab on the daemon whose data folder is `data`.
pub async fn watch_chat(
    data: &Path,
    window: &str,
    chat: cm_proto::chat::ChatRef,
) -> Option<Result<ChatWatchProbe, cm_proto::ApiError>> {
    let viewer = crate::chat::Viewer::window(
        window,
        cm_proto::ViewerPlace::Tab,
        1,
        crate::chat::handlers::offered(cm_proto::ClientKind::Gui),
    );
    watch_chat_as(data, viewer, chat).await
}

/// Opens `chat` as a paired phone `phone` would, given the shared capabilities only.
pub async fn watch_chat_as_phone(
    data: &Path,
    phone: &str,
    chat: cm_proto::chat::ChatRef,
) -> Option<Result<ChatWatchProbe, cm_proto::ApiError>> {
    let viewer = crate::chat::Viewer::phone(phone, None, cm_proto::chat::Capability::V1.to_vec());
    watch_chat_as(data, viewer, chat).await
}

async fn watch_chat_as(
    data: &Path,
    viewer: crate::chat::Viewer,
    chat: cm_proto::chat::ChatRef,
) -> Option<Result<ChatWatchProbe, cm_proto::ApiError>> {
    let daemon = daemon(data)?;
    let opened = daemon.chat.open(
        viewer,
        cm_proto::chat::OpenChat {
            chat,
            epoch: None,
            after: None,
        },
    );
    Some(opened.await.map(ChatWatchProbe))
}

/// A connection to the own server `server` of a run of the crew (`builtin:crew/lead/…` of a
/// goal's lead, `builtin:task/…` of a task), from `instance`'s Linux, or from a program on this
/// computer without one, on the daemon whose data folder is `data`: admitted as a real one is.
pub async fn open_crew_tools(
    data: &Path,
    instance: Option<InstanceId>,
    server: &str,
) -> Option<Result<LeadConnection, String>> {
    use crate::mcp::Target;
    let daemon = daemon(data)?;
    let target = match instance {
        Some(instance) => daemon.mcp.target(instance, server, None).await,
        None => here(&daemon, server),
    };
    let target = match target {
        Ok(target) => target,
        Err(refused) => return Some(Err(refused)),
    };
    let opened = match target {
        Target::CrewLead { crew, admission } => {
            LeadConnection::open(|pipe, cancel| {
                crate::crew::serve_lead(crew, admission, pipe, cancel)
            })
            .await
        }
        Target::CrewTask { crew, task, token } => {
            LeadConnection::open(|pipe, cancel| {
                crate::crew::serve_task(crew, task, token, instance, pipe, cancel)
            })
            .await
        }
        _ => Err("not a server of the crew".into()),
    };
    Some(opened)
}

/// A connection to the built-in `cm-plugins` server from `instance`'s Linux, working in `cwd`,
/// on the daemon whose data folder is `data`: admitted as a real one is, then initialized.
pub async fn developer_tools(
    data: &Path,
    instance: InstanceId,
    cwd: &str,
) -> Option<Result<LeadConnection, String>> {
    use crate::mcp::Target;
    let daemon = daemon(data)?;
    let target = daemon
        .mcp
        .target(instance, crate::mcp::builtin_developer::ID, Some(cwd))
        .await;
    let opened = match target {
        Ok(Target::Developer { backing, cwd }) => {
            LeadConnection::open(|pipe, cancel| {
                crate::mcp::builtin_developer::serve(crate::mcp::builtin_developer::Caller {
                    backing,
                    instance,
                    cwd,
                    pipe,
                    cancel,
                })
            })
            .await
        }
        Ok(_) => Err("not the developer's server".into()),
        Err(error) => Err(error),
    };
    Some(opened)
}

/// The task tools a program on this computer opens by its run's token.
fn here(daemon: &Daemon, server: &str) -> Result<crate::mcp::Target, String> {
    let (task, token) = server
        .strip_prefix(crate::crew::TASK_SERVER_PREFIX)
        .and_then(|rest| rest.split_once('/'))
        .ok_or("no task's server")?;
    daemon.crew.admits_task_token(task, token)?;
    Ok(crate::mcp::Target::CrewTask {
        crew: Arc::clone(&daemon.crew),
        task: task.to_owned(),
        token: token.to_owned(),
    })
}

/// See [`open_crew_tools`] and [`developer_tools`].
pub struct LeadConnection {
    to_tools: tokio::sync::mpsc::Sender<bytes::Bytes>,
    from_tools: tokio::sync::mpsc::Receiver<crate::mcp::ToGuest>,
    pending: Vec<u8>,
    next: u64,
    /// Notifications the server sent, oldest first, until [`Self::notified`] takes them.
    notifications: Vec<Value>,
    /// The server's answer to `initialize`.
    initialized: Value,
    cancel: tokio_util::sync::CancellationToken,
}

impl LeadConnection {
    /// Opens it on what `serve` serves.
    async fn open<F>(
        serve: impl FnOnce(crate::mcp::GuestPipe, tokio_util::sync::CancellationToken) -> F,
    ) -> Result<Self, String>
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let (to_tools, output) = tokio::sync::mpsc::channel::<bytes::Bytes>(16);
        let (input, from_tools) = tokio::sync::mpsc::channel::<crate::mcp::ToGuest>(16);
        let cancel = tokio_util::sync::CancellationToken::new();
        tokio::spawn(serve(
            crate::mcp::GuestPipe { input, output },
            cancel.clone(),
        ));
        let mut connection = Self {
            to_tools,
            from_tools,
            pending: Vec::new(),
            next: 1,
            notifications: Vec::new(),
            initialized: Value::Null,
            cancel,
        };
        let initialize = serde_json::json!({"protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "test", "version": "1"}});
        connection.initialized = connection.ask("initialize", initialize).await?;
        let initialized =
            serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        let closed = connection.send(&initialized).await;
        closed.map_err(|()| "the tools closed".to_owned())?;
        Ok(connection)
    }

    async fn send(&self, line: &Value) -> Result<(), ()> {
        self.to_tools
            .send(bytes::Bytes::from(format!("{line}\n")))
            .await
            .map_err(|_| ())
    }

    /// The `result` of request `method`, or that the connection closed.
    async fn ask(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next;
        self.next += 1;
        let request =
            serde_json::json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let closed = || "the tools closed".to_owned();
        self.send(&request).await.map_err(|()| closed())?;
        loop {
            while let Some(message) = self.next_message() {
                if message["id"] == id {
                    return Ok(message["result"].clone());
                }
            }
            if !self.read_more().await {
                return Err(closed());
            }
        }
    }

    /// The next whole message read, keeping notifications aside.
    fn next_message(&mut self) -> Option<Value> {
        while let Some(end) = self.pending.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=end).collect();
            let Ok(message) = serde_json::from_slice::<Value>(&line) else {
                continue;
            };
            if message.get("id").is_none() && message.get("method").is_some() {
                self.notifications.push(message.clone());
            }
            return Some(message);
        }
        None
    }

    /// `false` once the connection closed.
    async fn read_more(&mut self) -> bool {
        match self.from_tools.recv().await {
            Some(crate::mcp::ToGuest::Data(bytes)) => {
                self.pending.extend_from_slice(&bytes);
                true
            }
            Some(crate::mcp::ToGuest::Eof) | None => false,
        }
    }

    /// Whether the server sends notification `method` within `limit`, counting those it sent
    /// since the last look; the ones looked at are forgotten.
    pub async fn notified(&mut self, method: &str, limit: Duration) -> bool {
        let deadline = tokio::time::Instant::now() + limit;
        loop {
            while self.next_message().is_some() {}
            let seen = self
                .notifications
                .iter()
                .any(|notification| notification["method"] == method);
            if seen {
                self.notifications.clear();
                return true;
            }
            match tokio::time::timeout_at(deadline, self.read_more()).await {
                Ok(true) => {}
                Ok(false) | Err(_) => return false,
            }
        }
    }

    /// The server's answer to `initialize`: its name, capabilities and instructions.
    pub fn initialized(&self) -> &Value {
        &self.initialized
    }

    /// The tools `tools/list` answers, as the server describes them.
    pub async fn tools(&mut self) -> Result<Vec<Value>, String> {
        let listed = self.ask("tools/list", serde_json::json!({})).await?;
        Ok(listed["tools"].as_array().cloned().unwrap_or_default())
    }

    /// The names `tools/list` answers, or that the connection closed.
    pub async fn tool_names(&mut self) -> Result<Vec<String>, String> {
        Ok(self
            .tools()
            .await?
            .iter()
            .filter_map(|tool| tool["name"].as_str().map(str::to_owned))
            .collect())
    }

    /// The `tools/call` result of tool `name`, or that the connection closed.
    pub async fn call(&mut self, name: &str, arguments: Value) -> Result<Value, String> {
        self.ask(
            "tools/call",
            serde_json::json!({"name": name, "arguments": arguments}),
        )
        .await
    }
}

impl Drop for LeadConnection {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}
