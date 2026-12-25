//! When the computer must not idle-sleep for phone remote control (decision 4B): while phone
//! remote control is on, someone is signed in and a phone is paired, and either
//!
//! - a turn is running in some conversation, counting a turn stopped on a permission, question
//!   or plan card for at most 30 minutes, or 協作 works (a member, a lead's turn, or a lead's
//!   job for the first 12 hours of it), and for 60 seconds after the last of these ended (so the
//!   next queued turn does not let go and take hold again), or
//! - a phone is connected and sent a request within the last 5 minutes.
//!
//! "A turn is running" comes from the chat service as a [`Turns`] watch ([`ChatTurns`]).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use cm_chat_proto::{ChatRef, ConversationState};
use tokio::sync::{broadcast, watch};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::api::{ChatChange, Chats};

pub(crate) const CARD_LIMIT: Duration = Duration::from_secs(30 * 60);
pub(crate) const LINGER: Duration = Duration::from_secs(60);
pub(crate) const PHONE_ACTIVITY: Duration = Duration::from_secs(5 * 60);
/// While 協作 works, it is looked at again this often: not every end of its work is announced.
pub(crate) const CREW_RECHECK: Duration = Duration::from_secs(60);

/// What the chat service reports of every conversation's turn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Turns {
    /// Turns replying now.
    pub(crate) replying: usize,
    /// Among turns stopped on a card, when the most recent stopped there.
    pub(crate) waiting_since: Option<Instant>,
}

/// The chat service's view of turns.
pub(crate) trait TurnSource: Send + Sync {
    fn turns(&self) -> watch::Receiver<Turns>;
}

/// Every live conversation's turn, from the entries the chat service broadcasts.
#[derive(Default)]
pub(crate) struct TurnCount {
    /// Each conversation's state, and since when it stopped on a card.
    chats: HashMap<ChatRef, (ConversationState, Option<Instant>)>,
}

impl TurnCount {
    pub(crate) fn apply(&mut self, change: &ChatChange, now: Instant) -> Turns {
        match change {
            ChatChange::Listed(entry) => {
                // What `/clear` went on from runs no turn any more.
                for session in &entry.previous {
                    self.chats.remove(&ChatRef {
                        instance: entry.chat.instance,
                        session: session.clone(),
                    });
                }
                let on_card = matches!(
                    entry.state,
                    ConversationState::NeedsApproval
                        | ConversationState::NeedsAnswer
                        | ConversationState::NeedsPlanReview
                );
                let since = match self.chats.get(&entry.chat) {
                    Some((_, Some(since))) if on_card => Some(*since),
                    _ if on_card => Some(now),
                    _ => None,
                };
                self.chats.insert(entry.chat.clone(), (entry.state, since));
            }
            ChatChange::Gone(chat) => {
                self.chats.remove(chat);
            }
        }
        self.turns()
    }

    fn turns(&self) -> Turns {
        Turns {
            replying: self
                .chats
                .values()
                .filter(|(state, _)| *state == ConversationState::Replying)
                .count(),
            waiting_since: self.chats.values().filter_map(|(_, since)| *since).max(),
        }
    }
}

/// Turns as the chat service reports them, followed for as long as the daemon runs.
pub(crate) struct ChatTurns(watch::Sender<Turns>);

impl ChatTurns {
    pub(crate) fn follow(chats: &Arc<dyn Chats>, shutdown: CancellationToken) -> Self {
        let sender = watch::Sender::new(Turns::default());
        let mut changes = chats.subscribe();
        let turns = sender.clone();
        tokio::spawn(async move {
            let mut count = TurnCount::default();
            loop {
                let change = tokio::select! {
                    () = shutdown.cancelled() => return,
                    change = changes.recv() => change,
                };
                match change {
                    Ok(change) => {
                        let now = count.apply(&change, Instant::now());
                        turns.send_if_modified(|turns| {
                            let is_changed = *turns != now;
                            *turns = now;
                            is_changed
                        });
                    }
                    Err(broadcast::error::RecvError::Lagged(skipped)) => {
                        tracing::warn!(skipped, "missed turns of the chat service");
                    }
                    Err(broadcast::error::RecvError::Closed) => return,
                }
            }
        });
        Self(sender)
    }
}

