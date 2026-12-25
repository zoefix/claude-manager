//! Reading one plugin event, as `parseEvent` in the desktop's `protocol.ts` does.

use serde_json::Value;

use super::announcements::parse_company_announcements;
use super::detail::parse_tool_detail;
use super::event::{
    AttentionReason, BridgeEvent, ChatUsage, ContextCategory, InFlightTask, LaunchedTask, PlanItem,
    PlanStatus, RateLimit, SettledOutcome, SlashCommand, TurnUsage, WorktreeRef,
};
use super::mcp::parse_mcp_event;
use super::mode::parse_mode_event;
use super::values::{
    MAX_NAME_UNITS, Object, array, branch, clamp_count, count, guest_path, is_js_space, is_true,
    js_trim, long_text, name, number, object, one_of, session_id, text, text_or_empty,
};

const MAX_ARGS_UNITS: usize = 100;
const MAX_TASK_LINE_UNITS: usize = 2000;
const MAX_TASK_TEXT_UNITS: usize = 64 * 1024;
const MAX_IN_FLIGHT: usize = 200;
const MAX_NOTE_UNITS: usize = 300;
const MAX_SUGGESTION_UNITS: usize = 500;
const MAX_DETAIL_UNITS: usize = 2000;
const MAX_RATE_LIMITS: usize = 8;
const MAX_PLAN_ITEMS: usize = 100;
const MAX_PLAN_UNITS: usize = 500;
const MAX_COMMANDS: usize = 200;
const MAX_DESCRIPTION_UNITS: usize = 200;
const MAX_MODELS: usize = 40;
const MAX_CATEGORIES: usize = 40;
const MAX_ULTRACODE_UNITS: usize = 500;

const PLAN_STATUSES: &[(&str, PlanStatus)] = &[
    ("pending", PlanStatus::Pending),
    ("in_progress", PlanStatus::InProgress),
    ("completed", PlanStatus::Completed),
];

const SETTLED_OUTCOMES: &[(&str, SettledOutcome)] = &[
    ("denied", SettledOutcome::Denied),
    ("ask", SettledOutcome::Ask),
];

const ATTENTION_REASONS: &[(&str, AttentionReason)] = &[
    ("question", AttentionReason::Question),
    ("plan", AttentionReason::Plan),
    ("permission", AttentionReason::Permission),
    ("elicitation", AttentionReason::Elicitation),
];

fn parse_usage(raw: &Object) -> ChatUsage {
    let context = object(raw.get("context"));
    let field = |key: &str| number(context.and_then(|context| context.get(key)));
    let limits = array(raw.get("rateLimits"))
        .map(Vec::as_slice)
        .unwrap_or_default();
    ChatUsage {
        context_tokens: field("tokens"),
        context_window: field("window"),
        context_percent: field("percent"),
        rate_limits: limits
            .iter()
            .take(MAX_RATE_LIMITS)
            .filter_map(|limit| {
                let limit = limit.as_object()?;
                Some(RateLimit {
                    kind: name(limit.get("kind"))?,
                    percent_used: number(limit.get("percentUsed"))?,
                    resets_at: name(limit.get("resetsAt")),
                })
            })
            .collect(),
        cost_usd: object(raw.get("cost")).and_then(|cost| number(cost.get("usd"))),
    }
}

fn parse_plan(raw: Option<&Value>) -> Vec<PlanItem> {
    let items = array(raw).map(Vec::as_slice).unwrap_or_default();
    items
        .iter()
        .take(MAX_PLAN_ITEMS)
        .filter_map(|item| {
            let item = item.as_object()?;
            let content =
                text(item.get("content"), MAX_PLAN_UNITS).filter(|text| !text.is_empty())?;
            Some(PlanItem {
                content,
                status: one_of(item.get("status"), PLAN_STATUSES)?,
            })
        })
        .collect()
}

fn parse_commands(raw: Option<&Value>) -> Vec<SlashCommand> {
    let items = array(raw).map(Vec::as_slice).unwrap_or_default();
    items
        .iter()
        .take(MAX_COMMANDS)
        .filter_map(|item| {
            let item = item.as_object()?;
            Some(SlashCommand {
                name: name(item.get("name"))?,
                description: text_or_empty(item.get("description"), MAX_DESCRIPTION_UNITS),
            })
        })
        .collect()
}

fn parse_in_flight(items: &[Value]) -> Vec<InFlightTask> {
    items
        .iter()
        .take(MAX_IN_FLIGHT)
        .filter_map(|item| {
            let item = item.as_object()?;
            Some(InFlightTask {
                id: name(item.get("id"))?,
                task_type: name(item.get("type")).unwrap_or_default(),
                description: text_or_empty(item.get("description"), MAX_TASK_LINE_UNITS),
                command: text_or_empty(item.get("command"), MAX_TASK_LINE_UNITS),
                detail: name(item.get("detail")).unwrap_or_default(),
            })
        })
        .collect()
}

