//! What a viewer is shown of a conversation that is taken up. Its past is on the official server
//! alone: shown before that told it, the conversation would pass for a new one.

use std::time::Duration;

use cm_proto::chat::OpenChat;
use tokio::time::timeout;

use crate::chat::handle::{Opened, RunnerGone, RunnerStatus};
use crate::chat::runners::Runner;

/// How long one who opens it waits for its past.
pub(crate) const FIRST_LOOK: Duration = Duration::from_secs(10);
/// How long one who has it open keeps what they see: the longest wait after a break, and what a
/// relay takes to open.
pub(crate) const NEXT_LOOK: Duration = Duration::from_secs(40);

/// The conversation as `runner` has it, with its past where that comes within `patience`.
pub(crate) async fn opened(
    runner: &dyn Runner,
    request: &OpenChat,
    patience: Duration,
) -> Result<Opened, RunnerGone> {
    // Answered by the runner that runs it now, so the status after it is that one's too.
    let opened = runner.open(request.clone()).await?;
    let mut status = runner.status();
    if !awaits_past(&status.borrow_and_update()) {
        return Ok(opened);
    }
    let _ = timeout(patience, status.wait_for(|now| !awaits_past(now))).await;
    // One that ended meanwhile answers no more: how it ended is in what followed the first answer.
    runner.open(request.clone()).await.or(Ok(opened))
}

fn awaits_past(now: &RunnerStatus) -> bool {
    now.is_resumed && !now.is_linked && now.ended.is_none()
}
