//! `conversations.continueInDesktop`: the person goes on with a conversation in the account's
//! Claude Desktop (`docs/claude-desktop.md`〈在桌面版繼續〉), which opens it by its own
//! `claude://resume` link. Claude Desktop takes up any conversation that is idle, whoever else
//! has it open, and nothing keeps two Claude Codes from writing one record: whatever runs it in
//! the account's Linux ends before the link goes, Claude Desktop's own aside, and what is at
//! work only once the person agreed. This computer's own Claude Code and other accounts are
//! never ended from here.
//!
//! Only the person's own conversations go. Claude Desktop runs what it is given with the
//! person's usual permissions, so a conversation a plugin opened stays until its `claude`,
//! which may only read, ended (`crate::chat::plugin_tier`); the crew's never go.

mod answer;

use std::sync::Arc;
use std::time::Duration;

use cm_chat::conversation::WaitingMessage;
use cm_conversations::Registered;
use cm_model::{InstanceId, Provider};
use cm_proto::chat::ConversationState;
use cm_proto::{
    ApiError, ContinueInDesktop, ContinuedInDesktop, DesktopAnswer, ErrorCode, InstanceState,
    provider,
};

use super::ASK_LIMIT;
use super::delete::{OpenPlaces, in_use, open_elsewhere, refusal, unsure};
use super::labels::checked_session;
use crate::chat::Live;
use crate::chat::claims::DesktopClaim;
use crate::chat_host::Host;
use crate::daemon::Daemon;
use crate::resolve;
use crate::runtime::Account;
use crate::streams::desktop::DesktopSessions;

/// How long the crew may take to say which conversations are its, as the daemon starts.
const STARTING_WAIT: Duration = Duration::from_secs(10);
const END_WAIT: Duration = Duration::from_secs(15);
const QUIT_LOOK: Duration = Duration::from_secs(1);
/// How long Claude Desktop's own Claude Code may take to say in Linux that it has one that
/// Claude Desktop says it opened; about five seconds, measured with 19.39161.
const REGISTER_WAIT: Duration = Duration::from_secs(15);
/// A registration says a turn is over a moment after the conversation does.
const SETTLE_LOOKS: u32 = 4;
const SETTLE_PAUSE: Duration = Duration::from_millis(500);

/// What the app runs of the conversation, on either engine.
struct Ours {
    /// The daemon's own runner, before Claude Code says so in Linux too.
    live: Option<Arc<Live>>,
    hosts: Vec<Arc<Host>>,
}

pub(crate) async fn continue_in_desktop(
    daemon: &Daemon,
    params: ContinueInDesktop,
) -> Result<ContinuedInDesktop, ApiError> {
    let session = checked_session(params.session)?;
    let (instance, handle) = resolve::handle(daemon, &params.instance).await?;
    provider::require(&instance, Provider::Claude)?;
    let id = instance.id;
    let is_running = handle.with_status(|status| matches!(status.state, InstanceState::Running));
    let Some(account) = handle.account().filter(|_| is_running).cloned() else {
        return Err(
            ApiError::new(ErrorCode::InstanceNotRunning, "Linux is not running")
                .with_param("account", instance.command()),
        );
    };
    match daemon.chat.provider_of(id, &session).await {
        Provider::Claude => {}
        // Claude Desktop knows none of these: it would only end here.
        Provider::Codex => return Err(crate::chat::unsupported()),
    }
    // Until this is over nothing here takes it up again: not a tab, nor a phone, nor another
    // account's Claude Desktop.
    let claim = daemon.chat.claim_for_desktop(id, &session).await;
    let hosts = &daemon.chat.surroundings.hosts;
    let ours = Ours {
        live: daemon
            .chat
            .live_session(id, &session)
            .filter(|live| live.host.lock().is_live()),
        hosts: hosts.running(&session),
    };
    refuse_anothers(daemon, &session, ours.live.as_deref()).await?;
    let places = places(daemon, id, &session, &account, &ours, params.stop).await?;
    if let Some(refused) = refusal(&places, params.stop) {
        return Err(refused);
    }
    // Last of what may refuse it: the app asks the person first, then opens Claude Desktop.
    if !daemon.desktop.is_claude_running(id) {
        return Err(not_open());
    }

    for host in &ours.hosts {
        host.end_for_desktop();
    }
    let all_ended = futures::future::join_all(ours.hosts.iter().map(|host| host.until_ended()));
    if tokio::time::timeout(END_WAIT, all_ended).await.is_err() {
        tracing::warn!(instance = %id, "a conversation took too long to end for Claude Desktop");
        return Err(in_use("linux"));
    }
    let released = account.release_conversation(&session).await?;
    let is_held = released.left > 0
        || !hosts.running(&session).is_empty()
        || holders(&account, &session)
            .await?
            .iter()
            .any(|open| !open.desktop);
    if is_held {
        return Err(in_use("linux"));
    }

    let mark = answer::mark(&account).await;
    let answer = if daemon.desktop.hand_link(id, link(&session)) {
        tokio::select! {
            biased;
            answer = answer::after(&account, &session, mark) => answer,
            // One that was on its way out already takes the link and opens nothing.
            () = until_quit(&daemon.desktop, id) => DesktopAnswer::Closed,
        }
    } else {
        // It quit while the conversation ended here.
        DesktopAnswer::Closed
    };
    tracing::info!(instance = %id, ?answer, ended = ours.hosts.len(), released = released.stopped, "handed a conversation to Claude Desktop");
    if answer == DesktopAnswer::Opened {
        for host in hosts.every().await {
            let has_ended_now = ours.hosts.iter().any(|ended| Arc::ptr_eq(ended, &host));
            if host.instance == id && (has_ended_now || host.lock().is_of(&session)) {
                host.went_to_desktop();
            }
        }
        keep_until_registered(claim, daemon.desktop.clone(), id, account, session);
    }
    Ok(ContinuedInDesktop { answer })
}

