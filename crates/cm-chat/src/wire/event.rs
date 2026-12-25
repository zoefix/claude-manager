//! The plugin's events, as the bridge forwards them in `{"type":"event","event":…}`. They
//! serialize to the shape the desktop's parser gave them, which the tests compare against.

use serde::Serialize;
use serde_json::Value;

use super::detail::ToolDetail;
use super::mcp::McpServerState;

fn is_false(value: &bool) -> bool {
    !value
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum BridgeEvent {
    User {
        text: String,
        origin: String,
        images: u32,
    },
    TurnStart {
        turn: String,
        session: Option<String>,
    },
    Text {
        turn: String,
        block: String,
        text: String,
    },
    Thinking {
        turn: String,
        block: String,
        text: String,
    },
    Step {
        model: String,
        effort: Option<String>,
    },
    Tokens {
        output: f64,
    },
    Usage {
        usage: ChatUsage,
    },
    Plan {
        items: Vec<PlanItem>,
    },
    Commands {
        list: Vec<SlashCommand>,
    },
    Models {
        options: Vec<String>,
    },
    ToolStart {
        id: String,
        tool: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        input: Option<Value>,
        agent: Option<String>,
    },
    ToolEnd {
        id: String,
        is_error: bool,
        text: String,
        agent: Option<String>,
        /// The call only started something that goes on in the background.
        task: Option<LaunchedTask>,
        /// The worktree a call entered, left, or had its subagent work in.
        worktree: Option<WorktreeRef>,
        /// What a main-loop call that ended well gave back, typed.
        #[serde(skip_serializing_if = "Option::is_none")]
        detail: Option<ToolDetail>,
    },
    AgentStart {
        tool: Option<String>,
        agent: String,
        description: String,
        #[serde(rename = "type")]
        agent_type: String,
        is_background: bool,
        /// The agent whose loop spawned it; none from the main loop.
        parent: Option<String>,
    },
    AgentEnd {
        agent: String,
        reason: String,
        answer: String,
    },
    AgentStep {
        agent: String,
        model: String,
        effort: Option<String>,
    },
    TaskEnd {
        task: Option<String>,
        tool: Option<String>,
        status: String,
        summary: String,
        result: String,
    },
    TaskOutput {
        task: String,
        text: String,
        /// There is nothing to read, its file gone or never named: `text` is empty and says
        /// nothing of what the task wrote.
        #[serde(skip_serializing_if = "is_false")]
        is_unreadable: bool,
    },
    /// A person's prompt is now in the session file, under this id.
    UserRef {
        #[serde(rename = "ref")]
        reference: String,
        text: String,
    },
    /// The model reads a prompt from its next request on: one that was folded into the running
    /// turn, or the turn's own.
    UserRead {
        text: String,
    },
    /// The CLI compacts the conversation, or has.
    Compact {
        is_on: bool,
    },
    TasksInflight {
        tasks: Vec<InFlightTask>,
    },
    CommandOutput {
        name: String,
        args: String,
        text: String,
    },
    Ultracode {
        is_on: bool,
        text: String,
    },
    Context {
        model: String,
        total: f64,
        max: f64,
        percent: f64,
        categories: Vec<ContextCategory>,
    },
    /// A main turn ended; the numbers come only when the CLI gave them.
    TurnEnd {
        turn: String,
        reason: String,
        detail: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        duration_ms: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        usage: Option<TurnUsage>,
        #[serde(skip_serializing_if = "Option::is_none")]
        cost_usd: Option<f64>,
        /// Claude Code cut it short by itself, for a prompt that came in before its answer began,
        /// and goes on with both: nobody stopped it.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        is_cut: bool,
    },
    /// Allowed in the view, and the hooks beneath the plugin decided otherwise.
    PermissionSettled {
        id: String,
        outcome: SettledOutcome,
        reason: String,
    },
    /// Claude Code waits in the terminal for something the view was not given.
    Attention {
        reason: AttentionReason,
        message: String,
        /// The plugin's own hook for the prompt never ran: another plugin sent it past.
        skipped: bool,
    },
    Notice {
        code: String,
        detail: String,
    },
    Cwd {
        cwd: String,
    },
    CompanyAnnouncements {
        texts: Vec<String>,
        is_from_organization: bool,
    },
    AgentWorktree {
        agent: String,
        path: String,
        branch: Option<String>,
    },
    Gap {
        lost: f64,
    },
    /// Claude Code's guess at the next prompt, on one line.
    Suggestion {
        text: String,
    },
    /// What became of a `fill_prompt`; no refusal when it filled the box.
    PromptFilled {
        request_id: String,
        is_filled: bool,
        refusal: Option<FillRefusal>,
    },
    TaskStop {
        request_id: String,
        task: String,
        ok: bool,
        text: String,
    },
    /// `/fast` ran: asked for (`requestId`) or typed (none); `setting` as merged afterwards.
    Fast {
        request_id: Option<String>,
        is_on: Option<bool>,
        text: String,
        setting: Option<bool>,
    },
    /// `/output-style` ran for the view: `current` is the style in force, none for the default.
    OutputStyle {
        request_id: String,
        name: String,
        current: Option<String>,
        text: String,
    },
    /// The session's model, after the view's `/model` or a switch made anywhere else.
    Model {
        request_id: Option<String>,
        model: Option<String>,
        text: String,
        /// The switch let the prompt cache go: the next request reads the whole conversation.
        #[serde(skip_serializing_if = "is_false")]
        is_cache_warm: bool,
        /// The CLI switched by itself, as to a fallback: nobody chose it.
        #[serde(skip_serializing_if = "is_false")]
        is_auto: bool,
    },
    /// The effort the CLI set, by its own word; `auto` leaves it to the model.
    Effort {
        request_id: Option<String>,
        level: Option<String>,
        text: String,
    },
    Modes {
        fast: Option<bool>,
        output_style: Option<String>,
        output_styles: Vec<String>,
        is_style_list_complete: bool,
        is_style_locked: bool,
    },
    Mcp {
        servers: Vec<McpServerState>,
    },
    /// What the CLI said to the view's `/mcp reconnect`.
    McpReconnect {
        request_id: String,
        server: String,
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatUsage {
    pub context_tokens: Option<f64>,
    pub context_window: Option<f64>,
    pub context_percent: Option<f64>,
    pub rate_limits: Vec<RateLimit>,
    pub cost_usd: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RateLimit {
    pub kind: String,
    pub percent_used: f64,
    pub resets_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PlanItem {
    pub content: String,
    pub status: PlanStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanStatus {
    Pending,
    InProgress,
    Completed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SlashCommand {
    pub name: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LaunchedTask {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WorktreeRef {
    pub path: String,
    pub branch: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct InFlightTask {
    pub id: String,
    #[serde(rename = "type")]
    pub task_type: String,
    pub description: String,
    pub command: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ContextCategory {
    pub name: String,
    pub tokens: f64,
    pub kind: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnUsage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SettledOutcome {
    Denied,
    Ask,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AttentionReason {
    Question,
    Plan,
    Permission,
    Elicitation,
}

/// Why the plugin did not fill the terminal's box. `Unknown` is a word of the wire: a refusal
/// with no reason, or a call that failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FillRefusal {
    Dialog,
    NoComposer,
    Draft,
    /// The box is empty, where it was to hold given words.
    Absent,
    Unknown,
}
