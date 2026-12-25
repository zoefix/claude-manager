//! A phone's `chat.command`, as its session's ordered work carries it out: checked against the
//! conversation as it stands and the phone's switches as they are, then handed to the chat
//! service with what the check saw, which the service holds it to in the same step as it carries
//! it out. Should the mode have moved in between, the command is checked again as things stand
//! now, a few times at most; a card that changed is never answered.

use std::sync::Arc;

use cm_chat_proto::{Capability, ChatAction, ChatCommand, ChatCommandResult};
use cm_remote::api::{ApiError, BusyReason, PhoneCommand};

use super::chats::{CARD_CHANGED, Chats, MODE_CHANGED, PhoneViewer};
use super::deferred::{defuse_command, starting};
use super::errors::{to_phone, to_phone_of};
use super::gate;
use super::given::is_to_terminal;
use super::notes::Notes;
use super::session::{Allowed, Given, allowed_now, given_now, viewer_of};
use super::shown;
use crate::remote::secrets::PhoneId;

/// Checks a command may go through before the conversation is taken to be moving under it.
const MAX_CHECKS: usize = 3;

pub(super) struct Commander {
    pub(super) chats: Arc<dyn Chats>,
    pub(super) notes: Arc<Notes>,
    pub(super) allowed: Allowed,
    pub(super) given: Given,
    pub(super) phone: PhoneId,
    pub(super) name: String,
}

impl Commander {
    pub(super) async fn carry_out(
        &self,
        command: PhoneCommand,
    ) -> Result<ChatCommandResult, ApiError> {
        let PhoneCommand { command, seen } = command;
        for _ in 0..MAX_CHECKS {
            let capabilities = allowed_now(&self.allowed);
            let given = given_now(&self.given);
            gate::check_given(&given, &command.action)?;
            let viewer = viewer_of(self.phone, &self.name, &capabilities, &given);
            let state = self.chats.current(&command.chat).await;
            // Not live here, nothing would be carried out: the phone hears why (open in a tab
            // of the app, ended, unknown), not which switch a conversation in any mode needs.
            if state.is_none() {
                return Err(to_phone(&self.chats.not_live(&command.chat).await));
            }
            let notified = match &command.action {
                ChatAction::Answer { card, .. } => {
                    if let Some(waiting) = state.as_ref().and_then(|state| state.waiting(card)) {
                        gate::check_card(&given, &waiting.card.ask)?;
                    }
                    self.notes.notified(self.phone, &command.chat, card)
                }
                _ => None,
            };
            let is_stop = matches!(command.action, ChatAction::Stop);
            if !is_stop && !self.chats.are_crews_known() {
                return Err(starting());
            }
            if self.chats.is_crews(&command.chat) {
                gate::check_crews(&capabilities, &command.action)?;
            } else if let Some(state) = &state {
                // Of 協作 every phone says that its members may be Codex.
                gate::check_words(&given, state.provider, &command.action)?;
            }
            gate::check_command(
                &capabilities,
                state.as_ref(),
                notified.as_ref(),
                seen,
                &command,
            )?;
            let checked = gate::checked_as(state.as_ref(), &command);
            let done = self
                .chats
                .command(
                    &rights_for(&viewer, &command),
                    defuse_command(command.clone()),
                    checked,
                )
                .await;
            match done {
                Ok(result) => {
                    return Ok(shown::command_result(result, shown::Sight::of(&viewer)));
                }
                Err(error) if error.param("reason") == Some(MODE_CHANGED) => {}
                Err(error) if error.param("reason") == Some(CARD_CHANGED) => {
                    return Err(ApiError::Invalid {
                        field: "seen".to_owned(),
                    });
                }
                Err(error) => return Err(to_phone_of(&error, command.chat.instance)),
            }
        }
        Err(ApiError::Busy {
            reason: BusyReason::Unknown,
        })
    }
}

/// The viewer the service carries `command` out for. The chat contract lets only a terminal's
/// own viewer move a card to the terminal; a phone given the terminal, whose switches the checks
/// above held to all five, may too, for this command alone and as long as it names no viewer.
/// What comes back is still shown as `viewer` may see it.
fn rights_for(viewer: &PhoneViewer, command: &ChatCommand) -> PhoneViewer {
    let mut rights = viewer.clone();
    if is_to_terminal(&command.action) && command.viewer.is_none() {
        rights.capabilities.push(Capability::Terminal);
    }
    rights
}
