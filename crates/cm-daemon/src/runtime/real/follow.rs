//! Following what an account's Linux does on its own: idling out, powering off, crashing,
//! setting itself up, and how its proxy fares. The actor decides what each report means for
//! the account; reports that only repeat its own start or stop are ignored there.

use std::sync::Arc;

use cm_instance::{InstanceEvent, InstanceRuntime, InstanceState, StopCause};
use cm_proto::{ApiError, ProxyHealth, SetupState};
use tokio::sync::broadcast::error::RecvError;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::helpers::HelperRecords;
use super::mapping;
use super::setup::SetupReport;
use crate::runtime::{CommandName, ReportFn};

/// Something an account's runtime did by itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RuntimeUpdate {
    /// Linux is shutting down, for example after being idle.
    Stopping,
    /// Linux has stopped.
    Stopped {
        is_idle: bool,
    },
    /// Linux went away unexpectedly or could not start.
    Failed(ApiError),
    Setup(SetupState),
    Health(ProxyHealth),
    /// Which Claude account Linux is signed in with, if any, whether that is Claude Desktop's
    /// sign-in, and whether the sign-in has ended: Claude Code there still names the account but
    /// must be signed in again.
    SignedIn {
        email: Option<String>,
        is_from_desktop: bool,
        has_ended: bool,
    },
    /// The account's two sign-ins of Claude Code.
    Engines(cm_proto::ClaudeEngines),
    /// The account has no usable proxy any more (why), so nothing leaves its network.
    ProxyLost(ApiError),
    /// It has one again.
    ProxyRestored,
    /// Which Claude Code runs in Linux and the release this boot holds it to; `None` while
    /// Linux is not ready.
    ClaudeCode(Option<cm_proto::ClaudeCodeStatus>),
    /// The conversation view was mounted or went away, or moving conversations into it ended:
    /// `Account::conversation_mount` and `Account::conversation_move` say how it is now.
    Conversations,
}

/// The lifecycle report for a Linux state, if it is a stop or a failure.
pub(crate) fn lifecycle(state: &InstanceState, account: &str) -> Option<RuntimeUpdate> {
    match state {
        InstanceState::Stopping => Some(RuntimeUpdate::Stopping),
        InstanceState::Stopped(cause) => Some(RuntimeUpdate::Stopped {
            is_idle: *cause == StopCause::Idle,
        }),
        InstanceState::Failed(failure) => {
            Some(RuntimeUpdate::Failed(mapping::failure(failure, account)))
        }
        InstanceState::Creating
        | InstanceState::Starting
        | InstanceState::Booting(_)
        | InstanceState::Ready { .. } => None,
    }
}

/// Reports state, setup, and proxy health changes until `closing` is cancelled.
pub(super) fn spawn(
    runtime: &InstanceRuntime,
    account: CommandName,
    report: Arc<ReportFn>,
    helpers: Option<Arc<HelperRecords>>,
    closing: CancellationToken,
) {
    let mut states = runtime.state();
    let mut progress = runtime.install_progress();
    let state_report = Arc::clone(&report);
    let state_closing = closing.clone();
    tokio::spawn(async move {
        let mut setup = SetupReport::new(account.clone());
        loop {
            let next_check = setup.next_check(Instant::now());
            tokio::select! {
                () = state_closing.cancelled() => return,
                changed = states.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    let state = states.borrow_and_update().clone();
                    if let Some(helpers) = helpers.as_ref().filter(|_| launches_or_ends(&state)) {
                        helpers.reconcile_soon();
                    }
                    match &state {
                        InstanceState::Ready { provisioning } => {
                            setup.provisioning(Some(provisioning));
                        }
                        other => {
                            setup.provisioning(None);
                            if let Some(update) = lifecycle(other, &account.get()) {
                                state_report(update);
                            }
                        }
                    }
                }
                changed = progress.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    let current = *progress.borrow_and_update();
                    setup.progress(current, Instant::now());
                }
                () = sleep_until(next_check) => {}
            }
            if let Some(state) = setup.due(Instant::now()) {
                state_report(RuntimeUpdate::Setup(state));
            }
        }
    });
    let mut health = runtime.net().health();
    let health_report = Arc::clone(&report);
    let health_closing = closing.clone();
    tokio::spawn(async move {
        loop {
            tokio::select! {
                () = health_closing.cancelled() => return,
                changed = health.changed() => if changed.is_err() { return },
            }
            let current = *health.borrow_and_update();
            health_report(RuntimeUpdate::Health(mapping::proxy_health(current)));
        }
    });
    follow_conversations(runtime, Arc::clone(&report), closing.clone());
    follow_claude_code(runtime, report, closing);
}

