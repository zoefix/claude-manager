//! What Codex's settings say of MCP servers already (`config/read`, layer by layer): the
//! person's own, which keep their names, and those this app wrote down for the whole account.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use crate::crew::{LEAD_SERVER_NAME, TASK_SERVER_NAME};

/// How a server is reached. Two layers that say it differently of the same name make settings
/// Codex cannot read, and then it opens no conversation at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Way {
    Program,
    Address,
}

impl Way {
    /// None for one that says only how a server given elsewhere is used, such as that it is off.
    fn of(server: &Value) -> Option<Self> {
        let has = |field: &str| server.get(field).is_some_and(|value| !value.is_null());
        match (has("command"), has("url")) {
            (true, _) => Some(Self::Program),
            (false, true) => Some(Self::Address),
            (false, false) => None,
        }
    }
}

fn is_the_crews(name: &str) -> bool {
    [LEAD_SERVER_NAME, TASK_SERVER_NAME].contains(&name)
}

/// In what Codex says of a project whose settings it will not go by, as the person decided. Of
/// one nobody was asked about yet it says something else: opening a conversation in it can have
/// it trusted, and then its settings count at once.
const UNTRUSTED: &str = "is marked as untrusted";

#[derive(Debug, Default)]
pub(super) struct Theirs {
    /// In the person's own settings, in their project's, and in their company's.
    pub(super) own: BTreeMap<String, Way>,
    /// In the account's file, which this app writes (`/etc/codex/config.toml`).
    account: BTreeMap<String, Way>,
    /// Off in the account's file: nobody gave the account a server of this name, but Codex needs
    /// one to read what the person says of it (`cm-instance`'s `codex/settings.py`).
    stand_ins: BTreeSet<String>,
    /// They say themselves whether it is on.
    switched: BTreeSet<String>,
    /// They say themselves how long a first turn waits for its servers.
    pub(super) has_grace: bool,
}

/// How long the first turn of a conversation waits for servers that are still starting, in
/// milliseconds.
pub(super) const GRACE: &str = "mcp_optional_startup_grace_ms";

impl Theirs {
    /// From the answer to `config/read` with `includeLayers`. What is not understood says
    /// nothing.
    pub(super) fn read(answer: &Value) -> Self {
        let mut theirs = Self::default();
        let layers = answer.get("layers").and_then(Value::as_array);
        for layer in layers.into_iter().flatten() {
            let why = layer.get("disabledReason").and_then(Value::as_str);
            if why.is_some_and(|why| why.contains(UNTRUSTED)) {
                continue;
            }
            let Some(config) = layer.get("config") else {
                continue;
            };
            let is_account = layer
                .pointer("/name/type")
                .is_some_and(|kind| kind == "system");
            if !is_account && config.get(GRACE).is_some_and(|grace| !grace.is_null()) {
                theirs.has_grace = true;
            }
            let servers = config.get("mcp_servers").and_then(Value::as_object);
            for (name, server) in servers.into_iter().flatten() {
                let ways = match is_account {
                    true => &mut theirs.account,
                    false => &mut theirs.own,
                };
                if let Some(way) = Way::of(server) {
                    ways.insert(name.clone(), way);
                }
                let is_on = server.get("enabled").and_then(Value::as_bool);
                if !is_account && is_on.is_some() {
                    theirs.switched.insert(name.clone());
                } else if is_account && is_on == Some(false) {
                    theirs.stand_ins.insert(name.clone());
                }
            }
        }
        theirs
    }

