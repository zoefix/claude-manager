//! What the desktop shows beside the conversation: how full the context is, the account's limits,
//! the plan, the MCP servers; and the command a hook turned away.

mod blocked;
mod panel;
mod tokens;
mod windows;

use cm_chat_proto::desktop::{DesktopUsage, DesktopUsageLimit};
use cm_chat_proto::{Timestamp, TurnTokens};
use serde_json::Value;

pub(crate) use blocked::{blocked_row, refused_message};
pub(crate) use panel::{listed_server, mcp_server_of, plan_of, server_name};
use tokens::Tokens;
use windows::Windows;

/// What the conversation has used, as the server's notifications told.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Usage {
    tokens: Tokens,
    windows: Windows,
}

impl Usage {
    /// `thread/tokenUsage/updated` of the conversation itself, not of a subagent; whether what
    /// [`Self::view`] gives changed.
    pub(crate) fn on_tokens(&mut self, params: &Value) -> bool {
        let before = self.view();
        if let Some(usage) = params.get("tokenUsage") {
            self.tokens.hear(usage);
        }
        self.view() != before
    }

    /// `account/rateLimits/updated`: only what changed comes, the rest stands.
    pub(crate) fn on_limits(&mut self, params: &Value) -> bool {
        let before = self.view();
        if let Some(limits) = params.get("rateLimits") {
            self.windows.hear(limits);
        }
        self.view() != before
    }

    pub(crate) fn view(&self) -> Option<DesktopUsage> {
        let rate_limits = self.windows.view();
        let context = self.tokens.context();
        if context.is_none() && rate_limits.is_empty() {
            return None;
        }
        Some(DesktopUsage {
            context_tokens: context.map(|tokens| tokens as f64),
            context_window: self.tokens.window().map(|tokens| tokens as f64),
            context_percent: self.tokens.percent(),
            rate_limits,
            cost_usd: None,
        })
    }

    /// A turn begins: what it takes counts from here.
    pub(crate) fn begin_turn(&mut self) {
        self.tokens.begin_turn();
    }

    /// What the turn that runs, or ran last, took; none when nothing was told of it.
    pub(crate) fn turn_tokens(&self) -> Option<TurnTokens> {
        self.tokens.of_turn()
    }

    /// The limit that is used up, the one that ends last; none while none is known to be.
    pub(crate) fn used_up(&self, now: Timestamp) -> Option<DesktopUsageLimit> {
        self.windows.used_up(now)
    }
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::desktop::DesktopRateLimit;
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    #[test]
    fn shows_nothing_until_something_is_told() {
        let mut usage = Usage::default();
        assert_eq!(usage.view(), None);
        for odd in [
            Value::Null,
            json!({}),
            json!([1]),
            json!({ "tokenUsage": 3 }),
        ] {
            assert!(!usage.on_tokens(&odd), "{odd}");
            assert!(!usage.on_limits(&odd), "{odd}");
        }
        assert_eq!(usage.view(), None);
        assert_eq!(usage.turn_tokens(), None);
    }

    #[test]
    fn puts_the_context_and_the_limits_together() {
        let mut usage = Usage::default();
        let count = json!({
            "totalTokens": 18,
            "inputTokens": 11,
            "cachedInputTokens": 0,
            "cacheWriteInputTokens": 0,
            "outputTokens": 7,
            "reasoningOutputTokens": 0,
        });
        let tokens = json!({
            "threadId": "th",
            "turnId": "t",
            "tokenUsage": { "total": count, "last": count, "modelContextWindow": 258_400 },
        });
        assert!(usage.on_tokens(&tokens));
        assert!(!usage.on_tokens(&tokens), "told twice");

        let limits = json!({ "rateLimits": {
            "limitId": "codex",
            "limitName": null,
            "normalModelSlug": null,
            "primary": { "usedPercent": 64, "windowDurationMins": 300, "resetsAt": 1_798_025_311 },
            "secondary": null,
            "credits": null,
            "individualLimit": null,
            "spendControlReached": null,
            "planType": null,
            "rateLimitReachedType": null,
        } });
        assert!(usage.on_limits(&limits));
        assert!(!usage.on_limits(&limits), "told twice");
        assert_eq!(
            usage.view(),
            Some(DesktopUsage {
                context_tokens: Some(18.0),
                context_window: Some(258_400.0),
                context_percent: Some(0.0),
                rate_limits: vec![DesktopRateLimit {
                    kind: "five_hour".to_owned(),
                    percent_used: 64.0,
                    resets_at: Some("2026-12-23T11:28:31Z".to_owned()),
                }],
                cost_usd: None,
            })
        );
    }
}
