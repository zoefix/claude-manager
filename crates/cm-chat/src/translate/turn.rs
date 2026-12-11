//! Turns, messages, notices and endings (`protocol.md`, 對照表: `turn_end`, `user`, `text`,
//! `notice`／`gap`, `attention`, `command_output`, `failed`).

use std::collections::BTreeMap;

use cm_chat_proto::limits::{self, MAX_USER_ITEM_BYTES};
use cm_chat_proto::{
    AttentionReason, CardState, ChatEndReason, ChatEventBody, ChatImage, ChatNeed, ItemBody,
    ToolState, TurnEndReason, TurnTokens, Usd, notice,
};

use crate::wire::{self, BridgeEvent, BridgeMessage};

/// The CLI's word for how a turn ended.
pub fn turn_end_reason(reason: &str) -> TurnEndReason {
    match reason {
        "error" => TurnEndReason::Error,
        "aborted" => TurnEndReason::Stopped,
        _ => TurnEndReason::Done,
    }
}

/// What a turn's end adds, and what becomes of what it left open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnEnding {
    pub reason: TurnEndReason,
    /// `turn_error` or `turn_stopped`, before the end itself.
    pub notice: Option<ItemBody>,
    /// The `TurnEnd` item with the CLI's numbers. Its files, and the duration and tokens the CLI
    /// did not give, come from the turn's calls and status, which the reducer holds.
    pub end: ItemBody,
    /// What a call still running becomes.
    pub open_calls: ToolState,
    /// What a card still waiting becomes.
    pub open_cards: CardState,
}

pub fn turn_ended(event: &BridgeEvent) -> Option<TurnEnding> {
    let BridgeEvent::TurnEnd {
        reason,
        detail,
        duration_ms,
        usage,
        cost_usd,
        ..
    } = event
    else {
        return None;
    };
    let reason = turn_end_reason(reason);
    let notice = match reason {
        TurnEndReason::Error => Some(notice_body(
            notice::TURN_ERROR,
            Some((notice::DETAIL, detail)),
        )),
        TurnEndReason::Stopped => Some(notice_body(notice::TURN_STOPPED, None)),
        _ => None,
    };
    Some(TurnEnding {
        reason,
        notice,
        end: ItemBody::TurnEnd {
            reason,
            files: Vec::new(),
            duration_ms: duration_ms.map(|ms| u32::try_from(ms).unwrap_or(u32::MAX)),
            tokens: usage.map(|usage| TurnTokens {
                input: usage.input,
                output: usage.output,
                cache_read: usage.cache_read,
                cache_write: usage.cache_write,
            }),
            cost_usd: cost_usd
                .filter(|cost| cost.is_finite() && *cost >= 0.0)
                .map(Usd),
        },
        open_calls: if reason == TurnEndReason::Stopped {
            ToolState::Stopped
        } else {
            ToolState::Error
        },
        open_cards: CardState::Cancelled,
    })
}

fn notice_body(code: &str, param: Option<(&str, &str)>) -> ItemBody {
    let params = param
        .filter(|(_, value)| !value.is_empty())
        .map(|(key, value)| BTreeMap::from([(key.to_owned(), value.to_owned())]))
        .unwrap_or_default();
    ItemBody::Notice {
        code: code.to_owned(),
        params,
    }
}

/// The notice an event is shown as. The plugin's `notice` reaches the conversation only with a
/// code the viewers word: today `submit_failed`.
pub fn notice_of(event: &BridgeEvent) -> Option<ItemBody> {
    match event {
        BridgeEvent::Notice { code, detail } if code == notice::SUBMIT_FAILED => Some(notice_body(
            notice::SUBMIT_FAILED,
            Some((notice::DETAIL, detail)),
        )),
        BridgeEvent::Gap { lost } => Some(notice_body(
            notice::EVENTS_LOST,
            Some((notice::LOST, &lost.to_string())),
        )),
        _ => None,
    }
}

/// A slash command's output as its own item. `/clear`, `/model` and `/effort` are not: what
/// they mean turns on the conversation's state.
pub fn command_item(event: &BridgeEvent) -> Option<ItemBody> {
    match event {
        BridgeEvent::CommandOutput { name, text, .. }
            if !matches!(name.as_str(), "clear" | "model" | "effort") =>
        {
            Some(ItemBody::Command {
                name: name.clone(),
                text: text.clone(),
            })
        }
        _ => None,
    }
}

/// What the CLI waits for in the terminal, which a viewer can only point the person to.
pub fn attention_need(event: &BridgeEvent) -> Option<ChatNeed> {
    let BridgeEvent::Attention { reason, .. } = event else {
        return None;
    };
    Some(ChatNeed::Terminal {
        reason: match reason {
            wire::AttentionReason::Question => AttentionReason::Question,
            wire::AttentionReason::Plan => AttentionReason::Plan,
            wire::AttentionReason::Permission => AttentionReason::Permission,
            wire::AttentionReason::Elicitation => AttentionReason::Elicitation,
        },
        is_expired: false,
        prompt: None,
    })
}

/// The bridge's `failed`: the conversation's log ends.
pub fn ending_of(message: &BridgeMessage) -> Option<ChatEventBody> {
    matches!(message, BridgeMessage::Failed { .. }).then_some(ChatEventBody::Ended {
        reason: ChatEndReason::Failed,
    })
}

/// The item id of a streamed text or thinking block. Whether a piece starts the item or is
/// appended to it is the reducer's to know.
pub fn block_item_id(event: &BridgeEvent) -> Option<String> {
    match event {
        BridgeEvent::Text { turn, block, .. } => Some(format!("text-{turn}-{block}")),
        BridgeEvent::Thinking { turn, block, .. } => Some(format!("think-{turn}-{block}")),
        _ => None,
    }
}

/// A person's message as an item. Which images it carries, and whether it came from the queue,
/// are the reducer's; with images, the CLI's `[Image #N]` markers go, as the thumbnails say it.
pub fn user_body(text: &str, images: Vec<ChatImage>, from_queue: bool) -> ItemBody {
    let shown = if images.is_empty() {
        text.to_owned()
    } else {
        without_image_markers(text)
    };
    let bounded = limits::bound_text(&shown, MAX_USER_ITEM_BYTES, usize::MAX);
    ItemBody::User {
        text: bounded.text,
        text_total: bounded.total,
        images,
        from_queue,
        is_automatic: false,
        is_report: cm_chat_proto::is_report_text(&shown),
        reference: None,
    }
}

/// `text` without `[Image #N]` and the white space after each.
fn without_image_markers(text: &str) -> String {
    let mut kept = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("[Image #") {
        let after = &rest[start + "[Image #".len()..];
        let digits = after.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 && after[digits..].starts_with(']') {
            kept.push_str(&rest[..start]);
            rest = after[digits + 1..].trim_start();
        } else {
            kept.push_str(&rest[..start + 1]);
            rest = &rest[start + 1..];
        }
    }
    kept.push_str(rest);
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_image_markers_out_of_a_message_with_images() {
        assert_eq!(
            without_image_markers("[Image #1] look\n[Image #12]  here"),
            "look\nhere"
        );
        assert_eq!(
            without_image_markers("[Image #x] [Image #] keep"),
            "[Image #x] [Image #] keep"
        );
    }
}
