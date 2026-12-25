//! The host of a conversation without a terminal, as one with Codex (`crate::chat::codex`): its
//! bridge is all that runs there, and may end and open again. While the conversation's runner has
//! a seat the host outlives the bridge, unless something ends it, and before the host is removed
//! the runner stops what the conversation runs, which would go on without it. Once the host has
//! ended that takes another one, beside it ([`Host::aside`]).

use std::sync::Arc;
use std::time::Duration;

use cm_proto::{ApiError, ChatHostRole};

use super::host::{Host, Surroundings};
use super::lifecycle::{NewLog, Outcome, Reservation};
use super::signals::Signals;
use super::store::Saved;
use crate::events::EventBus;

/// How long a removal waits for the runner; a little longer than that one takes at most.
const LET_GO_WAIT: Duration = Duration::from_secs(6);

/// The runner's place in its host, for as long as it is held.
pub(crate) struct RunnerSeat(Arc<Host>);

impl Host {
    pub(crate) fn seat_runner(self: &Arc<Self>) -> RunnerSeat {
        self.tap.change(|tap| tap.seats += 1);
        RunnerSeat(Arc::clone(self))
    }

    /// The host is about to be removed: a runner with a seat stops what its conversation runs,
    /// then lets go. At once where none has one.
    pub(crate) async fn until_let_go(&self) {
        if !self.tap.has_seat() {
            return;
        }
        let mut tap = self.tap.subscribe();
        self.tap.change(|tap| tap.is_leaving = true);
        let free = tap.wait_for(|tap| tap.seats == 0);
        if tokio::time::timeout(LET_GO_WAIT, free).await.is_err() {
            tracing::warn!(host = %self.id, "a conversation did not let go of its host in time; the host goes anyway");
        }
    }

    /// A host of the same account and folder that nobody is told of, whose files are all under
    /// `run/`, until [`Self::remove_aside`].
    pub(crate) fn aside(&self) -> Arc<Self> {
        let id = super::limits::new_id();
        let folder = self.run_folder.with_file_name(&id);
        let mut saved = Saved::new(
            id,
            self.instance,
            self.cwd.clone(),
            self.app_version.clone(),
            self.lock().record.clone(),
        );
        saved.provider = self.provider;
        let surroundings = Surroundings {
            folder: folder.clone(),
            run_folder: folder,
            events: EventBus::new(),
            preferences: self.preferences.clone(),
            signals: Signals::new(),
        };
        Arc::new(Self::new(saved, None, Vec::new(), surroundings))
    }

    pub(crate) async fn remove_aside(&self) {
        // What is being written now would bring its folder back.
        let _saving = self.saving.lock().await;
        self.remove();
    }

    /// The conversation could not begin, or cannot go on, for `error`: its bridge says so from
    /// now on, as one that could not start. Nothing of a host that ended or is ending.
    pub(crate) fn refuse_bridge(&self, error: ApiError) {
        let reserved = self.reserve(Reservation {
            role: ChatHostRole::Bridge,
            log: NewLog::Bridge,
            clipboard: false,
            accepts_images: false,
            viewer_id: None,
        });
        if let Ok(reserved) = reserved {
            self.session_ended(
                ChatHostRole::Bridge,
                reserved.generation,
                Outcome::Failed(error),
                None,
            );
        }
    }
}

impl Drop for RunnerSeat {
    fn drop(&mut self) {
        let mut state = self.0.lock();
        self.0
            .tap
            .change(|tap| tap.seats = tap.seats.saturating_sub(1));
        self.0.settle(&mut state);
        state.refresh_idle();
        self.0.publish(&state);
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::{ChatHostEndedBy, ErrorCode};
    use tokio::time::Instant;

    use super::super::tap::fixture;
    use super::*;

    #[tokio::test]
    async fn a_host_outlives_its_bridge_only_while_its_runner_has_a_seat() {
        let fixture = fixture::empty();
        let host = &fixture.host;
        let seat = host.seat_runner();
        fixture::end_bridge(host, fixture::bridge(host), None);
        assert_eq!(host.lock().ended, None);
        let second = fixture::bridge(host);
        fixture::end_bridge(host, second, None);
        // One runner goes and the next has taken its seat already, as in a rebuild.
        let next = host.seat_runner();
        drop(seat);
        assert_eq!(host.lock().ended, None);
        drop(next);
        assert_eq!(host.lock().ended, Some(ChatHostEndedBy::Exited));
    }

    #[tokio::test]
    async fn a_seat_does_not_keep_what_something_ends() {
        let fixture = fixture::empty();
        let host = &fixture.host;
        let _seat = host.seat_runner();
        let bridge = fixture::bridge(host);
        host.lock().ending = Some(ChatHostEndedBy::Idle);
        assert_eq!(host.lock().ended, None, "its bridge still runs");
        fixture::end_bridge(host, bridge, None);
        assert_eq!(host.lock().ended, Some(ChatHostEndedBy::Idle));
    }

    #[tokio::test]
    async fn a_conversation_that_could_not_begin_says_why() {
        let fixture = fixture::empty();
        let host = &fixture.host;
        let seat = host.seat_runner();
        let error = ApiError::new(ErrorCode::Cancelled, "why");
        host.refuse_bridge(error.clone());
        assert_eq!(host.bridge_failure(), Some(error));
        assert_eq!(host.lock().ended, None);
        drop(seat);
        assert_eq!(host.lock().ended, Some(ChatHostEndedBy::Exited));
    }

    #[tokio::test]
    async fn one_aside_opens_what_an_ended_one_cannot_and_leaves_nothing_behind() {
        let fixture = fixture::host();
        let host = &fixture.host;
        fixture::end_bridge(host, fixture::bridge(host), None);
        assert!(!host.lock().is_live());
        let aside = host.aside();
        assert_ne!(aside.id, host.id);
        let of = |host: &Host| (host.instance, host.cwd.clone(), host.provider);
        assert_eq!(of(&aside), of(host));

        let chat = host.lock().chat.clone().unwrap();
        aside.adopt(chat).unwrap();
        fixture::bridge(&aside);
        assert!(aside.run_folder.exists());
        aside.remove_aside().await;
        let gone = async {
            while aside.folder.exists() || aside.run_folder.exists() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        };
        let gone = tokio::time::timeout(Duration::from_secs(10), gone).await;
        gone.expect("its files stay");
    }

    #[tokio::test(start_paused = true)]
    async fn a_removal_waits_for_the_runner_but_not_forever() {
        let fixture = fixture::empty();
        let host = Arc::clone(&fixture.host);
        let began = Instant::now();
        host.until_let_go().await;
        assert_eq!(began.elapsed(), Duration::ZERO, "nobody has a seat");

        let seat = host.seat_runner();
        let mut tap = host.tap.subscribe();
        let runner = tokio::spawn(async move {
            tap.wait_for(|tap| tap.is_leaving).await.unwrap();
            tokio::time::sleep(Duration::from_secs(2)).await;
            drop(seat);
        });
        host.until_let_go().await;
        assert_eq!(began.elapsed(), Duration::from_secs(2));
        runner.await.unwrap();

        let _stuck = host.seat_runner();
        host.until_let_go().await;
        assert_eq!(began.elapsed(), Duration::from_secs(2) + LET_GO_WAIT);
    }
}
