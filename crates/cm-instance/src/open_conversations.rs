//! The conversations Claude Code has open inside Linux right now, from its own registrations
//! in `~/.claude/sessions/<pid>.json`: only those whose process is still the Claude Code that
//! wrote them, by the same test that ending a conversation uses (`conversation_files`).
//!
//! The account's query helper answers (`guest_queries`); when it cannot, the one-shot command
//! does, with the same bounds and timeout.

use std::sync::Arc;
use std::time::Duration;

use cm_conversations::Registered;
use cm_guest::RunOpts;

use crate::error::{InstanceError, Result};
use crate::guest_queries::{self, Query};
use crate::runtime::Inner;

const TIMEOUT: Duration = Duration::from_secs(5);
const MAX_OUTPUT: usize = 64 * 1024;

/// Fails, rather than answering none, when Linux could not say. None are open without Claude.
pub(crate) async fn read(inner: &Arc<Inner>) -> Result<Vec<Registered>> {
    if !inner.has_claude() {
        return Ok(Vec::new());
    }
    let machine = inner.ready_machine()?;
    let client = machine.connected_client().await?;
    let options = RunOpts {
        timeout: TIMEOUT,
        max_output: MAX_OUTPUT,
        ..RunOpts::default()
    };
    let bounds = (options.timeout, options.max_output);
    let output = match guest_queries::ask(&machine, &client, Query::Open, &[], bounds).await {
        Some(output) => output,
        None => {
            client
                .run(&crate::conversation_files::open_command(), options)
                .await?
        }
    };
    if !output.status.is_success() || output.truncated {
        return Err(InstanceError::GuestCommand {
            action: "reading which conversations are open",
            detail: cm_guest::excerpt(&output.stderr_text()),
        });
    }
    Ok(parse(&output.stdout))
}

pub(crate) fn parse(stdout: &[u8]) -> Vec<Registered> {
    stdout
        .split(|byte| *byte == b'\n')
        .filter_map(cm_conversations::registered)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_conversation_questions_can_be_awaited_on_any_thread() {
        // The daemon spawns them: anything held across an await that cannot be shared between
        // threads makes them unusable there, and only a Send bound shows it.
        fn assert_send<T: Send>(_: T) {}
        fn questions(runtime: &crate::InstanceRuntime) {
            assert_send(runtime.open_conversations());
            assert_send(runtime.list_conversations(&[]));
        }
        let _ = questions;
    }

    #[test]
    fn reads_one_registration_a_line() {
        let open = parse(
            b"{\"pid\":12,\"sessionId\":\"6f1d2c3b-4a5e-4f60-8172-93a4b5c6d7e8\",\"status\":\"busy\"}\nnoise\n",
        );
        assert_eq!(open.len(), 1);
        assert_eq!(open[0].pid, 12);
        assert!(open[0].busy);
    }
}
