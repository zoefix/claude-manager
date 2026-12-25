//! Builds, test suites and package installs: they run at lower priority and take one of the
//! build slots every account shares (`crate::build_slots`) before they start.

use std::path::Path;
use std::time::Duration;

use cm_model::heavy_command::{self, Syntax};

use super::ToolError;
use crate::build_slots::{BuildRequest, SLOTS, Slot, SlotError, command_head, duration_text};
use crate::context::Context;
use crate::shell::Priority;

const NOT_STARTED: &str = "This command was not started; try again later.";

const SYNTAX: Syntax = if cfg!(windows) {
    Syntax::PowerShell
} else {
    Syntax::Posix
};

pub(super) fn priority_of(script: &str) -> Priority {
    if heavy_command::is_heavy(script, SYNTAX) {
        Priority::Low
    } else {
        Priority::Normal
    }
}

/// A development server or watcher: lower priority, but no build slot.
pub(super) fn keeps_running(script: &str) -> bool {
    heavy_command::keeps_running(script, SYNTAX)
}

/// A build slot for a low-priority command, waiting its turn; none for other commands or when
/// the daemon shares no slots. Dropping the future (a cancelled call) stops the wait.
pub(super) async fn slot_for(
    priority: Priority,
    script: &str,
    cwd: &Path,
    context: &Context,
) -> Result<Option<Slot>, ToolError> {
    let Some(slots) = context
        .build_slots
        .as_ref()
        .filter(|_| priority == Priority::Low)
    else {
        return Ok(None);
    };
    let request = BuildRequest {
        folder: cwd.to_string_lossy().into_owned(),
        command: command_head(script),
    };
    match slots.take(&request).await {
        Ok(slot) => Ok(Some(slot)),
        Err(error @ (SlotError::Busy { .. } | SlotError::Closed)) => {
            Err(ToolError::Busy(format!("{error} {NOT_STARTED}")))
        }
        Err(error) => Err(error.into()),
    }
}

/// For `run`'s headline: how long it waited for its turn, if it did.
pub(super) fn run_note(slot: Option<&Slot>) -> String {
    slot.and_then(Slot::waited)
        .map(|waited| {
            format!(
                " · waited {} for a build slot first, not counted in its time limit",
                shown(waited)
            )
        })
        .unwrap_or_default()
}

/// For `job_start`'s answer: which slot the job holds and how long it waited for it.
pub(super) fn job_note(slot: Option<&Slot>) -> String {
    let Some(slot) = slot else {
        return String::new();
    };
    let waited = slot
        .waited()
        .map(|waited| format!(" (it waited {} for it)", shown(waited)))
        .unwrap_or_default();
    format!(
        "; as a build it runs at lower priority and holds one of the {SLOTS} build slots on \
         this computer until it ends{waited}"
    )
}