/// Claude Desktop says that it opened a conversation, and starts its own Claude Code on it only
/// then: whatever takes a conversation up looks for that one in Linux, so `claim` stays until it
/// is there.
fn keep_until_registered(
    claim: DesktopClaim,
    desktop: DesktopSessions,
    id: InstanceId,
    account: Account,
    session: String,
) {
    tokio::spawn(async move {
        tokio::select! {
            () = answer::registered(&account, &session) => {}
            () = until_quit(&desktop, id) => {}
            () = tokio::time::sleep(REGISTER_WAIT) => {
                tracing::info!(instance = %id, "Claude Desktop opened a conversation, but no Claude Code of its own has it");
            }
        }
        drop(claim);
    });
}

async fn until_quit(desktop: &DesktopSessions, id: InstanceId) {
    while desktop.is_claude_running(id) {
        tokio::time::sleep(QUIT_LOOK).await;
    }
}

/// The one link Claude Desktop opens a Claude Code conversation by.
fn link(session: &str) -> String {
    format!("claude://resume?session={session}")
}

fn not_open() -> ApiError {
    ApiError::new(ErrorCode::NotFound, "Claude Desktop is not open").with_param("app", "claude")
}

fn not_the_persons(reason: &str) -> ApiError {
    ApiError::invalid_request("this conversation does not go to Claude Desktop")
        .with_param("reason", reason)
}

/// Refuses the crew's conversations, and one a plugin opened while its `claude` runs, whoever
/// took it over.
async fn refuse_anothers(
    daemon: &Daemon,
    session: &str,
    live: Option<&Live>,
) -> Result<(), ApiError> {
    let hidden = &daemon.chat.hidden;
    if !hidden.until_told(STARTING_WAIT).await {
        return Err(ApiError::new(ErrorCode::Busy, "Claude Manager is starting"));
    }
    let is_crews = hidden.is_hidden(session) || live.is_some_and(Live::is_teams) || {
        let session = session.to_owned();
        daemon
            .store
            .call(move |store| store.is_crew_session(&session))
            .await?
    };
    if is_crews {
        return Err(not_the_persons("crew"));
    }
    if live.is_some_and(is_a_plugins) {
        return Err(not_the_persons("plugin"));
    }
    Ok(())
}

fn is_a_plugins(live: &Live) -> bool {
    let has_claude = live.host.has_claude();
    let is_made_for_one = crate::chat::plugin_chats::is_plugins(&live.host.lock().record);
    let status = live.runner.status();
    let status = status.borrow();
    (has_claude || status.ended.is_none()) && (is_made_for_one || status.running.plugin.is_some())
}

