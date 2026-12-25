//! When something happened that a phone may hear of (remote.md, 通知), from the open
//! conversations' entries as the chat service broadcasts them:
//!
//! - needs you: it comes to wait for an approval, an answer, a plan review or something in the
//!   terminal, and still does five seconds later (handled meanwhile, nothing goes out);
//! - finished: a turn ended normally and nobody has seen it yet, once for each end. An unseen
//!   end not told of before is what counts, not that it showed working: a quick turn may never
//!   do so in the list, and `/compact` does without being a turn;
//! - failed: a turn failed, or `claude` or the bridge ended abnormally;
//! - settled: what it waited for was handled anywhere, or it was seen: take down what went out.
//!
//! Who hears of it (preferences, who looks at it, pacing) is decided afterwards, per phone.

use std::collections::HashMap;
use std::time::Duration;

use cm_chat_proto::{ChatListEntry, ChatNeed, ChatRef, ConversationState};
use tokio::time::Instant;

/// How long a conversation must still need the person before a phone hears of it.
pub(crate) const NEEDS_YOU_AFTER: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Happened {
    Finished,
    Failed,
    Settled,
}

struct Seen {
    state: ConversationState,
    need: Option<ChatNeed>,
    is_unseen: bool,
    /// The end nobody has seen was told of, or was there when it was first heard of.
    is_told: bool,
}

impl Seen {
    fn needs(&self) -> bool {
        needs(self.state, self.need.as_ref())
    }
}

pub(crate) fn needs(state: ConversationState, need: Option<&ChatNeed>) -> bool {
    matches!(
        state,
        ConversationState::NeedsApproval
            | ConversationState::NeedsAnswer
            | ConversationState::NeedsPlanReview
    ) || matches!(need, Some(ChatNeed::Terminal { .. }))
}

#[derive(Default)]
pub(crate) struct Policy {
    seen: HashMap<ChatRef, Seen>,
    /// When to see whether a conversation still needs the person.
    checks: HashMap<ChatRef, Instant>,
}

impl Policy {
    /// What `entry` tells of its conversation since the last one.
    pub(crate) fn observe(&mut self, entry: &ChatListEntry, now: Instant) -> Vec<Happened> {
        // Only a turn's end makes a conversation unseen, and the next turn's start makes it seen
        // again: as long as it stays unseen that is one end, whatever shows it working meanwhile
        // (`/compact`, another command, a message going in).
        let was_told = self.seen.get(&entry.chat).is_some_and(|seen| seen.is_told);
        let is_at_rest = matches!(
            entry.state,
            ConversationState::Idle | ConversationState::Failed
        );
        let next = Seen {
            state: entry.state,
            need: entry.need.clone(),
            is_unseen: entry.is_unseen,
            is_told: entry.is_unseen && (was_told || is_at_rest),
        };
        let mut happened = Vec::new();
        let previous = self.seen.insert(entry.chat.clone(), next);
        let next = &self.seen[&entry.chat];
        let was_needing = previous.as_ref().is_some_and(Seen::needs);
        if next.needs() {
            let is_new = previous
                .as_ref()
                .is_none_or(|previous| !previous.needs() || previous.need != next.need);
            if is_new {
                self.checks
                    .insert(entry.chat.clone(), now + NEEDS_YOU_AFTER);
            }
        } else {
            self.checks.remove(&entry.chat);
            if was_needing {
                happened.push(Happened::Settled);
            }
        }
        let Some(previous) = previous else {
            return happened;
        };
        let is_end = next.state == ConversationState::Idle && next.is_unseen;
        if is_end && !previous.is_told {
            happened.push(Happened::Finished);
        }
        if next.state == ConversationState::Failed && previous.state != ConversationState::Failed {
            happened.push(Happened::Failed);
        }
        let is_seen = previous.is_unseen && !next.is_unseen && !next.needs();
        if is_seen && !happened.contains(&Happened::Settled) {
            happened.push(Happened::Settled);
        }
        happened
    }

    /// The conversation is no longer live.
    pub(crate) fn gone(&mut self, chat: &ChatRef) -> Vec<Happened> {
        self.checks.remove(chat);
        match self.seen.remove(chat) {
            Some(seen) if seen.needs() => vec![Happened::Settled],
            _ => Vec::new(),
        }
    }

