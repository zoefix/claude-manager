//! Codex's settings for the whole machine, both files written whole by us.
//!
//! - `config.toml` has defaults and the account's MCP servers. The person's own
//!   `~/.codex/config.toml` overrules it key by key, and we never change that one. But Codex
//!   opens nothing at all once both say how the same server is reached: so `codex-settings`
//!   makes our file whenever Codex is about to start, from the list the app left in Linux
//!   (`set_servers`) and from what theirs says (`settings.py`).
//! - `requirements.toml` has what nobody overrules, and the hooks that keep builds where the
//!   account wants them (`builds`). The person's own hooks run next to these, so it never says
//!   `allow_managed_hooks_only`.

use std::sync::Arc;

use serde_json::{Map, Value};

use super::files::{self, GuestFile};
use super::ready::while_running;
use crate::error::Result;
use crate::runtime::Inner;
use crate::store::UserRecord;

const NOTE: &str = "# Written by Claude Manager at every start; changes are overwritten. Your own settings belong in ~/.codex/config.toml.\n";

const DEFAULTS: &str = r#"check_for_update_on_startup = false
# Only read where there is no AGENTS.md.
project_doc_fallback_filenames = ["CLAUDE.md"]
# Claude Code reads them whole, and Codex would stop after 32 KiB.
project_doc_max_bytes = 262144

[tools.update_plan]
enabled = true
"#;

const REQUIREMENTS: &str = r#"allowed_approvals_reviewers = ["user"]
allow_remote_control = false

[features]
# Without effect in config.toml.
daemon_updates = false
"#;

/// Of `config.toml` the program that makes it, and the other one.
pub(super) fn files(user: &UserRecord) -> Vec<GuestFile> {
    vec![
        GuestFile {
            path: "/usr/local/libexec/cm/codex-settings",
            mode: 0o755,
            content: program("", user),
        },
        GuestFile {
            path: "/etc/codex/requirements.toml",
            mode: 0o644,
            content: requirements(),
        },
    ]
}

fn requirements() -> String {
    let hooks = table("hooks", &crate::builds::codex_hooks());
    format!("{NOTE}{REQUIREMENTS}{hooks}")
}

/// `codex-settings`, for a Linux below `root`.
pub(super) fn program(root: &str, user: &UserRecord) -> String {
    let uid = user.uid.to_string();
    let told = super::assignments(&[
        ("root", root),
        ("uid", &uid),
        ("home", &user.home),
        ("defaults", &format!("{NOTE}{DEFAULTS}")),
        ("look", include_str!("settings.py")),
    ]);
    let functions = files::FUNCTIONS;
    let text = include_str!("codex-settings");
    format!("#!/bin/sh\n{}{told}{functions}{text}", files::NOTE)
}

/// Has these MCP servers in the settings from now on, in every boot, as far as the person's own
/// settings leave them their names. By name, what stands under `[mcp_servers.<name>]`.
pub(crate) async fn set_servers(inner: &Arc<Inner>, servers: &Map<String, Value>) -> Result<()> {
    let machine = inner.ready_machine()?;
    let client = machine.connected_client().await?;
    let list = list(servers);
    let is_wanted = inner.codex.wanted();
    let work = async move {
        // It may have been taken out meanwhile.
        if *is_wanted.borrow() {
            files::write(&client, &[list]).await?;
        }
        Ok(())
    };
    while_running(inner, &machine, inner.codex.in_turn(work)).await
}

/// What `codex-settings` picks from: by name, a server's piece of the file. Addresses and
/// headers can have keys in them, which are nobody else's.
fn list(servers: &Map<String, Value>) -> GuestFile {
    let pieces: Map<String, Value> = servers
        .iter()
        .filter_map(|(name, server)| {
            let piece = table(&format!("mcp_servers.{}", key(name)), server.as_object()?);
            (!piece.is_empty()).then(|| (name.clone(), piece.into()))
        })
        .collect();
    GuestFile {
        path: "/etc/cm/codex-servers.json",
        mode: 0o600,
        content: format!("{}\n", Value::Object(pieces)),
    }
}

/// A table with a line for each field; nothing at all without any.
fn table<'a>(name: &str, fields: impl IntoIterator<Item = (&'a String, &'a Value)>) -> String {
    let lines = pairs(fields).join("\n");
    match lines.is_empty() {
        true => lines,
        false => format!("\n[{name}]\n{lines}\n"),
    }
}

fn pairs<'a>(fields: impl IntoIterator<Item = (&'a String, &'a Value)>) -> Vec<String> {
    fields
        .into_iter()
        .filter_map(|(name, value)| Some(format!("{} = {}", key(name), inline(value)?)))
        .collect()
}

