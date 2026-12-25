//! A phone's panel of a conversation, made field by field from what the computer's app shows
//! beside it (`ChatDesktop`): every desktop field is named, without `..`, so that one the chat
//! contract adds later does not build until someone decides it here. Never given: the session's
//! folder, the CLI's version, the plugin's place and the organization's settings, a card the CLI
//! waits on in its terminal, a subagent's calls, a compaction (its status says busy). Without
//! `fullItems` a task has no summary or result and no card's input is given.

use cm_chat_proto::desktop::{
    ChatDesktop, DesktopAnnouncements, DesktopCardInput, DesktopContext, DesktopEngine,
    DesktopMcpServer, DesktopMcpSource, DesktopMcpStatus, DesktopModes, DesktopOutcome,
    DesktopOutcomeResult, DesktopPlanItem, DesktopPlanStatus, DesktopRateLimit,
    DesktopSlashCommand, DesktopTask, DesktopTaskKind, DesktopTaskState, DesktopUltracode,
    DesktopUsage,
};
use cm_chat_proto::limits::cut_bytes;
use cm_chat_proto::{ChatRef, ModelTier, Usd};
use cm_model::Provider;
use cm_remote::api::limits::{MAX_PANEL_TASKS, PANEL_TASK_RESULT_BYTES};
use cm_remote::api::{
    ChatPanel, PanelAnnouncements, PanelCardInput, PanelCommand, PanelContext,
    PanelContextCategory, PanelEngine, PanelMcpServer, PanelMcpSource, PanelMcpStatus, PanelModes,
    PanelOutcome, PanelOutcomeResult, PanelPlanItem, PanelPlanStatus, PanelRateLimit, PanelTask,
    PanelTaskKind, PanelTaskState, PanelTier, PanelUltracode, PanelUsage, SlashRoute,
};

use super::fit::fit;
use super::route::route_of;
use crate::remote::api::shown::Sight;

/// The panel of `chat`, which is with `provider`, as a phone shown `sight` gets it, from what the
/// computer's app shows; an empty one when nothing runs the conversation. Within one answer: see
/// [`fit`].
pub(crate) fn panel_of(
    chat: ChatRef,
    provider: Provider,
    desktop: Option<ChatDesktop>,
    sight: Sight,
) -> ChatPanel {
    let Some(desktop) = desktop else {
        return ChatPanel::empty(chat);
    };
    let ChatDesktop {
        chat: _,
        org: _,
        base_ref: _,
        usage,
        context,
        mcp_servers,
        plan,
        commands,
        suggestion,
        session_cwd: _,
        modes,
        ultracode,
        announcements,
        attention: _,
        stream_chars,
        tasks,
        cli: _,
        outcomes,
        cards,
        is_clearing,
        engine,
        account_dialog: _,
        lacks_tools: _,
        compacting_since: _,
        usage_limit: _,
    } = desktop;
    let is_full = sight == Sight::Full;
    let from = tasks.len().saturating_sub(MAX_PANEL_TASKS);
    let mut panel = ChatPanel {
        chat,
        revision: 0,
        plan: plan.into_iter().map(plan_item).collect(),
        usage: usage.map(usage_of),
        context: context.map(context_of),
        mcp_servers: mcp_servers.map(|servers| servers.into_iter().map(server).collect()),
        commands: commands
            .into_iter()
            .map(|shown| command(shown, provider))
            .collect(),
        suggestion,
        announcements: announcements.map(announced),
        tasks: tasks
            .into_iter()
            .skip(from)
            .map(|task| task_of(task, is_full))
            .collect(),
        modes: modes_of(modes),
        ultracode: ultracode_of(ultracode),
        engine: engine.map(engine_of),
        cards: if is_full {
            cards
                .into_iter()
                .filter(|card| !is_said_on_the_card(card))
                .map(card_input)
                .collect()
        } else {
            Vec::new()
        },
        outcomes: outcomes.into_iter().map(outcome).collect(),
        stream_chars,
        is_clearing,
        is_cut: false,
    };
    fit(&mut panel);
    panel
}

/// A count as a whole number; nothing for one that is not a number. `as` saturates.
fn count(number: f64) -> Option<u64> {
    (number.is_finite() && number >= 0.0).then(|| number.round() as u64)
}

/// A share as whole percents, 0–100.
fn percent(number: f64) -> u8 {
    if number.is_finite() {
        number.round().clamp(0.0, 100.0) as u8
    } else {
        0
    }
}