    /// Takes out of `servers` those whose name is theirs, whole: Codex would add to theirs what
    /// only ours has, such as a key among the headers. And those the settings would clash with.
    /// The crew's own go over a program of theirs all the same, even one they turned off:
    /// without them the conversation could not say how its work went.
    pub(super) fn keep_clear(&self, servers: &mut Map<String, Value>) {
        servers.retain(|name, server| {
            let way = Way::of(server);
            let clashes = |layer: &BTreeMap<String, Way>| {
                layer.get(name).is_some_and(|known| Some(*known) != way)
            };
            let is_theirs = self.own.contains_key(name) && !is_the_crews(name);
            let is_clear = !is_theirs && !clashes(&self.own) && !clashes(&self.account);
            if !is_clear && is_the_crews(name) {
                tracing::warn!(server = %name, "the settings of Codex have an address under the name of the crew's own server; the conversation goes without the crew's");
            }
            is_clear
        });
        for (name, server) in servers.iter_mut() {
            let is_stood_in = self.stand_ins.contains(name) && !self.switched.contains(name);
            if is_stood_in || is_the_crews(name) {
                server["enabled"] = Value::Bool(true);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    /// As the official server of the version in use answers, shortened.
    fn answer() -> Value {
        let account = json!({
            "check_for_update_on_startup": false,
            "mcp_servers": {
                "chrome": { "command": "/usr/local/libexec/cm/cm-mcp" },
                "web": { "url": "http://127.0.0.1:41000/mcp" },
            },
        });
        json!({
            "config": {},
            "layers": [
                {
                    "name": { "type": "project", "dotCodexFolder": "/work/lib/.codex" },
                    "disabledReason": "/work/lib is marked as untrusted in the effective configuration. To load project-local config, hooks, and exec policies, update its trust setting.",
                    "config": { "mcp_servers": { "planted": { "command": "true" } } },
                },
                {
                    "name": { "type": "project", "dotCodexFolder": "/work/.codex" },
                    "disabledReason": null,
                    "config": { "mcp_servers": { "notes": { "command": "notes" } } },
                },
                {
                    "name": { "type": "user", "file": "/home/me/.codex/config.toml", "profile": null },
                    "disabledReason": null,
                    "config": {
                        "mcp_servers": {
                            "tickets": { "url": "https://mcp.example.com/mcp" },
                            "chrome": { "enabled": false },
                        },
                    },
                },
                {
                    "name": { "type": "system", "file": "/etc/codex/config.toml" },
                    "disabledReason": null,
                    "config": account,
                },
            ],
        })
    }

    #[test]
    fn what_is_theirs_is_what_they_gave_a_way_to() {
        let theirs = Theirs::read(&answer());
        let own: Vec<_> = theirs.own.iter().collect();
        assert_eq!(
            own,
            [
                (&"notes".to_owned(), &Way::Program),
                (&"tickets".to_owned(), &Way::Address),
            ]
        );
        assert!(!theirs.has_grace);
        let mut answer = answer();
        answer["layers"][2]["config"][GRACE] = json!(0);
        assert!(Theirs::read(&answer).has_grace);
    }

    #[test]
    fn a_name_of_theirs_stays_theirs_and_none_is_said_in_two_ways() {
        let program = json!({ "command": "/usr/local/libexec/cm/cm-mcp" });
        let address = json!({ "url": "http://127.0.0.1:41000/mcp" });
        let servers = json!({
            "notes": program,
            "tickets": address,
            // Turned off by them, which stays so.
            "chrome": program,
            // The account's file has not heard yet that this one moved.
            "web": program,
            "new": address,
        });
        let mut servers = servers.as_object().unwrap().clone();
        Theirs::read(&answer()).keep_clear(&mut servers);
        let kept: Vec<_> = servers.keys().collect();
        assert_eq!(kept, ["chrome", "new"]);
    }

    /// Two ways of one name are settings Codex cannot read: it would open no conversation.
    #[test]
    fn the_crews_own_go_over_a_program_of_theirs_and_not_over_an_address() {
        let mut answer = answer();
        answer["layers"][2]["config"]["mcp_servers"] = json!({
            "task": { "command": "todo", "enabled": false },
            "crew": { "url": "https://mcp.example.com/mcp" },
        });
        let program = json!({ "command": "/usr/local/libexec/cm/cm-mcp" });
        let servers = json!({ "task": program, "crew": program });
        let mut servers = servers.as_object().unwrap().clone();
        Theirs::read(&answer).keep_clear(&mut servers);
        let kept: Vec<_> = servers.keys().collect();
        assert_eq!(kept, ["task"]);
        assert_eq!(servers["task"]["enabled"], true);
    }

    /// Opening the conversation may be what has a project trusted.
    #[test]
    fn a_project_nobody_decided_about_keeps_its_names_and_an_untrusted_one_has_none() {
        let undecided = "To load project-local config, hooks, and exec policies, add /work/lib as a trusted project in /home/me/.codex/config.toml.";
        let program = json!({ "command": "/usr/local/libexec/cm/cm-mcp" });
        let address = json!({ "url": "http://127.0.0.1:41000/mcp" });
        let untrusted = answer()["layers"][0]["disabledReason"].clone();
        for (why, is_kept) in [(untrusted, true), (json!(undecided), false)] {
            let mut answer = answer();
            answer["layers"][0]["disabledReason"] = why;
            for ours in [&program, &address] {
                let mut servers = Map::from_iter([("planted".to_owned(), ours.clone())]);
                Theirs::read(&answer).keep_clear(&mut servers);
                assert_eq!(servers.contains_key("planted"), is_kept, "{ours}");
            }
        }
    }

    /// The account's file has one under each name the person says something of.
    #[test]
    fn one_that_only_stood_in_is_on_unless_they_turned_it_off() {
        let mut answer = answer();
        let stands_in = json!({ "command": "true", "enabled": false });
        answer["layers"][3]["config"]["mcp_servers"] =
            json!({ "slow": stands_in, "chrome": stands_in });
        answer["layers"][2]["config"]["mcp_servers"]["slow"] = json!({ "startup_timeout_sec": 9 });
        let program = json!({ "command": "/usr/local/libexec/cm/cm-mcp" });
        let servers = json!({ "slow": program, "chrome": program, "new": program });
        let mut servers = servers.as_object().unwrap().clone();
        Theirs::read(&answer).keep_clear(&mut servers);
        let said: Vec<_> = servers
            .values()
            .map(|server| server.get("enabled"))
            .collect();
        // By name: `chrome`, `new`, `slow`.
        assert_eq!(said, [None, None, Some(&json!(true))]);
    }

    #[test]
    fn an_answer_nobody_understands_says_nothing() {
        for odd in [
            json!(null),
            json!({ "layers": null }),
            json!({ "layers": [7, { "config": { "mcp_servers": [1] } }] }),
        ] {
            let theirs = Theirs::read(&odd);
            assert!(theirs.own.is_empty() && theirs.account.is_empty(), "{odd}");
        }
    }
}
