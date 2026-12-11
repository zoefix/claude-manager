//! A menu of Claude Code's own that the chat cannot show (such as `/mcp`'s) holding a goal's
//! terminal: no message, the person's or the tasks' news, goes in until it closes. Once it has
//! held the terminal for `Timing::menu` the goal says since when (`menuSince`), and stops once it
//! closes. The goal stays on its lead meanwhile: another account would not help, and would lose
//! the person's place. The person closes it from the app (`closeMenu`) or in the terminal.

use std::time::Duration;

use cm_proto::chat::{AttentionReason, ChatNeed};
use jiff::Timestamp;
use tokio::time::Instant;

use super::{Leads, Slot, lock};
use crate::crew::lead_port::LeadUpdate;

/// Since when a menu has held the terminal, as the runner's status first said.
#[derive(Debug, Default)]
pub(super) struct MenuWatch {
    since: Option<(Instant, Timestamp)>,
}

impl MenuWatch {
    /// Notes the conversation's need; true once a menu that held the terminal no longer does.
    fn noted(&mut self, need: Option<&ChatNeed>) -> bool {
        let is_menu = matches!(
            need,
            Some(ChatNeed::Terminal {
                reason: AttentionReason::Menu,
                ..
            })
        );
        match (is_menu, self.since) {
            (true, None) => {
                self.since = Some((Instant::now(), Timestamp::now()));
                false
            }
            (false, Some(_)) => {
                self.since = None;
                true
            }
            _ => false,
        }
    }

    /// Since when the menu has held the terminal, once it has for `wait`.
    fn due(&self, wait: Duration) -> Option<Timestamp> {
        let (began, since) = self.since?;
        (began.elapsed() >= wait).then_some(since)
    }
}

impl Leads {
    /// From the conversation's need: once the menu closed, the goal no longer says it holds it.
    pub(super) async fn follow_menu(
        &self,
        slot: &Slot,
        watch: &mut MenuWatch,
        need: Option<&ChatNeed>,
    ) {
        if !watch.noted(need) || !std::mem::take(&mut *lock(&slot.is_menu_told)) {
            return;
        }
        tracing::info!(goal = slot.goal, "a menu no longer holds a goal's terminal");
        self.tell_menu(slot, None).await;
    }

    /// Once a menu has held the terminal long enough, the goal says since when.
    pub(super) async fn look_at_menu(&self, slot: &Slot, watch: &MenuWatch) {
        let Some(since) = watch.due(self.timing().menu) else {
            return;
        };
        if std::mem::replace(&mut *lock(&slot.is_menu_told), true) {
            return;
        }
        tracing::info!(
            goal = slot.goal,
            "a menu of Claude Code's own has held a goal's terminal for a while"
        );
        self.tell_menu(slot, Some(since)).await;
    }

    async fn tell_menu(&self, slot: &Slot, since: Option<Timestamp>) {
        let update = LeadUpdate {
            menu_since: Some(since),
            ..LeadUpdate::default()
        };
        self.update(&slot.goal, update).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu() -> ChatNeed {
        ChatNeed::Terminal {
            reason: AttentionReason::Menu,
            is_expired: false,
            prompt: None,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_menu_is_due_once_it_held_the_terminal_long_enough_and_gone_once_it_closed() {
        let mut watch = MenuWatch::default();
        assert!(!watch.noted(None));
        assert!(!watch.noted(Some(&menu())));
        let since = watch.due(Duration::ZERO);
        assert!(since.is_some());
        assert_eq!(watch.due(Duration::from_secs(90)), None);
        tokio::time::advance(Duration::from_secs(60)).await;
        assert!(!watch.noted(Some(&menu())), "the same menu");
        tokio::time::advance(Duration::from_secs(30)).await;
        assert_eq!(watch.due(Duration::from_secs(90)), since);
        let question = ChatNeed::Terminal {
            reason: AttentionReason::Question,
            is_expired: false,
            prompt: None,
        };
        assert!(watch.noted(Some(&question)), "a question is no menu");
        assert_eq!(watch.due(Duration::ZERO), None);
        assert!(!watch.noted(None));
    }
}
