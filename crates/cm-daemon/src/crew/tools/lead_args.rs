//! What a lead's tools are called with.

use cm_proto::{ApiError, CrewClosedHow, CrewTaskState};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::invalid_arguments;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Start {
    pub(super) tasks: Vec<Value>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Tasks {
    #[serde(default)]
    pub(super) state: Vec<CrewTaskState>,
    #[serde(default)]
    pub(super) member: Option<String>,
    #[serde(default, alias = "text")]
    pub(super) query: Option<String>,
    #[serde(default, rename = "ref")]
    pub(super) reference: Option<String>,
    #[serde(default)]
    pub(super) after: Option<String>,
    #[serde(default)]
    pub(super) limit: Option<u32>,
    /// Instead of tasks, the news that waits to be told (`crew::news`).
    #[serde(default)]
    pub(super) news: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OneTask {
    pub(super) task: String,
}

/// `members`, first having the member `wake` names try now when it is at a usage limit.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Members {
    #[serde(default)]
    pub(super) wake: Option<String>,
}

/// `task`, or several in `tasks`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Targets {
    #[serde(default)]
    pub(super) task: Option<String>,
    #[serde(default)]
    pub(super) tasks: Option<Vec<String>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Send {
    #[serde(default)]
    pub(super) task: Option<String>,
    #[serde(default)]
    pub(super) tasks: Option<Vec<String>>,
    #[serde(default)]
    pub(super) text: String,
    #[serde(default)]
    pub(super) interrupt: bool,
    /// False: a task that does not work keeps it for when it goes on.
    #[serde(default)]
    pub(super) wake: Option<bool>,
    /// A review task whose comments go to its author.
    #[serde(default)]
    pub(super) from_review: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Answer {
    /// None only with `decisions`.
    #[serde(default)]
    pub(super) task: Option<String>,
    #[serde(default)]
    pub(super) answer: Option<String>,
    /// For a command it asks to run; with `to_person`, the lead's advice.
    #[serde(default)]
    pub(super) approve: Option<bool>,
    /// The question whose command the lead read.
    #[serde(default)]
    pub(super) question: Option<String>,
    /// The same command, asked again before the task closes, is approved at once.
    #[serde(default)]
    pub(super) always: bool,
    /// The person decides the command too.
    #[serde(default)]
    pub(super) to_person: bool,
    /// Several commands at once, instead of `task`.
    #[serde(default)]
    pub(super) decisions: Option<Vec<Decision>>,
    /// A rule to propose (`exact:`, `prefix:`, `read:` or `tool:`, then its value), `answer`
    /// saying why; empty lists the goal's rules.
    #[serde(default)]
    pub(super) rule: Option<String>,
}

/// One of several commands decided in one call.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Decision {
    pub(super) task: String,
    pub(super) question: String,
    pub(super) approve: bool,
    #[serde(default)]
    pub(super) always: bool,
    #[serde(default)]
    pub(super) to_person: bool,
    #[serde(default)]
    pub(super) answer: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Move {
    #[serde(default)]
    pub(super) task: Option<String>,
    #[serde(default)]
    pub(super) tasks: Option<Vec<String>>,
    #[serde(default)]
    pub(super) member: Option<String>,
    /// Another goal of the project, in place of `member`.
    #[serde(default)]
    pub(super) goal: Option<String>,
    #[serde(default)]
    pub(super) tier: Option<String>,
}

/// Lists the project's goals; with `title` and `brief`, opens one.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Goals {
    #[serde(default)]
    pub(super) title: Option<String>,
    #[serde(default)]
    pub(super) brief: Option<String>,
    #[serde(default)]
    pub(super) lead: Option<String>,
    /// The local branch it starts from and lands in.
    #[serde(default)]
    pub(super) base: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Update {
    pub(super) task: String,
    #[serde(default)]
    pub(super) depends_on: Option<Vec<String>>,
    #[serde(default)]
    pub(super) uses: Option<Vec<String>>,
    #[serde(default)]
    pub(super) first: bool,
    /// `merged`, `rejected`, `withdraw`, `release` or `check`.
    #[serde(default)]
    pub(super) hand_in: Option<HandInStep>,
    #[serde(default)]
    pub(super) reason: Option<String>,
    #[serde(default)]
    pub(super) commit: Option<String>,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum HandInStep {
    Merged,
    Rejected,
    Withdraw,
    Release,
    Check,
}

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Land {
    /// The person's latest message agrees to it.
    #[serde(default)]
    pub(super) agreed: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Merge {
    pub(super) tasks: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Close {
    #[serde(default)]
    pub(super) task: Option<String>,
    #[serde(default)]
    pub(super) tasks: Option<Vec<String>>,
    pub(super) how: CrewClosedHow,
    #[serde(default)]
    pub(super) keep_worktree: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Fork {
    pub(super) task: String,
    pub(super) direction: String,
    /// A member's name; absent: the original's.
    #[serde(default)]
    pub(super) member: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ApplyLineup {
    pub(super) lineup: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Notes {
    #[serde(default)]
    pub(super) text: Option<String>,
}

pub(super) fn read<T: DeserializeOwned>(arguments: Value) -> Result<T, ApiError> {
    let arguments = if arguments.is_null() {
        json!({})
    } else {
        arguments
    };
    serde_json::from_value(arguments)
        .map_err(|error| ApiError::invalid_request(invalid_arguments(&error)))
}