    /// Conversations to look at again: do they still need the person?
    pub(crate) fn due(&mut self, now: Instant) -> Vec<ChatRef> {
        let mut due: Vec<ChatRef> = self
            .checks
            .iter()
            .filter(|(_, at)| **at <= now)
            .map(|(chat, _)| chat.clone())
            .collect();
        due.sort_by(|a, b| a.session.cmp(&b.session));
        for chat in &due {
            self.checks.remove(chat);
        }
        due
    }

    pub(crate) fn still_needs(&self, chat: &ChatRef) -> bool {
        self.seen.get(chat).is_some_and(Seen::needs)
    }

    pub(crate) fn next_deadline(&self) -> Option<Instant> {
        self.checks.values().min().copied()
    }
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::{InstanceId, Timestamp};

    use super::*;

    fn entry(state: ConversationState, is_unseen: bool) -> ChatListEntry {
        ChatListEntry {
            chat: ChatRef {
                instance: InstanceId::from(uuid::Uuid::from_bytes([1; 16])),
                session: "11111111-1111-4111-8111-111111111111".to_owned(),
            },
            provider: cm_chat_proto::Provider::Claude,
            title: "Fix login".to_owned(),
            project: "app".to_owned(),
            worktree: None,
            updated_at: Timestamp::UNIX_EPOCH,
            state,
            need: None,
            is_unseen,
            is_linux_only: false,
            parent: None,
            is_headless: false,
            previous: Vec::new(),
        }
    }

    #[test]
    fn needs_you_waits_five_seconds_and_settles_when_handled() {
        let start = Instant::now();
        let mut policy = Policy::default();
        assert!(
            policy
                .observe(&entry(ConversationState::Replying, false), start)
                .is_empty()
        );
        assert!(
            policy
                .observe(&entry(ConversationState::NeedsApproval, false), start)
                .is_empty()
        );
        assert_eq!(policy.next_deadline(), Some(start + NEEDS_YOU_AFTER));
        assert!(policy.due(start + Duration::from_secs(4)).is_empty());
        assert_eq!(policy.due(start + NEEDS_YOU_AFTER).len(), 1);
        let answered = policy.observe(
            &entry(ConversationState::Replying, false),
            start + Duration::from_secs(6),
        );
        assert_eq!(answered, vec![Happened::Settled]);
    }

    #[test]
    fn handled_within_five_seconds_nothing_is_due() {
        let start = Instant::now();
        let mut policy = Policy::default();
        policy.observe(&entry(ConversationState::Replying, false), start);
        policy.observe(&entry(ConversationState::NeedsAnswer, false), start);
        let handled = policy.observe(
            &entry(ConversationState::Replying, false),
            start + Duration::from_secs(2),
        );
        assert_eq!(handled, vec![Happened::Settled]);
        assert!(policy.due(start + NEEDS_YOU_AFTER).is_empty());
    }

    #[test]
    fn a_turn_that_ends_finished_or_failed_and_being_seen_takes_it_down() {
        let start = Instant::now();
        let mut policy = Policy::default();
        policy.observe(&entry(ConversationState::Replying, false), start);
        assert_eq!(
            policy.observe(&entry(ConversationState::Idle, true), start),
            vec![Happened::Finished]
        );
        assert_eq!(
            policy.observe(&entry(ConversationState::Idle, false), start),
            vec![Happened::Settled]
        );
        policy.observe(&entry(ConversationState::Replying, false), start);
        assert_eq!(
            policy.observe(&entry(ConversationState::Failed, true), start),
            vec![Happened::Failed]
        );
        assert!(
            policy
                .observe(&entry(ConversationState::Failed, true), start)
                .is_empty()
        );
    }

    #[test]
    fn a_turn_too_quick_to_show_working_is_finished_once() {
        let start = Instant::now();
        let mut policy = Policy::default();
        policy.observe(&entry(ConversationState::Idle, false), start);
        assert_eq!(
            policy.observe(&entry(ConversationState::Idle, true), start),
            vec![Happened::Finished]
        );
        // The same end told again, as when the title changes.
        assert!(
            policy
                .observe(&entry(ConversationState::Idle, true), start)
                .is_empty()
        );
        assert_eq!(
            policy.observe(&entry(ConversationState::Idle, false), start),
            vec![Happened::Settled]
        );
        assert_eq!(
            policy.observe(&entry(ConversationState::Idle, true), start),
            vec![Happened::Finished],
            "the next quick turn"
        );
    }

