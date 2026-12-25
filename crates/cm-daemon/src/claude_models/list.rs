//! One list: what Claude Code said it offers, as the app offers it. Names come from the models'
//! full names by one rule (`cm_proto::claude_model_name`), never from a table, so that a model that
//! comes out later is shown as it should be.

use std::borrow::Cow;
use std::cmp::Reverse;

use cm_proto::chat::ModelChoice;
use cm_proto::claude_model_name;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::team::models::ClaudeModel;

/// The families by their aliases, offered without a version until Claude Code was asked: which
/// models they stand for is its to say.
const UNREAD: [&str; 4] = ["opus", "sonnet", "fable", "haiku"];
/// Models from before the app kept what an alias stood for, which Claude Code still takes by their
/// full names, and whether each has fast mode. Later ones come here by themselves
/// ([`Kept::earlier`]); never add one.
const EARLIER: [(&str, bool); 5] = [
    ("claude-opus-5-5", true),
    ("claude-sonnet-5-5", false),
    ("claude-opus-5", true),
    ("claude-sonnet-5", false),
    ("claude-opus-4-8", true),
];
const EARLIER_EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
/// Earlier models kept of an account at most.
const MAX_EARLIER: usize = 12;
/// The end of an id that asks for the long context of the same model.
const LONG_CONTEXT: &str = "[1m]";
/// What stands between the parts of a description.
const PART: &str = " · ";

/// What Claude Code answered once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Reading {
    /// In its order, without its default and the long-context variants.
    listed: Vec<ModelChoice>,
    default_model: Option<String>,
}

impl Reading {
    /// `None` when it lists no model to choose, as an early Claude Code does.
    pub(super) fn of(found: &[ClaudeModel]) -> Option<Self> {
        let says_efforts = found.iter().any(|found| !found.model.efforts.is_empty());
        let has_alias = |full: &str| {
            found.iter().any(|alias| {
                !alias.model.is_default
                    && !is_full(&alias.model.id)
                    && alias.model.model.as_deref() == Some(full)
            })
        };
        let listed: Vec<ModelChoice> = found
            .iter()
            .filter(|found| !found.model.is_default && !found.model.id.ends_with(LONG_CONTEXT))
            .filter(|found| !is_full(&found.model.id) || !has_alias(&found.model.id))
            .map(|found| choice(found, says_efforts))
            .collect();
        let default_model = found
            .iter()
            .find(|found| found.model.is_default)
            .and_then(|found| found.model.model.clone());
        (!listed.is_empty()).then_some(Self {
            listed,
            default_model,
        })
    }

    pub(super) fn len(&self) -> usize {
        self.listed.len()
    }
}

fn choice(found: &ClaudeModel, says_efforts: bool) -> ModelChoice {
    let model = &found.model;
    let full = model
        .model
        .clone()
        .or_else(|| is_full(&model.id).then(|| model.id.clone()));
    let said = model.description.as_deref().unwrap_or_default();
    let label = full
        .as_deref()
        .and_then(claude_model_name)
        .or_else(|| {
            // An earlier Claude Code names the version in its words alone.
            let first = said.split(PART).next()?.trim();
            (first.len() > model.label.len() && first.starts_with(&model.label))
                .then(|| first.to_owned())
        })
        .unwrap_or_else(|| model.label.clone());
    ModelChoice {
        description: words(said, &label, &model.id),
        id: model.id.clone(),
        label,
        efforts: says_efforts.then(|| model.efforts.clone()),
        has_fast: (found.has_fast || model.model.is_some()).then_some(found.has_fast),
        model: full,
        is_older: false,
        ..ModelChoice::default()
    }
}

/// What a description says a model is for: without its name, its price and its id.
fn words(said: &str, label: &str, id: &str) -> Option<String> {
    let said = said.trim();
    let said = said.strip_suffix(&format!("({id})")).unwrap_or(said);
    let words = said
        .split(PART)
        .map(str::trim)
        .filter(|part| !part.is_empty() && *part != label && !part.contains('$'))
        .collect::<Vec<_>>()
        .join(PART);
    (!words.is_empty()).then_some(words)
}

fn is_full(id: &str) -> bool {
    id.contains("claude-")
}

