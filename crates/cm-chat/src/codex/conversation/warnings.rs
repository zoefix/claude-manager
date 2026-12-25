//! What the server warns of, such as a setting it does not know: a line in the conversation,
//! once, however often it is said.

use cm_chat_proto::ItemBody;
use serde_json::Value;

use super::CodexConversation;
use super::emit::with_detail;
use crate::codex::notices::{WARNING, fallback_of, warning_in};

/// Warnings kept in mind.
const KEPT: usize = 50;

impl CodexConversation {
    pub(super) fn on_warning(&mut self, params: &Value) {
        let Some(said) = warning_in(params) else {
            return;
        };
        if self.warned.iter().any(|known| known == said) {
            return;
        }
        self.warned.push(said.to_owned());
        if self.warned.len() > KEPT {
            self.warned.remove(0);
        }
        let params = with_detail(said);
        let fallback = fallback_of(&ItemBody::Notice {
            code: WARNING.to_owned(),
            params: params.clone(),
        });
        let id = self.next_item_id("notice");
        self.add_told_notice(id, WARNING, params, fallback);
    }
}
