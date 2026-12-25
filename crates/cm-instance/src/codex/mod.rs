//! The account's Codex inside Linux: OpenAI's own package, installed apart from Claude Code's
//! setup, and the service every Codex conversation of the account goes through.
//!
//! - An account without a Codex runs nothing of this.
//! - One with it gets the package in the background, after Claude Code's own setup (`keep`,
//!   `install`): neither waits for the other, and a failure here is only told of.
//! - Every boot puts our files in place (`files`): the settings for the whole machine
//!   (`settings`), the service (`service`) and what looks after it (`renew`).
//! - A release that an earlier version of the app put there goes on being used while the new one
//!   comes in beside it (`keep`), until nobody needs it any more (`renew`).
//! - The service starts with the first conversation, or with the first `codex` in a terminal;
//!   both use the one that listens, whoever started it.

use std::fmt;

mod files;
mod install;
#[cfg(all(test, unix))]
mod install_tests;
mod keep;
mod ready;
mod release;
mod remove;
mod renew;
mod service;
mod settings;
#[cfg(all(test, unix))]
mod settings_tests;
mod state;

pub(crate) use self::keep::spawn;
pub(crate) use self::ready::{ready, remove, rest};
pub(crate) use self::release::VERSION;
pub(crate) use self::settings::set_servers;
pub(crate) use self::state::Codex;

/// How far the installation of the account's Codex is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodexInstall {
    /// Not looked at yet, or not its turn yet; also while Linux does not run.
    Waiting,
    Installing {
        /// Of the download, once its size counts for something.
        percent: Option<u8>,
    },
    /// This release is in place: the one this app goes with, or an earlier one that does as well
    /// and that the new one will follow by itself. Its service need not run.
    Ready { version: String },
    /// Given up for now; it is tried again once the proxy recovers, when Linux starts again and
    /// whenever somebody asks.
    Failed { detail: String },
}

/// Why the account's Codex cannot be used. What Codex says can quote the person's settings: it is
/// for the screen alone, so neither the messages nor `Debug`, which end in logs, have it.
#[derive(Clone, PartialEq, Eq, thiserror::Error)]
pub enum CodexError {
    /// The account has none yet, or installing it failed.
    #[error("Codex is not installed yet: {0}")]
    NotInstalled(String),

    /// The person's own `~/.codex/config.toml` keeps its service from starting; Codex's words.
    #[error("Codex refuses the person's settings")]
    Settings(String),

    /// Its service did not start for another reason; the last it said.
    #[error("the Codex service did not start")]
    Service(String),
}

impl fmt::Debug for CodexError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotInstalled(why) => formatter.debug_tuple("NotInstalled").field(why).finish(),
            Self::Settings(_) => formatter.write_str("Settings(..)"),
            Self::Service(_) => formatter.write_str("Service(..)"),
        }
    }
}

/// The releases besides [`VERSION`] that the app works with, should an account have one.
fn earlier() -> impl Iterator<Item = &'static str> {
    let all = release::EARLIER.iter().copied();
    // Tests have one whatever this version of the app goes with.
    #[cfg(feature = "test-util")]
    let all = all.chain([crate::testing::EARLIER_CODEX_VERSION]);
    all
}

fn works_with(version: &str) -> bool {
    version == VERSION || earlier().any(|release| release == version)
}

/// A script for Linux: the line it is known by, what it is told, and its text.
fn script(name: &str, variables: &[(&str, &str)], body: &str) -> String {
    format!("# cm-codex: {name}\n{}{body}", assignments(variables))
}

/// `variables` as assignments, each on lines of its own, quoted for the shell.
fn assignments(variables: &[(&str, &str)]) -> String {
    variables
        .iter()
        .map(|(name, value)| format!("{name}={}\n", cm_guest::quote(value)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::{InstanceError, chain};

    #[test]
    fn no_message_has_what_codex_said() {
        let said = "config.toml:3:9: `experimental_bearer_token = \"hunter2` is not closed";
        let settings = CodexError::Settings(said.into());
        let service = CodexError::Service(said.into());
        for error in [settings, service].map(InstanceError::from) {
            let messages = [error.to_string(), chain(&error), format!("{error:?}")];
            for message in messages {
                assert!(!message.contains("hunter2"), "{message}");
                assert!(!message.contains("config.toml"), "{message}");
            }
        }
        let missing = InstanceError::from(CodexError::NotInstalled("no room".into()));
        assert!(chain(&missing).ends_with("no room"));
    }
}
