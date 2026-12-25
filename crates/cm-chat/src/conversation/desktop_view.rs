//! `chat.desktop`: what only the desktop shows of the conversation, as the contract gives it
//! (`cm_chat_proto::desktop`), within [`MAX_DESKTOP_BYTES`]. The service sends it again only once
//! [`Conversation::desktop_revision`] moved.

use cm_chat_proto::desktop::{
    ChatDesktop, DesktopAnnouncements, DesktopAttention, DesktopCardInput, DesktopContext,
    DesktopContextCategory, DesktopMarketplace, DesktopMcpServer, DesktopMcpSource,
    DesktopMcpStatus, DesktopModes, DesktopOrg, DesktopOutcome as ProtoOutcome,
    DesktopOutcomeAction, DesktopOutcomeResult, DesktopPlanItem, DesktopPlanStatus,
    DesktopPluginTier, DesktopRateLimit, DesktopSlashCommand, DesktopUltracode,
    DesktopUltracodeReply, DesktopUsage, DesktopWorktreeBase,
};
use cm_chat_proto::limits::{
    MAX_DESKTOP_BYTES, MAX_DESKTOP_CARD_BYTES, bound_tool_input, encoded_len,
};

use super::desktop::Desktop;
use super::desktop_command::{DesktopOutcome, DesktopSwitch, SwitchResult};
use super::status::reason_of;
use super::tasks::desktop_tasks;
use super::{Conversation, OrgStatus};
use crate::wire::{
    ChatUsage, MarketplaceState, McpServerState, McpSource, McpStatus, PlanItem, PlanStatus,
    PluginTier, RequestKind, WorktreeBase,
};

/// Room for the tasks' list around them.
const TASKS_ROOM: usize = 1024;

fn org_of(org: &OrgStatus) -> DesktopOrg {
    DesktopOrg {
        marketplace: org.marketplace.map(|state| match state {
            MarketplaceState::Installed => DesktopMarketplace::Installed,
            MarketplaceState::Current => DesktopMarketplace::Current,
            MarketplaceState::Repaired => DesktopMarketplace::Repaired,
            MarketplaceState::Unavailable => DesktopMarketplace::Unavailable,
        }),
        uses_plugin_dir: org.uses_plugin_dir,
        plugin_version: org.plugin_version.clone(),
        tier: org.tier.map(|tier| match tier {
            PluginTier::Prepend => DesktopPluginTier::Prepend,
            PluginTier::User => DesktopPluginTier::User,
            PluginTier::Append => DesktopPluginTier::Append,
            PluginTier::Builtin => DesktopPluginTier::Builtin,
        }),
        is_managed: org.is_managed,
        has_skipped_prompt: org.has_skipped_prompt,
    }
}

fn usage_of(usage: &ChatUsage) -> DesktopUsage {
    DesktopUsage {
        context_tokens: usage.context_tokens,
        context_window: usage.context_window,
        context_percent: usage.context_percent,
        rate_limits: usage
            .rate_limits
            .iter()
            .map(|limit| DesktopRateLimit {
                kind: limit.kind.clone(),
                percent_used: limit.percent_used,
                resets_at: limit.resets_at.clone(),
            })
            .collect(),
        cost_usd: usage.cost_usd,
    }
}

fn server_of(server: &McpServerState) -> DesktopMcpServer {
    DesktopMcpServer {
        name: server.name.clone(),
        status: match server.status {
            McpStatus::Failed => DesktopMcpStatus::Failed,
            McpStatus::NeedsAuth => DesktopMcpStatus::NeedsAuth,
            McpStatus::Blocked => DesktopMcpStatus::Blocked,
            McpStatus::Unapproved => DesktopMcpStatus::Unapproved,
            McpStatus::Pending => DesktopMcpStatus::Pending,
            McpStatus::Connected => DesktopMcpStatus::Connected,
            McpStatus::Disabled => DesktopMcpStatus::Disabled,
        },
        source: server.source.map(|source| match source {
            McpSource::Cm => DesktopMcpSource::Cm,
            McpSource::Host => DesktopMcpSource::Host,
            McpSource::User => DesktopMcpSource::User,
            McpSource::Local => DesktopMcpSource::Local,
            McpSource::Project => DesktopMcpSource::Project,
            McpSource::Session => DesktopMcpSource::Session,
            McpSource::Plugin => DesktopMcpSource::Plugin,
            McpSource::Claudeai => DesktopMcpSource::Claudeai,
        }),
        tools: server
            .tools
            .map(|tools| u32::try_from(tools).unwrap_or(u32::MAX)),
        error: server.error.clone(),
    }
}

