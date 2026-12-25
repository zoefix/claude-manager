//! What a viewer may ask beyond the base contract: the capabilities the daemon gave it
//! (`protocol.md`, 版本相容 and 安全).

use crate::card::{CardAnswer, PlanDecision};
use crate::command::{AddChatImage, ChatAction, ChatCommand, StartChat};
use crate::provider::Provider;
use crate::request::RequestError;
use crate::status::PermissionModeId;
use crate::version::Capability;

/// Whether the CLI could take `text` as a slash command: `/` and a name, after any blanks. A
/// first word with another `/` in it is a path, and what it opens is words.
pub fn is_slash_command(text: &str) -> bool {
    // The CLI counts U+FEFF among the blanks, as JavaScript does.
    let is_blank = |c: char| c.is_whitespace() || c == '\u{feff}';
    text.trim_start_matches(is_blank)
        .strip_prefix('/')
        .and_then(|rest| rest.split(is_blank).next())
        .is_some_and(|name| !name.contains('/'))
}

fn require(
    granted: &[Capability],
    capability: Capability,
    name: &'static str,
) -> Result<(), RequestError> {
    if granted.contains(&capability) {
        Ok(())
    } else {
        Err(RequestError::Unsupported(name))
    }
}

fn check_message_rights(
    text: &str,
    images: &[String],
    granted: &[Capability],
) -> Result<(), RequestError> {
    if !images.is_empty() {
        require(granted, Capability::Images, "images")?;
    }
    if is_slash_command(text) && !granted.contains(&Capability::SlashCommands) {
        return Err(RequestError::SlashCommand);
    }
    Ok(())
}

impl ChatCommand {
    /// Refuses what the viewer was not given: `granted` is what the daemon's `chat.hello`
    /// answer listed for it.
    pub fn check_rights(&self, granted: &[Capability]) -> Result<(), RequestError> {
        if self.viewer.is_some() {
            require(granted, Capability::Terminal, "viewer")?;
        }
        match &self.action {
            ChatAction::Send { text, images, .. } => check_message_rights(text, images, granted),
            ChatAction::SetMode { mode, .. } if *mode == PermissionModeId::Bypass => {
                require(granted, Capability::FullAccess, "fullAccess")
            }
            ChatAction::Answer { answer, .. } => match answer {
                CardAnswer::Plan {
                    decision: PlanDecision::Approve { .. },
                } => require(granted, Capability::PlanModes, "planModes"),
                CardAnswer::SubSession { .. } => {
                    require(granted, Capability::SubSessions, "subSessions")
                }
                CardAnswer::Terminal => require(granted, Capability::Terminal, "terminal"),
                CardAnswer::Question {
                    is_skipped: true, ..
                } => require(granted, Capability::SkipQuestions, "skipQuestions"),
                _ => Ok(()),
            },
            ChatAction::Unqueue { .. } => require(granted, Capability::Queue, "queue"),
            ChatAction::Retry => require(granted, Capability::Retry, "retry"),
            _ => Ok(()),
        }
    }
}

impl StartChat {
    pub fn check_rights(&self, granted: &[Capability]) -> Result<(), RequestError> {
        let is_tab = self.host.is_some()
            || self.resume.is_some()
            || self.size.is_some()
            || self.parent.is_some()
            || self.worktree_start.is_some();
        if is_tab {
            require(granted, Capability::Terminal, "host")?;
        }
        if self.resume.as_ref().is_some_and(|resume| resume.take_over) {
            require(granted, Capability::TakeOver, "takeOver")?;
        }
        if self.resume.as_ref().is_some_and(|resume| resume.unarchive) {
            require(granted, Capability::Codex, "unarchive")?;
        }
        if self.mode == Some(PermissionModeId::Bypass) {
            require(granted, Capability::FullAccess, "fullAccess")?;
        }
        if self.provider.unwrap_or_default() != Provider::Claude {
            require(granted, Capability::Codex, "provider")?;
        }
        check_message_rights(&self.text, &self.images, granted)
    }
}

impl AddChatImage {
    pub fn check_rights(&self, granted: &[Capability]) -> Result<(), RequestError> {
        require(granted, Capability::Images, "images")?;
        if self.is_part() {
            require(granted, Capability::ImageParts, "imageParts")?;
        }
        Ok(())
    }
}