/// Where else it is open; in the account's own Linux only what works on it now counts.
async fn places(
    daemon: &Daemon,
    id: InstanceId,
    session: &str,
    account: &Account,
    ours: &Ours,
    stop: bool,
) -> Result<OpenPlaces, ApiError> {
    let mut places = open_elsewhere(daemon, id, session).await;
    // A shared folder lists it under each of its accounts; another one may run it.
    let others = ours.hosts.iter().filter(|host| host.instance != id);
    for other in others {
        let other = resolve::instance(daemon, &other.instance.to_string()).await?;
        places.accounts.push(other.name.to_string());
    }
    if !places.here && places.accounts.is_empty() {
        // Whatever the person agreed to end need not settle first.
        let looks = if stop { 1 } else { SETTLE_LOOKS };
        places.linux = is_at_work(account, session, ours, looks).await?;
    }
    Ok(places)
}

/// Whether ending the conversation in the account's Linux would cut something off: a turn, a
/// question to the person, a task in the background, or a message about to go in.
async fn is_at_work(
    account: &Account,
    session: &str,
    ours: &Ours,
    looks: u32,
) -> Result<bool, ApiError> {
    if ours.is_at_work().await {
        return Ok(true);
    }
    for look in 0..looks {
        if look > 0 {
            tokio::time::sleep(SETTLE_PAUSE).await;
        }
        let open = holders(account, session).await?;
        if !open.iter().any(|open| open.at_work && !open.desktop) {
            // A message may have reached it while Linux was asked.
            return Ok(ours.is_at_work().await);
        }
        if ours.hosts.is_empty() {
            break;
        }
    }
    Ok(true)
}

impl Ours {
    async fn is_at_work(&self) -> bool {
        let is_busy_on_app = self.hosts.iter().any(|host| {
            let state = host.lock();
            !state.is_daemons() && state.turns.is_busy()
        });
        let Some(live) = self.live.as_deref() else {
            return is_busy_on_app;
        };
        // In this order: a message that goes in meanwhile shows as work.
        is_busy_on_app || sends_once_it_starts(live).await || works(live)
    }
}

/// Whether its `claude` is still to come and a message goes in as soon as it does.
async fn sends_once_it_starts(live: &Live) -> bool {
    if !is_starting(live) {
        return false;
    }
    match tokio::time::timeout(ASK_LIMIT, live.runner.waiting()).await {
        Ok(waiting) => waiting.is_ok_and(|waiting| goes_by_itself(&waiting)),
        // Not known: the person is asked.
        Err(_) => true,
    }
}

fn is_starting(live: &Live) -> bool {
    let status = live.runner.status();
    let now = status.borrow();
    now.ended.is_none() && !now.is_linked
}

/// A message kept for the person to send again holds back all behind it.
fn goes_by_itself(waiting: &[WaitingMessage]) -> bool {
    waiting.first().is_some_and(|first| !first.is_held)
}

fn works(live: &Live) -> bool {
    let status = live.runner.status();
    let now = status.borrow();
    let is_busy = matches!(
        now.agent_state(),
        ConversationState::Replying
            | ConversationState::NeedsApproval
            | ConversationState::NeedsAnswer
            | ConversationState::NeedsPlanReview
    );
    now.ended.is_none() && (is_busy || now.is_compacting || !now.tasks.is_empty())
}

/// The Claude Codes in the account's Linux that have the conversation open; an error when
/// Linux could not say.
async fn holders(account: &Account, session: &str) -> Result<Vec<Registered>, ApiError> {
    let mut open = tokio::time::timeout(ASK_LIMIT, account.checked_open_conversations())
        .await
        .map_err(|_| unsure("linux", None))??;
    open.retain(|open| open.session == session);
    Ok(open)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_link_is_the_one_claude_desktop_knows() {
        let link = link("0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f");
        assert_eq!(
            link,
            "claude://resume?session=0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f"
        );
        assert!(cm_desktop_wire::is_claude_link(&link));
    }

    #[test]
    fn a_message_goes_by_itself_unless_the_person_has_to_send_it_again() {
        let message = |text: &str, is_held| WaitingMessage {
            key: text.to_owned(),
            text: text.to_owned(),
            images: Vec::new(),
            is_held,
        };
        let (words, held) = (message("and then", false), message("go on", true));
        assert!(!goes_by_itself(&[]));
        assert!(goes_by_itself(&[words.clone(), held.clone()]));
        // As one kept for a used-up limit.
        assert!(!goes_by_itself(&[held, words]));
    }
}
