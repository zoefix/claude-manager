//! The terminal's requests (`chatTerminal.*`): the dispatcher numbers each terminal's stream and
//! holds the session to its terminals; the computer does the rest.

use super::{Computer, Dispatcher};
use crate::api::capability::{PhoneCapabilities, PhoneCapability};
use crate::api::computer::PhoneFeature;
use crate::api::conversation::Done;
use crate::api::error::{ApiError, Missing};
use crate::api::method::{ApiRequest, ApiResponse};

impl Dispatcher {
    pub(super) fn terminal<C: Computer>(
        &mut self,
        computer: &mut C,
        request: ApiRequest,
    ) -> Result<ApiResponse, ApiError> {
        Ok(match request {
            ApiRequest::OpenChatTerminal(request) => {
                self.streams.check_terminal(&request.chat)?;
                let chat = request.chat.clone();
                let opening = computer.open_terminal(request)?;
                let terminal = opening.terminal.clone();
                match self.streams.open_terminal(chat, opening) {
                    Ok(opened) => ApiResponse::OpenChatTerminal(opened),
                    Err(error) => {
                        computer.close_terminal(&terminal);
                        return Err(error);
                    }
                }
            }
            ApiRequest::CloseChatTerminal(request) => {
                if self.streams.close_terminal(&request.terminal).is_some() {
                    computer.close_terminal(&request.terminal);
                }
                ApiResponse::CloseChatTerminal(Done {})
            }
            ApiRequest::ResyncChatTerminal(request) => {
                let watching = self.streams.resync_terminal(&request.terminal)?;
                computer.resync_terminal(&request.terminal)?;
                ApiResponse::ResyncChatTerminal(watching)
            }
            ApiRequest::PressTerminalKeys(request) => {
                self.require_open_terminal(&request.terminal)?;
                computer.press_terminal_keys(request)?;
                ApiResponse::PressTerminalKeys(Done {})
            }
            ApiRequest::SendToTerminal(request) => {
                self.require_open_terminal(&request.terminal)?;
                computer.send_to_terminal(request)?;
                ApiResponse::SendToTerminal(Done {})
            }
            ApiRequest::SizeChatTerminal(request) => {
                self.require_open_terminal(&request.terminal)?;
                computer.size_terminal(request)?;
                ApiResponse::SizeChatTerminal(Done {})
            }
            // As closing, it holds for one already gone.
            ApiRequest::ReleaseChatTerminal(request) => {
                if self.streams.is_terminal_open(&request.terminal) {
                    computer.release_terminal(&request.terminal);
                }
                ApiResponse::ReleaseChatTerminal(Done {})
            }
            _ => return Err(ApiError::Internal),
        })
    }

    fn require_open_terminal(&self, terminal: &str) -> Result<(), ApiError> {
        if self.streams.is_terminal_open(terminal) {
            Ok(())
        } else {
            Err(ApiError::NotFound {
                what: Missing::Terminal,
            })
        }
    }

    /// The switches as this session is told them: the terminal's only to a phone given it, so
    /// that every other reads what it read before.
    pub(super) fn told(&self, capabilities: &PhoneCapabilities) -> PhoneCapabilities {
        if self.granted.has_feature(PhoneFeature::ChatTerminal) {
            capabilities.clone()
        } else {
            capabilities.clone().without(PhoneCapability::ChatTerminal)
        }
    }
}
