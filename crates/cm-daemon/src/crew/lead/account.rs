//! What the leads ask of an account: whether its agent can take a conversation now, whether its
//! conversations are in the one library, whether Claude Code would ask it whose one is, and the
//! mode a lead starts in.

use cm_model::{InstanceId, Provider};
use cm_proto::chat::PermissionModeId;
use cm_proto::{ClaudeEngine, CrewProblem, InstanceState, TeamMemberRef};
use jiff::Timestamp;

use super::pick::Lead;
use crate::chat::session_owner::{self, Crossing, Taker};
use crate::chat::{Records, records_of};
use crate::codex::CodexAccounts;
use crate::crew::engine::account_codex;
use crate::crew::lead_port::LeadGoal;
use crate::daemon::Daemon;
use crate::team::SubSessionGuard;

/// What keeps `lead` from working in its account, when that is known: with Claude, the engine its
/// choice comes to.
pub(super) fn trouble(daemon: &Daemon, lead: &Lead) -> Option<CrewProblem> {
    match lead.provider {
        Provider::Claude => {
            let handle = daemon.instances.get(lead.account)?;
            handle.engine_standing(lead.engine).problem
        }
        Provider::Codex => account_codex::known_problem(daemon.codex.status(lead.account).as_ref()),
    }
}

/// What the goal's conversation goes on with under `lead`, where that Claude ran it last: it never
/// moves to another sign-in by itself.
pub(super) async fn last_engine(
    daemon: &Daemon,
    goal: &LeadGoal,
    lead: &Lead,
) -> Option<ClaudeEngine> {
    let account = match lead.provider {
        Provider::Claude => lead.account,
        // Its account has one sign-in for it.
        Provider::Codex => return None,
    };
    let session = goal
        .session
        .as_deref()
        .filter(|_| goal.lead.as_ref() == Some(&lead.worker()))?;
    let last = daemon
        .chat
        .surroundings
        .engines
        .last(account, session)
        .await?;
    let handle = daemon.instances.get(account)?;
    Some(
        handle.with_status(|status| match status.engines.as_deref() {
            Some(engines) => engines.goes_on_with(last),
            None => last,
        }),
    )
}

/// Whose limits and troubles the lead's are.
pub(super) fn key(daemon: &Daemon, lead: &Lead) -> super::limits::Key {
    let is_second = match lead.provider {
        Provider::Claude => daemon
            .instances
            .get(lead.account)
            .is_some_and(|handle| handle.engine_standing(lead.engine).is_second),
        Provider::Codex => false,
    };
    (lead.account, lead.provider, is_second)
}

pub(super) fn is_gone(daemon: &Daemon, account: InstanceId) -> bool {
    daemon.instances.get(account).is_none()
}

/// Whether the person removed what `lead` runs on: its account, or its agent there.
pub(super) fn is_lead_gone(daemon: &Daemon, lead: &Lead) -> bool {
    is_gone(daemon, lead.account)
        || match lead.provider {
            Provider::Claude => false,
            Provider::Codex => daemon.codex.status(lead.account).is_none(),
        }
}

/// Whether its Linux runs.
pub(super) fn is_up(daemon: &Daemon, account: InstanceId) -> bool {
    daemon
        .instances
        .get(account)
        .is_some_and(|handle| handle.with_status(|status| status.state == InstanceState::Running))
}

/// Whether its Linux runs, or starts already.
pub(super) fn is_up_soon(daemon: &Daemon, account: InstanceId) -> bool {
    daemon.instances.get(account).is_some_and(|handle| {
        handle.with_status(|status| {
            matches!(
                status.state,
                InstanceState::Running | InstanceState::Starting { .. }
            )
        })
    })
}

/// Whether its Linux stops now, or has.
pub(super) fn is_stopping(daemon: &Daemon, account: InstanceId) -> bool {
    daemon.instances.get(account).is_some_and(|handle| {
        handle.with_status(|status| {
            matches!(
                status.state,
                InstanceState::Stopping
                    | InstanceState::Stopped
                    | InstanceState::Moving { .. }
                    | InstanceState::Deleting
            )
        })
    })
}

/// How an account stands, as to what its Linux may still have of a conversation it ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Standing {
    /// Its Linux runs, and finds its conversations so.
    Up(Records),
    Starting,
    /// Its Linux stops now, or does not run for any other reason.
    Stopped,
    /// Its Linux could not start, or broke.
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Run {
    Up,
    Starting,
    Stopped,
    Failed,
}