fn plan_item(item: DesktopPlanItem) -> PanelPlanItem {
    let DesktopPlanItem { content, status } = item;
    PanelPlanItem {
        content,
        status: match status {
            DesktopPlanStatus::Pending => PanelPlanStatus::Pending,
            DesktopPlanStatus::InProgress => PanelPlanStatus::InProgress,
            DesktopPlanStatus::Completed => PanelPlanStatus::Completed,
            DesktopPlanStatus::Unknown => PanelPlanStatus::Unknown,
        },
    }
}

fn usage_of(usage: DesktopUsage) -> PanelUsage {
    let DesktopUsage {
        context_tokens,
        context_window,
        context_percent,
        rate_limits,
        cost_usd,
    } = usage;
    PanelUsage {
        context_tokens: context_tokens.and_then(count),
        context_window: context_window.and_then(count),
        context_percent: context_percent.map(percent),
        rate_limits: rate_limits.into_iter().map(rate_limit).collect(),
        cost_usd: cost_usd.filter(|usd| usd.is_finite()).map(Usd),
    }
}

fn rate_limit(limit: DesktopRateLimit) -> PanelRateLimit {
    let DesktopRateLimit {
        kind,
        percent_used,
        resets_at,
    } = limit;
    PanelRateLimit {
        kind,
        percent_used: percent(percent_used),
        resets_at,
    }
}

fn context_of(context: DesktopContext) -> PanelContext {
    let DesktopContext {
        total,
        max,
        percent: share,
        categories,
    } = context;
    PanelContext {
        total: count(total).unwrap_or(0),
        max: count(max).unwrap_or(0),
        percent: percent(share),
        categories: categories
            .into_iter()
            .map(|category| PanelContextCategory {
                name: category.name,
                tokens: count(category.tokens).unwrap_or(0),
                kind: category.kind,
            })
            .collect(),
    }
}

fn server(server: DesktopMcpServer) -> PanelMcpServer {
    let DesktopMcpServer {
        name,
        status,
        source,
        tools,
        error,
    } = server;
    PanelMcpServer {
        name,
        status: match status {
            DesktopMcpStatus::Failed => PanelMcpStatus::Failed,
            DesktopMcpStatus::NeedsAuth => PanelMcpStatus::NeedsAuth,
            DesktopMcpStatus::Blocked => PanelMcpStatus::Blocked,
            DesktopMcpStatus::Unapproved => PanelMcpStatus::Unapproved,
            DesktopMcpStatus::Pending => PanelMcpStatus::Pending,
            DesktopMcpStatus::Connected => PanelMcpStatus::Connected,
            DesktopMcpStatus::Disabled => PanelMcpStatus::Disabled,
            DesktopMcpStatus::Unknown => PanelMcpStatus::Unknown,
        },
        source: source.map(|source| match source {
            DesktopMcpSource::Cm => PanelMcpSource::Cm,
            DesktopMcpSource::Host => PanelMcpSource::Host,
            DesktopMcpSource::User => PanelMcpSource::User,
            DesktopMcpSource::Local => PanelMcpSource::Local,
            DesktopMcpSource::Project => PanelMcpSource::Project,
            DesktopMcpSource::Session => PanelMcpSource::Session,
            DesktopMcpSource::Plugin => PanelMcpSource::Plugin,
            DesktopMcpSource::Claudeai => PanelMcpSource::Claudeai,
            DesktopMcpSource::Unknown => PanelMcpSource::Unknown,
        }),
        tools,
        error,
    }
}

fn command(command: DesktopSlashCommand, provider: Provider) -> PanelCommand {
    let DesktopSlashCommand {
        name,
        description,
        is_skill: _,
    } = command;
    PanelCommand {
        route: match provider {
            Provider::Claude => route_of(&name),
            // It has no screens a command could open: each goes as a message.
            Provider::Codex => SlashRoute::Conversation,
        },
        name,
        description,
    }
}

fn announced(announcements: DesktopAnnouncements) -> PanelAnnouncements {
    let DesktopAnnouncements {
        texts,
        is_from_organization,
    } = announcements;
    PanelAnnouncements {
        texts,
        is_from_organization,
    }
}