    #[test]
    fn an_end_already_unseen_is_never_finished_again() {
        let start = Instant::now();
        let mut policy = Policy::default();
        // First heard of unseen, as after the daemon restarted: that end is old.
        assert!(
            policy
                .observe(&entry(ConversationState::Idle, true), start)
                .is_empty()
        );
        assert!(
            policy
                .observe(&entry(ConversationState::Idle, true), start)
                .is_empty()
        );
        policy.observe(&entry(ConversationState::Replying, false), start);
        assert_eq!(
            policy.observe(&entry(ConversationState::Idle, true), start),
            vec![Happened::Finished]
        );
        assert!(
            policy
                .observe(&entry(ConversationState::Idle, true), start)
                .is_empty()
        );
        // A failed end that stays unseen is no finished turn either.
        policy.observe(&entry(ConversationState::Replying, false), start);
        policy.observe(&entry(ConversationState::Failed, true), start);
        assert!(
            policy
                .observe(&entry(ConversationState::Failed, true), start)
                .is_empty()
        );
        // Rebuilt after it failed: the engine starts over idle, the end still unseen.
        assert!(
            policy
                .observe(&entry(ConversationState::Idle, true), start)
                .is_empty()
        );
    }

    /// `/compact` shows as replying, starts no turn and leaves the last end unseen.
    #[test]
    fn work_that_is_no_turn_does_not_finish_the_last_one_again() {
        let start = Instant::now();
        let mut policy = Policy::default();
        policy.observe(&entry(ConversationState::Replying, false), start);
        assert_eq!(
            policy.observe(&entry(ConversationState::Idle, true), start),
            vec![Happened::Finished]
        );
        // So does a background agent that asks for something while the conversation rests.
        for state in [
            ConversationState::Replying,
            ConversationState::NeedsApproval,
        ] {
            policy.observe(&entry(state, true), start);
            let over = policy.observe(&entry(ConversationState::Idle, true), start);
            assert!(!over.contains(&Happened::Finished), "{state:?}");
        }
        policy.observe(&entry(ConversationState::Replying, true), start);
        policy.observe(&entry(ConversationState::Replying, false), start);
        assert_eq!(
            policy.observe(&entry(ConversationState::Idle, true), start),
            vec![Happened::Finished],
            "the next turn"
        );
    }

    /// `/compact` sent during a turn goes in as that ends: the conversation rests only after it.
    #[test]
    fn an_end_that_work_follows_at_once_is_finished_after_that_work() {
        let start = Instant::now();
        let mut policy = Policy::default();
        policy.observe(&entry(ConversationState::Replying, false), start);
        assert!(
            policy
                .observe(&entry(ConversationState::Replying, true), start)
                .is_empty()
        );
        assert_eq!(
            policy.observe(&entry(ConversationState::Idle, true), start),
            vec![Happened::Finished]
        );
        policy.observe(&entry(ConversationState::Replying, true), start);
        assert!(
            policy
                .observe(&entry(ConversationState::Idle, true), start)
                .is_empty()
        );
    }

    #[test]
    fn a_dialog_in_the_terminal_needs_you_too() {
        let start = Instant::now();
        let mut policy = Policy::default();
        let mut waiting = entry(ConversationState::Replying, false);
        waiting.need = Some(ChatNeed::Terminal {
            reason: cm_chat_proto::AttentionReason::Dialog,
            is_expired: false,
            prompt: None,
        });
        policy.observe(&waiting, start);
        assert_eq!(policy.due(start + NEEDS_YOU_AFTER).len(), 1);
        assert_eq!(policy.gone(&waiting.chat), vec![Happened::Settled]);
    }

    /// A card that waited too long moves to the terminal: the phone hears of it again, the new
    /// notification taking the card's place, with nothing settled in between.
    #[test]
    fn a_card_that_moved_to_the_terminal_needs_you_again() {
        let start = Instant::now();
        let mut policy = Policy::default();
        let mut asked = entry(ConversationState::NeedsAnswer, false);
        asked.need = Some(ChatNeed::Questions { count: 1 });
        policy.observe(&asked, start);
        assert_eq!(policy.due(start + NEEDS_YOU_AFTER).len(), 1);
        let later = start + Duration::from_secs(1140);
        let mut moved = asked.clone();
        moved.need = Some(ChatNeed::Terminal {
            reason: cm_chat_proto::AttentionReason::Question,
            is_expired: true,
            prompt: None,
        });
        assert!(policy.observe(&moved, later).is_empty());
        assert_eq!(policy.due(later + NEEDS_YOU_AFTER).len(), 1);
        assert!(policy.still_needs(&moved.chat));
    }
}