/// `None` once the account is gone.
pub(super) fn standing(daemon: &Daemon, account: InstanceId) -> Option<Standing> {
    let handle = daemon.instances.get(account)?;
    let run = || {
        handle.with_status(|status| match status.state {
            InstanceState::Running => Run::Up,
            InstanceState::Starting { .. } => Run::Starting,
            InstanceState::Failed { .. } => Run::Failed,
            _ => Run::Stopped,
        })
    };
    let records = || handle.account().map(records_of).unwrap_or_default();
    Some(stands(run, records))
}

/// `records` of an account that runs, read between two looks that find it running: one that
/// begins to stop in between says so, and never that it has nothing left to move.
fn stands(run: impl Fn() -> Run, records: impl Fn() -> Records) -> Standing {
    loop {
        let now = match run() {
            Run::Starting => return Standing::Starting,
            Run::Stopped => return Standing::Stopped,
            Run::Failed => return Standing::Failed,
            Run::Up => records(),
        };
        if run() == Run::Up {
            return Standing::Up(now);
        }
    }
}

/// Until when the usage readings say it is at a limit.
pub(super) fn limited_until(
    daemon: &Daemon,
    account: InstanceId,
    now: Timestamp,
) -> Option<Timestamp> {
    daemon
        .team
        .usage_of(account, now)
        .into_iter()
        .filter(|window| window.is_limited && window.limited_until > now)
        .map(|window| window.limited_until)
        .max()
}

/// Counts a run toward its account's limit of work at once (`task_limit`) while the guard lives,
/// as Claude's own sub-sessions count: a lead's conversations and the account's tasks share it.
pub(super) fn count_run(daemon: &Daemon, account: InstanceId) -> SubSessionGuard {
    daemon.team.open_sub_session(account)
}

/// Whether its conversations are in the one library every account shares.
async fn is_synced(daemon: &Daemon, account: InstanceId) -> bool {
    let is_on = daemon.preferences.borrow().conversation_sync;
    is_on
        && crate::resolve::instance(daemon, &account.to_string())
            .await
            .is_ok_and(|instance| instance.syncs_conversations())
}

/// Whether what `from` ran is in the one library `to` reads.
pub(super) async fn are_synced(daemon: &Daemon, from: Option<InstanceId>, to: InstanceId) -> bool {
    let is_from_synced = match from {
        Some(from) => is_synced(daemon, from).await,
        None => true,
    };
    is_from_synced && is_synced(daemon, to).await
}

/// Whether `to` can take up `session`, which `from` ran. The lead that ran it always may: whether
/// its record is still there, [`super::missing`] tells. Another Claude may from the one library,
/// and only once the record is there (Claude Code goes on with none it cannot read); whose the
/// conversation is comes after ([`crossing`]). No agent reads what another's wrote, and one
/// Codex's conversations stay in its own account.
pub(super) async fn can_take_up(
    daemon: &Daemon,
    session: &str,
    from: Option<&TeamMemberRef>,
    to: &Lead,
) -> bool {
    if from == Some(&to.worker()) {
        return true;
    }
    let from = match (to.provider, from) {
        (Provider::Claude, None) => None,
        (Provider::Claude, Some(TeamMemberRef::Account(from))) => Some(*from),
        (Provider::Claude, Some(_)) | (Provider::Codex, _) => return false,
    };
    are_synced(daemon, from, to.account).await
        && crate::chat::has_record_here(daemon, to.account, session).await
}

/// How `lead` comes to `session`, which the goal's lead before ran: Claude Code asks whose it is
/// when its record names another sign-in than the one `lead` runs as (`chat::session_owner`).
/// Codex asks no such thing.
pub(super) async fn crossing(
    daemon: &Daemon,
    session: &str,
    goal: &LeadGoal,
    lead: &Lead,
) -> Crossing {
    let account = match lead.provider {
        Provider::Claude => lead.account,
        Provider::Codex => return Crossing::Resume,
    };
    let taker = Taker {
        account,
        choice: lead.engine,
        last: None,
    };
    let from = goal.lead.as_ref().and_then(TeamMemberRef::account);
    session_owner::crossing(daemon, session, taker, from).await
}

/// How a lead starts: with full access (Claude Code's `--dangerously-skip-permissions`) on every
/// start, resume and handover (owner decision of 2026-11-30). Claude Code has a mode it falls
/// back to when the account's organization disables full access
/// (`permissions.disableBypassPermissionsMode`): the mode the account's own new conversations
/// start in, never full access, so that the lead still starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct LeadMode {
    pub(super) mode: PermissionModeId,
    pub(super) fallback: Option<PermissionModeId>,
}

