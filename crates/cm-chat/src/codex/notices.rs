//! What the engine tells by codes of its own that come of the server's words, and their plain
//! words for a viewer that does not know a code.

use std::collections::BTreeMap;

use cm_chat_proto::limits::cut_chars;
use cm_chat_proto::{ItemBody, notice};
use serde_json::Value;

use super::wire::text;
use super::{plan, words};

/// The conversation is a summary to the model from there on.
const COMPACTED: &str = "codex_compacted";
/// A warning of the server's, in its own words.
pub(super) const WARNING: &str = "codex_warning";
const MAX_WARNING_CHARS: usize = 1000;
/// How the server warns of what the app itself switched on.
const OF_THE_APP: &str = "Under-development features enabled:";

pub(super) fn compacted() -> ItemBody {
    ItemBody::Notice {
        code: COMPACTED.to_owned(),
        params: BTreeMap::new(),
    }
}

/// Whether a row only marks a place in the conversation: a turn of nothing else is no turn to
/// tell the end of.
pub(super) fn is_mark(body: &ItemBody) -> bool {
    matches!(body, ItemBody::Notice { code, .. } if code == COMPACTED)
}

/// The words of `warning` for the person; none where there is nothing they could do about it.
pub(super) fn warning_in(params: &Value) -> Option<&str> {
    let said = text(params, "message")?.trim();
    let is_wanted = !said.is_empty() && !said.starts_with(OF_THE_APP);
    is_wanted.then(|| cut_chars(said, MAX_WARNING_CHARS))
}

pub(super) fn fallback_of(body: &ItemBody) -> Option<String> {
    let ItemBody::Notice { code, params } = body else {
        return None;
    };
    match code.as_str() {
        COMPACTED => Some(words::compacted()),
        WARNING => params.get(notice::DETAIL).map(|said| words::warned(said)),
        _ => plan::fallback_of(body),
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    #[test]
    fn a_warning_is_told_in_the_servers_words() {
        let ignored = "Codex is ignoring 1 unrecognized configuration setting.\n  user: `x`";
        let given = json!({ "threadId": "t", "message": format!(" {ignored}\n") });
        assert_eq!(warning_in(&given), Some(ignored));
        let long = json!({ "message": "字".repeat(5000) });
        let told = warning_in(&long).map(|told| told.chars().count());
        assert_eq!(told, Some(MAX_WARNING_CHARS));
        for nothing in [
            json!({ "message": "Under-development features enabled: one, two. And so on." }),
            json!({ "message": " " }),
            json!({ "message": null }),
            json!({}),
        ] {
            assert_eq!(warning_in(&nothing), None, "{nothing}");
        }
    }

    #[test]
    fn has_plain_words_for_viewers_that_do_not_know_the_code() {
        let warning = ItemBody::Notice {
            code: WARNING.to_owned(),
            params: BTreeMap::from([(notice::DETAIL.to_owned(), "Mind the gap".to_owned())]),
        };
        let told = fallback_of(&warning).expect("words");
        assert!(told.contains("Mind the gap"), "{told}");
        assert!(fallback_of(&compacted()).is_some_and(|told| !told.is_empty()));
        assert!(fallback_of(&plan::yes()).is_some());
        assert!(is_mark(&compacted()) && !is_mark(&warning) && !is_mark(&plan::yes()));
        let other = ItemBody::Notice {
            code: "turn_stopped".to_owned(),
            params: BTreeMap::new(),
        };
        assert!(fallback_of(&other).is_none() && !is_mark(&other));
    }
}