fn plan_of(item: &PlanItem) -> DesktopPlanItem {
    DesktopPlanItem {
        content: item.content.clone(),
        status: match item.status {
            PlanStatus::Pending => DesktopPlanStatus::Pending,
            PlanStatus::InProgress => DesktopPlanStatus::InProgress,
            PlanStatus::Completed => DesktopPlanStatus::Completed,
        },
    }
}

fn modes_of(desktop: &Desktop) -> DesktopModes {
    let modes = &desktop.modes;
    DesktopModes {
        is_fast: modes.is_fast,
        is_switching_fast: modes.is_switching_fast,
        output_style: modes.output_style.clone(),
        output_styles: modes.output_styles.clone(),
        is_style_list_complete: modes.is_style_list_complete,
        is_style_locked: modes.is_style_locked,
        is_switching_style: modes.is_switching_style,
        ..DesktopModes::default()
    }
}

fn ultracode_of(desktop: &Desktop) -> DesktopUltracode {
    DesktopUltracode {
        is_on: desktop.is_ultracode,
        is_switching: desktop.is_switching_ultracode,
        unanswered: desktop.ultracode_unanswered,
        reply: desktop
            .ultracode_reply
            .as_ref()
            .map(|reply| DesktopUltracodeReply {
                serial: u32::try_from(reply.serial).unwrap_or(u32::MAX),
                is_on: reply.is_on,
                text: reply.text.clone(),
                is_awaited: reply.is_awaited,
            }),
    }
}

fn outcome_of(outcome: &DesktopOutcome) -> ProtoOutcome {
    let (result, reason) = match &outcome.result {
        SwitchResult::Done => (DesktopOutcomeResult::Done, None),
        SwitchResult::Unconfirmed => (DesktopOutcomeResult::Unconfirmed, None),
        SwitchResult::Failed { reason } => (DesktopOutcomeResult::Failed, reason.clone()),
    };
    ProtoOutcome {
        key: outcome.key.clone(),
        action: match outcome.switch {
            DesktopSwitch::Ultracode => DesktopOutcomeAction::SetUltracode,
            DesktopSwitch::Fast => DesktopOutcomeAction::SetFast,
            DesktopSwitch::OutputStyle => DesktopOutcomeAction::SetOutputStyle,
            DesktopSwitch::StopTask => DesktopOutcomeAction::StopTask,
            DesktopSwitch::McpReconnect => DesktopOutcomeAction::ReconnectMcp,
        },
        result,
        reason,
    }
}

impl Conversation {
    /// `chat.desktop`: everything only the desktop shows, the task panel's tasks with it. After
    /// `/clear`, until the conversation that goes on is named, it is already that one's, said
    /// to be so (`isClearing`); the cards are still this log's.
    pub fn chat_desktop(&self) -> ChatDesktop {
        match &self.successor {
            Some(successor) => {
                let mut view = successor.desktop_view(self);
                view.is_clearing = true;
                view
            }
            None => self.desktop_view(self),
        }
    }

