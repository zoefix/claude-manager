//! Live usage readings of the agents on this computer (`docs/delegation.md`〈本機 agent 的額度〉):
//! each kind read from its own official or local source where it has one (Codex's records and `app-server`, a host Claude Code's runs and `/usage`, `agy -p /usage`), and
//! from its vendor with the sign-in the agent keeps here where it has none (Gemini CLI, Kimi
//! Code, Droid, Qoder). Only agents that are registered and on a card of the crew are read;
//! nothing runs otherwise. An agent with readings is scheduled as an account is: a limit
//! reached rests it until the window resets.

pub(super) mod agy;
pub(super) mod book;
pub(super) mod cadence;
mod claude;
pub(super) mod codex_records;
pub(crate) mod codex_server;
mod poll;
pub(super) mod scope;
pub(super) mod vendor;
pub(crate) mod window;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use cm_proto::TeamMemberRef;
use jiff::Timestamp;

use self::book::AgentBook;
use self::cadence::Cadence;
use self::codex_records::CodexRecords;
pub(crate) use self::scope::model_family;
use self::window::Snapshot;
use super::Team;
use super::quota::{Reading, Standing};

/// What the agents' readings need between reads.
#[derive(Default)]
pub(super) struct AgentQuota {
    book: Mutex<AgentBook>,
    cadence: Mutex<Cadence>,
    /// What was read of Codex's records, per Codex home.
    records: Mutex<HashMap<PathBuf, Arc<Mutex<CodexRecords>>>>,
    agy: Mutex<agy::AgyVersions>,
    /// Only the agents' own programs are asked: nothing of the user's own files is read
    /// (simulated accounts, for development and tests).
    commands_only: AtomicBool,
    /// Agents whose last run showed them signed in, by id: Antigravity's usage report is only
    /// asked of those (it must never open a sign-in page in a browser).
    signed_in: Mutex<std::collections::HashSet<String>>,
    /// Vendors are first asked from then on, a while after the daemon started: what was read
    /// before is not kept, and a daemon that keeps restarting would otherwise ask them (and the
    /// keychain) every time.
    vendors_after: Mutex<Option<tokio::time::Instant>>,
}

impl Team {
    /// Reads agents' usage only through their own programs from now on.
    pub(crate) fn read_agent_commands_only(&self) {
        self.agent_quota
            .commands_only
            .store(true, Ordering::Relaxed);
    }

    fn agent_book(&self) -> std::sync::MutexGuard<'_, AgentBook> {
        self.agent_quota
            .book
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn agent_cadence(&self) -> std::sync::MutexGuard<'_, Cadence> {
        self.agent_quota
            .cadence
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// What `agent`'s live readings mean now; empty without any.
    pub(crate) fn agent_standing(&self, agent: &str, now: Timestamp) -> Standing {
        let mut standing = self.agent_book().standing(agent, now);
        self.forecast(
            &TeamMemberRef::Agent(agent.to_owned()),
            &mut standing.windows,
            now,
        );
        standing
    }

    /// What limits `agent`'s work in model family `family` (its own model's without one) at
    /// `now`: only the windows that do are listed.
    pub(crate) fn agent_limits(
        &self,
        agent: &str,
        family: Option<&str>,
        now: Timestamp,
    ) -> Standing {
        let mut standing = self.agent_book().limiting(agent, family, now);
        self.forecast(
            &TeamMemberRef::Agent(agent.to_owned()),
            &mut standing.windows,
            now,
        );
        standing
    }

    /// Notes what each of `agents` runs, for which of its named windows limit it: the model
    /// the user set, else the agent's own default when it said one.
    pub(super) fn note_scopes(&self, agents: &[super::agents::Agent]) {
        let scopes: Vec<(String, scope::Scope)> = {
            let options = self
                .agent_options
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            agents
                .iter()
                .map(|agent| {
                    let model = agent.model.clone().or_else(|| {
                        super::agents::options::offered_to(&options, agent)
                            .and_then(|offered| offered.default_model())
                            .map(str::to_owned)
                    });
                    (agent.id.clone(), scope::Scope::new(agent.kind, model))
                })
                .collect()
        };
        let mut book = self.agent_book();
        for (agent, scope) in scopes {
            book.set_scope(&agent, scope);
        }
    }

