//! The desktop's commands that the engine carries out (`stage2.md`, 本機協定): Ultracode, fast
//! mode, the output style, stopping a background task, reconnecting an MCP server and closing a
//! menu of the CLI's own. Each is checked and answered once per key like a `chat.command`; what
//! the CLI then makes of it shows in the desktop's state, and its outcome is kept with the
//! command's key.

use cm_chat_proto::ViewerRequest;
use cm_chat_proto::desktop::DesktopAction;

use super::effects::{CommandOutcome, CommandRefused};
use super::input::ViewerDesktopCommand;
use super::keys::Kept;
use super::mcp_reconnect::McpReconnecting;
use super::modes::{FastSwitch, StyleSwitch};
use super::task_stop::TaskStopping;
use super::ultracode::{UltracodeFollow, UltracodeSwitch};
use super::{Conversation, UltracodeOutcome};
use cm_chat_proto::Timestamp;

/// Outcomes kept, the newest: as many as `chat.desktop` holds.
const KEPT_OUTCOMES: usize = cm_chat_proto::limits::DESKTOP_OUTCOMES;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesktopSwitch {
    Ultracode,
    Fast,
    OutputStyle,
    StopTask,
    McpReconnect,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SwitchResult {
    Done,
    /// The CLI did not answer in time; it may still act on it once idle.
    Unconfirmed,
    /// `reason`: the CLI's own sentence, when it gave one.
    Failed {
        reason: Option<String>,
    },
}

/// What became of one desktop command the engine carried out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopOutcome {
    /// The command's key.
    pub key: String,
    pub switch: DesktopSwitch,
    pub result: SwitchResult,
}

/// The desktop commands on their way.
#[derive(Debug, Default)]
pub(super) struct DesktopSwitches {
    pub(super) ultracode: Option<UltracodeSwitch>,
    pub(super) follow: Option<UltracodeFollow>,
    /// The newest outcome the screen drew, and when: a reply that comes after it is taken up.
    pub(super) drawn: Option<(UltracodeOutcome, Timestamp)>,
    pub(super) fast: Option<FastSwitch>,
    pub(super) style: Option<StyleSwitch>,
    pub(super) stops: Vec<TaskStopping>,
    pub(super) next_stop: u32,
    pub(super) reconnects: Vec<McpReconnecting>,
    pub(super) next_reconnect: u32,
}

impl Conversation {
    pub(super) fn on_desktop_command(&mut self, given: ViewerDesktopCommand) -> CommandOutcome {
        let ViewerDesktopCommand {
            capabilities,
            command,
            ..
        } = given;
        command.validate()?;
        command.check_rights(&capabilities)?;
        if command.chat != self.chat && self.alias.as_ref() != Some(&command.chat) {
            return Err(CommandRefused::OtherChat);
        }
        // Desktop commands answer `done` alone.
        if let Some(Kept::Result(result)) = self.desktop_keys.result_of(&command.key, self.now) {
            return Ok(result);
        }
        if self.is_ended() {
            return Err(CommandRefused::Ended);
        }
        if !self.is_active() {
            return Err(CommandRefused::NotReady);
        }
        let key = command.key;
        let outcome = match command.action {
            DesktopAction::SetUltracode { is_on } => {
                let outcome = self.set_ultracode(&key, is_on);
                self.chosen_by(outcome)
            }
            DesktopAction::SetFast { is_on } => self.set_fast(&key, is_on),
            DesktopAction::SetOutputStyle { name } => self.set_output_style(&key, &name),
            DesktopAction::StopTask { task } => self.stop_task(&key, &task),
            DesktopAction::ReconnectMcp { server } => self.reconnect_mcp(&key, &server),
            DesktopAction::CloseMenu => self.close_menu(),
            // The service's own: none waits on the CLI's answer here.
            DesktopAction::Refresh { .. }
            | DesktopAction::SetEngine { .. }
            | DesktopAction::AnswerAppRequest { .. } => Err(CommandRefused::NotOffered),
            // The CLI knows one speed beside its own, and takes nothing in the middle of a turn.
            DesktopAction::SetTier { .. } | DesktopAction::TellNow => {
                Err(CommandRefused::NotOffered)
            }
        };
        if let Ok(result) = &outcome {
            self.desktop_keys.remember(&key, self.now, result);
        }
        outcome
    }

    /// One for each command: what the CLI says at last takes the place of `Unconfirmed`.
    pub(super) fn note_outcome(
        &mut self,
        key: String,
        switch: DesktopSwitch,
        result: SwitchResult,
    ) {
        let outcomes = &mut self.desktop_mut().outcomes;
        outcomes.retain(|outcome| outcome.key != key);
        outcomes.push(DesktopOutcome {
            key,
            switch,
            result,
        });
        if outcomes.len() > KEPT_OUTCOMES {
            outcomes.remove(0);
        }
    }

    /// The conversation can no longer be followed: nothing it waited for will answer.
    pub(super) fn end_desktop_switches(&mut self) {
        let failed = || SwitchResult::Failed { reason: None };
        let switches = std::mem::take(&mut self.switches);
        let desktop = self.desktop_mut();
        desktop.is_switching_ultracode = false;
        desktop.modes.is_switching_fast = false;
        desktop.modes.is_switching_style = false;
        let pending = [
            switches
                .ultracode
                .map(|s| (s.key, DesktopSwitch::Ultracode)),
            switches.fast.map(|s| (s.key, DesktopSwitch::Fast)),
            switches.style.map(|s| (s.key, DesktopSwitch::OutputStyle)),
        ];
        let stops = switches
            .stops
            .into_iter()
            .map(|stop| (stop.key, DesktopSwitch::StopTask));
        let reconnects = switches
            .reconnects
            .into_iter()
            .map(|reconnect| (reconnect.key, DesktopSwitch::McpReconnect));
        for (key, switch) in pending.into_iter().flatten().chain(stops).chain(reconnects) {
            self.note_outcome(key, switch, failed());
        }
    }
}

/// The CLI's first sentence of `text`: up to its first `.`, `!` or `?` before white space or the
/// end, within 300 characters; none for no words (`firstSentence` in `sessionModes.ts`).
pub(super) fn first_sentence(text: &str) -> Option<String> {
    let trimmed = cm_chat_proto::limits::cut_chars(text.trim(), 300);
    if trimmed.is_empty() {
        return None;
    }
    let mut chars = trimmed.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let ends = chars.peek().is_none_or(|(_, next)| next.is_whitespace());
        if matches!(c, '.' | '!' | '?') && ends {
            return Some(trimmed[..at + c.len_utf8()].trim().to_owned());
        }
    }
    Some(trimmed.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_first_sentence_as_the_desktop_does() {
        assert_eq!(
            first_sentence("  Fast mode requires credits. Buy some."),
            Some("Fast mode requires credits.".to_owned())
        );
        assert_eq!(
            first_sentence("v1.2 is out"),
            Some("v1.2 is out".to_owned())
        );
        assert_eq!(first_sentence("   "), None);
        assert_eq!(first_sentence("Done!"), Some("Done!".to_owned()));
    }
}