/// Reports that the conversation view, or the move into it, is no longer as it was.
fn follow_conversations(
    runtime: &InstanceRuntime,
    report: Arc<ReportFn>,
    closing: CancellationToken,
) {
    let mut events = runtime.events();
    tokio::spawn(async move {
        loop {
            let event = tokio::select! {
                () = closing.cancelled() => return,
                event = events.recv() => event,
            };
            match event {
                // Too slow to hear every event: this may have been one of them.
                Ok(InstanceEvent::ConversationsChanged) | Err(RecvError::Lagged(_)) => {
                    report(RuntimeUpdate::Conversations);
                }
                Ok(_) => {}
                Err(RecvError::Closed) => return,
            }
        }
    });
}

/// Reports Claude Code while Linux is ready, and that it is unknown otherwise.
fn follow_claude_code(
    runtime: &InstanceRuntime,
    report: Arc<ReportFn>,
    closing: CancellationToken,
) {
    let mut states = runtime.state();
    let mut claude_code = runtime.claude_code();
    tokio::spawn(async move {
        let mut sent = None;
        loop {
            let current = states
                .borrow_and_update()
                .is_ready()
                .then(|| {
                    claude_code
                        .borrow_and_update()
                        .as_ref()
                        .map(mapping::claude_code)
                })
                .flatten();
            if current != sent {
                report(RuntimeUpdate::ClaudeCode(current.clone()));
                sent = current;
            }
            tokio::select! {
                () = closing.cancelled() => return,
                changed = states.changed() => if changed.is_err() { return },
                changed = claude_code.changed() => if changed.is_err() { return },
            }
        }
    });
}

async fn sleep_until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

/// A helper process appears once Linux boots and is gone once it stops.
fn launches_or_ends(state: &InstanceState) -> bool {
    matches!(
        state,
        InstanceState::Booting(
            cm_instance::BootPhase::WaitingForSsh | cm_instance::BootPhase::TidyingFirmware
        ) | InstanceState::Stopped(_)
            | InstanceState::Failed(_)
    )
}

#[cfg(test)]
mod tests {
    use cm_instance::{Failure, FailureKind};
    use cm_proto::ErrorCode;

    use super::*;

    #[test]
    fn only_stops_and_failures_are_lifecycle_reports() {
        assert_eq!(
            lifecycle(&InstanceState::Stopped(StopCause::Idle), "claude1"),
            Some(RuntimeUpdate::Stopped { is_idle: true })
        );
        assert_eq!(
            lifecycle(
                &InstanceState::Stopped(StopCause::GuestPoweredOff),
                "claude1"
            ),
            Some(RuntimeUpdate::Stopped { is_idle: false })
        );
        let crashed = InstanceState::Failed(Failure {
            kind: FailureKind::Crashed,
            message: "the VM helper exited".into(),
            reason: None,
        });
        let Some(RuntimeUpdate::Failed(error)) = lifecycle(&crashed, "claude1") else {
            panic!("a failure is reported");
        };
        assert_eq!(error.code, ErrorCode::VmCrashed);
        assert_eq!(error.param("account"), Some("claude1"));
        assert_eq!(lifecycle(&InstanceState::Starting, "claude1"), None);
    }
}
