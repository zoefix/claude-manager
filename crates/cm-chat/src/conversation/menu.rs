//! A menu or screen of the CLI's own that the chat cannot show (`/mcp`, `/config`, a `/model`
//! picker typed in the terminal) holds the terminal's keys. The plugin only says that a dialog
//! turned a fill away, never which: what else could hold the keys is the conversation's to know,
//! and when nothing it knows does, it is such a menu, which Esc closes without choosing anything.
//! Once the menu closes the message it turned away goes again; the fill itself refuses while
//! anything still holds the keys, so nothing is ever typed into a dialog. The `/model` a new
//! session opened to read it is such a menu too when Esc left the footer hidden (`model_read`).

use cm_chat_proto::{CannotSend, ChatCommandResult, TerminalPrompt, Timestamp};

use super::Conversation;
use super::effects::{CommandOutcome, CommandRefused, Request};
use super::model_read::ESCAPE;
use super::timers::Purpose;

/// How long after Esc the message the menu turned away goes again: the CLI redraws its box.
const CLOSE_WAIT_MS: u64 = 600;

/// What holds the terminal's keys when the plugin turns a fill away for a dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Holder {
    /// A card waits, or the plugin said the CLI asks something in the terminal.
    Card,
    /// The CLI's own confirmation, shown, or watched for by a switch.
    Confirmation,
    /// The `/model` this conversation opened to read it.
    ModelRead,
    /// A dialog during a turn is a tool's permission prompt: Esc would deny it.
    Turn,
    /// None of these: a menu of the CLI's own.
    Menu,
}

/// A menu known to hold the terminal's keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Menu {
    since: Timestamp,
    /// The queue's entry it turned away, which goes again once it closes.
    turned_away: Option<String>,
    /// What it shows, once read off the screen.
    prompt: Option<TerminalPrompt>,
}

impl Menu {
    pub(super) fn prompt(&self) -> Option<&TerminalPrompt> {
        self.prompt.as_ref()
    }
}

impl Conversation {
    pub(super) fn holder(&self) -> Holder {
        let controls = &self.controls;
        if self.card_need().is_some() || self.attention.is_some() {
            Holder::Card
        } else if self.is_dialog_waiting
            || controls.dialog.is_some()
            || controls.model_switch.is_some()
            || controls.effort_switch.is_some()
            || self.switches.fast.is_some()
        {
            Holder::Confirmation
        } else if self.model_read.is_reading() {
            Holder::ModelRead
        } else if self.turn.is_running {
            Holder::Turn
        } else {
            Holder::Menu
        }
    }

    /// Since when a menu of the CLI's own has held the terminal's keys, as far as the chat knows.
    pub fn menu_since(&self) -> Option<Timestamp> {
        match &self.successor {
            Some(successor) => successor.menu_since(),
            None => self.menu.as_ref().map(|menu| menu.since),
        }
    }

    /// A menu holds the keys, from the first time it turned a fill away or was left open.
    pub(super) fn note_menu(&mut self, turned_away: Option<String>) {
        let (since, prompt) = self
            .menu
            .take()
            .map_or((self.now, None), |menu| (menu.since, menu.prompt));
        self.menu = Some(Menu {
            since,
            turned_away,
            prompt,
        });
    }

    /// The screen shows what the menu that holds the keys is, or no longer shows one.
    pub(super) fn on_menu_drawn(&mut self, prompt: Option<TerminalPrompt>) {
        if let Some(menu) = &mut self.menu {
            menu.prompt = prompt;
        }
    }

    /// The box took a fill, or a turn started: no menu holds the keys.
    pub(super) fn menu_gone(&mut self) {
        self.menu = None;
    }

    /// The CLI that had a menu open is gone or went on as something else.
    pub(super) fn forget_menu(&mut self) {
        self.menu = None;
        self.menu_resend = None;
        self.timers.cancel(Purpose::MenuClose);
    }