/// `value` on a single line, whatever is in it. TOML has no null: what is null is left out.
fn inline(value: &Value) -> Option<String> {
    Some(match value {
        Value::Null => return None,
        Value::Bool(is_true) => is_true.to_string(),
        // TOML's whole numbers end where `i64` does.
        Value::Number(number) => match number.as_i64() {
            Some(whole) => whole.to_string(),
            None => format!("{:?}", number.as_f64()?),
        },
        Value::String(text) => string(text),
        Value::Array(entries) => {
            let entries: Vec<String> = entries.iter().filter_map(inline).collect();
            format!("[{}]", entries.join(", "))
        }
        Value::Object(fields) => format!("{{{}}}", pairs(fields).join(", ")),
    })
}

fn key(name: &str) -> String {
    let is_bare = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-');
    match !name.is_empty() && name.bytes().all(is_bare) {
        true => name.to_owned(),
        false => string(name),
    }
}

/// TOML's escapes are JSON's, but it also wants DEL escaped.
fn string(text: &str) -> String {
    Value::from(text).to_string().replace('\u{7f}', "\\u007F")
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::collections::BTreeMap;

    use serde_json::json;

    use super::*;

    /// The pieces for `servers`, by name.
    fn pieces(servers: Value) -> BTreeMap<String, String> {
        let file = list(servers.as_object().unwrap());
        assert_eq!(file.path, "/etc/cm/codex-servers.json");
        assert_eq!(file.mode, 0o600);
        serde_json::from_str(&file.content).unwrap()
    }

    #[test]
    fn each_server_is_a_piece_of_the_file() {
        let servers = json!({
            "notes": {
                "command": "python3",
                "args": ["-B", "/bed/bed/mcp_server.py"],
                "env": {"MCP_EXTRA": "/home/lab/extra.json"},
                "cwd": null,
                "tool_timeout_sec": 900,
                "tools": {"save": {"approval_mode": "approve"}},
            },
            // A server that has nothing in it would keep the service from starting at all.
            "nothing": {},
            "null": {"command": null},
            "words": "python3",
        });
        let notes = r#"
[mcp_servers.notes]
args = ["-B", "/bed/bed/mcp_server.py"]
command = "python3"
env = {MCP_EXTRA = "/home/lab/extra.json"}
tool_timeout_sec = 900
tools = {save = {approval_mode = "approve"}}
"#;
        let expected = BTreeMap::from([("notes".to_owned(), notes.to_owned())]);
        assert_eq!(pieces(servers), expected);
        assert_eq!(pieces(json!({})), BTreeMap::new());
    }

    #[test]
    fn every_kind_of_value_has_its_form() {
        for (value, expected) in [
            (json!([true, null, false]), "[true, false]"),
            (json!([-7, 0.5, 1e300]), "[-7, 0.5, 1e300]"),
            (
                json!([i64::MAX, i64::MIN]),
                "[9223372036854775807, -9223372036854775808]",
            ),
            // One more than TOML's whole numbers go.
            (json!(9_223_372_036_854_775_808_u64), "9.223372036854776e18"),
            (json!([[], {}, ""]), r#"[[], {}, ""]"#),
            (json!({"a": {"b": null, "c d": 1}}), r#"{a = {"c d" = 1}}"#),
        ] {
            assert_eq!(inline(&value).as_deref(), Some(expected), "{value}");
        }
        assert_eq!(inline(&Value::Null), None);
    }

    #[test]
    fn no_name_and_no_value_gets_out_of_its_line() {
        for (text, expected) in [
            ("cm-pages_2", r#""cm-pages_2""#),
            ("", r#""""#),
            ("a.b c", r#""a.b c""#),
            ("笔记", r#""笔记""#),
            (
                "x]\n[features]\nhooks = false",
                r#""x]\n[features]\nhooks = false""#,
            ),
            ("\"\"\" = 1 # '''", r#""\"\"\" = 1 # '''""#),
            ("C:\\new\\u0041\\", r#""C:\\new\\u0041\\""#),
            ("\r\t\u{0}\u{1b}\u{7f}", r#""\r\t\u0000\u001b\u007F""#),
        ] {
            let name = match text {
                "cm-pages_2" => text,
                _ => expected,
            };
            let server = format!(
                "\n[mcp_servers.{name}]\ncommand = {expected}\nenv = {{{name} = {expected}}}\n"
            );
            assert_eq!(
                pieces(json!({text: {"command": text, "env": {text: text}}})),
                BTreeMap::from([(text.to_owned(), server)])
            );
        }
    }
}
