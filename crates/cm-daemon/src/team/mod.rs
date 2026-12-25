//! What the crew (`crate::crew`, `docs/crew.md`) works with beside its own scheduling: the
//! agents registered on this computer and how each is run, what accounts and agents have left
//! of their usage, this computer's memory, git in an account's Linux, and the transcripts of
//! programs. The accounts' usage is everyone's: the phones' overview and the monitored seats
//! read the same book.

pub(crate) mod agent_quota;
pub(crate) mod agents;
pub(crate) mod cause;
mod clearing;
pub(crate) mod converse;
mod crew_port;
pub(crate) mod folders;
pub(crate) mod git;
mod handlers;
mod host_usage;
pub(crate) mod integration;
pub(crate) mod leftovers;
mod limits;
pub(crate) mod lines;
pub(crate) mod linux;
pub(crate) mod live;
pub(crate) mod models;
pub(crate) mod naming;
pub(crate) mod output;
pub(crate) mod quota;
pub(crate) mod recovery;
pub(crate) mod report;
pub(crate) mod scheduler;
pub(crate) mod stream;
mod sub_sessions;
#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
pub(crate) mod tests;
mod uncommitted;
pub(crate) mod watchdog;
pub(crate) mod worktrees;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use cm_model::{InstanceId, Language};

pub(crate) use self::agents::Computer;
pub(crate) use self::cause::{
    limit_until, limit_window, reset_time as limit_reset, says_signed_out,
};
pub(crate) use self::handlers::{
    add_agent, agent_catalog, agent_options, agents, check_agent, detect_agents, remove_agent,
    update_agent,
};
pub(crate) use self::linux::{Accounts, Linux};
pub(crate) use self::quota::{SessionLimit, UsageWindow};
pub(crate) use self::sub_sessions::SubSessionGuard;
use self::sub_sessions::SubSessions;
use crate::events::EventBus;
use crate::store_handle::StoreHandle;

/// The language the user chose for the app, for what the app shows of agents.
pub(crate) type LanguageFn = Box<dyn Fn() -> Language + Send + Sync>;

pub(crate) struct Team {
    store: StoreHandle,
    events: EventBus,
    /// `instances/`.
    instances: PathBuf,
    linux: Arc<dyn Linux>,
    /// Where agents run.
    computer: Arc<Computer>,
    language: LanguageFn,
    /// What the last check of each agent found.
    agent_problems: Mutex<HashMap<String, Option<agents::Problem>>>,
    /// The models each agent program offered, by kind and program, and when it said so.
    agent_options: Mutex<HashMap<(String, PathBuf), agents::options::Offered>>,
    /// Who wants to hear that one of them listed others.
    model_lists: tokio::sync::watch::Sender<()>,
    /// Sub-sessions Claude opened in each account, while they are open.
    sub_sessions: Arc<SubSessions>,
    /// What each account has left of its usage.
    quota: Mutex<quota::QuotaBook>,
    probes: Mutex<quota::Probes>,
    /// The windows' recent readings, for when each runs out.
    trends: Mutex<quota::Trends>,
    /// What each agent on this computer has left of its usage, and when its sources are read.
    agent_quota: agent_quota::AgentQuota,
    /// Who wants to hear that a usage reading changed.
    usage: quota::UsageChanges,
    /// The processors' times `host.usage` read last.
    cpu: host_usage::CpuReading,
    /// Worktrees being made, one at a time per repository.
    worktrees: worktrees::Worktrees,
    /// What clean-ups set aside, being deleted on this computer.
    clearing: clearing::Clearing,
    is_closing: AtomicBool,
}

impl std::fmt::Debug for Team {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Team").finish_non_exhaustive()
    }
}

impl Team {
    pub(crate) fn new(
        store: StoreHandle,
        events: EventBus,
        instances: PathBuf,
        linux: Arc<dyn Linux>,
        computer: Arc<Computer>,
        language: LanguageFn,
    ) -> Arc<Self> {
        Arc::new(Self {
            store,
            events,
            instances,
            linux,
            computer,
            language,
            agent_problems: Mutex::default(),
            agent_options: Mutex::default(),
            model_lists: tokio::sync::watch::Sender::default(),
            sub_sessions: Arc::default(),
            quota: Mutex::default(),
            probes: Mutex::default(),
            trends: Mutex::default(),
            agent_quota: agent_quota::AgentQuota::default(),
            usage: quota::UsageChanges::default(),
            cpu: host_usage::CpuReading::default(),
            worktrees: worktrees::Worktrees::default(),
            clearing: clearing::Clearing::default(),
            is_closing: AtomicBool::new(false),
        })
    }

    /// Where agents run.
    pub(crate) fn computer(&self) -> Arc<Computer> {
        Arc::clone(&self.computer)
    }

    /// Turns to make and to clean up worktrees.
    pub(crate) fn worktrees(&self) -> &worktrees::Worktrees {
        &self.worktrees
    }

    /// The readings stop, and so does deleting what clean-ups set aside: the daemon is closing.
    pub(crate) fn shutdown(&self) {
        self.is_closing.store(true, Ordering::Release);
        self.clearing.stop();
    }

    fn is_closing(&self) -> bool {
        self.is_closing.load(Ordering::Acquire)
    }

    /// Counts a sub-session Claude opened in `account` for as long as the guard lives.
    pub(crate) fn open_sub_session(&self, account: InstanceId) -> SubSessionGuard {
        self.sub_sessions.open(account)
    }

    /// What counts toward `account`'s limit of Claude's own work at once now, beside 協作's tasks
    /// (`Crew::working_in`): its open sub-sessions and its leads' conversations.
    pub(crate) fn sub_session_count(&self, account: InstanceId) -> usize {
        self.sub_sessions.count(account)
    }
}