impl TurnSource for ChatTurns {
    fn turns(&self) -> watch::Receiver<Turns> {
        self.0.subscribe()
    }
}

pub(crate) struct Inputs {
    /// On, signed in and with a paired phone.
    pub(crate) is_eligible: bool,
    pub(crate) turns: Turns,
    pub(crate) is_crew_working: bool,
    /// The latest request from a phone that is connected now.
    pub(crate) last_request: Option<Instant>,
}

#[derive(Default)]
pub(crate) struct AwakeRule {
    was_working: bool,
    linger_until: Option<Instant>,
}

pub(crate) struct Decision {
    pub(crate) hold: bool,
    /// When to decide again even if nothing changes.
    pub(crate) next: Option<Instant>,
}

impl AwakeRule {
    pub(crate) fn decide(&mut self, inputs: &Inputs, now: Instant) -> Decision {
        if !inputs.is_eligible {
            self.was_working = false;
            self.linger_until = None;
            return Decision {
                hold: false,
                next: None,
            };
        }
        let card_until = inputs
            .turns
            .waiting_since
            .and_then(|since| since.checked_add(CARD_LIMIT))
            .filter(|until| *until > now);
        let is_working =
            inputs.turns.replying > 0 || inputs.is_crew_working || card_until.is_some();
        if is_working {
            self.linger_until = None;
        } else if self.was_working {
            self.linger_until = now.checked_add(LINGER);
        }
        self.was_working = is_working;
        let linger = self.linger_until.filter(|until| *until > now);
        let phone_until = inputs
            .last_request
            .and_then(|at| at.checked_add(PHONE_ACTIVITY))
            .filter(|until| *until > now);
        let recheck = now
            .checked_add(CREW_RECHECK)
            .filter(|_| inputs.is_crew_working);
        let next = [
            card_until.filter(|_| inputs.turns.replying == 0),
            linger,
            phone_until,
            recheck,
        ]
        .into_iter()
        .flatten()
        .min();
        Decision {
            hold: is_working || linger.is_some() || phone_until.is_some(),
            next,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs(turns: Turns, last_request: Option<Instant>) -> Inputs {
        Inputs {
            is_eligible: true,
            turns,
            is_crew_working: false,
            last_request,
        }
    }

    const REPLYING: Turns = Turns {
        replying: 1,
        waiting_since: None,
    };
    const IDLE: Turns = Turns {
        replying: 0,
        waiting_since: None,
    };

    #[test]
    fn a_running_turn_holds_and_lets_go_a_minute_after_it_ends() {
        let start = Instant::now();
        let mut rule = AwakeRule::default();
        assert!(rule.decide(&inputs(REPLYING, None), start).hold);
        let ended = start + Duration::from_secs(10);
        let decision = rule.decide(&inputs(IDLE, None), ended);
        assert!(decision.hold);
        assert_eq!(decision.next, Some(ended + LINGER));
        assert!(
            rule.decide(&inputs(IDLE, None), ended + LINGER - Duration::from_secs(1))
                .hold
        );
        assert!(!rule.decide(&inputs(IDLE, None), ended + LINGER).hold);
    }

    #[test]
    fn the_next_turn_within_the_minute_keeps_holding() {
        let start = Instant::now();
        let mut rule = AwakeRule::default();
        rule.decide(&inputs(REPLYING, None), start);
        rule.decide(&inputs(IDLE, None), start + Duration::from_secs(1));
        let decision = rule.decide(&inputs(REPLYING, None), start + Duration::from_secs(30));
        assert!(decision.hold);
        assert_eq!(decision.next, None);
    }

    #[test]
    fn a_turn_on_a_card_counts_for_thirty_minutes() {
        let start = Instant::now();
        let mut rule = AwakeRule::default();
        let waiting = Turns {
            replying: 0,
            waiting_since: Some(start),
        };
        let decision = rule.decide(&inputs(waiting, None), start + Duration::from_secs(60));
        assert!(decision.hold);
        assert_eq!(decision.next, Some(start + CARD_LIMIT));
        let expired = start + CARD_LIMIT;
        let decision = rule.decide(&inputs(waiting, None), expired);
        assert!(decision.hold, "the minute's grace follows");
        assert!(!rule.decide(&inputs(waiting, None), expired + LINGER).hold);
    }

    #[test]
    fn a_phone_that_asked_within_five_minutes_holds() {
        let start = Instant::now();
        let mut rule = AwakeRule::default();
        let decision = rule.decide(&inputs(IDLE, Some(start)), start + Duration::from_secs(1));
        assert!(decision.hold);
        assert_eq!(decision.next, Some(start + PHONE_ACTIVITY));
        assert!(
            !rule
                .decide(&inputs(IDLE, Some(start)), start + PHONE_ACTIVITY)
                .hold
        );
    }

    #[test]
    fn counts_the_chat_services_turns_and_cards() {
        use cm_chat_proto::{ChatListEntry, InstanceId, Timestamp};

        let entry = |session: &str, state| {
            ChatChange::Listed(Box::new(ChatListEntry {
                chat: ChatRef {
                    instance: InstanceId::from(uuid::Uuid::nil()),
                    session: session.to_owned(),
                },
                provider: cm_chat_proto::Provider::Claude,
                title: String::new(),
                project: String::new(),
                worktree: None,
                updated_at: Timestamp::UNIX_EPOCH,
                state,
                need: None,
                is_unseen: false,
                is_linux_only: false,
                parent: None,
                is_headless: false,
                previous: Vec::new(),
            }))
        };
        let start = Instant::now();
        let mut count = TurnCount::default();
        let turns = count.apply(&entry("a", ConversationState::Replying), start);
        assert_eq!(turns, REPLYING);
        let later = start + Duration::from_secs(5);
        let turns = count.apply(&entry("b", ConversationState::NeedsApproval), later);
        assert_eq!(turns.replying, 1);
        assert_eq!(turns.waiting_since, Some(later));
        let turns = count.apply(
            &entry("b", ConversationState::NeedsApproval),
            later + Duration::from_secs(60),
        );
        assert_eq!(turns.waiting_since, Some(later), "still the first moment");
        let turns = count.apply(&entry("a", ConversationState::Idle), later);
        assert_eq!(turns.replying, 0);
        let gone = ChatChange::Gone(ChatRef {
            instance: InstanceId::from(uuid::Uuid::nil()),
            session: "b".to_owned(),
        });
        assert_eq!(count.apply(&gone, later), IDLE);
    }

    #[test]
    fn it_stays_awake_while_the_crew_works() {
        let start = Instant::now();
        let mut rule = AwakeRule::default();
        let working = Inputs {
            is_crew_working: true,
            ..inputs(IDLE, None)
        };
        let decision = rule.decide(&working, start);
        assert!(decision.hold);
        assert_eq!(decision.next, Some(start + CREW_RECHECK));
        let ended = start + CREW_RECHECK;
        assert!(rule.decide(&inputs(IDLE, None), ended).hold, "it lingers");
        assert!(!rule.decide(&inputs(IDLE, None), ended + LINGER).hold);
    }

    #[test]
    fn nothing_holds_when_off_or_signed_out() {
        let start = Instant::now();
        let mut rule = AwakeRule::default();
        let off = Inputs {
            is_eligible: false,
            turns: REPLYING,
            is_crew_working: true,
            last_request: Some(start),
        };
        assert!(!rule.decide(&off, start).hold);
        assert!(
            !rule.decide(&inputs(IDLE, None), start).hold,
            "no linger after off"
        );
    }
}