fn parse_context(raw: &Object) -> Option<BridgeEvent> {
    let total = number(raw.get("total"))?;
    let max = number(raw.get("max"))?;
    let categories = array(raw.get("categories"))?
        .iter()
        .take(MAX_CATEGORIES)
        .filter_map(|item| {
            let item = item.as_object()?;
            Some(ContextCategory {
                name: name(item.get("name"))?,
                tokens: number(item.get("tokens"))?,
                kind: name(item.get("kind")).unwrap_or_default(),
            })
        })
        .collect();
    Some(BridgeEvent::Context {
        model: name(raw.get("model")).unwrap_or_default(),
        total,
        max,
        percent: number(raw.get("percent")).unwrap_or_default(),
        categories,
    })
}

/// What the plugin adds to a turn's end. A number out of bounds is left out, never the end.
fn parse_turn_end(raw: &Object) -> Option<BridgeEvent> {
    let usage = object(raw.get("usage")).and_then(|usage| {
        Some(TurnUsage {
            input: count(usage.get("input"))?,
            output: count(usage.get("output"))?,
            cache_read: count(usage.get("cacheRead"))?,
            cache_write: count(usage.get("cacheWrite"))?,
        })
    });
    Some(BridgeEvent::TurnEnd {
        turn: name(raw.get("turn"))?,
        reason: name(raw.get("reason"))?,
        detail: text_or_empty(raw.get("detail"), MAX_DETAIL_UNITS),
        duration_ms: count(raw.get("durationMs")),
        usage,
        cost_usd: number(raw.get("costUsd")).filter(|cost| *cost >= 0.0),
        is_cut: is_true(raw.get("isCut")),
    })
}

fn parse_tool_end(raw: &Object) -> Option<BridgeEvent> {
    let id = name(raw.get("id"))?;
    let is_error = is_true(raw.get("isError"));
    let agent = name(raw.get("agent"));
    // Only the main loop's own calls that ended well carry details, as the plugin sends them.
    let detail = if is_error || agent.is_some() {
        None
    } else {
        parse_tool_detail(raw.get("detail"))
    };
    let task = object(raw.get("task")).and_then(|task| {
        Some(LaunchedTask {
            id: name(task.get("id"))?,
            name: text_or_empty(task.get("name"), MAX_NAME_UNITS),
        })
    });
    let worktree = object(raw.get("worktree")).and_then(|worktree| {
        Some(WorktreeRef {
            path: guest_path(worktree.get("path"))?,
            branch: branch(worktree.get("branch")),
        })
    });
    Some(BridgeEvent::ToolEnd {
        id,
        is_error,
        text: long_text(raw.get("text")).unwrap_or_default(),
        agent,
        task,
        worktree,
        detail,
    })
}

/// Drawn on one line: whatever separates words there becomes a space.
fn parse_suggestion(raw: &Object) -> Option<BridgeEvent> {
    let text = text(raw.get("text"), MAX_SUGGESTION_UNITS)?;
    let mut line = String::with_capacity(text.len());
    let mut is_gap = false;
    for c in text.chars() {
        if c.is_control() || is_js_space(c) {
            is_gap = true;
            continue;
        }
        if is_gap && !line.is_empty() {
            line.push(' ');
        }
        is_gap = false;
        line.push(c);
    }
    let line = js_trim(&line);
    (!line.is_empty()).then(|| BridgeEvent::Suggestion {
        text: line.to_owned(),
    })
}

fn turn_block_text(raw: &Object) -> Option<(String, String, String)> {
    Some((
        name(raw.get("turn"))?,
        name(raw.get("block"))?,
        long_text(raw.get("text"))?,
    ))
}

