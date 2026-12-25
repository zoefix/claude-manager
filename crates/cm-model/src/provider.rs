use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::ParseEnumError;

/// Whose agent a conversation is with: Claude Code, or OpenAI's Codex. A conversation keeps its
/// own for good. An account has one of the two or both ([`crate::Instance::has_claude`],
/// [`crate::Instance::has_codex`]).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Provider {
    #[default]
    Claude,
    Codex,
}

impl Provider {
    pub const ALL: [Self; 2] = [Self::Claude, Self::Codex];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
        }
    }

    /// As people read it, in every language.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::Codex => "Codex",
        }
    }

    /// What the crew calls it as a worker of the account called `account`: where that `has_other`
    /// agents too, each says which it is.
    pub fn worker_name(self, account: &str, has_other: bool) -> String {
        if has_other {
            format!("{account} · {}", self.name())
        } else {
            account.to_owned()
        }
    }

    /// Left out of what is written, so that Claude's reads as it always did.
    pub fn is_claude(&self) -> bool {
        *self == Self::Claude
    }
}

impl FromStr for Provider {
    type Err = ParseEnumError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|provider| provider.as_str() == value)
            .ok_or_else(|| ParseEnumError {
                kind: "provider",
                value: value.to_owned(),
            })
    }
}

impl fmt::Display for Provider {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_back_what_it_writes_and_defaults_to_claude() {
        for provider in Provider::ALL {
            assert_eq!(provider.as_str().parse(), Ok(provider));
            assert_eq!(serde_json::to_value(provider).unwrap(), provider.as_str());
        }
        assert_eq!(Provider::default(), Provider::Claude);
        assert!(Provider::Claude.is_claude() && !Provider::Codex.is_claude());
        assert!("openai".parse::<Provider>().is_err());
    }

    #[test]
    fn of_an_account_with_several_each_says_which_it_is() {
        let names = |has_other| Provider::ALL.map(|own| own.worker_name("Work", has_other));
        assert_eq!(names(true), ["Work · Claude", "Work · Codex"]);
        assert_eq!(names(false), ["Work", "Work"]);
    }
}
