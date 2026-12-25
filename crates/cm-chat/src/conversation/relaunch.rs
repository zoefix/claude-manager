//! Full access comes only with a launch: going into it or out of it ends this `claude` and starts
//! it again on the same conversation in the new mode (`stage2.md`, `Relaunch`). The log goes on:
//! the old `claude`'s exit is the relaunch's, not the conversation's end, and the new one's
//! `hello` makes it active again in the mode asked for. What waits is sent then.
//!
//! A new `claude` that ends before its `hello`, or says none in time, failed: the conversation
//! says so and starts again in the mode it had, once. Only when that fails too does it end. Its
//! time begins once its account's conversations are in place: it is not started before.

use cm_chat_proto::{CardState, ChatEndReason, PermissionModeId, notice};

use super::switch::mode_word;
use super::timers::Purpose;
use super::{Conversation, Phase, Request};

/// The new `claude` has this long to say `hello`. The account runs already: unlike a first
/// start, nothing boots meanwhile.
const RELAUNCH_WAIT_MS: u64 = 60_000;
/// Its account's conversations may still be moved to this computer, which has no bound of its
/// own: they are waited for this long, then no longer.
const RECORDS_WAIT_MS: u64 = 600_000;
/// After the new `hello`, the old `claude`'s exit is waited for this long, then no longer.
const EXIT_WAIT_MS: u64 = 10_000;

#[derive(Debug, Clone)]
pub(super) struct Relaunching {
    mode: PermissionModeId,
    /// The mode `claude` ran in before, which a failed relaunch goes back to.
    from: PermissionModeId,
    /// The `claude` this relaunch ends has ended (or there was none).
    has_exited: bool,
    /// The new one is not started yet: it waits for its account's conversations.
    awaits_records: bool,
    /// The new one said `hello`.
    has_hello: bool,
    /// It goes back to `from` after the relaunch to `mode` failed: nothing follows it.
    is_fallback: bool,
    /// The mode stays: what is under `claude` changes, its sign-in.
    is_restart: bool,
}

impl Conversation {
    pub(super) fn begin_relaunch(&mut self, mode: PermissionModeId) {
        let (launched, now) = (self.launched_mode, self.controls.mode);
        // Shift+Tab, or the account's settings, may have led on from the mode it was started in.
        let from = if launched == PermissionModeId::Bypass || now == mode {
            launched
        } else {
            now
        };
        self.relaunch_to(mode, from, false, false, false);
    }

    /// `claude` again, in the mode it runs in.
    pub(super) fn begin_restart(&mut self) {
        let mode = match self.launched_mode {
            PermissionModeId::Bypass => PermissionModeId::Bypass,
            _ => self.controls.mode,
        };
        self.relaunch_to(mode, mode, false, false, true);
    }

    fn relaunch_to(
        &mut self,
        mode: PermissionModeId,
        from: PermissionModeId,
        has_exited: bool,
        is_fallback: bool,
        is_restart: bool,
    ) {
        self.controls.end_switches();
        self.wanted.ask_again();
        for purpose in [
            Purpose::ModePress,
            Purpose::ModelAnswer,
            Purpose::EffortAnswer,
            Purpose::PlanDeadline,
            Purpose::PlanFooter,
        ] {
            self.timers.cancel(purpose);
        }
        self.plan_follow = None;
        self.end_desktop_switches();
        self.set_attention(None);
        self.is_dialog_waiting = false;
        self.trust = None;
        self.forget_menu();
        self.delivery.forget_box();
        self.controls.observed_mode = None;
        self.controls.dialog = None;
        // Viewers see the switch on its way until the new `claude` takes the mode up.
        self.controls.relaunching = Some(mode);
        self.relaunch = Some(Relaunching {
            mode,
            from,
            has_exited,
            awaits_records: false,
            has_hello: false,
            is_fallback,
            is_restart,
        });
        self.phase = Phase::Waiting;
        self.start_timer(Purpose::Relaunch, RELAUNCH_WAIT_MS);
        self.request(Request::Relaunch { mode });
    }

