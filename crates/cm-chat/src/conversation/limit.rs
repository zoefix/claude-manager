//! A used-up limit that ended a turn: sent on, what waits would only fail in its turn, so it is
//! kept until the person sends it. The CLI may go on with the turn itself once the limit is over,
//! and `claude` may start again, with another sign-in too: what waits never goes by itself.
//! Messages for a turn's next step are not kept: a crew's conversations have no others.

use cm_chat_proto::desktop::DesktopUsageLimit;
use cm_chat_proto::{TurnEndReason, notice};

use super::Conversation;
use crate::translate::used_up_limit;
use crate::wire::BridgeEvent;

/// What a failed turn's notice says of the limit beside the CLI's words.
pub(crate) fn params_of(limit: &DesktopUsageLimit) -> impl Iterator<Item = (String, String)> {
    let kind = Some((notice::KIND, notice::USAGE_LIMIT.to_owned()));
    let window = limit.window.clone().map(|name| (notice::WINDOW, name));
    let resets_at = limit
        .resets_at
        .map(|at| (notice::RESETS_AT, at.to_string()));
    [kind, window, resets_at]
        .into_iter()
        .flatten()
        .map(|(name, value)| (name.to_owned(), value))
}

impl Conversation {
    /// The used-up limit `event`, a turn's end, tells of.
    pub(super) fn limit_in(&self, event: &BridgeEvent) -> Option<DesktopUsageLimit> {
        let BridgeEvent::TurnEnd { detail, .. } = event else {
            return None;
        };
        let usage = self.desktop.usage.as_ref();
        let windows = usage.map_or(&[][..], |usage| &usage.rate_limits);
        used_up_limit(detail, windows, self.now)
    }

    /// A turn ended, by `limit` if one was used up; one that went through says it is over.
    pub(super) fn follow_limit(&mut self, reason: TurnEndReason, limit: Option<DesktopUsageLimit>) {
        if limit.is_some() {
            self.queue.hold();
            self.keep_for(limit);
        } else if reason == TurnEndReason::Done {
            self.limit_is_over();
        }
    }

    /// What a restart kept for `limit` stays kept, unless the person said something since that
    /// it may go with.
    pub(super) fn restore_limit(&mut self, limit: Option<DesktopUsageLimit>, is_alone: bool) {
        if limit.is_none() {
            return;
        }
        self.keep_for(limit);
        if is_alone || self.is_limited() {
            self.queue.hold();
        }
    }

    /// A message may go through again: a turn did, or `claude` started again with another
    /// sign-in, whose limits are its own. What waits still waits for the person.
    pub(super) fn limit_is_over(&mut self) {
        let over = self.limit.clone().map(|kept| DesktopUsageLimit {
            resets_at: Some(kept.resets_at.map_or(self.now, |at| at.min(self.now))),
            ..kept
        });
        self.keep_for(over);
    }

    fn keep_for(&mut self, limit: Option<DesktopUsageLimit>) {
        if self.limit != limit {
            self.desktop_revision += 1;
            self.limit = limit;
        }
    }

    /// Nothing is kept once the person sent it or took it back.
    pub(super) fn settle_limit(&mut self) {
        if !self.queue.is_holding() {
            self.keep_for(None);
        }
    }

    /// Whether a message sent now would only fail: it waits behind those kept. Not known when it
    /// is over, the person's next message tries.
    pub(super) fn is_limited(&self) -> bool {
        let resets_at = self.limit.as_ref().and_then(|limit| limit.resets_at);
        resets_at.is_some_and(|at| at > self.now)
    }

    /// The limit messages wait for, for the desktop and for a restart.
    pub fn usage_limit(&self) -> Option<&DesktopUsageLimit> {
        match &self.successor {
            Some(successor) => successor.usage_limit(),
            None => self.limit.as_ref(),
        }
    }
}
