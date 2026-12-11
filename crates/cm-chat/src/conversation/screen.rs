//! What the conversation waits to read off the terminal's screen now, so that the screen's
//! watcher runs only those parsers (`stage2.md`, 誰餵它). Asked after every input: it changes
//! only with what the conversation waits for.

use super::interest::{Interest, ScreenFact};
use super::model_read::ModelRead;
use super::{Conversation, Phase};

impl Conversation {
    /// The screen's facts this conversation waits for:
    /// - `Mode` while `claude` runs: the footer says the mode a switch starts from.
    /// - `Dialog` while a switch of the model, the effort or fast mode watches for the CLI's
    ///   confirmation, while one waits for the person, or until one seen has closed.
    /// - `ModelDialog` while `/model` is opened to be read.
    /// - `ImageMarkers` while a picture's path pasted into the box is waited for.
    /// - `Fast` while fast mode is switched.
    /// - `Ultracode` while the session is active: a reply that names no outcome is taken up from
    ///   words drawn just before it, as when the person typed `/effort ultracode` in the terminal.
    /// - `Menu` while a menu of the CLI's own holds the keys: what it shows goes with the need.
    pub fn screen_interest(&self) -> Interest {
        if let Some(successor) = &self.successor {
            return successor.screen_interest();
        }
        if !matches!(self.phase, Phase::Waiting | Phase::Active) {
            return Interest::NONE;
        }
        let controls = &self.controls;
        let wants = [
            (ScreenFact::Mode, true),
            (
                ScreenFact::Dialog,
                controls.model_switch.is_some()
                    || controls.effort_switch.is_some()
                    || self.switches.fast.is_some()
                    || self.is_dialog_waiting
                    || controls.dialog.is_some(),
            ),
            (
                ScreenFact::ModelDialog,
                matches!(self.model_read, ModelRead::Typed | ModelRead::Opening),
            ),
            (ScreenFact::ImageMarkers, self.delivery.is_attaching()),
            (ScreenFact::Fast, self.switches.fast.is_some()),
            (ScreenFact::Ultracode, self.is_active()),
            (ScreenFact::Menu, self.menu.is_some()),
        ];
        wants
            .into_iter()
            .filter(|(_, is_wanted)| *is_wanted)
            .map(|(fact, _)| fact)
            .collect()
    }
}
