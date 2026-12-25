//! What a card, or a notice in the place of one, says in this app's own words: in Chinese, for
//! whoever shows them as they are, and by a code with its values, for a viewer that says the same
//! in the person's language.

use cm_chat_proto::limits::{self, MAX_OTHER_CHARS, MAX_TOOL_INPUT_BYTES, one_line};
use cm_chat_proto::{CardPlace, CardWords};
use serde_json::{Map, Value, json};

use crate::codex::wire;

/// The room for what has a place of its own on a card: a change to a thousand files names each.
const PLACED_BYTES: usize = MAX_TOOL_INPUT_BYTES / 2;

/// Where on the card a line stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    /// Among what is said of the request.
    Description,
    Subject,
    Detail,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Line {
    /// Empty for words of the server's or the model's own.
    pub(crate) code: &'static str,
    pub(crate) values: Map<String, Value>,
    pub(crate) text: String,
    pub(crate) place: Place,
}

impl Line {
    pub(super) fn new(code: &'static str, text: impl Into<String>) -> Self {
        Self {
            code,
            values: Map::new(),
            text: text.into(),
            place: Place::Description,
        }
    }

    /// Words that are not this app's, for nobody to say otherwise.
    pub(super) fn theirs(text: &str) -> Self {
        Self::new("", limits::cut_chars(text, MAX_OTHER_CHARS))
    }

    /// `value` as the one called `name`, unless it is empty.
    pub(super) fn with(mut self, name: &str, value: impl Into<Value>) -> Self {
        let value = value.into();
        if value.as_str() != Some("") {
            self.values.insert(name.to_owned(), value);
        }
        self
    }

    pub(super) fn at(self, place: Place) -> Self {
        Self { place, ..self }
    }

    /// Who it is about: a subagent by its name, empty where it has none; nothing is noted for the
    /// conversation itself.
    pub(super) fn by(mut self, agent: Option<&str>) -> Self {
        if let Some(name) = agent {
            self.values
                .insert("agent".to_owned(), Value::from(one_line(name)));
        }
        self
    }

    fn told(&self) -> Value {
        let mut told = json!({ "text": self.text });
        if !self.code.is_empty() {
            told["code"] = json!(self.code);
            told["params"] = json!(self.values);
        }
        match self.place {
            Place::Description => {}
            Place::Subject => told["in"] = json!("subject"),
            Place::Detail => told["in"] = json!("detail"),
        }
        told
    }
}

/// The lines as every viewer can show them.
pub(super) fn description(lines: &[Line]) -> Option<String> {
    let texts: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
    let text = texts.join("\n");
    (!text.is_empty()).then(|| limits::cut_chars(&text, MAX_OTHER_CHARS).to_owned())
}

/// The same with their codes, for the desktop, and what has a code elsewhere on the card; null
/// where there is nothing of either.
pub(super) fn told(said: &[Line], placed: &[Line]) -> Value {
    if said.is_empty() && placed.is_empty() {
        return Value::Null;
    }
    let mut room = PLACED_BYTES;
    let placed = placed.iter().map(Line::told).take_while(|line| {
        let left = room.checked_sub(line.to_string().len());
        room = left.unwrap_or(0);
        left.is_some()
    });
    said.iter().map(Line::told).chain(placed).collect()
}

/// What [`told`] came to, for the card itself.
pub(crate) fn on_the_card(told: &Value) -> Vec<CardWords> {
    let lines = told.as_array().map_or(&[][..], Vec::as_slice);
    let words = lines.iter().map(|line| CardWords {
        code: wire::text(line, "code").map(str::to_owned),
        params: match line.get("params") {
            Some(Value::Object(params)) => params.clone().into_iter().collect(),
            _ => Default::default(),
        },
        text: wire::text(line, "text").unwrap_or_default().to_owned(),
        place: match wire::text(line, "in") {
            Some("subject") => Some(CardPlace::Subject),
            Some("detail") => Some(CardPlace::Detail),
            _ => None,
        },
    });
    words.collect()
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn the_card_says_line_by_line_what_the_desktop_is_told() {
        let said = [
            Line::new("codex_card_edits", "子代理「Ada」要改文件。").by(Some("Ada")),
            Line::theirs("Its own words."),
        ];
        let placed = [
            Line::new("codex_card_files", "a.txt、b.txt")
                .with("count", 2)
                .at(Place::Subject),
            Line::new("codex_card_file_added", "/work/a.txt\n（新文件）").at(Place::Detail),
        ];
        let words = on_the_card(&told(&said, &placed));
        let word = |code: &str, params: Value, text: &str, place| CardWords {
            code: Some(code.to_owned()).filter(|code| !code.is_empty()),
            params: serde_json::from_value(params).expect("an object"),
            text: text.to_owned(),
            place,
        };
        assert_eq!(
            words,
            [
                word(
                    "codex_card_edits",
                    json!({ "agent": "Ada" }),
                    "子代理「Ada」要改文件。",
                    None
                ),
                word("", json!({}), "Its own words.", None),
                word(
                    "codex_card_files",
                    json!({ "count": 2 }),
                    "a.txt、b.txt",
                    Some(CardPlace::Subject)
                ),
                word(
                    "codex_card_file_added",
                    json!({}),
                    "/work/a.txt\n（新文件）",
                    Some(CardPlace::Detail)
                ),
            ]
        );
        assert_eq!(on_the_card(&told(&[], &[])), []);
    }
}
