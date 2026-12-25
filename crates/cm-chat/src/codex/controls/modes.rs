//! The permission modes in the official server's words: when it asks, and what its sandbox lets a
//! command touch. The person themselves answers whatever it asks, in every mode. To plan is a way
//! of working there, beside those two: here it is a mode in which nothing can be written.

use cm_chat_proto::PermissionModeId;
use serde_json::{Map, Value, json};

use crate::codex::wire::text;

/// Those a conversation may be in, in the order to show them.
pub const OFFERED: [PermissionModeId; 4] = [
    PermissionModeId::Default,
    PermissionModeId::AcceptEdits,
    PermissionModeId::Plan,
    PermissionModeId::Bypass,
];

/// `mode` where there is such a one here, else the strictest.
pub(super) fn or_strictest(mode: PermissionModeId) -> PermissionModeId {
    if OFFERED.contains(&mode) {
        mode
    } else {
        PermissionModeId::Default
    }
}

/// What a conversation is opened with. Without a mode the account's own settings hold until the
/// first message goes.
pub(super) fn thread_settings(mode: Option<PermissionModeId>) -> Map<String, Value> {
    let mut settings = reviewed();
    if let Some(mode) = mode {
        let sandbox = match mode {
            PermissionModeId::AcceptEdits => "workspace-write",
            PermissionModeId::Bypass => "danger-full-access",
            _ => "read-only",
        };
        settings.insert("approvalPolicy".to_owned(), json!(approval_policy(mode)));
        settings.insert("sandbox".to_owned(), json!(sandbox));
    }
    settings
}

/// What a turn is started with. It names the sandbox otherwise than the opening does, and the
/// server ignores a wrong name without a word.
pub(super) fn turn_settings(mode: PermissionModeId) -> Map<String, Value> {
    let sandbox = match mode {
        PermissionModeId::AcceptEdits => {
            json!({ "type": "workspaceWrite", "networkAccess": false })
        }
        PermissionModeId::Bypass => json!({ "type": "dangerFullAccess" }),
        _ => json!({ "type": "readOnly" }),
    };
    let mut settings = reviewed();
    settings.insert("approvalPolicy".to_owned(), json!(approval_policy(mode)));
    settings.insert("sandboxPolicy".to_owned(), sandbox);
    settings
}

/// The way of working a turn in `mode` is told. It holds from then on, for others' turns too, and
/// its model and effort win over those the turn names.
pub(super) fn way_of_working(mode: PermissionModeId, model: &str, effort: Option<&str>) -> Value {
    let way = match mode {
        PermissionModeId::Plan => "plan",
        _ => "default",
    };
    json!({
        "mode": way,
        "settings": {
            "model": model,
            "reasoning_effort": effort,
            // The server has instructions of its own for each.
            "developer_instructions": null,
        },
    })
}

/// Whether the server has a conversation plan, by its `settings`.
pub(super) fn is_planning(settings: &Value) -> bool {
    let way = settings.get("collaborationMode").unwrap_or(&Value::Null);
    text(way, "mode") == Some("plan")
}

/// Never left to a model.
fn reviewed() -> Map<String, Value> {
    Map::from_iter([("approvalsReviewer".to_owned(), json!("user"))])
}

fn approval_policy(mode: PermissionModeId) -> &'static str {
    match mode {
        PermissionModeId::Bypass => "never",
        _ => "on-request",
    }
}

