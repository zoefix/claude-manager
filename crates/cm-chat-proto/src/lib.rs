//! The chat contract: what the daemon, which owns chat conversations, says to the viewers that
//! show them (the desktop app and the phone), and what they ask of it. See
//! `docs/daemon-chat/protocol.md`.
//!
//! Version tolerance runs one way. What the daemon sends decodes leniently: a kind this side does
//! not know becomes `Unknown` (an item keeps its `fallback` text), and an event or item whose body
//! cannot be read still keeps its `seq` or `id`. What a viewer sends is parsed strictly through
//! [`parse_request`]: unknown fields, kinds and values are refused.
//!
//! Sizes are UTF-8 bytes where the design says KiB or MiB, and characters (Unicode scalar values)
//! where it counts 字.
//!
//! [`desktop`] is the desktop's own extension: none of it is conversation data, and a phone
//! never receives or sends its types. Since the phone's second contract version a phone reads
//! what of it it may through the remote API's own panel, which the daemon makes field by field
//! (`docs/daemon-chat/remote.md`, 第二期契約).

mod card;
mod codex;
mod command;
mod crew_call;
pub mod desktop;
mod engine;
mod event;
mod id;
mod item;
mod lenient;
pub mod limits;
mod list;
mod provider;
mod redact;
mod request;
mod rights;
mod shape;
mod status;
mod tool;
mod upload;
mod validate;
mod version;

pub use card::{
    Card, CardAnswer, CardAsk, CardPlace, CardState, CardWords, OptionKind, OptionScope, Overruled,
    PermissionDecision, PermissionOption, PlanDecision, Question, QuestionAnswer, QuestionOption,
    SubSessionRefusal, ViewerKind, ViewerRef,
};
pub use codex::{CodexBlock, CodexProblem};
pub use command::{
    AddChatImage, ChatAction, ChatCommand, ChatCommandResult, ChatImageAdded, ChatStarted,
    ResumeChat, SendWhen, StartChat, TerminalSize, WorktreeStart,
};
pub use crew_call::{
    CrewCall, CrewCallDecided, CrewCallDecision, CrewCallResult, CrewCallTask, CrewTool,
};
pub use engine::{ClaudeEngine, EngineBlock, EngineId, EngineObstacle, EngineStanding};
pub use event::{
    ChatEndReason, ChatEvent, ChatEventBatch, ChatEventBody, ChatOpened, ChatSnapshot, CloseChat,
    KeptCopy, OpenChat,
};
pub use id::{ChatRef, InstanceId, is_session_id};
pub use item::{
    ChatImage, ChatItem, ImageType, ItemBody, REPORT_HEAD, TaskEnd, TurnEndReason, TurnTokens, Usd,
    WorktreeChange, is_report_text, notice,
};
/// The contract's time, re-exported so that its users name the same type.
pub use jiff::Timestamp;
pub use list::{
    ChatImageChunk, ChatImageQuery, ChatItemsPage, ChatItemsQuery, ChatListChanged, ChatListEntry,
    ChatListPage, ChatListQuery, ItemTextPage, ItemTextQuery, MarkChatSeen,
};
pub use provider::Provider;
pub use redact::{StreamRedaction, sees_desktop_fields};
pub use request::{RequestError, ViewerRequest, parse_request};
pub use rights::is_slash_command;
pub use status::{
    AttentionReason, CannotResume, CannotSend, CannotStart, ChatControls, ChatNeed, ChatStatus,
    ConversationState, ModelChoice, ModelTier, PermissionModeId, QueuedMessage, QueuedStage,
    STANDARD_TIER, Switching, TerminalOption, TerminalPrompt,
};
pub use tool::{FileChange, PatchHunk, Source, ToolCall, ToolCategory, ToolDetail, ToolState};
pub use validate::is_level_name;
pub use version::{
    CHAT_PROTOCOL, Capability, ChatHello, ChatHelloReply, Compatibility, MIN_CHAT_PROTOCOL,
};
