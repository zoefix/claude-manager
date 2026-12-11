//! No plugin call gives the models' names. `/model` shows them, so a new session opens it in the
//! terminal once, while nothing else goes on, has its rows read off the screen and closes it, as a
//! person would (`modelDialog.ts`). Messages wait until it is closed. What it opened is closed also
//! when its rows could not be read: Enter there would save a model as the account's default. The
//! crew's conversations never open it (`Config::reads_models`).

use super::menu::Holder;
use super::timers::Purpose;
use super::typing::pasted;
use super::{Conversation, Request};

const STARTUP_MS: u64 = 800;
const TYPE_MS: u64 = 100;
const OPEN_WAIT_MS: u64 = 10_000;
const CLOSE_WAIT_MS: u64 = 5000;
pub(super) const ESCAPE: &str = "\u{1b}";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum ModelRead {
    #[default]
    None,
    /// The session settles before anything is typed.
    Starting,
    /// `/model` is typed; Enter follows.
    Typed,
    /// Waiting for the dialog to be drawn.
    Opening,
    /// Esc was pressed; the command's end closes the reading.
    Closing,
    Done,
}

impl ModelRead {
    pub(super) fn is_reading(self) -> bool {
        !matches!(self, ModelRead::None | ModelRead::Done)
    }

    pub(super) fn finish(&mut self) {
        *self = ModelRead::Done;
    }
}

impl Conversation {
    /// Reads `/model` once for a new session.
    pub(super) fn begin_model_read(&mut self) {
        if self.model_read != ModelRead::None {
            return;
        }
        if self.is_resumed || !self.reads_models {
            self.model_read = ModelRead::Done;
            return;
        }
        self.model_read = ModelRead::Starting;
        self.start_timer(Purpose::ModelRead, STARTUP_MS);
    }

    fn is_idle_for_reading(&self) -> bool {
        self.is_active() && !self.turn.is_running && self.items.is_empty()
    }

    /// Nothing but what `/model` opened may hold the terminal's keys: no turn Esc would stop,
    /// nothing the CLI asks that Esc would answer.
    fn is_read_alone(&self) -> bool {
        self.is_active() && !self.turn.is_running && self.holder() == Holder::ModelRead
    }

    pub(super) fn model_read_step(&mut self) {
        match self.model_read {
            ModelRead::Starting if self.is_idle_for_reading() => {
                self.request(Request::Type(pasted("/model")));
                self.model_read = ModelRead::Typed;
                self.start_timer(Purpose::ModelRead, TYPE_MS);
            }
            ModelRead::Typed => {
                self.request(Request::Type("\r".to_owned()));
                self.model_read = ModelRead::Opening;
                self.start_timer(Purpose::ModelRead, OPEN_WAIT_MS);
            }
            // Not read, as a CLI may draw the dialog otherwise: it is closed all the same.
            ModelRead::Opening if self.is_read_alone() => self.close_model_dialog(),
            ModelRead::Closing => {
                // The footer under the box has not come back: the dialog still holds the keys.
                let is_left_open = self.controls.observed_mode.is_none() && self.is_read_alone();
                if is_left_open && self.menu.is_none() {
                    self.note_menu(None);
                }
                self.end_model_read();
            }
            ModelRead::Starting | ModelRead::Opening => self.end_model_read(),
            ModelRead::None | ModelRead::Done => {}
        }
    }

    /// The dialog is drawn: its rows are the session's models, and Esc closes it.
    pub(super) fn on_model_dialog(&mut self, choices: Vec<cm_chat_proto::ModelChoice>) {
        if self.model_read != ModelRead::Opening {
            return;
        }
        self.controls.model_choices = choices;
        self.close_model_dialog();
    }

    fn close_model_dialog(&mut self) {
        self.request(Request::Type(ESCAPE.to_owned()));
        self.model_read = ModelRead::Closing;
        self.start_timer(Purpose::ModelRead, CLOSE_WAIT_MS);
    }

    /// Closing the dialog reports a command's end, which the person did not do.
    pub(super) fn ends_model_read(&mut self) -> bool {
        if !self.model_read.is_reading() {
            return false;
        }
        self.end_model_read();
        true
    }

    fn end_model_read(&mut self) {
        self.timers.cancel(Purpose::ModelRead);
        self.model_read = ModelRead::Done;
        self.after_model_read();
    }
}