    /// This conversation's desktop state, as `shown` names it and with `shown`'s cards: those
    /// of the log its viewers follow.
    fn desktop_view(&self, shown: &Conversation) -> ChatDesktop {
        let desktop = &self.desktop;
        let mut view = ChatDesktop {
            chat: shown.chat.clone(),
            org: org_of(&desktop.org),
            base_ref: desktop.base_ref.map(|base| match base {
                WorktreeBase::Fresh => DesktopWorktreeBase::Fresh,
                WorktreeBase::Head => DesktopWorktreeBase::Head,
            }),
            usage: desktop.usage.as_ref().map(usage_of),
            context: desktop
                .context
                .as_ref()
                .map(|(total, max, percent, categories)| DesktopContext {
                    total: *total,
                    max: *max,
                    percent: *percent,
                    categories: categories
                        .iter()
                        .map(|category| DesktopContextCategory {
                            name: category.name.clone(),
                            tokens: category.tokens,
                            kind: category.kind.clone(),
                        })
                        .collect(),
                }),
            mcp_servers: desktop
                .mcp_servers
                .as_ref()
                .map(|servers| servers.iter().map(server_of).collect()),
            plan: desktop.plan.iter().map(plan_of).collect(),
            commands: desktop
                .commands
                .iter()
                .map(|command| DesktopSlashCommand {
                    name: command.name.clone(),
                    description: command.description.clone(),
                    is_skill: false,
                })
                .collect(),
            suggestion: desktop.suggestion.clone(),
            session_cwd: desktop.session_cwd.clone(),
            modes: modes_of(desktop),
            ultracode: ultracode_of(desktop),
            announcements: desktop
                .announcements
                .as_ref()
                .map(|told| DesktopAnnouncements {
                    texts: told.texts.clone(),
                    is_from_organization: told.is_from_organization,
                }),
            attention: self.attention.as_ref().map(|attention| DesktopAttention {
                reason: reason_of(attention.reason),
                message: attention.message.clone(),
                is_expired: attention.is_expired,
            }),
            stream_chars: u32::try_from(desktop.stream_chars).unwrap_or(u32::MAX),
            tasks: Vec::new(),
            cli: desktop.cli.clone(),
            outcomes: desktop.outcomes.iter().map(outcome_of).collect(),
            cards: Vec::new(),
            is_clearing: false,
            compacting_since: self.reach.compacting_since(),
            usage_limit: self.limit.clone(),
            engine: None,
            account_dialog: None,
            lacks_tools: false,
        };
        let mut size = encoded_len(&view).unwrap_or(MAX_DESKTOP_BYTES);
        if size + TASKS_ROOM > MAX_DESKTOP_BYTES {
            // Only lists the plugin made far too long come this far.
            view.commands.clear();
            view.plan.clear();
            size = encoded_len(&view).unwrap_or(MAX_DESKTOP_BYTES);
        }
        let room = MAX_DESKTOP_BYTES.saturating_sub(size + TASKS_ROOM);
        view.cards = shown.card_inputs(room.min(MAX_DESKTOP_CARD_BYTES));
        let room = room.saturating_sub(encoded_len(&view.cards).unwrap_or(room));
        view.tasks = desktop_tasks(self.tasks.list(), room, &self.stopping_tasks());
        view
    }

    /// What the permission cards still waiting were given, oldest first, within `room` bytes.
    fn card_inputs(&self, room: usize) -> Vec<DesktopCardInput> {
        let mut left = room;
        let mut cards = Vec::new();
        for entry in self.items.iter().filter(|entry| entry.is_waiting_card()) {
            let Some(request) = entry
                .request
                .as_ref()
                .filter(|request| request.kind == RequestKind::Permission)
            else {
                continue;
            };
            let mut card = DesktopCardInput {
                card: entry.item.id.clone(),
                input: request.input.as_ref().map(bound_tool_input),
                can_remember: request.can_remember,
            };
            let mut size = encoded_len(&card).unwrap_or(usize::MAX);
            if size >= left {
                // Too much to give whole: the desktop draws it from the card's detail.
                card.input = None;
                size = encoded_len(&card).unwrap_or(usize::MAX);
            }
            if size >= left {
                break;
            }
            left -= size + 1;
            cards.push(card);
        }
        cards.extend(self.items.own_words(left));
        cards
    }
}
