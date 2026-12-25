//! What the official Codex answers about an account, as the daemon's own types: who is signed in
//! (`account/read`, `getAuthStatus`), the models it offers (`model/list`) and its quota
//! ([`Limits`]). It asks nothing itself.
//!
//! The answers come from another company's program, which changes often: what is missing, new or
//! of another kind is passed over, and the rest still counts. They name the account, so nothing
//! here logs them.

mod limits;

use std::collections::BTreeMap;

use cm_chat_proto::{ModelChoice, ModelTier, STANDARD_TIER};
use cm_model::plain_text::{hides_characters, is_blank, plain_line};
use cm_proto::CodexSignIn;
use serde_json::Value;

pub(crate) use self::limits::Limits;

const MAX_EMAIL: usize = 254;
const MAX_WORD: usize = 64;
/// The longest name of a model.
const MAX_ID: usize = 128;
const MAX_LABEL_CHARS: usize = 80;
const MAX_DESCRIPTION_CHARS: usize = 400;
/// Codex offers a dozen.
const MAX_MODELS: usize = 200;
/// Speeds of one model; Codex offers one beside the standard one.
const MAX_TIERS: usize = 8;

/// Codex goes on by itself for hours with it: none to pick for an ordinary turn.
const LONG_RUNNING: &str = "persistent";

/// Who is signed in, by the answer to `account/read`; `None` when it does not say.
///
/// A sign-in OpenAI would not renew reads as [`CodexSignIn::SignedOut`] too, for Codex answers
/// the same: [`holds_sign_in`] tells the two apart.
pub(crate) fn sign_in(answer: &Value) -> Option<CodexSignIn> {
    match answer.get("account") {
        Some(Value::Object(account)) => {
            let text = |key: &str| account.get(key).and_then(Value::as_str);
            Some(CodexSignIn::SignedIn {
                email: text("email").and_then(email),
                plan: text("planType").and_then(plan),
                is_key: text("type") == Some("apiKey"),
            })
        }
        Some(Value::Null) => Some(CodexSignIn::SignedOut),
        // What is empty may be left out one day.
        None if answer
            .get("requiresOpenaiAuth")
            .is_some_and(Value::is_boolean) =>
        {
            Some(CodexSignIn::SignedOut)
        }
        _ => None,
    }
}

/// Whether Codex still keeps a sign-in, by the answer to `getAuthStatus`; `None` when it does
/// not say. One it keeps while `account/read` names nobody is one that OpenAI would not renew.
///
/// To be asked with `includeToken` and `refreshToken` both `false`: the answer has no token then.
pub(crate) fn holds_sign_in(answer: &Value) -> Option<bool> {
    match answer.get("authMethod")? {
        Value::Null => Some(false),
        Value::String(_) => Some(true),
        _ => None,
    }
}

/// The models a person may pick, as [`models`] read them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Models {
    /// In Codex's order.
    pub(crate) models: Vec<ModelChoice>,
    /// The one Codex takes when a conversation names none.
    pub(crate) default_model: Option<String>,
    /// The effort Codex takes with each of them when a conversation names none, by the model's
    /// id.
    pub(crate) default_efforts: BTreeMap<String, String>,
}

/// The models in the answers to `model/list`, one for each page of it; `None` when none of them
/// holds a list. A model that cannot be read is left out, and so is one Codex keeps out of its
/// own menu.
pub(crate) fn models(pages: &[Value]) -> Option<Models> {
    let mut lists = pages
        .iter()
        .filter_map(|page| page.get("data")?.as_array())
        .peekable();
    lists.peek()?;
    let mut read = Models::default();
    for said in lists.flatten() {
        let Some(model) = model(said) else {
            continue;
        };
        if read.models.len() == MAX_MODELS {
            break;
        }
        if read.models.iter().any(|known| known.id == model.id) {
            continue;
        }
        if read.default_model.is_none() && is_true(said, "isDefault") {
            read.default_model = Some(model.id.clone());
        }
        if let Some(effort) = &model.default_effort {
            read.default_efforts
                .insert(model.id.clone(), effort.clone());
        }
        read.models.push(model);
    }
    Some(read)
}

