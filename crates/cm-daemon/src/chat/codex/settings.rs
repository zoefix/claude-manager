//! What a conversation with Codex takes besides the account's own settings and its MCP servers
//! (`crate::mcp::codex`): the variables and the instructions of one the daemon runs itself.

use serde_json::{Map, Value};

use crate::chat::runner::config::RunnerConfig;

/// Variables of the commands Codex runs, on top of those the account's settings give.
const ENV: &str = "shell_environment_policy.set";

/// `config` of every thread/start, thread/resume and thread/fork of the conversation.
pub(super) fn settings(config: &RunnerConfig) -> Map<String, Value> {
    let env: Map<String, Value> = config
        .owned
        .iter()
        .flat_map(|owned| &owned.env)
        .map(|(name, value)| (name.clone(), Value::from(value.as_str())))
        .collect();
    let mut settings = Map::new();
    if !env.is_empty() {
        settings.insert(ENV.to_owned(), Value::Object(env));
    }
    settings
}

/// What the conversation is told as it begins.
pub(super) fn instructions(config: &RunnerConfig) -> Option<String> {
    let owned = config.owned.as_ref()?;
    (!owned.instructions.is_empty()).then(|| owned.instructions.clone())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use serde_json::json;

    use super::*;
    use crate::chat::runner::config::{LaunchChoice, LaunchStart, OwnServer, OwnedLaunch};

    fn config(instructions: &str, env: &[(&str, &str)]) -> RunnerConfig {
        let start = LaunchStart::New {
            session: "0f4e2c1a-7b3d-7e5f-8a9b-1c2d3e4f5a6b".to_owned(),
        };
        let mut config = RunnerConfig::new(start, LaunchChoice::default());
        config.owned = Some(OwnedLaunch {
            server: OwnServer::Member("builtin:task/1/2".to_owned()),
            instructions: instructions.to_owned(),
            env: env
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
            person: Default::default(),
            ready_within: Duration::ZERO,
            fallback_mode: None,
        });
        config
    }

    #[test]
    fn a_persons_own_conversation_adds_nothing() {
        let mut own = config("Do the task.", &[("CM_TASK", "1")]);
        own.owned = None;
        for config in [own, config("", &[])] {
            assert!(settings(&config).is_empty());
            assert_eq!(instructions(&config), None);
        }
    }

    #[test]
    fn one_the_daemon_runs_has_its_variables_and_its_instructions() {
        let config = config("Do the task.", &[("CM_TASK", "1"), ("CM_EMPTY", "")]);
        let expected = json!({
            "shell_environment_policy.set": { "CM_TASK": "1", "CM_EMPTY": "" },
        });
        assert_eq!(Value::Object(settings(&config)), expected);
        assert_eq!(instructions(&config).as_deref(), Some("Do the task."));
    }
}
