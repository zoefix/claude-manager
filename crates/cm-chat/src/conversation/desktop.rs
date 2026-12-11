//! What only the desktop shows, kept as the session last said it: no event of the log carries
//! it, the desktop's own `chat.desktop` does ([`Conversation::chat_desktop`]).

use super::Conversation;
use super::desktop_command::DesktopOutcome;
use crate::wire::{
    BridgeEvent, ChatUsage, ContextCategory, MarketplaceState, McpServerState, PlanItem,
    PluginTier, SlashCommand, WorktreeBase,
};

/// The styles every CLI has, as documented; what is offered until the CLI lists its own.
pub const DOCUMENTED_STYLES: [&str; 5] =
    ["default", "Proactive", "Concise", "Explanatory", "Learning"];

/// Where the plugin sits in this session, and whether an organization's hooks pass it by.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrgStatus {
    pub marketplace: Option<MarketplaceState>,
    /// False when the organization seats the plugin, so `--plugin-dir` was not passed.
    pub uses_plugin_dir: bool,
    pub plugin_version: Option<String>,
    pub tier: Option<PluginTier>,
    pub is_managed: Option<bool>,
    /// Another plugin sent a prompt past this one's hook, once in this session.
    pub has_skipped_prompt: bool,
}

impl Default for OrgStatus {
    fn default() -> Self {
        Self {
            marketplace: None,
            uses_plugin_dir: true,
            plugin_version: None,
            tier: None,
            is_managed: None,
            has_skipped_prompt: false,
        }
    }
}

/// Fast mode and the output style, as the CLI last said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionModes {
    pub is_fast: Option<bool>,
    pub output_style: Option<String>,
    pub output_styles: Vec<String>,
    pub is_style_list_complete: bool,
    pub is_style_locked: bool,
    pub is_switching_fast: bool,
    pub is_switching_style: bool,
}

impl Default for SessionModes {
    fn default() -> Self {
        Self {
            is_fast: None,
            output_style: None,
            output_styles: DOCUMENTED_STYLES
                .iter()
                .map(|style| (*style).to_owned())
                .collect(),
            is_style_list_complete: false,
            is_style_locked: false,
            is_switching_fast: false,
            is_switching_style: false,
        }
    }
}

/// What the terminal shows under its logo from the settings' `companyAnnouncements`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Announcements {
    /// Never empty.
    pub texts: Vec<String>,
    pub is_from_organization: bool,
}

/// The latest word of `/effort ultracode`: that a command finished, not what became of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UltracodeReply {
    pub serial: u64,
    pub is_on: Option<bool>,
    pub text: String,
    /// A switch was waiting for it.
    pub is_awaited: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Desktop {
    pub org: OrgStatus,
    pub base_ref: Option<WorktreeBase>,
    pub usage: Option<ChatUsage>,
    /// Good until the next turn changes what the context holds.
    pub context: Option<(f64, f64, f64, Vec<ContextCategory>)>,
    pub mcp_servers: Option<Vec<McpServerState>>,
    pub plan: Vec<PlanItem>,
    pub commands: Vec<SlashCommand>,
    /// Claude Code's guess at the next prompt.
    pub suggestion: Option<String>,
    /// The session's directory in Linux as the plugin last reported it.
    pub session_cwd: Option<String>,
    /// Characters streamed in the current request, for an estimate of its tokens.
    pub stream_chars: u64,
    pub is_ultracode: bool,
    pub is_switching_ultracode: bool,
    /// Switches the CLI has yet to answer: it runs them once idle.
    pub ultracode_unanswered: u32,
    pub ultracode_reply: Option<UltracodeReply>,
    pub modes: SessionModes,
    pub announcements: Option<Announcements>,
    /// What became of the newest desktop commands the engine carried out, oldest first.
    pub outcomes: Vec<DesktopOutcome>,
    /// The CLI's version: the plugin's word, else the bridge's.
    pub cli: Option<String>,
}

impl Desktop {
    pub(super) fn turn_started(&mut self) {
        self.stream_chars = 0;
        self.context = None;
        // A plan belongs to the turn that wrote it, steps left or not: the next turn shows one
        // only once it writes its own, even the same list again.
        self.plan.clear();
        self.suggestion = None;
    }

    pub(super) fn hear_ultracode(&mut self, is_on: Option<bool>, text: &str) {
        self.ultracode_reply = Some(UltracodeReply {
            serial: self
                .ultracode_reply
                .as_ref()
                .map_or(0, |reply| reply.serial)
                + 1,
            is_on,
            text: text.to_owned(),
            is_awaited: self.is_switching_ultracode,
        });
    }