/// Where the next page of `model/list` begins; `None` after the last one.
pub(crate) fn next_cursor(page: &Value) -> Option<&str> {
    let cursor = page.get("nextCursor")?.as_str()?;
    (!cursor.is_empty()).then_some(cursor)
}

fn model(said: &Value) -> Option<ModelChoice> {
    if is_true(said, "hidden") {
        return None;
    }
    let id = ["model", "id"]
        .into_iter()
        .find_map(|key| word(said.get(key)?.as_str()?, MAX_ID))?;
    let default_effort = said.get("defaultReasoningEffort").and_then(effort);
    Some(ModelChoice {
        label: line(said, "displayName", MAX_LABEL_CHARS).unwrap_or_else(|| id.clone()),
        description: line(said, "description", MAX_DESCRIPTION_CHARS),
        efforts: efforts(said),
        default_effort: default_effort.filter(|effort| effort != LONG_RUNNING),
        tiers: tiers(said),
        id,
        ..ModelChoice::default()
    })
}

/// The speeds beside the standard one, in Codex's order.
fn tiers(said: &Value) -> Vec<ModelTier> {
    let listed = said.get("serviceTiers").and_then(Value::as_array);
    let mut read: Vec<ModelTier> = Vec::new();
    for said in listed.into_iter().flatten() {
        let id = said.get("id").and_then(Value::as_str);
        let Some(id) = id.and_then(|id| word(id, MAX_WORD)) else {
            continue;
        };
        if read.len() == MAX_TIERS {
            break;
        }
        if id == STANDARD_TIER || read.iter().any(|known| known.id == id) {
            continue;
        }
        read.push(ModelTier {
            label: line(said, "name", MAX_LABEL_CHARS).unwrap_or_else(|| id.clone()),
            description: line(said, "description", MAX_DESCRIPTION_CHARS),
            id,
        });
    }
    read
}

/// What it says under `key` for people to read.
fn line(said: &Value, key: &str, max_chars: usize) -> Option<String> {
    let text = plain_line(said.get(key)?.as_str()?, max_chars);
    (!is_blank(&text)).then_some(text)
}

/// The efforts a person may pick with the model, lowest first as Codex lists them; `None` when it
/// did not say.
fn efforts(said: &Value) -> Option<Vec<String>> {
    let listed = said.get("supportedReasoningEfforts")?.as_array()?;
    let mut read: Vec<String> = listed
        .iter()
        .filter_map(|said| effort(said.get("reasoningEffort")?))
        .collect();
    if read.is_empty() && !listed.is_empty() {
        return None;
    }
    read.retain(|effort| effort != LONG_RUNNING);
    Some(read)
}

fn effort(said: &Value) -> Option<String> {
    word(said.as_str()?, MAX_WORD)
}

/// The plan in OpenAI's own word, unless that says it does not know.
fn plan(text: &str) -> Option<String> {
    word(text, MAX_WORD).filter(|plan| plan != "unknown")
}

/// One of OpenAI's own words; whole or not at all.
fn word(text: &str, max: usize) -> Option<String> {
    let text = text.trim();
    let is_word =
        !text.is_empty() && text.len() <= max && text.bytes().all(|byte| byte.is_ascii_graphic());
    is_word.then(|| text.to_owned())
}

/// An address, if it looks like one and shows every character it has: a part of one would name
/// somebody else.
fn email(text: &str) -> Option<String> {
    let text = text.trim();
    let is_shown = text.len() <= MAX_EMAIL
        && text.contains('@')
        && !text.contains(char::is_whitespace)
        && !hides_characters(text);
    is_shown.then(|| text.to_owned())
}

fn is_true(said: &Value, key: &str) -> bool {
    said.get(key) == Some(&Value::Bool(true))
}

#[cfg(test)]
#[path = "reading_tests.rs"]
mod tests;
