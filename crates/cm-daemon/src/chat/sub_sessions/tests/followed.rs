//! A sub-session that its monitor follows, as the daemon has it.

use pretty_assertions::assert_eq;

use super::*;
use crate::chat::monitor;
use crate::chat::service::ChatChange;

/// Longer than anything here takes, also on a busy computer.
const PATIENCE: Duration = Duration::from_secs(30);
/// Of two things that are there together its monitor may look at either first: that all went
/// well once proves nothing.
const ROUNDS: usize = 30;

/// `chat` is listed once its monitor listens to it.
async fn follow(lab: &Lab, chat: &Chat) {
    let mut told = lab.service.subscribe();
    monitor::spawn(&lab.service, &chat.live);
    let listed = tokio::time::timeout(PATIENCE, told.recv()).await;
    assert!(matches!(listed, Ok(Ok(ChatChange::Listed(_)))));
}

#[tokio::test]
async fn one_closed_before_its_task_went_in_says_so_though_its_runner_goes_with_it() {
    for round in 0..ROUNDS {
        let lab = Lab::new().await;
        let mut child = lab.child().await;
        follow(&lab, &child).await;

        // Nothing here waits: its monitor finds its end and its runner gone at once.
        child.closes();
        child.live.runner.close().await;

        let arrives = async {
            while lab.waiting().is_empty() {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        };
        let _ = tokio::time::timeout(PATIENCE, arrives).await;
        let told = lab.told(&child).await;
        assert_eq!(told, only(TurnOutcome::Unstarted, ""), "round {round}");
    }
}
