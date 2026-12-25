//! What the computer's app shows beside a conversation, holding everything: what a phone may
//! read of it, and what is the computer's own (the session's folder, the CLI's version, the
//! plugin's place, a subagent's calls), each word of which ends in `SECRET`. A task's summary
//! and result and a card's input end in `FULL`: only a phone given `fullItems` reads them.

use cm_chat_proto::desktop::{
    ChatDesktop, DesktopAnnouncements, DesktopAttention, DesktopCardInput, DesktopContext,
    DesktopContextCategory, DesktopEngine, DesktopMarketplace, DesktopMcpServer, DesktopMcpSource,
    DesktopMcpStatus, DesktopModes, DesktopOrg, DesktopOutcome, DesktopOutcomeAction,
    DesktopOutcomeResult, DesktopPlanItem, DesktopPlanStatus, DesktopRateLimit,
    DesktopSlashCommand, DesktopTask, DesktopTaskKind, DesktopTaskState, DesktopTaskStep,
    DesktopUltracode, DesktopUsage, DesktopWorktreeBase,
};
use cm_chat_proto::{AttentionReason, ClaudeEngine, Timestamp, ToolState};
use serde_json::json;

use super::chats::chat;

/// A task of the panel, `id`, done unless `state` says.
pub(crate) fn task(id: &str, kind: DesktopTaskKind, state: DesktopTaskState) -> DesktopTask {
    DesktopTask {
        id: id.to_owned(),
        kind,
        title: format!("Task {id}"),
        detail: "general-purpose".to_owned(),
        command: "npm run build".to_owned(),
        state,
        is_background: true,
        started_at: Some(Timestamp::UNIX_EPOCH),
        ended_at: None,
        cli_id: Some(format!("cli-{id}")),
        steps: vec![DesktopTaskStep {
            id: "s1".to_owned(),
            tool: "Grep".to_owned(),
            input: Some(json!({ "pattern": "STEP-INPUT-SECRET" })),
            state: ToolState::Done,
            output: "STEP-OUTPUT-SECRET".to_owned(),
            started_at: Timestamp::UNIX_EPOCH,
            is_blocked: false,
            is_refused: false,
            ended_at: None,
        }],
        step_count: 7,
        summary: "SUMMARY-FULL".to_owned(),
        result: format!("RESULT-FULL {}", "r".repeat(10_000)),
        result_total: Some(40_000),
        is_handed_back: false,
        model: Some("sonnet".to_owned()),
        effort: None,
        branch: None,
        parent: None,
        is_stopping: false,
    }
}

pub(crate) fn desktop() -> ChatDesktop {
    ChatDesktop {
        chat: chat(),
        org: DesktopOrg {
            marketplace: Some(DesktopMarketplace::Installed),
            uses_plugin_dir: true,
            plugin_version: Some("PLUGIN-SECRET".to_owned()),
            tier: None,
            is_managed: Some(false),
            has_skipped_prompt: false,
        },
        base_ref: Some(DesktopWorktreeBase::Fresh),
        usage: Some(DesktopUsage {
            context_tokens: Some(41_234.4),
            context_window: Some(200_000.0),
            context_percent: Some(20.6),
            rate_limits: vec![DesktopRateLimit {
                kind: "five_hour".to_owned(),
                percent_used: 133.0,
                resets_at: Some("2026-12-05T18:00:00Z".to_owned()),
            }],
            cost_usd: Some(1.25),
        }),
        context: Some(DesktopContext {
            total: 41_234.0,
            max: 200_000.0,
            percent: 20.6,
            categories: vec![DesktopContextCategory {
                name: "Messages".to_owned(),
                tokens: 30_000.0,
                kind: "messages".to_owned(),
            }],
        }),
        mcp_servers: Some(vec![DesktopMcpServer {
            name: "github".to_owned(),
            status: DesktopMcpStatus::NeedsAuth,
            source: Some(DesktopMcpSource::User),
            tools: None,
            error: "Sign in to use it".to_owned(),
        }]),
        plan: vec![DesktopPlanItem {
            content: "Read the form".to_owned(),
            status: DesktopPlanStatus::InProgress,
        }],
        commands: vec![DesktopSlashCommand {
            name: "review".to_owned(),
            description: "Review the changes".to_owned(),
            is_skill: false,
        }],
        suggestion: Some("Run the tests".to_owned()),
        session_cwd: Some("/home/CWD-SECRET/app".to_owned()),
        modes: DesktopModes {
            is_fast: Some(false),
            output_styles: vec!["default".to_owned(), "Explanatory".to_owned()],
            ..DesktopModes::default()
        },
        ultracode: DesktopUltracode {
            unanswered: 3,
            ..DesktopUltracode::default()
        },
        announcements: Some(DesktopAnnouncements {
            texts: vec!["Freeze on Friday".to_owned()],
            is_from_organization: true,
        }),
        attention: Some(DesktopAttention {
            reason: AttentionReason::Menu,
            message: "ATTENTION-SECRET".to_owned(),
            is_expired: false,
        }),
        stream_chars: 120,
        tasks: vec![
            task("a", DesktopTaskKind::Agent, DesktopTaskState::Done),
            task("b", DesktopTaskKind::Shell, DesktopTaskState::Running),
        ],
        cli: Some("CLI-SECRET".to_owned()),
        outcomes: vec![DesktopOutcome {
            key: "k1".to_owned(),
            action: DesktopOutcomeAction::SetFast,
            result: DesktopOutcomeResult::Failed,
            reason: Some("Fast mode is not available".to_owned()),
        }],
        cards: vec![DesktopCardInput {
            card: "request-1".to_owned(),
            input: Some(json!({ "old_string": "OLD-FULL", "new_string": "NEW-FULL" })),
            can_remember: true,
        }],
        is_clearing: false,
        compacting_since: None,
        usage_limit: None,
        engine: Some(DesktopEngine {
            choice: None,
            engine: ClaudeEngine::Cli,
            is_switching: false,
        }),
        account_dialog: None,
        lacks_tools: false,
    }
}
