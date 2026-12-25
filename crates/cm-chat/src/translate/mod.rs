//! Bridge events into the chat contract, where `protocol.md`'s 對照表 makes that a matter of
//! the event alone. Ids, `order`, `at`, groups of calls, queues, status and controls need the
//! conversation's state, and are the reducer's.

mod card;
mod cut;
mod host_command;
mod label;
mod limit;
mod sub_session;
mod tool;
mod turn;

pub use card::{
    PLAN_FOLLOW_MODES, attention_of, bridge_answer, cancelled_state, card_item_id, need_of,
    offered_options, pending_card, settled_state,
};
pub use cut::PLUGIN_INPUT_CHARS;
pub use host_command::{
    HOST_JOB_START, HOST_RUN, ended_server_tool, how_it_left, left_with_one, moved_to_task,
};
pub use label::{answer_from_label, answer_label, label_words};
pub use limit::used_up_limit;
pub use sub_session::{
    MAX_SUB_SESSION_TASK_CHARS, MAX_SUB_SESSION_TITLE_CHARS, SubSessionOutcome, is_starting,
    named_agent, starting, sub_session_ask, sub_session_ask_of, title_line,
};
pub use tool::{
    ToolOutcome, ToolTarget, ended_call, is_isolation_refusal, started_call, tool_category,
    tool_target,
};
pub use turn::{
    TurnEnding, attention_need, block_item_id, command_item, ending_of, notice_of, turn_end_reason,
    turn_ended, user_body,
};
