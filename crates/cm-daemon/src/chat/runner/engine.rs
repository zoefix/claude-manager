//! Whose sign-in the conversation's `claude` works with (`docs/engines.md`): what it started with,
//! and `setEngine`, which starts `claude` again in the same session with another sign-in once
//! the turn that runs is over. One that cannot start goes back to the sign-in it had, once.

use cm_chat::conversation::Input;
use cm_proto::chat::desktop::DesktopEngine;
use cm_proto::chat::{ChatCommandResult, ClaudeEngine, ConversationState};

use super::Runner;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct EngineState {
    /// What the last `claude` that ran was started with.
    pub(super) used: Option<ClaudeEngine>,
    change: Option<Change>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Change {
    to: Option<ClaudeEngine>,
    /// What a `claude` that cannot start goes back to.
    from: Option<ClaudeEngine>,
    step: Step,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// A turn runs, or `claude` is not there yet.
    Waits,
    /// The engine was asked to start `claude` again.
    Asked,
    /// `claude` is being started with it.
    Starts,
}

impl Runner {
    /// `setEngine`, already checked against the account's sign-ins.
    pub(super) async fn set_engine(&mut self, engine: Option<ClaudeEngine>) {
        let from = match self.engine.change.take() {
            // Changed again before it began.
            Some(Change {
                step: Step::Waits,
                from,
                ..
            }) => from,
            Some(change) => change.to,
            None => self.config.launch.engine,
        };
        self.engine.change = Some(Change {
            to: engine,
            from,
            step: Step::Waits,
        });
        tracing::info!(host = %self.host.id, ?engine, "a chat is to go on with another sign-in");
        self.engine_changed();
        self.try_engine().await;
    }

    /// Starts `claude` again for a change that waits, once nothing runs.
    pub(super) async fn try_engine(&mut self) {
        let status = &self.shown_status;
        // A card of the daemon's own keeps nothing of `claude`'s waiting.
        let beneath = self.conversation.state_but_for_own_card();
        let is_free = match beneath.unwrap_or(status.state) {
            ConversationState::Idle => true,
            // Its last turn went wrong: a used-up limit is what a sign-in is changed for.
            ConversationState::Failed => status.is_live,
            _ => false,
        };
        let Some(change) = &mut self.engine.change else {
            return;
        };
        if change.step != Step::Waits || self.is_done || !is_free {
            return;
        }
        let to = change.to;
        change.step = Step::Asked;
        let before = std::mem::replace(&mut self.config.launch.engine, to);
        // Asked to follow the account: as it is now.
        self.config.launch.last_engine = None;
        match self.feed(Input::Restart).await {
            Some(Ok(ChatCommandResult::Done)) => {}
            _ => {
                self.config.launch.engine = before;
                self.config.launch.last_engine = self.engine.used;
                if let Some(change) = &mut self.engine.change {
                    change.step = Step::Waits;
                }
            }
        }
    }

    /// The engine starts `claude` again: for the change, or, when that failed, back.
    pub(super) fn engine_relaunched(&mut self) {
        let Some(change) = &mut self.engine.change else {
            return;
        };
        match change.step {
            Step::Asked => change.step = Step::Starts,
            Step::Starts => {
                let from = change.from;
                tracing::warn!(host = %self.host.id, "a chat's claude did not start with another sign-in; it goes back");
                self.config.launch.engine = from;
                self.config.launch.last_engine = self.engine.used;
                self.engine.change = None;
            }
            Step::Waits => {}
        }
        self.engine_changed();
    }

    /// The terminal's `claude` runs: what it was started with is what the conversation has.
    pub(super) fn engine_started(&mut self) {
        let Some(used) = self.engine_use.get() else {
            return;
        };
        self.host.set_second_sign_in(used.is_second);
        self.config.launch.last_engine = Some(used.engine);
        if self.engine.used != Some(used.engine) {
            self.engine.used = Some(used.engine);
            self.offer_models();
            self.engine_changed();
        }
    }

    /// The new `claude`'s plugin said `hello`: the change is done.
    pub(super) fn engine_settled(&mut self) {
        let is_done = self
            .engine
            .change
            .as_ref()
            .is_some_and(|change| change.step == Step::Starts);
        if is_done {
            self.engine.change = None;
            self.engine_changed();
        }
    }

    fn engine_changed(&mut self) {
        // The desktop's state says it, whose revision is the engine's own.
        self.desktop_shown = None;
        self.after_input();
    }

    pub(super) fn engine_view(&self) -> Option<DesktopEngine> {
        let change = self.engine.change.as_ref();
        Some(DesktopEngine {
            choice: match change {
                Some(change) => change.to,
                None => self.config.launch.engine,
            },
            engine: self.engine.used?,
            is_switching: change.is_some(),
        })
    }
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