fn task_of(task: DesktopTask, is_full: bool) -> PanelTask {
    let DesktopTask {
        id,
        kind,
        title,
        detail,
        command,
        state,
        is_background,
        started_at,
        ended_at,
        cli_id,
        steps,
        step_count,
        summary,
        result,
        result_total,
        is_handed_back,
        model,
        effort,
        branch,
        parent,
        is_stopping,
    } = task;
    let kept = cut_bytes(&result, PANEL_TASK_RESULT_BYTES);
    let whole = result_total.unwrap_or_else(|| u32::try_from(result.len()).unwrap_or(u32::MAX));
    let is_cut = kept.len() < result.len() || result_total.is_some();
    PanelTask {
        id,
        kind: match kind {
            DesktopTaskKind::Agent => PanelTaskKind::Agent,
            DesktopTaskKind::Shell => PanelTaskKind::Shell,
            DesktopTaskKind::Monitor => PanelTaskKind::Monitor,
            DesktopTaskKind::Workflow => PanelTaskKind::Workflow,
            DesktopTaskKind::Other => PanelTaskKind::Other,
            DesktopTaskKind::Unknown => PanelTaskKind::Unknown,
        },
        title,
        detail,
        command,
        state: task_state(state),
        is_background,
        started_at,
        ended_at,
        cli_id,
        parent,
        step_count: step_count.max(u32::try_from(steps.len()).unwrap_or(u32::MAX)),
        latest_tool: steps.last().map(|step| step.tool.clone()),
        summary: if is_full { summary } else { String::new() },
        result: if is_full {
            kept.to_owned()
        } else {
            String::new()
        },
        result_total: (is_full && is_cut).then_some(whole),
        is_handed_back,
        model,
        effort,
        branch,
        is_stopping,
    }
}

fn task_state(state: DesktopTaskState) -> PanelTaskState {
    match state {
        DesktopTaskState::Running => PanelTaskState::Running,
        DesktopTaskState::Done => PanelTaskState::Done,
        DesktopTaskState::Failed => PanelTaskState::Failed,
        DesktopTaskState::Stopped => PanelTaskState::Stopped,
        DesktopTaskState::Unknown => PanelTaskState::Unknown,
    }
}

fn modes_of(modes: DesktopModes) -> PanelModes {
    let DesktopModes {
        is_fast,
        is_switching_fast,
        tiers,
        tier,
        is_switching_tier,
        output_style,
        output_styles,
        is_style_list_complete,
        is_style_locked,
        is_switching_style,
    } = modes;
    PanelModes {
        is_fast,
        is_switching_fast,
        output_style,
        output_styles,
        is_style_list_complete,
        is_style_locked,
        is_switching_style,
        tiers: tiers.into_iter().map(speed).collect(),
        tier,
        is_switching_tier,
    }
}

fn speed(tier: ModelTier) -> PanelTier {
    let ModelTier {
        id,
        label,
        description,
    } = tier;
    PanelTier {
        id,
        label,
        description,
    }
}

fn ultracode_of(ultracode: DesktopUltracode) -> PanelUltracode {
    let DesktopUltracode {
        is_on,
        is_switching,
        unanswered: _,
        reply: _,
    } = ultracode;
    PanelUltracode {
        is_on,
        is_switching,
    }
}

fn engine_of(engine: DesktopEngine) -> PanelEngine {
    let DesktopEngine {
        choice,
        engine,
        is_switching,
    } = engine;
    PanelEngine {
        choice,
        engine: Some(engine),
        is_switching,
    }
}

/// A row beside a card's own with what this app says on it, which a phone reads in the card.
fn is_said_on_the_card(card: &DesktopCardInput) -> bool {
    card.card.ends_with(cm_chat::codex::CARD_WORDS)
}

fn card_input(card: DesktopCardInput) -> PanelCardInput {
    let DesktopCardInput {
        card,
        input,
        can_remember: _,
    } = card;
    PanelCardInput { card, input }
}

fn outcome(outcome: DesktopOutcome) -> PanelOutcome {
    let DesktopOutcome {
        key,
        action: _,
        result,
        reason,
    } = outcome;
    PanelOutcome {
        key,
        result: match result {
            DesktopOutcomeResult::Done => PanelOutcomeResult::Done,
            DesktopOutcomeResult::Unconfirmed => PanelOutcomeResult::Unconfirmed,
            DesktopOutcomeResult::Failed => PanelOutcomeResult::Failed,
            DesktopOutcomeResult::Unknown => PanelOutcomeResult::Unknown,
        },
        reason,
    }
}
