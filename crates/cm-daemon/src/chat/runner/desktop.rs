//! A desktop window's `chat.desktopCommand` (stage2.md, 本機協定). Ultracode, fast mode, the
//! output style, stopping a task, reconnecting MCP servers and closing a menu of the CLI's own
//! are the engine's: it checks each, answers once per key and follows what the CLI makes of it.
//! The rest the runner asks the bridge itself, once `claude` said `hello`: the panel's refreshes
//! and the answers to Claude's requests of the app.

use cm_chat::conversation::{CommandOutcome, CommandRefused, Input, ViewerDesktopCommand};
use cm_chat::wire::{BridgeCommand, Decision};
use cm_proto::chat::desktop::{AppRequestDecision, DesktopAction, DesktopRefresh};
use cm_proto::chat::{ChatCommandResult, ViewerRequest};
use serde_json::Map;

use super::Runner;

/// Whether the engine carries `action` out itself, and so knows whose answer it waits for.
fn is_engines(action: &DesktopAction) -> bool {
    matches!(
        action,
        DesktopAction::SetUltracode { .. }
            | DesktopAction::SetFast { .. }
            | DesktopAction::SetOutputStyle { .. }
            | DesktopAction::StopTask { .. }
            | DesktopAction::ReconnectMcp { .. }
            | DesktopAction::CloseMenu
    )
}

impl Runner {
    pub(super) async fn desktop_command(&mut self, given: ViewerDesktopCommand) -> CommandOutcome {
        if is_engines(&given.command.action) {
            return self
                .feed(Input::Desktop(given))
                .await
                .unwrap_or(Err(CommandRefused::Ended));
        }
        let command = &given.command;
        command.validate()?;
        command.check_rights(&given.capabilities)?;
        if command.chat != *self.conversation.chat() {
            return Err(CommandRefused::OtherChat);
        }
        if self.conversation.is_ended() {
            return Err(CommandRefused::Ended);
        }
        if let DesktopAction::SetEngine { engine } = command.action {
            self.set_engine(engine).await;
            return Ok(ChatCommandResult::Done);
        }
        if !self.is_hello {
            return Err(CommandRefused::NotReady);
        }
        let Some(bridge) = service_command(given.command.action) else {
            return Err(CommandRefused::NotOffered);
        };
        self.write_bridge(&bridge);
        Ok(ChatCommandResult::Done)
    }
}

/// The bridge command a control of the service's own is; none for the engine's.
fn service_command(action: DesktopAction) -> Option<BridgeCommand> {
    Some(match action {
        DesktopAction::SetUltracode { .. }
        | DesktopAction::SetFast { .. }
        | DesktopAction::SetOutputStyle { .. }
        | DesktopAction::StopTask { .. }
        | DesktopAction::ReconnectMcp { .. }
        | DesktopAction::SetEngine { .. }
        | DesktopAction::SetTier { .. }
        | DesktopAction::TellNow
        | DesktopAction::CloseMenu => return None,
        DesktopAction::Refresh { what } => match what {
            DesktopRefresh::Usage => BridgeCommand::Usage,
            DesktopRefresh::Context => BridgeCommand::Context,
            DesktopRefresh::Mcp => BridgeCommand::ReadMcp,
            DesktopRefresh::Commands => BridgeCommand::ListCommands,
            DesktopRefresh::Modes => BridgeCommand::ReadModes,
        },
        DesktopAction::AnswerAppRequest {
            request,
            decision,
            answers,
            message,
        } => BridgeCommand::Answer {
            id: request,
            decision: match decision {
                AppRequestDecision::Allow => Decision::Allow,
                AppRequestDecision::Deny => Decision::Deny,
            },
            answers: (answers != Map::new()).then_some(answers),
            message,
            suggestion: None,
            label: None,
        },
    })
}