/// What is kept of what an account's Claude Code said, over the daemon's restarts too.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Kept {
    /// The version of Claude Code that said it, when that was known.
    #[serde(default)]
    pub(super) version: Option<String>,
    pub(super) read_at: Timestamp,
    listed: Vec<ModelChoice>,
    #[serde(default)]
    pub(super) default_model: Option<String>,
    /// What its aliases stood for before, by their full names.
    #[serde(default)]
    earlier: Vec<ModelChoice>,
}

impl Kept {
    /// What is kept once Claude Code `version` answered `reading`: models an alias stood for
    /// before and stands for no more stay as earlier ones.
    pub(super) fn after(
        before: Option<&Self>,
        reading: Reading,
        version: Option<String>,
        read_at: Timestamp,
    ) -> Self {
        let mut earlier: Vec<ModelChoice> = Vec::new();
        if let Some(before) = before {
            let replaced = before.listed.iter().filter_map(|row| {
                let now = reading.listed.iter().find(|now| now.id == row.id)?;
                let was = row.model.clone().filter(|_| !is_full(&row.id))?;
                (now.model.as_deref() != Some(&was)).then(|| ModelChoice {
                    id: was,
                    ..row.clone()
                })
            });
            for row in replaced.chain(before.earlier.iter().cloned()) {
                if !earlier.iter().any(|known| known.id == row.id) {
                    earlier.push(row);
                }
            }
            earlier.truncate(MAX_EARLIER);
        }
        Self {
            version,
            read_at,
            listed: reading.listed,
            default_model: reading.default_model,
            earlier,
        }
    }
}

/// What an account offers: its list, then the earlier models of the families on it, newest first.
pub(super) fn offered(kept: Option<&Kept>) -> Vec<ModelChoice> {
    let listed: Cow<'_, [ModelChoice]> = match kept {
        Some(kept) => Cow::Borrowed(&kept.listed),
        None => UNREAD
            .iter()
            .map(|alias| ModelChoice {
                id: (*alias).to_owned(),
                label: claude_model_name(alias).unwrap_or_default(),
                ..ModelChoice::default()
            })
            .collect(),
    };
    let (mut older, mut offered): (Vec<ModelChoice>, Vec<ModelChoice>) = listed
        .iter()
        .cloned()
        .partition(|row| is_replaced(row, &listed));
    let earlier = kept.map(|kept| kept.earlier.as_slice()).unwrap_or_default();
    let before = EARLIER.iter().map(|(id, has_fast)| ModelChoice {
        id: (*id).to_owned(),
        label: claude_model_name(id).unwrap_or_default(),
        model: Some((*id).to_owned()),
        efforts: Some(EARLIER_EFFORTS.map(str::to_owned).to_vec()),
        has_fast: Some(*has_fast),
        ..ModelChoice::default()
    });
    for row in earlier.iter().cloned().chain(before) {
        let is_same = |known: &ModelChoice| {
            known.model.as_ref().unwrap_or(&known.id) == &row.id || known.label == row.label
        };
        // A family an organization leaves out leaves its earlier models out too.
        if is_replaced(&row, &listed) && !offered.iter().chain(&older).any(is_same) {
            older.push(row);
        }
    }
    older.sort_by_key(|row| Reverse(version(&row.label)));
    offered.extend(older.into_iter().map(|row| ModelChoice {
        description: None,
        is_older: true,
        ..row
    }));
    offered
}

/// Whether `row` is a full name whose family's alias is on the list and stands for another model.
fn is_replaced(row: &ModelChoice, listed: &[ModelChoice]) -> bool {
    is_full(&row.id)
        && listed
            .iter()
            .any(|alias| alias.id == family(&row.label) && alias.model.as_deref() != Some(&row.id))
}

/// The alias of the family a name is of: `Opus 5.5` is an `opus`.
fn family(label: &str) -> String {
    label
        .split(' ')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase()
}

/// The numbers of a name, for the newest first: `Opus 5.5` before `Opus 5`.
fn version(label: &str) -> Vec<u32> {
    label
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|digits| digits.parse().ok())
        .collect()
}

#[cfg(test)]
#[path = "list_tests.rs"]
mod tests;