    /// The conversation starts over: what it showed goes with it.
    pub(super) fn cleared(&mut self) {
        self.plan.clear();
        self.context = None;
        self.suggestion = None;
    }
}

impl Conversation {
    /// What only the desktop shows, and background work.
    pub(super) fn on_desktop_event(&mut self, event: &BridgeEvent) {
        let desktop = self.desktop_mut();
        match event {
            BridgeEvent::Usage { usage } => desktop.usage = Some(usage.clone()),
            BridgeEvent::Plan { items } => desktop.plan = items.clone(),
            BridgeEvent::Commands { list } => desktop.commands = list.clone(),
            BridgeEvent::Mcp { servers } => desktop.mcp_servers = Some(servers.clone()),
            BridgeEvent::Context {
                total,
                max,
                percent,
                categories,
                ..
            } => desktop.context = Some((*total, *max, *percent, categories.clone())),
            BridgeEvent::Cwd { cwd } => {
                desktop.session_cwd = Some(cwd.clone());
                self.cwd = cwd.clone();
            }
            BridgeEvent::Suggestion { text } => {
                // One that arrives after the next prompt went out belongs to the turn before.
                if !self.is_busy() {
                    self.desktop.suggestion = Some(text.clone());
                }
            }
            BridgeEvent::Ultracode { is_on, text } => {
                desktop.ultracode_unanswered = desktop.ultracode_unanswered.saturating_sub(1);
                desktop.hear_ultracode(Some(*is_on), text);
                self.ultracode_replied();
            }
            BridgeEvent::Modes {
                fast,
                output_style,
                output_styles,
                is_style_list_complete,
                is_style_locked,
            } => {
                let modes = &mut desktop.modes;
                modes.is_fast = modes.is_fast.or(*fast);
                modes.output_style = output_style.clone();
                if !output_styles.is_empty() {
                    modes.output_styles = output_styles.clone();
                } else {
                    modes.output_styles = SessionModes::default().output_styles;
                }
                modes.is_style_list_complete = *is_style_list_complete && !output_styles.is_empty();
                modes.is_style_locked = *is_style_locked;
            }
            BridgeEvent::Fast {
                request_id,
                text,
                setting,
                ..
            } => {
                // Any other answer says where the CLI now stands.
                if !self.fast_answered(request_id.as_deref(), text, *setting)
                    && let Some(is_fast) = fast_words(text).last().copied().or(*setting)
                {
                    self.desktop.modes.is_fast = Some(is_fast);
                }
            }
            BridgeEvent::OutputStyle {
                request_id,
                current,
                text,
                ..
            } => self.style_answered(request_id, current.as_deref(), text),
            BridgeEvent::CompanyAnnouncements {
                texts,
                is_from_organization,
            } => {
                desktop.announcements = (!texts.is_empty()).then(|| Announcements {
                    texts: texts.clone(),
                    is_from_organization: *is_from_organization,
                });
            }
            BridgeEvent::TaskStop {
                request_id,
                ok,
                text,
                ..
            } => {
                self.on_background(event);
                self.task_stop_answered(request_id, *ok, text);
            }
            BridgeEvent::McpReconnect {
                request_id, text, ..
            } => self.mcp_reconnect_answered(request_id, text),
            _ => self.on_background(event),
        }
    }
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Each "Fast mode ON" (true) and "Fast mode OFF" (false) in what the CLI wrote, in order.
pub(super) fn fast_words(text: &str) -> Vec<bool> {
    const LEAD: &str = "Fast mode ";
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut words = Vec::new();
    for (at, _) in text.match_indices(LEAD) {
        if text[..at].chars().next_back().is_some_and(is_word) {
            continue;
        }
        let after = &text[at + LEAD.len()..];
        for (word, is_on) in [("ON", true), ("OFF", false)] {
            let is_whole = after
                .strip_prefix(word)
                .is_some_and(|rest| !rest.chars().next().is_some_and(is_word));
            if is_whole {
                words.push(is_on);
            }
        }
    }
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_last_word_on_fast_mode() {
        assert_eq!(fast_words("Fast mode ON"), [true]);
        assert_eq!(
            fast_words("Fast mode ON then\nFast  mode OFF."),
            [true, false]
        );
        assert!(fast_words("Fast mode requires usage credits").is_empty());
    }
}
