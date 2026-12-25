//! The computer's own words in a notification's detail, by their codes, for a phone that says
//! them in its own language ([`PushMessage::words`](super::PushMessage::words)). What a line
//! says stands in the detail already, so it is sealed as its code, its values and where it ends
//! there. Whatever a phone cannot read of them, the detail says.

use std::collections::BTreeMap;

use cm_chat_proto::{CardPlace, CardWords};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::message::PushMessageDetail;
use crate::error::FormatError;
use crate::text::{Text, check_text, cut_text};

const WHAT: &str = "the words";

#[derive(Serialize, Deserialize)]
struct SealedLine {
    #[serde(rename = "c", default, skip_serializing_if = "Option::is_none")]
    code: Option<String>,
    #[serde(rename = "p", default, skip_serializing_if = "BTreeMap::is_empty")]
    params: BTreeMap<String, Value>,
    /// Where it ends in what is said, in bytes; none for the line that is the command.
    #[serde(rename = "e", default, skip_serializing_if = "Option::is_none")]
    end: Option<usize>,
}

/// The part of a detail that a card's lines say, read one after another.
struct Said<'a> {
    text: &'a str,
    /// Lines may go on where it was cut.
    is_cut: bool,
    /// They say all of it, not only how it begins.
    is_all: bool,
    command: Option<&'a str>,
    /// How far it was read.
    at: usize,
}

impl<'a> Said<'a> {
    fn of(detail: Option<&'a PushMessageDetail>) -> Option<Self> {
        let (said, command) = match detail? {
            PushMessageDetail::Command {
                command,
                explanation,
                ..
            } => (explanation, Some(command.text.as_str())),
            PushMessageDetail::Question { first, .. } => (first, None),
            PushMessageDetail::Error { .. } | PushMessageDetail::Line { .. } => return None,
        };
        Some(Self {
            text: &said.text,
            is_cut: said.is_cut,
            is_all: command.is_some(),
            command,
            at: 0,
        })
    }

    /// The next line, which is `line`, or as much of it as was not cut: nothing, for one that
    /// comes after the cut, where the lines say all of it.
    fn next(&mut self, line: &str) -> Option<&'a str> {
        let rest = self.text[self.at..].trim_start();
        let start = self.text.len() - rest.len();
        let said = if rest.starts_with(line) {
            &rest[..line.len()]
        } else if self.is_cut && line.starts_with(rest) && (self.is_all || !rest.is_empty()) {
            rest
        } else {
            return None;
        };
        self.at = start + said.len();
        Some(said)
    }

    /// The next line, up to `end`.
    fn until(&mut self, end: usize) -> Option<&'a str> {
        let said = self.text.get(self.at..end)?;
        self.at = end;
        Some(said.trim())
    }

    fn is_read(&self) -> bool {
        !self.is_all || self.text[self.at..].trim().is_empty()
    }
}

/// `words` of a card as its notification says them; `None` where they do not say all of what it
/// explains. What stands elsewhere on the card, such as an option's words, is left out.
pub(super) fn of_card(
    words: &[CardWords],
    detail: Option<&PushMessageDetail>,
) -> Option<Vec<CardWords>> {
    if words.is_empty() {
        return Some(Vec::new());
    }
    let mut said = Said::of(detail)?;
    let mut lines = Vec::new();
    for word in words {
        let line = cleaned_text(&word.text);
        let text = match word.place {
            None => match said.next(&line) {
                Some(text) => text,
                None if said.is_all => return None,
                None => continue,
            },
            Some(CardPlace::Subject) if said.command == Some(line.as_str()) => line.as_str(),
            Some(_) => continue,
        };
        lines.push(CardWords {
            code: word.code.clone(),
            params: cleaned_params(&word.params),
            text: text.to_owned(),
            place: word.place,
        });
    }
    said.is_read().then_some(lines)
}

/// The field's value, empty where nothing is to be sealed. Refused where a line does not stand
/// in `detail`.
pub(super) fn sealed(
    words: &[CardWords],
    detail: Option<&PushMessageDetail>,
) -> Result<Vec<u8>, FormatError> {
    if words.is_empty() {
        return Ok(Vec::new());
    }
    let wrong = || FormatError::Value(WHAT);
    let mut said = Said::of(detail).ok_or_else(wrong)?;
    let mut lines = Vec::with_capacity(words.len());
    for word in words {
        let end = match word.place {
            None if said.next(&word.text).is_some_and(|text| text == word.text) => Some(said.at),
            Some(CardPlace::Subject) if said.command == Some(word.text.as_str()) => None,
            _ => return Err(wrong()),
        };
        lines.push(SealedLine {
            code: word.code.clone(),
            params: word.params.clone(),
            end,
        });
    }
    if !(said.is_read() && lines.iter().all(is_shown_safely)) {
        return Err(wrong());
    }
    serde_json::to_vec(&lines).map_err(|_| wrong())
}

/// The lines as they were sealed, each with its text again; none at all where one cannot be
/// read, or where something is said that no line says.
pub(super) fn opened(sealed: &[u8], detail: Option<&PushMessageDetail>) -> Vec<CardWords> {
    words_in(sealed, detail).unwrap_or_default()
}

fn words_in(sealed: &[u8], detail: Option<&PushMessageDetail>) -> Option<Vec<CardWords>> {
    let lines: Vec<SealedLine> = serde_json::from_slice(sealed).ok()?;
    let mut said = Said::of(detail)?;
    let mut words = Vec::with_capacity(lines.len());
    for line in lines {
        if !is_shown_safely(&line) {
            return None;
        }
        let (text, place) = match line.end {
            Some(end) => (said.until(end)?, None),
            None => (said.command?, Some(CardPlace::Subject)),
        };
        words.push(CardWords {
            code: line.code,
            params: line.params,
            text: text.to_owned(),
            place,
        });
    }
    said.is_read().then_some(words)
}

/// `text` as the detail says it.
fn cleaned_text(text: &str) -> String {
    cut_text(text, usize::MAX).0
}

fn cleaned_params(params: &BTreeMap<String, Value>) -> BTreeMap<String, Value> {
    let params = params.iter();
    params
        .map(|(name, value)| (name.clone(), cleaned(value)))
        .collect()
}

fn cleaned(value: &Value) -> Value {
    match value {
        Value::String(text) => Value::String(cleaned_text(text)),
        Value::Array(values) => values.iter().map(cleaned).collect(),
        Value::Object(fields) => fields
            .iter()
            .map(|(name, value)| (name.clone(), cleaned(value)))
            .collect(),
        Value::Null | Value::Bool(_) | Value::Number(_) => value.clone(),
    }
}

/// Whether nothing of a line could disguise what a person reads.
fn is_shown_safely(line: &SealedLine) -> bool {
    line.code.as_deref().is_none_or(is_shown) && line.params.values().all(says_safely)
}

fn says_safely(value: &Value) -> bool {
    match value {
        Value::String(text) => is_shown(text),
        Value::Array(values) => values.iter().all(says_safely),
        Value::Object(fields) => fields.values().all(says_safely),
        Value::Null | Value::Bool(_) | Value::Number(_) => true,
    }
}

fn is_shown(text: &str) -> bool {
    check_text(text, Text::Shown, usize::MAX, WHAT).is_ok()
}

#[cfg(test)]
#[path = "words_tests.rs"]
mod tests;