    /// The footer under the prompt box came back, which a menu takes the place of.
    pub(super) fn footer_back(&mut self) {
        if let Some(Menu {
            turned_away: Some(entry),
            ..
        }) = self.menu.take()
        {
            self.resend(&entry);
        }
    }

    /// `closeMenu`: Esc closes a menu of the CLI's own. Anything else that holds the keys is
    /// the person's to answer in the terminal: Esc there would deny or cancel it.
    pub(super) fn close_menu(&mut self) -> CommandOutcome {
        if self.holder() != Holder::Menu {
            return Err(CommandRefused::Busy(CannotSend::InTerminal));
        }
        let Some(menu) = self.menu.take() else {
            return Err(CommandRefused::NoMenu);
        };
        self.request(Request::Type(ESCAPE.to_owned()));
        self.menu_resend = menu.turned_away;
        self.start_timer(Purpose::MenuClose, CLOSE_WAIT_MS);
        Ok(ChatCommandResult::Done)
    }

    pub(super) fn menu_closed(&mut self) {
        if let Some(entry) = self.menu_resend.take() {
            self.resend(&entry);
        }
    }

    /// The message a menu turned away goes again, while it is still the failed head.
    fn resend(&mut self, entry: &str) {
        if self.is_busy() || self.queue.failed_head() != Some(entry) {
            return;
        }
        self.queue.retry_head();
        self.pump();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conversation::controls::{Answering, Watch};
    use crate::conversation::model_read::ModelRead;
    use crate::conversation::{Attention, Config, TerminalDialog};
    use cm_chat_proto::{ChatRef, PermissionModeId};

    fn conversation() -> Conversation {
        let config = Config {
            chat: ChatRef {
                instance: "11111111-2222-4333-8444-555555555555"
                    .parse()
                    .expect("an instance"),
                session: "33333333-2222-4333-8444-555555555555".to_owned(),
            },
            epoch: "e".to_owned(),
            cwd: "/w".to_owned(),
            title: String::new(),
            mode: PermissionModeId::Default,
            model: None,
            effort: None,
            is_resumed: true,
            reads_models: true,
            is_fork: false,
            request_prefix: String::new(),
            person: Default::default(),
        };
        Conversation::new(Timestamp::UNIX_EPOCH, config).0
    }

    fn answering() -> Answering {
        Answering {
            value: "low".to_owned(),
            request_id: "m-1".to_owned(),
            watch: Watch {
                is_armed: true,
                done: None,
            },
        }
    }

    /// Makes something hold the terminal's keys.
    type Hold = fn(&mut Conversation);

    #[test]
    fn tells_what_holds_the_terminals_keys_from_what_the_conversation_knows() {
        let holders: [(Hold, Holder); 8] = [
            (|_| {}, Holder::Menu),
            (
                |held| {
                    held.attention = Some(Attention {
                        reason: crate::wire::AttentionReason::Question,
                        message: String::new(),
                        is_expired: true,
                    });
                    held.turn.is_running = true;
                },
                Holder::Card,
            ),
            (|held| held.is_dialog_waiting = true, Holder::Confirmation),
            (
                |held| {
                    held.controls.dialog = Some(TerminalDialog {
                        title: "Switch model?".to_owned(),
                        options: Vec::new(),
                    });
                },
                Holder::Confirmation,
            ),
            (
                |held| held.controls.model_switch = Some(answering()),
                Holder::Confirmation,
            ),
            (
                |held| held.controls.effort_switch = Some(answering()),
                Holder::Confirmation,
            ),
            (
                |held| held.model_read = ModelRead::Opening,
                Holder::ModelRead,
            ),
            (|held| held.turn.is_running = true, Holder::Turn),
        ];
        for (index, (hold, expected)) in holders.into_iter().enumerate() {
            let mut held = conversation();
            hold(&mut held);
            assert_eq!(held.holder(), expected, "case {index}");
        }
    }
}
