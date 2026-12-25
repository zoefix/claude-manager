//! The server loses the model's answer and asks for it again by itself: `error` with
//! `willRetry`. A row says so while it lasts, as it may last for as long as the network is gone,
//! and that what was said until then was never said to its end. The history keeps none of it.

use cm_chat_proto::{ItemBody, notice};
use serde_json::Value;

use super::CodexConversation;
use super::emit::with_detail;
use crate::codex::wire::text;
use crate::codex::words;

/// The code of the notice that says so.
const RETRYING: &str = "codex_retrying";
/// Its value for how it went: `retrying`, `recovered`, or `over` with the turn.
const STATE: &str = "state";
/// Its value, `true`, where the reply before it was cut short.
const HALF_SAID: &str = "half_said";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Retrying {
    row: String,
    /// The reply before it was cut short.
    is_half_said: bool,
}

impl CodexConversation {
    pub(super) fn on_error(&mut self, params: &Value) {
        let Some(error) = params.get("error") else {
            return;
        };
        if params.get("willRetry") != Some(&Value::Bool(true)) {
            self.turn.error = Some(error.clone());
            return;
        }
        let turn = text(params, "turnId").unwrap_or_default();
        let main = self.main.clone();
        if !self.goes_on(&main, turn) {
            return;
        }
        let detail = text(error, "message").unwrap_or_default().to_owned();
        if let Some(retrying) = &self.retrying {
            let (row, words) = (
                retrying.row.clone(),
                words::retrying(retrying.is_half_said, &detail),
            );
            self.change_retry(&row, notice::DETAIL, &detail, Some(words));
            return;
        }
        self.close_streams();
        let last = self.items.iter().next_back().map(|entry| &entry.item.body);
        let is_half_said = matches!(last, Some(ItemBody::Assistant { .. }));
        let row = self.next_item_id("retry");
        let words = words::retrying(is_half_said, &detail);
        let mut params = with_detail(&detail);
        params.insert(STATE.to_owned(), "retrying".to_owned());
        if is_half_said {
            params.insert(HALF_SAID.to_owned(), "true".to_owned());
        }
        self.add_told_notice(row.clone(), RETRYING, params, Some(words));
        self.turn.has_rows = true;
        self.retrying = Some(Retrying { row, is_half_said });
    }

    /// The model goes on: the connection is back.
    pub(super) fn recovered(&mut self) {
        if let Some(retrying) = self.retrying.take() {
            let words = words::recovered(retrying.is_half_said);
            self.change_retry(&retrying.row, STATE, "recovered", Some(words));
        }
    }

    /// The turn ended while the server still tried: its end says why.
    pub(super) fn recovery_over(&mut self) {
        if let Some(retrying) = self.retrying.take() {
            let words = retrying.is_half_said.then(words::half_said);
            self.change_retry(&retrying.row, STATE, "over", words);
        }
    }

    fn change_retry(&mut self, row: &str, name: &str, value: &str, words: Option<String>) {
        self.change_item(row, |entry| {
            if let ItemBody::Notice { params, .. } = &mut entry.item.body {
                params.insert(name.to_owned(), value.to_owned());
            }
            entry.item.fallback = words;
        });
    }
}