pub(super) fn mode(daemon: &Daemon, lead: &Lead) -> LeadMode {
    let desktop_mode = match lead.provider {
        Provider::Claude => {
            let instance = cm_proto::chat::InstanceId::from(lead.account.as_uuid());
            daemon.chat.known.of(instance).desktop_mode
        }
        Provider::Codex => None,
    };
    launch_mode(desktop_mode)
}

fn launch_mode(desktop_mode: Option<PermissionModeId>) -> LeadMode {
    LeadMode {
        mode: PermissionModeId::Bypass,
        fallback: match desktop_mode {
            Some(PermissionModeId::Bypass | PermissionModeId::Unknown) | None => None,
            mode => mode,
        },
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use cm_chat::wire::Ready;
    use cm_proto::chat::PermissionModeId;

    use super::{Run, Standing, launch_mode, stands};
    use crate::chat::Records;
    use crate::chat::launch::claude_args;
    use crate::chat::runners::{LaunchChoice, LaunchStart};

    /// How an account stands that ran at the first `looks` and is `then` from there on. What it
    /// says of its conversations is what it did as it ran: nothing once it does not.
    fn seen(looks: u32, then: Run) -> Standing {
        let looked = Cell::new(0);
        let run = || {
            looked.set(looked.get() + 1);
            if looked.get() <= looks { Run::Up } else { then }
        };
        let records = || {
            if looked.get() < looks {
                Records::Moving
            } else {
                Records::Unsaid
            }
        };
        stands(run, records)
    }

    #[test]
    fn one_that_stops_while_it_is_looked_at_never_seems_to_have_moved_everything() {
        for (then, standing) in [
            (Run::Stopped, Standing::Stopped),
            (Run::Failed, Standing::Failed),
            (Run::Starting, Standing::Starting),
        ] {
            assert_eq!(seen(0, then), standing, "before");
            assert_eq!(seen(1, then), standing, "in between");
            assert_eq!(
                seen(2, then),
                Standing::Up(Records::Moving),
                "after: what it said is from while it ran"
            );
        }
        assert_eq!(seen(u32::MAX, Run::Up), Standing::Up(Records::Moving));
    }

    fn args(desktop_mode: Option<PermissionModeId>) -> Vec<String> {
        let mode = launch_mode(desktop_mode);
        let ready = Ready {
            plugin_dir: None,
            plugin_dirs: Vec::new(),
            rendezvous: "r".into(),
            cli: Some("2.1.332".into()),
            marketplace: None,
            claimed: false,
        };
        let start = LaunchStart::Resume {
            session: "33333333-2222-4333-8444-555555555555".into(),
        };
        let choice = LaunchChoice {
            mode: Some(mode.mode),
            ..LaunchChoice::default()
        };
        claude_args(&ready, &start, &choice, mode.fallback)
    }

    fn settings(args: &[String]) -> serde_json::Value {
        let at = args.iter().position(|arg| arg == "--settings").unwrap();
        serde_json::from_str(&args[at + 1]).unwrap()
    }

    #[test]
    fn a_lead_always_starts_with_full_access() {
        for desktop_mode in [
            None,
            Some(PermissionModeId::Default),
            Some(PermissionModeId::Plan),
            Some(PermissionModeId::Bypass),
            Some(PermissionModeId::Unknown),
        ] {
            let args = args(desktop_mode);
            assert!(
                args.iter()
                    .any(|arg| arg == "--dangerously-skip-permissions"),
                "{desktop_mode:?}: {args:?}"
            );
            assert!(!args.iter().any(|arg| arg == "--permission-mode"));
            assert_eq!(
                settings(&args)["skipDangerousModePermissionPrompt"],
                serde_json::json!(true),
                "no confirmation nobody would answer"
            );
        }
    }

    #[test]
    fn a_lead_whose_organization_disables_full_access_falls_back_to_the_accounts_mode() {
        assert_eq!(
            settings(&args(Some(PermissionModeId::AcceptEdits)))["permissions"],
            serde_json::json!({"defaultMode": "acceptEdits"})
        );
        assert_eq!(
            settings(&args(Some(PermissionModeId::Auto)))["permissions"]["defaultMode"],
            "auto"
        );
        for desktop_mode in [
            None,
            Some(PermissionModeId::Bypass),
            Some(PermissionModeId::Unknown),
        ] {
            assert!(
                settings(&args(desktop_mode)).get("permissions").is_none(),
                "{desktop_mode:?}: Claude Code's own fallback, never full access"
            );
        }
    }
}
