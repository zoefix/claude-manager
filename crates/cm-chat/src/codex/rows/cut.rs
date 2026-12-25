//! Texts the relay cut in their middle to get a line through. What is left of one looks whole, so
//! a mark stands where something is missing.

use std::borrow::Cow;

use serde_json::Value;

use crate::codex::patch::kept_ends;
use crate::codex::wire::{list, text};

/// As in what an item keeps of a tool's long output.
pub(super) const MARK: &str = "\n…\n";

/// `item` with a mark in every text of its that the relay cut.
pub(super) fn marked(item: &Value) -> Cow<'_, Value> {
    let mut marked = Cow::Borrowed(item);
    for at in list(item, "_cut").iter().filter_map(|cut| text(cut, "at")) {
        let Some(kept) = item.pointer(at).and_then(Value::as_str) else {
            continue;
        };
        let (start, end) = kept_ends(kept);
        if let Some(text) = marked.to_mut().pointer_mut(at) {
            *text = Value::from(format!("{start}{MARK}{end}"));
        }
    }
    marked
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;
    use crate::codex::rows::tests::{OVER, call, item, only, with};

    #[test]
    fn a_text_with_a_hole_in_it_never_looks_whole() {
        let content = json!([{ "type": "text", "text": "一二三四五六" }]);
        let cut = json!([{ "at": "/content/0/text", "total": 900 }]);
        let given = item("userMessage", "u1", json!({ "content": content }));
        assert!(matches!(marked(&given), Cow::Borrowed(_)));
        let given = with(given, json!({ "_cut": cut }));
        let whole = marked(&given);
        assert_eq!(whole["content"][0]["text"], "一二三四\n…\n五六");
        assert_eq!(whole["_cut"], given["_cut"]);

        let given = item(
            "commandExecution",
            "c1",
            json!({
                "command": "/bin/bash -lc 'cat notes.txt'",
                "status": "completed",
                "exitCode": 0,
                "aggregatedOutput": "one\ntwo last\n",
                "_cut": [{ "at": "/aggregatedOutput", "total": 5000 }],
            }),
        );
        let row = only(&given, OVER);
        assert_eq!(call(&row).output.as_deref(), Some("one\ntwo \n…\nlast\n"));
        assert_eq!(call(&row).output_total, Some(5000));
    }

    #[test]
    fn what_was_cut_otherwise_stays_as_it_is() {
        for cut in [
            json!([{ "at": "/content", "total": 900 }]),
            json!([{ "at": "/nowhere", "total": 900 }]),
            json!([{ "at": "", "total": 900 }]),
            json!([{ "total": 900 }, null, 3]),
            json!("odd"),
        ] {
            let given = item(
                "aKindOfLaterOn",
                "k1",
                json!({ "content": ["a"], "_cut": cut }),
            );
            assert_eq!(*marked(&given), given);
        }
    }
}