fn shown(waited: Duration) -> String {
    duration_text(waited.as_millis().max(1000))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn builds_run_at_low_priority_and_other_commands_do_not() {
        assert_eq!(priority_of("cargo build --release"), Priority::Low);
        assert_eq!(priority_of("./vitest run"), Priority::Low);
        assert_eq!(priority_of("ls -la"), Priority::Normal);
        assert_eq!(run_note(None), "");
        assert_eq!(job_note(None), "");
    }

    #[cfg(unix)]
    mod calls {
        use std::os::unix::fs::PermissionsExt;
        use std::path::Path;
        use std::time::Duration;

        use serde_json::{Value, json};

        use crate::build_slots::{BuildRequest, BuildSlots};
        use crate::context::Context;

        /// A project folder with a harmless `./vitest` that the classifier counts as a build.
        fn project() -> tempfile::TempDir {
            let folder = tempfile::tempdir().unwrap();
            let script = folder.path().join("vitest");
            std::fs::write(&script, "#!/bin/sh\necho built\n").unwrap();
            std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
            folder
        }

        fn context(project: &Path) -> Context {
            let (desktop, _run) = crate::platform::run_desktop();
            Context::new(desktop, project.to_owned(), Some("A".to_owned()), None)
                .with_build_slots(Some(BuildSlots::new(project.join("slots"), "A".to_owned())))
        }

        fn waiting(project: &Path, wait: Duration) -> Context {
            let slots = BuildSlots::new(project.join("slots"), "A".to_owned()).waiting(wait);
            context(project).with_build_slots(Some(slots))
        }

        /// Two other accounts' builds, holding both slots until dropped.
        async fn other_builds(
            project: &Path,
        ) -> (crate::build_slots::Slot, crate::build_slots::Slot) {
            let mut held = Vec::new();
            for account in ["B", "C"] {
                let slots = BuildSlots::new(project.join("slots"), account.to_owned());
                held.push(slots.take(&BuildRequest::default()).await.unwrap());
            }
            let second = held.pop().unwrap();
            (held.pop().unwrap(), second)
        }

        async fn call(name: &str, arguments: Value, context: &Context) -> (bool, String) {
            let result = crate::tools::call(name, arguments, context).await;
            let text = result["content"][0]["text"].as_str().unwrap().to_owned();
            (result["isError"].as_bool().unwrap(), text)
        }

        #[tokio::test]
        async fn a_build_waits_its_turn_and_says_who_holds_the_slots_when_none_frees() {
            let project = project();
            let impatient = waiting(project.path(), Duration::from_millis(300));
            let context = context(project.path());
            let (first, _second) = other_builds(project.path()).await;

            let (is_error, light) = call("run", json!({ "command": "echo light" }), &context).await;
            assert!(!is_error && light.starts_with("exit code 0"), "{light}");

            let (is_error, refused) =
                call("run", json!({ "command": "./vitest run" }), &impatient).await;
            assert!(is_error, "{refused}");
            for part in ["account B", "account C", "was not started"] {
                assert!(refused.contains(part), "{refused}");
            }
            impatient.finish().await;

            let release = tokio::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(700)).await;
                drop(first);
            });
            let (is_error, report) = call(
                "run",
                json!({ "command": "./vitest run", "timeout_ms": 10000 }),
                &context,
            )
            .await;
            assert!(!is_error, "{report}");
            assert!(report.contains(" s for a build slot first"), "{report}");
            assert!(report.contains("built"), "{report}");
            release.await.unwrap();
            context.finish().await;
        }

        #[tokio::test]
        async fn the_wait_for_a_slot_is_not_counted_in_the_time_limit() {
            let project = project();
            let context = context(project.path());
            let (first, _second) = other_builds(project.path()).await;
            let release = tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(3400)).await;
                drop(first);
            });
            let (is_error, report) = call(
                "run",
                json!({ "command": "./vitest run", "timeout_ms": 3000 }),
                &context,
            )
            .await;
            assert!(!is_error, "{report}");
            assert!(report.starts_with("exit code 0"), "{report}");
            for part in ["waited 3 s", "not counted in its time limit", "built"] {
                assert!(report.contains(part), "{report}");
            }
            release.await.unwrap();
            context.finish().await;
        }

        #[tokio::test]
        async fn a_cancelled_call_stops_waiting_and_never_runs() {
            let project = project();
            let marker = project.path().join("ran");
            let context = std::sync::Arc::new(context(project.path()));
            let held = other_builds(project.path()).await;
            let command = format!("./vitest run && touch '{}'", marker.display());
            let waiting = tokio::spawn({
                let context = std::sync::Arc::clone(&context);
                async move { call("run", json!({ "command": command }), &context).await }
            });
            tokio::time::sleep(Duration::from_millis(300)).await;
            waiting.abort();
            assert!(waiting.await.unwrap_err().is_cancelled());
            drop(held);
            let free = other_builds(project.path()).await;
            assert!(!marker.exists());
            drop(free);
            context.finish().await;
        }

        #[tokio::test]
        async fn a_background_build_takes_a_slot() {
            let project = project();
            let context = context(project.path());
            let (first, _second) = other_builds(project.path()).await;
            let release = tokio::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(700)).await;
                drop(first);
            });
            let (is_error, started) =
                call("job_start", json!({ "command": "./vitest run" }), &context).await;
            assert!(!is_error, "{started}");
            assert!(
                started.contains("holds one of the 2 build slots on this computer until it ends"),
                "{started}"
            );
            assert!(started.contains("(it waited "), "{started}");
            release.await.unwrap();
            context.finish().await;
        }

        #[tokio::test]
        async fn a_watcher_starts_at_once_without_a_slot() {
            let project = project();
            let context = context(project.path());
            let _held = other_builds(project.path()).await;
            let (is_error, started) = call(
                "job_start",
                json!({ "command": "./vitest --watch" }),
                &context,
            )
            .await;
            assert!(!is_error, "{started}");
            assert!(!started.contains("build slots"), "{started}");
            context.finish().await;
        }
    }
}
