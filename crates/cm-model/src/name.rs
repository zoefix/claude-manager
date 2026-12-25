use std::fmt;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::instance_ref::{is_command_name, is_reserved_name};
use crate::validation::{NameProblem, ValidationError};

const MAX_NAME_CHARS: usize = 40;

/// An account's display name.
///
/// Names are never all digits, never look like a command such as `claudeN` or `codexN`, and never
/// parse as a UUID, so an [`InstanceRef`](crate::InstanceRef) always resolves unambiguously. One
/// given before `codexN` was a command stays ([`InstanceName::kept`]). Uniqueness
/// (case-insensitive) is enforced by the store.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(type = "string"))]
#[serde(try_from = "String", into = "String")]
pub struct InstanceName(String);

impl InstanceName {
    /// Validates a name somebody gives an account now; surrounding whitespace is removed.
    pub fn parse(input: &str) -> Result<Self, ValidationError> {
        let name = Self::kept(input)?;
        if is_command_name(&name.0) {
            return Err(name_error(&name.0, NameProblem::LooksLikeCommand));
        }
        Ok(name)
    }

    /// Validates a name an account has already, as a file or the database says it: it may look
    /// like `codexN`, from before that was a command.
    pub fn kept(input: &str) -> Result<Self, ValidationError> {
        let name = check_display_name(input)?;
        let problem = if name.chars().all(|c| c.is_ascii_digit()) {
            Some(NameProblem::OnlyDigits)
        } else if is_reserved_name(name) {
            Some(NameProblem::LooksLikeCommand)
        } else if Uuid::try_parse(name).is_ok() {
            Some(NameProblem::LooksLikeId)
        } else {
            None
        };
        match problem {
            Some(problem) => Err(name_error(name, problem)),
            None => Ok(Self(name.to_owned())),
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl InstanceName {
    pub const MAX_CHARS: usize = MAX_NAME_CHARS;
}

impl ProxyName {
    pub const MAX_CHARS: usize = MAX_NAME_CHARS;
}

/// A proxy server's display name. Uniqueness (case-insensitive) is enforced by the store.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(type = "string"))]
#[serde(try_from = "String", into = "String")]
pub struct ProxyName(String);

impl ProxyName {
    /// Validates a user-supplied name; surrounding whitespace is removed.
    pub fn parse(input: &str) -> Result<Self, ValidationError> {
        let name = check_display_name(input)?;
        if Uuid::try_parse(name).is_ok() {
            return Err(name_error(name, NameProblem::LooksLikeId));
        }
        Ok(Self(name.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn check_display_name(input: &str) -> Result<&str, ValidationError> {
    let name = input.trim();
    let problem = if name.is_empty() {
        Some(NameProblem::Empty)
    } else if name.chars().count() > MAX_NAME_CHARS {
        Some(NameProblem::TooLong)
    } else if name.chars().any(char::is_control) {
        Some(NameProblem::ControlCharacter)
    } else {
        None
    };
    match problem {
        Some(problem) => Err(name_error(name, problem)),
        None => Ok(name),
    }
}

fn name_error(name: &str, problem: NameProblem) -> ValidationError {
    ValidationError::Name {
        name: name.chars().take(MAX_NAME_CHARS * 2).collect(),
        problem,
    }
}

macro_rules! string_newtype_conversions {
    ($name:ident, $check:ident) => {
        impl TryFrom<String> for $name {
            type Error = ValidationError;

            fn try_from(value: String) -> Result<Self, Self::Error> {
                Self::$check(&value)
            }
        }

        impl From<$name> for String {
            fn from(value: $name) -> Self {
                value.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

string_newtype_conversions!(InstanceName, kept);
string_newtype_conversions!(ProxyName, parse);

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn problem(input: &str) -> Option<NameProblem> {
        match InstanceName::parse(input) {
            Ok(_) => None,
            Err(ValidationError::Name { problem, .. }) => Some(problem),
            Err(other) => panic!("unexpected error {other:?}"),
        }
    }

    #[test]
    fn accepts_ordinary_names_and_trims_them() {
        assert_eq!(InstanceName::parse("  Work ").unwrap().as_str(), "Work");
        assert_eq!(
            InstanceName::parse("工作 帳號").unwrap().as_str(),
            "工作 帳號"
        );
        assert!(InstanceName::parse("claude").is_ok());
        assert!(InstanceName::parse("claude 2").is_ok());
        assert!(InstanceName::parse("2nd").is_ok());
        assert!(InstanceName::parse(&"字".repeat(40)).is_ok());
    }

    #[test]
    fn rejects_names_that_could_be_confused_with_other_references() {
        assert_eq!(problem(""), Some(NameProblem::Empty));
        assert_eq!(problem("   "), Some(NameProblem::Empty));
        assert_eq!(problem(&"a".repeat(41)), Some(NameProblem::TooLong));
        assert_eq!(problem("a\u{7}b"), Some(NameProblem::ControlCharacter));
        assert_eq!(problem("2"), Some(NameProblem::OnlyDigits));
        assert_eq!(problem("0042"), Some(NameProblem::OnlyDigits));
        assert_eq!(problem("claude2"), Some(NameProblem::LooksLikeCommand));
        assert_eq!(problem("CLAUDE07"), Some(NameProblem::LooksLikeCommand));
        assert_eq!(problem("claude0"), Some(NameProblem::LooksLikeCommand));
        assert_eq!(problem("codex2"), Some(NameProblem::LooksLikeCommand));
        assert_eq!(problem("CODEX07"), Some(NameProblem::LooksLikeCommand));
        assert!(InstanceName::parse("codex").is_ok() && InstanceName::parse("codex 2").is_ok());
        assert_eq!(
            problem("0192f7a0-0000-7000-8000-000000000000"),
            Some(NameProblem::LooksLikeId)
        );
    }

    #[test]
    fn proxy_names_only_need_to_be_displayable() {
        assert_eq!(ProxyName::parse(" tokyo ").unwrap().as_str(), "tokyo");
        assert!(ProxyName::parse("2").is_ok());
        assert!(ProxyName::parse("claude2").is_ok());
        assert!(ProxyName::parse("").is_err());
    }

    #[test]
    fn deserialization_validates() {
        assert!(serde_json::from_str::<InstanceName>("\"claude3\"").is_err());
        assert!(serde_json::from_str::<InstanceName>("\"3\"").is_err());
        let name: InstanceName = serde_json::from_str("\"Work\"").unwrap();
        assert_eq!(serde_json::to_string(&name).unwrap(), "\"Work\"");
    }

    #[test]
    fn a_name_from_before_codex_had_commands_is_still_read() {
        for text in ["codex2", "Codex12"] {
            assert!(InstanceName::parse(text).is_err());
            let name = InstanceName::kept(text).unwrap();
            assert_eq!(name.as_str(), text);
            let wire = serde_json::to_string(&name).unwrap();
            assert_eq!(serde_json::from_str::<InstanceName>(&wire).unwrap(), name);
        }
        for never in ["claude2", "2", "", "0192f7a0-0000-7000-8000-000000000000"] {
            assert!(InstanceName::kept(never).is_err(), "{never:?}");
        }
    }

    proptest! {
        #[test]
        fn accepted_names_satisfy_every_rule(input in "(?s).{0,50}|[0-9]{1,5}|[cC](laude|odex)[0-9]{1,3}") {
            if let Ok(name) = InstanceName::parse(&input) {
                let text = name.as_str();
                prop_assert_eq!(text, input.trim());
                prop_assert!((1..=40).contains(&text.chars().count()));
                prop_assert!(!text.chars().any(char::is_control));
                prop_assert!(!text.chars().all(|c| c.is_ascii_digit()));
                prop_assert!(!is_command_name(text));
                prop_assert_eq!(InstanceName::parse(text).unwrap(), name);
            }
        }

        #[test]
        fn digit_and_command_names_are_always_rejected(number in 0u32..100_000) {
            prop_assert!(InstanceName::parse(&number.to_string()).is_err());
            for command in ["claude", "codex"] {
                let name = format!("{command}{number}");
                prop_assert!(InstanceName::parse(&name).is_err());
            }
        }
    }
}