    /// Whether `claude` is being started again: its programs ending meanwhile are the
    /// relaunch's to judge, not a breakage.
    pub fn is_relaunching(&self) -> bool {
        match &self.successor {
            Some(successor) => successor.is_relaunching(),
            None => self.relaunch.is_some(),
        }
    }

    /// Whether the new `claude` waits for its account's conversations, as last told; none while
    /// no `hello` is waited for.
    pub fn relaunch_awaits_records(&self) -> Option<bool> {
        if let Some(successor) = &self.successor {
            return successor.relaunch_awaits_records();
        }
        self.relaunch
            .as_ref()
            .filter(|relaunch| !relaunch.has_hello)
            .map(|relaunch| relaunch.awaits_records)
    }

    /// `Fact::AwaitsRecords`: the time for its `hello` stands still meanwhile, then begins anew.
    pub(super) fn relaunch_awaits(&mut self, is_waiting: bool) {
        let Some(relaunch) = &mut self.relaunch else {
            return;
        };
        if relaunch.has_hello || relaunch.awaits_records == is_waiting {
            return;
        }
        relaunch.awaits_records = is_waiting;
        let wait = if is_waiting {
            RECORDS_WAIT_MS
        } else {
            RELAUNCH_WAIT_MS
        };
        self.start_timer(Purpose::Relaunch, wait);
    }

    /// Whether this exit was the relaunch's: the old `claude`'s, which the relaunch ended, or
    /// the new one's before its `hello`, which failed it.
    pub(super) fn relaunch_exited(&mut self) -> bool {
        let Some(relaunch) = &mut self.relaunch else {
            return false;
        };
        if relaunch.has_exited {
            if relaunch.has_hello {
                return false;
            }
            self.relaunch_failed(false);
            return true;
        }
        relaunch.has_exited = true;
        if relaunch.has_hello {
            self.relaunch = None;
            self.timers.cancel(Purpose::Relaunch);
        }
        true
    }

    /// The new `claude`'s `hello`: the conversation goes on in the mode asked for.
    pub(super) fn relaunched(&mut self, model: Option<String>) {
        let Some(relaunch) = &mut self.relaunch else {
            return;
        };
        if relaunch.has_hello {
            return;
        }
        relaunch.has_hello = true;
        let mode = relaunch.mode;
        let is_elsewhere = relaunch.is_restart && !relaunch.is_fallback;
        if relaunch.has_exited {
            self.relaunch = None;
            self.timers.cancel(Purpose::Relaunch);
        } else {
            self.start_timer(Purpose::Relaunch, EXIT_WAIT_MS);
        }
        self.controls.relaunching = None;
        self.launched_mode = mode;
        self.controls.set_mode(mode);
        if model.is_some() {
            self.controls.model = model;
        }
        self.phase = Phase::Active;
        if is_elsewhere {
            self.limit_is_over();
        }
    }

    pub(super) fn relaunch_timed_out(&mut self) {
        let Some(relaunch) = &self.relaunch else {
            return;
        };
        // Its exit never came to the conversation, which goes on.
        if relaunch.has_hello {
            self.relaunch = None;
            return;
        }
        // The `claude` it waited for may still run, stuck: the next relaunch ends it first.
        self.relaunch_failed(true);
    }

    /// The new `claude` would not take the conversation up: back to the mode before, once;
    /// after that the conversation ends.
    fn relaunch_failed(&mut self, is_running: bool) {
        let Some(failed) = self.relaunch.take() else {
            return;
        };
        self.timers.cancel(Purpose::Relaunch);
        self.controls.relaunching = None;
        if failed.is_fallback || (failed.from == failed.mode && !failed.is_restart) {
            self.fall_back(ChatEndReason::Failed, CardState::Cancelled);
            self.request(Request::CloseBridge);
            return;
        }
        if failed.is_restart {
            self.add_notice(notice::ENGINE_SWITCH_FAILED, "");
        } else {
            self.add_notice(notice::MODE_SWITCH_FAILED, mode_word(failed.mode));
        }
        self.relaunch_to(
            failed.from,
            failed.from,
            !is_running,
            true,
            failed.is_restart,
        );
    }
}