pub(crate) fn parse_event(raw: Option<&Value>) -> Option<BridgeEvent> {
    let raw = object(raw)?;
    let kind = raw.get("kind").and_then(Value::as_str).unwrap_or_default();
    Some(match kind {
        "user" => BridgeEvent::User {
            text: long_text(raw.get("text"))?,
            origin: name(raw.get("origin")).unwrap_or_default(),
            images: number(raw.get("images")).map_or(0, |images| clamp_count(images, u32::MAX)),
        },
        "turn_start" => BridgeEvent::TurnStart {
            turn: name(raw.get("turn"))?,
            session: session_id(raw.get("session")),
        },
        "text" => {
            let (turn, block, text) = turn_block_text(raw)?;
            BridgeEvent::Text { turn, block, text }
        }
        "thinking" => {
            let (turn, block, text) = turn_block_text(raw)?;
            BridgeEvent::Thinking { turn, block, text }
        }
        "step" => BridgeEvent::Step {
            model: name(raw.get("model"))?,
            effort: name(raw.get("effort")),
        },
        "tokens" => BridgeEvent::Tokens {
            output: number(raw.get("output")).filter(|output| *output >= 0.0)?,
        },
        "usage" => BridgeEvent::Usage {
            usage: parse_usage(raw),
        },
        "plan" => BridgeEvent::Plan {
            items: parse_plan(raw.get("items")),
        },
        "commands" => BridgeEvent::Commands {
            list: parse_commands(raw.get("list")),
        },
        "models" => BridgeEvent::Models {
            options: array(raw.get("options"))
                .map(Vec::as_slice)
                .unwrap_or_default()
                .iter()
                .take(MAX_MODELS)
                .filter_map(|option| name(Some(option)))
                .collect(),
        },
        "tool_start" => BridgeEvent::ToolStart {
            id: name(raw.get("id"))?,
            tool: name(raw.get("tool"))?,
            input: raw.get("input").cloned(),
            agent: name(raw.get("agent")),
        },
        "tool_end" => parse_tool_end(raw)?,
        "agent_start" => BridgeEvent::AgentStart {
            tool: name(raw.get("tool")),
            agent: name(raw.get("agent"))?,
            description: text_or_empty(raw.get("description"), MAX_NAME_UNITS),
            agent_type: name(raw.get("type")).unwrap_or_default(),
            is_background: is_true(raw.get("isBackground")),
            parent: name(raw.get("parent")),
        },
        "agent_end" => BridgeEvent::AgentEnd {
            agent: name(raw.get("agent"))?,
            reason: name(raw.get("reason")).unwrap_or_default(),
            answer: text_or_empty(raw.get("answer"), MAX_TASK_TEXT_UNITS),
        },
        "agent_step" => BridgeEvent::AgentStep {
            agent: name(raw.get("agent"))?,
            model: name(raw.get("model"))?,
            effort: name(raw.get("effort")),
        },
        "task_end" => {
            let (task, tool) = (name(raw.get("task")), name(raw.get("tool")));
            if task.is_none() && tool.is_none() {
                return None;
            }
            BridgeEvent::TaskEnd {
                task,
                tool,
                status: name(raw.get("status"))?,
                summary: text_or_empty(raw.get("summary"), MAX_TASK_LINE_UNITS),
                result: text_or_empty(raw.get("result"), MAX_TASK_TEXT_UNITS),
            }
        }
        "task_output" => BridgeEvent::TaskOutput {
            task: name(raw.get("task"))?,
            text: text_or_empty(raw.get("text"), MAX_TASK_TEXT_UNITS),
            is_unreadable: is_true(raw.get("isUnreadable")),
        },
        "user_ref" => BridgeEvent::UserRef {
            reference: session_id(raw.get("ref"))?,
            text: text_or_empty(raw.get("text"), MAX_TASK_LINE_UNITS),
        },
        "user_read" => BridgeEvent::UserRead {
            text: long_text(raw.get("text"))?,
        },
        "compact" => BridgeEvent::Compact {
            is_on: raw.get("isOn")?.as_bool()?,
        },
        "tasks_inflight" => BridgeEvent::TasksInflight {
            tasks: parse_in_flight(array(raw.get("tasks"))?),
        },
        "context" => parse_context(raw)?,
        "command_output" => BridgeEvent::CommandOutput {
            name: name(raw.get("name"))?,
            args: text_or_empty(raw.get("args"), MAX_ARGS_UNITS),
            text: long_text(raw.get("text")).unwrap_or_default(),
        },
        "ultracode" => BridgeEvent::Ultracode {
            is_on: raw.get("isOn")?.as_bool()?,
            text: text_or_empty(raw.get("text"), MAX_ULTRACODE_UNITS),
        },
        "turn_end" => parse_turn_end(raw)?,
        "permission_settled" => BridgeEvent::PermissionSettled {
            id: name(raw.get("id"))?,
            outcome: one_of(raw.get("outcome"), SETTLED_OUTCOMES)?,
            reason: text_or_empty(raw.get("reason"), MAX_NOTE_UNITS),
        },
        "attention" => BridgeEvent::Attention {
            reason: one_of(raw.get("reason"), ATTENTION_REASONS)?,
            message: text_or_empty(raw.get("message"), MAX_NOTE_UNITS),
            skipped: match raw.get("skipped") {
                None => false,
                skipped => skipped?.as_bool()?,
            },
        },
        "notice" => BridgeEvent::Notice {
            code: name(raw.get("code"))?,
            detail: text_or_empty(raw.get("detail"), MAX_DETAIL_UNITS),
        },
        "cwd" => BridgeEvent::Cwd {
            cwd: guest_path(raw.get("cwd"))?,
        },
        "company_announcements" => parse_company_announcements(raw)?,
        "agent_worktree" => BridgeEvent::AgentWorktree {
            agent: name(raw.get("agent"))?,
            path: guest_path(raw.get("path"))?,
            branch: branch(raw.get("branch")),
        },
        "gap" => BridgeEvent::Gap {
            lost: number(raw.get("lost"))?,
        },
        "suggestion" => parse_suggestion(raw)?,
        _ => return parse_mode_event(raw).or_else(|| parse_mcp_event(raw)),
    })
}