/// The mode the server says it opened a conversation in; the strictest for a pair that is none
/// of them, which the next message then goes with.
pub(super) fn opened_in(answer: &Value) -> PermissionModeId {
    if is_planning(answer) {
        return PermissionModeId::Plan;
    }
    let sandbox = answer.get("sandbox").unwrap_or(&Value::Null);
    let has_network = sandbox.get("networkAccess") == Some(&Value::Bool(true));
    match (text(answer, "approvalPolicy"), text(sandbox, "type")) {
        (Some("on-request"), Some("workspaceWrite")) if !has_network => {
            PermissionModeId::AcceptEdits
        }
        (Some("never"), Some("dangerFullAccess")) => PermissionModeId::Bypass,
        _ => PermissionModeId::Default,
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn opens_a_conversation_in_the_words_of_its_mode() {
        for (mode, words) in [
            (
                PermissionModeId::Default,
                json!({
                    "approvalPolicy": "on-request",
                    "approvalsReviewer": "user",
                    "sandbox": "read-only",
                }),
            ),
            (
                PermissionModeId::AcceptEdits,
                json!({
                    "approvalPolicy": "on-request",
                    "approvalsReviewer": "user",
                    "sandbox": "workspace-write",
                }),
            ),
            (
                PermissionModeId::Plan,
                json!({
                    "approvalPolicy": "on-request",
                    "approvalsReviewer": "user",
                    "sandbox": "read-only",
                }),
            ),
            (
                PermissionModeId::Bypass,
                json!({
                    "approvalPolicy": "never",
                    "approvalsReviewer": "user",
                    "sandbox": "danger-full-access",
                }),
            ),
        ] {
            assert_eq!(Value::Object(thread_settings(Some(mode))), words);
        }
    }

    #[test]
    fn starts_a_turn_in_the_words_of_its_mode() {
        for (mode, words) in [
            (
                PermissionModeId::Default,
                json!({
                    "approvalPolicy": "on-request",
                    "approvalsReviewer": "user",
                    "sandboxPolicy": { "type": "readOnly" },
                }),
            ),
            (
                PermissionModeId::AcceptEdits,
                json!({
                    "approvalPolicy": "on-request",
                    "approvalsReviewer": "user",
                    "sandboxPolicy": { "type": "workspaceWrite", "networkAccess": false },
                }),
            ),
            (
                PermissionModeId::Plan,
                json!({
                    "approvalPolicy": "on-request",
                    "approvalsReviewer": "user",
                    "sandboxPolicy": { "type": "readOnly" },
                }),
            ),
            (
                PermissionModeId::Bypass,
                json!({
                    "approvalPolicy": "never",
                    "approvalsReviewer": "user",
                    "sandboxPolicy": { "type": "dangerFullAccess" },
                }),
            ),
        ] {
            assert_eq!(Value::Object(turn_settings(mode)), words);
        }
    }

    #[test]
    fn says_whether_a_turn_plans_in_the_servers_own_words() {
        let told = |mode, effort| way_of_working(mode, "gpt-5.5", effort);
        assert_eq!(
            told(PermissionModeId::Plan, Some("medium")),
            json!({
                "mode": "plan",
                "settings": {
                    "model": "gpt-5.5",
                    "reasoning_effort": "medium",
                    "developer_instructions": null,
                },
            })
        );
        for mode in OFFERED {
            let way = if mode == PermissionModeId::Plan {
                "plan"
            } else {
                "default"
            };
            assert_eq!(told(mode, None)["mode"], way, "{mode:?}");
            assert_eq!(
                told(mode, None)["settings"]["reasoning_effort"],
                json!(null)
            );
        }
    }

    #[test]
    fn leaves_a_mode_nobody_named_to_the_account() {
        assert_eq!(
            Value::Object(thread_settings(None)),
            json!({ "approvalsReviewer": "user" })
        );
    }

    #[test]
    fn takes_a_mode_there_is_not_for_the_strictest() {
        for mode in OFFERED {
            assert_eq!(or_strictest(mode), mode);
        }
        for mode in [
            PermissionModeId::Auto,
            PermissionModeId::DontAsk,
            PermissionModeId::Unknown,
        ] {
            assert_eq!(or_strictest(mode), PermissionModeId::Default);
        }
    }

    /// As `thread/start` answers it.
    fn opened(policy: Value, sandbox: Value) -> PermissionModeId {
        opened_in(&json!({
            "model": "gpt-5.5",
            "approvalPolicy": policy,
            "approvalsReviewer": "user",
            "sandbox": sandbox,
            "reasoningEffort": null,
        }))
    }

    fn work_folder(has_network: bool) -> Value {
        json!({
            "type": "workspaceWrite",
            "writableRoots": [],
            "networkAccess": has_network,
            "excludeTmpdirEnvVar": false,
            "excludeSlashTmp": false,
        })
    }

    #[test]
    fn reads_the_mode_off_the_answer() {
        let read_only = json!({ "type": "readOnly", "networkAccess": false });
        for (policy, sandbox, mode) in [
            ("on-request", read_only, PermissionModeId::Default),
            (
                "on-request",
                work_folder(false),
                PermissionModeId::AcceptEdits,
            ),
            (
                "never",
                json!({ "type": "dangerFullAccess" }),
                PermissionModeId::Bypass,
            ),
        ] {
            assert_eq!(opened(json!(policy), sandbox.clone()), mode, "{sandbox}");
        }
    }

    #[test]
    fn a_conversation_that_plans_is_in_that_mode_whatever_else_it_may_do() {
        let way = |mode: Value| {
            json!({
                "approvalPolicy": "never",
                "sandbox": { "type": "dangerFullAccess" },
                "collaborationMode": { "mode": mode, "settings": { "model": "gpt-5.5" } },
            })
        };
        assert_eq!(opened_in(&way(json!("plan"))), PermissionModeId::Plan);
        for other in [json!("default"), json!("of-later-on"), json!(null)] {
            assert_eq!(opened_in(&way(other)), PermissionModeId::Bypass);
        }
        assert!(!is_planning(&json!({ "collaborationMode": "plan" })));
    }

    #[test]
    fn takes_any_other_pair_for_the_strictest_mode() {
        let read_only = json!({ "type": "readOnly", "networkAccess": false });
        let granular = json!({ "granular": { "sandbox_approval": true, "rules": true } });
        for (policy, sandbox) in [
            (json!("on-request"), json!({ "type": "dangerFullAccess" })),
            (json!("on-request"), work_folder(true)),
            (json!("never"), work_folder(false)),
            (json!("never"), read_only.clone()),
            (json!("untrusted"), read_only.clone()),
            (granular, read_only),
            (Value::Null, Value::Null),
            (json!(3), json!("workspaceWrite")),
        ] {
            let mode = opened(policy.clone(), sandbox.clone());
            assert_eq!(mode, PermissionModeId::Default, "{policy} {sandbox}");
        }
        assert_eq!(opened_in(&Value::Null), PermissionModeId::Default);
    }
}