    /// Keeps what a source said of `agents`' usage (agents sharing a program or a sign-in
    /// share it), and tells who rests when that changed.
    async fn observe_agents(&self, agents: &[String], snapshot: &Snapshot) {
        let now = Timestamp::now();
        let changes: Vec<(bool, bool)> = {
            let mut book = self.agent_book();
            agents
                .iter()
                .map(|agent| {
                    let before = book.standing(agent, now);
                    let has_changed = book.observe(agent, snapshot);
                    let after = book.standing(agent, now);
                    (has_changed, changes_work(&before, &after))
                })
                .collect()
        };
        self.note_agent_trends(agents, now);
        self.after_observing(&changes);
    }

    /// Notes `agents`' windows as they read now, for when each runs out.
    fn note_agent_trends(&self, agents: &[String], now: Timestamp) {
        for agent in agents {
            let windows = self.agent_book().standing(agent, now).windows;
            self.note_trends(&TeamMemberRef::Agent(agent.clone()), &windows);
        }
    }

    /// Keeps what a host Claude Code agent's run or `/usage` said of one window.
    pub(in crate::team) async fn observe_agent_claude(
        &self,
        agent: &str,
        readings: Vec<(String, Reading, Option<String>)>,
    ) {
        let now = Timestamp::now();
        let change = {
            let mut book = self.agent_book();
            let before = book.standing(agent, now);
            let mut has_changed = false;
            for (kind, reading, name) in readings {
                has_changed |= book.observe_claude(agent, &kind, reading, name.as_deref());
            }
            (
                has_changed,
                changes_work(&before, &book.standing(agent, now)),
            )
        };
        self.note_agent_trends(&[agent.to_owned()], now);
        self.after_observing(&[change]);
    }

    /// Whether reading `agents`' `source` worked: a far limit nobody can confirm for an hour
    /// stops holding them back (`book`).
    async fn note_read(
        &self,
        agents: &[String],
        source: cm_proto::TeamQuotaSource,
        has_worked: bool,
    ) {
        let now = Timestamp::now();
        let changes: Vec<(bool, bool)> = {
            let mut book = self.agent_book();
            agents
                .iter()
                .map(|agent| {
                    let before = book.standing(agent, now);
                    if has_worked {
                        book.read_worked(agent, source);
                    } else {
                        book.read_failed(agent, source, now);
                    }
                    let after = book.standing(agent, now);
                    (before != after, changes_work(&before, &after))
                })
                .collect()
        };
        self.after_observing(&changes);
    }

    /// What one source said of one agent's usage.
    pub(super) async fn observe_snapshot(&self, agent: &str, snapshot: &Snapshot) {
        self.observe_agents(&[agent.to_owned()], snapshot).await;
    }

    fn after_observing(&self, changes: &[(bool, bool)]) {
        if changes.iter().any(|(has_changed, _)| *has_changed) {
            self.usage.agents.send_replace(());
        }
        if changes.iter().any(|(_, changes_work)| *changes_work) {
            tracing::info!("an agent's usage changed whether it takes tasks");
        }
    }

    /// Has `agent` try now despite a limit its live readings say it is at, or close to, as
    /// a person asks.
    pub(super) fn lift_agent_limit(&self, agent: &str) {
        // A browser whose keychain prompt the person refused may be asked again.
        vendor::forget_keychain_refusals();
        if self.agent_book().lift(agent, Timestamp::now()) {
            self.usage.agents.send_replace(());
        }
    }
}

impl Team {
    /// What a run of `worker` said of an agent's sign-in: a turn that got somewhere means signed
    /// in, a run that said it is signed out means not.
    pub(crate) fn note_agent_sign_in(&self, worker: &TeamMemberRef, is_signed_in: bool) {
        let TeamMemberRef::Agent(agent) = worker else {
            return;
        };
        let mut signed_in = self
            .agent_quota
            .signed_in
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if is_signed_in {
            signed_in.insert(agent.clone());
        } else {
            signed_in.remove(agent);
        }
    }

    fn forget_agent_sign_in(&self, agent: &str) {
        self.note_agent_sign_in(&TeamMemberRef::Agent(agent.to_owned()), false);
    }

    /// Whether Antigravity's usage report may be asked of `agent`: once a run showed it signed
    /// in. agy has no command that says so without signing in, and a signed-out agy opens a
    /// sign-in page however it is shut in (on Windows through `start` or rundll32).
    fn may_ask_agy(&self, agent: &str) -> bool {
        self.agent_quota
            .signed_in
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(agent)
    }
}

/// Whether going from `before` to `after` changes what work the agent takes.
fn changes_work(before: &Standing, after: &Standing) -> bool {
    before.state() != after.state() || before.limited != after.limited
}
