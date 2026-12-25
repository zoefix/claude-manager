//! A program of the conversation ended though nothing asked it to, or a rebuild's could not
//! start (stage2.md, 執行者當掉後的重建). The engine is not told, since it would end the
//! conversation: the runner stops, holding its host, and its supervisor starts the conversation
//! again. An end that was asked for (the conversation over, the account stopping, the host
//! ending, a relaunch, `claude` leaving by itself) and one before the conversation ever ran are
//! told to the engine as before; so is a break past the limit, after which the rest of the
//! programs end too and the conversation stays ended until the person continues it.

use cm_chat::conversation::{Fact, Input};
use tokio::time::Instant;

use super::Runner;
use crate::chat::earlier_texts::{self, EarlierText};
use crate::chat::recovery::{self, Breakage};
use crate::chat_host::HostHold;

/// Why a runner's task ended.
pub(crate) enum RunnerExit {
    /// It was let go, its inbox closed, or its host went.
    Done,
    /// Something ended under the conversation; `hold` keeps its host for the next runner, and
    /// `texts` find the whole texts it let go in the record.
    Broken {
        cause: Breakage,
        hold: HostHold,
        texts: Vec<EarlierText>,
    },
    /// It stopped though nobody let it go.
    Stopped,
}

impl Runner {
    /// The runner is let go: whatever ended under it before stays its reason.
    pub(super) fn done(&mut self) {
        self.is_done = true;
        self.exit.get_or_insert(RunnerExit::Done);
    }

    /// Whether an end nobody asked for is for the supervisor to rebuild.
    fn may_rebuild(&self) -> bool {
        (self.is_hello || self.config.rebuild.is_some())
            && !self.conversation.is_ended()
            && !self.is_account_told
            && !self.tap.borrow().is_account_stopping
            && self.host.is_steady()
    }

    /// One taken up again by itself whose account stopped meanwhile ends with it, as every other
    /// one in that account did: its host is told, and the runner hears of it from there
    /// (`follow`). False while the account is up, and for one that a person opened.
    pub(super) fn end_with_account(&self) -> bool {
        if self.config.rebuild.is_none() || self.is_account_told || self.conversation.is_ended() {
            return false;
        }
        let Some(why) = self.opener.account_down(&self.host) else {
            return false;
        };
        tracing::info!(host = %self.host.id, ?why, "the account of a conversation to be rebuilt does not run; it ends with it");
        self.host.account_ended(why);
        true
    }

    /// `cause` ended under the conversation: true once the runner stops to be rebuilt, or the
    /// conversation ends with its account; else the caller tells the engine.
    pub(super) fn break_off(&mut self, cause: Breakage) -> bool {
        if self.is_done || self.recovery.is_off() {
            return false;
        }
        if self.end_with_account() {
            return true;
        }
        if !self.may_rebuild() {
            return false;
        }
        if !self.recovery.has_room(Instant::now()) {
            self.give_up(cause);
            return false;
        }
        let Some(hold) = self.hold.take().or_else(|| self.host.hold()) else {
            return false;
        };
        tracing::warn!(host = %self.host.id, cause = cause.word(), "a conversation's program ended under it; rebuilding it");
        // The window on its terminal waits for the rebuilt conversation's `claude`.
        self.host.relaunching();
        self.exit = Some(RunnerExit::Broken {
            cause,
            hold,
            texts: Vec::new(),
        });
        self.is_done = true;
        true
    }

    /// The task ends though nobody let it go: the host is kept before its programs end, for
    /// the supervisor to rebuild the conversation in it.
    pub(super) fn stopped_by_itself(&mut self) {
        if self.exit.is_some() || self.recovery.is_off() || self.conversation.is_ended() {
            return;
        }
        if let Some(hold) = self.hold.take().or_else(|| self.host.hold()) {
            tracing::warn!(host = %self.host.id, "a conversation's runner stopped by itself; rebuilding it");
            self.host.relaunching();
            self.exit = Some(RunnerExit::Broken {
                cause: Breakage::RunnerStopped,
                hold,
                texts: Vec::new(),
            });
        }
    }

    /// A runner stopping to be rebuilt hands on what finds its replies' and thinking's whole
    /// texts in the record, every one it still held let go first (stage2.md, 放掉的全文).
    pub(super) fn hand_on_texts(&mut self) {
        if let Some(RunnerExit::Broken { texts, .. }) = &mut self.exit {
            let chat = self.conversation.chat().clone();
            *texts = earlier_texts::let_go_all(&mut self.conversation, &chat);
        }
    }

    /// Too many breaks in a row: the rest of the programs end, and the host after them.
    fn give_up(&mut self, cause: Breakage) {
        let count = self.recovery.count(Instant::now());
        tracing::warn!(host = %self.host.id, cause = cause.word(), rebuilds = count, "a conversation broke too often; it stays ended until it is continued");
        self.host
            .set_recovery(Some(recovery::stopped(cause, count)));
        for link in [&self.bridge, &self.terminal].into_iter().flatten() {
            link.stop();
        }
    }

    /// A rebuild given up before it began: the conversation ends at once with what it kept
    /// (its queue, whether its end was seen), and nothing is opened.
    pub(super) async fn park(&mut self, cause: Breakage) {
        let count = self.recovery.count(Instant::now());
        self.host
            .set_recovery(Some(recovery::stopped(cause, count)));
        self.is_bridge_told = true;
        self.feed(Input::Fact(Fact::BridgeExited)).await;
        self.hold = None;
    }

    /// The rebuilt conversation's plugin said `hello`: it goes on.
    pub(super) fn rebuilt(&mut self) {
        if self.config.rebuild.is_some() {
            tracing::info!(host = %self.host.id, "a rebuilt conversation goes on");
            self.host.set_recovery(None);
        }
    }
}

#[cfg(test)]
#[path = "breakage_tests.rs"]
mod tests;
