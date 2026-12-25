//! `item/commandExecution/requestApproval`: a command to run, words to type into a terminal that
//! is open already, or a host to reach.

use cm_chat_proto::PermissionOption;
use cm_chat_proto::limits::one_line;
use serde_json::{Map, Value};

use super::draft::{self, Draft};
use super::line::{self, Line};
use super::{Approval, Kind, folder, who};
use crate::codex::{shell, wire};

const MORE: &str = "additionalPermissions";
const COMMAND: &str = "command";
const TYPING: &str = "writeStdin";
/// How the folder follows a command in the detail, for whoever reads it off there.
const FOLDER: &str = "\n\ncwd: ";

pub(super) fn approval(params: &Value, item: Option<&Value>, agent: Option<&str>) -> Approval {
    let rule = Rule::of(params);
    let fields = fields_of(params);
    let is_known = fields.contains_key("command") || fields.contains_key("url");
    let is_whole = is_known && !passes_for_a_folder(&fields);
    let of_the_command = [
        (
            is_retry(params),
            "codex_card_outside_sandbox",
            "这条命令被 Codex 自己的限制挡住了，没有跑成。这次会不受限制地再跑一次：\
             能改这个账号能改的任何文件，也能联网。",
        ),
        (
            fields.contains_key(MORE),
            "codex_card_more_permissions",
            "这条命令还要更多权限，列在下面。",
        ),
        (
            !is_known,
            "codex_card_command_unknown",
            "没有收到要跑的是哪条命令。",
        ),
    ];
    let of_the_command = of_the_command.into_iter().filter(|(is_so, ..)| *is_so);
    let of_the_command = of_the_command.map(|(_, code, text)| Line::new(code, text));
    let lines: Vec<Line> = opening(params, item, agent)
        .into_iter()
        .chain(later_kind(params))
        .chain(of_the_command)
        .chain(draft::reason(params))
        .chain(rule.as_ref().map(Rule::consequence))
        .collect();
    let description = line::description(&lines);
    let input = draft::described(Value::Object(fields), description.as_deref());
    let mut draft = Draft::of("Bash", input);
    draft.lines = lines;
    draft.note_cuts(
        params,
        &[
            "/command",
            "/cwd",
            "/networkApprovalContext",
            "/additionalPermissions",
        ],
    );
    if !is_whole {
        draft.whole = draft.whole.or(Some(0));
    }
    draft.options = rule.iter().map(Rule::option).collect();
    // The server keeps a yes "for this conversation" to a command or a host, though it lists that
    // answer for hosts only; what is typed into a terminal it asks about every time.
    let can_remember = !is_typing(params);
    let rule = rule.map(|rule| rule.proposed);
    draft.into_approval(can_remember, Kind::Decision { rule })
}

fn is_typing(params: &Value) -> bool {
    wire::text(params, "kind") == Some(TYPING)
}

/// A kind of request this app does not know, by the server's own name for it.
fn later_kind(params: &Value) -> Option<Line> {
    let kind = params.get("kind").filter(|kind| !kind.is_null())?;
    let name = kind
        .as_str()
        .map_or_else(|| kind.to_string(), str::to_owned);
    let is_known = [COMMAND, TYPING].contains(&name.as_str());
    (!is_known).then(|| Line::theirs(&format!("kind: {}", one_line(&name))))
}

/// The request names no folder, and the command's own words read as if it did.
fn passes_for_a_folder(fields: &Map<String, Value>) -> bool {
    let command = fields.get("command").and_then(Value::as_str);
    !fields.contains_key("cwd") && command.is_some_and(|command| command.contains(FOLDER))
}

/// The command ran once already, and its sandbox stopped it.
fn is_retry(params: &Value) -> bool {
    wire::text(params, "approvalId").is_some_and(|id| id.starts_with("sandbox-retry:"))
        || wire::text(params, "reason") == Some("command failed; retry without sandbox?")
}

/// Everything it asks for, by the names the desktop lists it under.
fn fields_of(params: &Value) -> Map<String, Value> {
    let text = |key: &str| wire::text(params, key).filter(|text| !text.is_empty());
    let address = reached(params).map(|(host, protocol)| match protocol {
        "" => host.to_owned(),
        _ => format!("{protocol}://{host}"),
    });
    let more = params.get(MORE).filter(|more| !more.is_null());
    [
        (
            "command",
            text("command").map(shell::plain).map(Value::from),
        ),
        ("url", address.map(Value::from)),
        ("cwd", text("cwd").map(folder::as_here).map(Value::from)),
        (MORE, more.cloned()),
    ]
    .into_iter()
    .filter_map(|(key, value)| Some((key.to_owned(), value?)))
    .collect()
}

/// The host it would reach, and over which protocol. Such a request mostly has no command.
fn reached(params: &Value) -> Option<(&str, &str)> {
    let network = params.get("networkApprovalContext")?;
    let host = wire::text(network, "host").filter(|host| !host.is_empty())?;
    Some((host, wire::text(network, "protocol").unwrap_or_default()))
}

/// Who wants what, where the command alone does not say it. `item` is the terminal's when
/// something is to be typed.
fn opening(params: &Value, item: Option<&Value>, agent: Option<&str>) -> Option<Line> {
    let who = who(agent);
    let line = if is_typing(params) {
        let terminal = item
            .and_then(|item| wire::text(item, "command"))
            .map(|command| one_line(&shell::plain(command)))
            .filter(|command| !command.is_empty());
        match terminal {
            Some(command) => {
                let text = format!("{who}要往开着的终端（{command}）里打字。");
                Line::new("codex_card_types", text).with("command", command)
            }
            None => Line::new(
                "codex_card_types",
                format!("{who}要往一个开着的终端里打字。"),
            ),
        }
    } else if let Some((host, protocol)) = reached(params) {
        let (host, protocol) = (one_line(host), one_line(protocol));
        let over = match protocol.as_str() {
            "" => String::new(),
            _ => format!("（{protocol}）"),
        };
        Line::new("codex_card_connects", format!("{who}要连到 {host}{over}。"))
            .with("host", host)
            .with("protocol", protocol)
    } else {
        agent?;
        Line::new("codex_card_runs", format!("{who}要跑一条命令。"))
    };
    Some(line.by(agent))
}

/// Commands the server would not ask about again.
struct Rule {
    /// Just as the server put it.
    proposed: Value,
    /// As a person would type it.
    words: String,
    /// It is a whole script, and only the same one goes by it; else it is how a command begins.
    is_script: bool,
}

impl Rule {
    fn of(params: &Value) -> Option<Self> {
        let proposed = proposed_rule(params)?;
        let list: Vec<&str> = proposed
            .as_array()?
            .iter()
            .map(Value::as_str)
            .collect::<Option<_>>()?;
        let (words, is_script) = match list.as_slice() {
            [shell, "-lc" | "-c", script] if is_shell(shell) => (script.trim().to_owned(), true),
            list => {
                let typed: Vec<String> = list.iter().map(|word| quoted(word)).collect();
                (typed.join(" "), false)
            }
        };
        // Nobody agrees to a rule by the start of it, which is all a line would show.
        (!words.is_empty() && one_line(&words) == words).then(|| Self {
            proposed: proposed.clone(),
            words,
            is_script,
        })
    }

    fn option(&self) -> PermissionOption {
        draft::always(&self.words)
    }

    /// What the option's own words do not say, for the person to read before choosing it.
    fn consequence(&self) -> Line {
        let (code, which) = if self.is_script {
            ("codex_card_rule_same", "以后一模一样的命令".to_owned())
        } else {
            let which = format!("以后开头是「{}」的命令", self.words);
            ("codex_card_rule_prefix", which)
        };
        let text = format!(
            "如果选「始终允许」：{which}都不再问，也不受 Codex 自己的限制\
             （能改这个账号能改的任何文件，也能联网），对这个账号的所有 Codex 对话都有效。"
        );
        Line::new(code, text).with("command", self.words.as_str())
    }
}

/// The rule among the answers the server lists; the one it proposes only where it lists none,
/// for it also proposes one where it would not take it.
fn proposed_rule(params: &Value) -> Option<&Value> {
    let is_cut = |at: &str| draft::cut_under(params, at).is_some();
    if is_cut("/availableDecisions") || is_cut("/proposedExecpolicyAmendment") {
        return None;
    }
    match params.get("availableDecisions").and_then(Value::as_array) {
        Some(listed) => listed.iter().find_map(|decision| {
            decision
                .get("acceptWithExecpolicyAmendment")?
                .get("execpolicy_amendment")
        }),
        None => params.get("proposedExecpolicyAmendment"),
    }
}

fn is_shell(path: &str) -> bool {
    matches!(path.rsplit('/').next(), Some("bash" | "zsh" | "sh"))
}

/// A word as it is typed in a shell: in quotes where it would come apart.
fn quoted(word: &str) -> String {
    let is_plain = |c: char| c.is_alphanumeric() || "%+,-./:=@_".contains(c);
    if !word.is_empty() && word.chars().all(is_plain) {
        return word.to_owned();
    }
    format!("'{}'", word.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::limits::MAX_TOOL_STRING_BYTES;
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;
    use crate::codex::approval::tests::{card, codes, told};

    const METHOD: &str = "item/commandExecution/requestApproval";

    fn asks(command: &str, rule: &[&str]) -> Value {
        json!({
            "kind": "command",
            "threadId": "thread",
            "turnId": "turn",
            "itemId": "k1",
            "startedAtMs": 1_798_021_720_057_i64,
            "environmentId": "local",
            "command": command,
            "cwd": "/home/lab/work",
            "commandActions": [{ "type": "unknown", "command": command }],
            "proposedExecpolicyAmendment": rule,
            "availableDecisions": [
                "accept",
                { "acceptWithExecpolicyAmendment": { "execpolicy_amendment": rule } },
                "cancel",
            ],
        })
    }

    fn typing(words: &str) -> Value {
        let command = format!("write_stdin --session-id 91524 '{words}'");
        json!({
            "kind": "writeStdin",
            "threadId": "thread",
            "turnId": "turn",
            "itemId": "w1",
            "approvalId": "w2",
            "environmentId": "local",
            "reason": "Send input to an existing terminal.",
            "command": command,
            "cwd": "/home/lab/work",
            "commandActions": [{ "type": "unknown", "command": command }],
            "availableDecisions": ["accept", "cancel"],
        })
    }

    fn reaching(host: &str) -> Value {
        let allow = json!({ "host": host, "action": "allow" });
        json!({
            "kind": "command",
            "threadId": "thread",
            "turnId": "turn",
            "itemId": format!("network#local#https#{host}#443#1"),
            "environmentId": "local",
            "reason": format!("Network access to {host} requires approval"),
            "networkApprovalContext": { "host": host, "protocol": "https" },
            "proposedNetworkPolicyAmendments": [allow, { "host": host, "action": "deny" }],
            "availableDecisions": [
                "accept",
                "acceptForSession",
                { "applyNetworkPolicyAmendment": { "network_policy_amendment": allow } },
                "cancel",
            ],
        })
    }

    #[test]
    fn a_command_is_shown_without_its_shell_and_with_its_folder() {
        let approval = card(METHOD, &asks("/bin/bash -lc ls", &["ls"]), None, None);
        let told = told(&approval);
        assert_eq!((told.tool, told.subject), ("Bash", "ls"));
        assert_eq!(told.detail, "ls\n\ncwd: /home/lab/work");
        assert_eq!(told.total, None);
        assert_eq!(
            approval.input,
            json!({ "command": "ls", "cwd": "/home/lab/work", "description": told.description })
        );
        assert!(approval.ask.is_answerable_away());
    }

    #[test]
    fn the_reason_is_shown_in_the_words_of_whoever_asks() {
        let mut params = asks("/bin/bash -lc 'touch /home/lab/up.txt'", &["touch"]);
        params["reason"] = json!("May I write there?");
        let approval = card(METHOD, &params, None, None);
        assert!(
            told(&approval)
                .description
                .starts_with("Codex 说：「May I write there?」")
        );
    }

    #[test]
    fn a_command_asked_about_twice_says_that_the_second_time_is_outside_the_sandbox() {
        let first = asks("/bin/bash -lc 'touch in.txt'", &["touch", "in.txt"]);
        let mut again = first.clone();
        again["approvalId"] = json!("sandbox-retry:1");
        again["reason"] = json!("command failed; retry without sandbox?");
        let mut only_the_id = again.clone();
        only_the_id["reason"] = json!(null);
        let [first, again, only_the_id] =
            [first, again, only_the_id].map(|params| card(METHOD, &params, None, None));
        for approval in [&first, &again, &only_the_id] {
            assert_eq!(told(approval).subject, "touch in.txt");
            assert_eq!(told(approval).total, None);
        }
        assert!(!told(&first).description.contains("再跑一次"));
        assert!(told(&again).description.contains("不受限制地再跑一次"));
        assert!(
            told(&again)
                .description
                .contains("command failed; retry without sandbox?")
        );
        assert!(
            told(&only_the_id)
                .description
                .contains("不受限制地再跑一次")
        );
    }

    #[test]
    fn a_rule_is_offered_in_its_words_with_what_comes_of_it() {
        let params = asks("/bin/bash -lc 'touch in.txt'", &["touch", "in.txt"]);
        let approval = card(METHOD, &params, None, None);
        assert_eq!(told(&approval).options, [draft::always("touch in.txt")]);
        for words in [
            "「touch in.txt」",
            "都不再问",
            "不受 Codex 自己的限制",
            "所有 Codex 对话",
        ] {
            assert!(told(&approval).description.contains(words), "{words}");
        }
    }

    #[test]
    fn a_rule_that_is_a_whole_script_is_not_called_the_start_of_a_command() {
        let script = "echo 3 > count.txt";
        let params = asks(
            "/bin/bash -lc 'echo 3 > count.txt'",
            &["/bin/bash", "-lc", script],
        );
        let approval = card(METHOD, &params, None, None);
        assert_eq!(told(&approval).options, [draft::always(script)]);
        assert!(told(&approval).description.contains("一模一样的命令"));
        assert!(!told(&approval).description.contains("开头是"));
    }

    #[test]
    fn words_that_would_come_apart_are_quoted() {
        assert_eq!(quoted("--name=a/b"), "--name=a/b");
        assert_eq!(quoted("名字"), "名字");
        assert_eq!(quoted(""), "''");
        assert_eq!(quoted("two words"), "'two words'");
        assert_eq!(quoted("it's"), r"'it'\''s'");
        let params = asks("git commit", &["python3", "-c", "print(1)"]);
        let approval = card(METHOD, &params, None, None);
        assert_eq!(
            told(&approval).options,
            [draft::always("python3 -c 'print(1)'")]
        );
    }

    #[test]
    fn a_rule_the_server_does_not_list_is_offered_only_when_it_lists_nothing() {
        let mut params = asks("/bin/bash -lc ls", &["ls"]);
        params["availableDecisions"] = json!(["accept", "cancel"]);
        assert_eq!(told(&card(METHOD, &params, None, None)).options, []);
        for nothing in [json!(null), json!("odd")] {
            params["availableDecisions"] = nothing;
            assert_eq!(
                told(&card(METHOD, &params, None, None)).options,
                [draft::always("ls")]
            );
        }
        params["proposedExecpolicyAmendment"] = json!(null);
        assert_eq!(told(&card(METHOD, &params, None, None)).options, []);
    }

    #[test]
    fn a_rule_nobody_can_read_whole_is_not_offered() {
        let long = "a".repeat(201);
        for rule in [
            json!([]),
            json!({}),
            json!(["ls", 3]),
            json!("ls"),
            json!([long]),
            json!(["/bin/bash", "-lc", "cat <<'END'\ntext\nEND"]),
        ] {
            let mut params = asks("/bin/bash -lc ls", &["ls"]);
            params["availableDecisions"][1]["acceptWithExecpolicyAmendment"]["execpolicy_amendment"] =
                rule.clone();
            let approval = card(METHOD, &params, None, None);
            assert_eq!(told(&approval).options, [], "{rule}");
            assert_eq!(told(&approval).description, "", "{rule}");
        }
        for at in [
            "/availableDecisions/1/acceptWithExecpolicyAmendment/execpolicy_amendment/0",
            "/proposedExecpolicyAmendment",
        ] {
            let mut params = asks("/bin/bash -lc ls", &["ls"]);
            params["_cut"] = json!([{ "at": at, "total": 2_000_000 }]);
            assert_eq!(told(&card(METHOD, &params, None, None)).options, [], "{at}");
        }
    }

    #[test]
    fn typing_into_a_terminal_says_so_and_is_asked_every_time() {
        let terminal = json!({
            "type": "commandExecution",
            "id": "w1",
            "command": "/bin/bash -lc bash",
        });
        let params = typing("touch typed.txt\n");
        let approval = card(METHOD, &params, Some(&terminal), None);
        let told_of = told(&approval);
        assert!(
            told_of
                .description
                .starts_with("Codex 要往开着的终端（bash）里打字。")
        );
        assert!(told_of.description.contains("Send input to an existing"));
        assert!(told_of.detail.contains("touch typed.txt\n"));
        assert_eq!(told_of.options, []);
        assert!(!approval.can_remember);

        let unknown = card(METHOD, &params, None, Some("Ada"));
        assert!(
            told(&unknown)
                .description
                .starts_with("子代理「Ada」要往一个开着的终端里打字。")
        );
    }

    #[test]
    fn a_host_to_reach_is_named_where_there_is_no_command() {
        let approval = card(METHOD, &reaching("example.com"), None, None);
        let told = told(&approval);
        assert_eq!((told.tool, told.subject), ("Bash", "example.com"));
        assert_eq!(told.detail, "https://example.com");
        assert!(
            told.description
                .starts_with("Codex 要连到 example.com（https）。")
        );
        assert!(told.description.contains("requires approval"));
        assert_eq!(told.total, None);
        assert_eq!(told.options, []);
        assert!(approval.can_remember);
    }

    #[test]
    fn a_command_that_also_names_a_host_shows_both() {
        let mut params = asks("/bin/bash -lc 'curl example.com'", &["curl"]);
        params["networkApprovalContext"] = json!({ "host": "example.com" });
        let approval = card(METHOD, &params, None, None);
        let told = told(&approval);
        assert_eq!(told.subject, "curl example.com");
        assert_eq!(
            told.detail,
            "curl example.com\n\ncwd: /home/lab/work\nurl: example.com"
        );
        assert!(told.description.starts_with("Codex 要连到 example.com。"));
    }

    #[test]
    fn more_permissions_than_the_sandbox_gives_are_all_listed() {
        let mut params = asks("/bin/bash -lc 'touch /home/lab/extra/one.txt'", &["touch"]);
        params["availableDecisions"] = json!(["accept", "cancel"]);
        params["additionalPermissions"] = json!({
            "network": { "enabled": true },
            "fileSystem": { "read": ["/etc"], "write": ["/home/lab/extra"] },
        });
        let approval = card(METHOD, &params, None, None);
        let told = told(&approval);
        assert!(told.description.contains("还要更多权限"));
        for words in ["\"enabled\": true", "\"/etc\"", "\"/home/lab/extra\""] {
            assert!(told.detail.contains(words), "{words}");
        }
        assert_eq!(
            approval.input["additionalPermissions"],
            params["additionalPermissions"]
        );
        assert_eq!(told.options, []);
        assert!(approval.can_remember);
    }

    #[test]
    fn a_command_the_relay_cut_is_for_the_desktop_only() {
        for (at, total) in [
            ("/command", 2_000_000),
            ("/cwd", 3),
            ("/additionalPermissions/fileSystem/write", 90_000),
        ] {
            let mut params = asks("/bin/bash -lc 'echo start…end'", &["echo"]);
            params["_cut"] = json!([{ "at": at, "total": total }]);
            let approval = card(METHOD, &params, None, None);
            let told = told(&approval);
            assert!(!approval.ask.is_answerable_away(), "{at}");
            assert!(told.total > Some(told.detail.len() as u32), "{at}");
            let shown = approval.input["truncated"].as_str().expect("a start");
            assert!(shown.starts_with(told.description), "{at}");
            assert!(shown.contains("echo start…end"), "{at}");
        }
        let mut params = asks("/bin/bash -lc ls", &["ls"]);
        params["_cut"] = json!([{ "at": "/commandActions", "total": 5000 }]);
        assert_eq!(told(&card(METHOD, &params, None, None)).total, None);
    }

    #[test]
    fn a_kind_this_app_does_not_know_is_named_on_the_card() {
        let mut params = asks("/bin/bash -lc ls", &["ls"]);
        params["availableDecisions"] = json!(["accept", "cancel"]);
        for (kind, said) in [
            (json!("command"), ""),
            (json!(null), ""),
            (json!("runLater"), "kind: runLater"),
            (json!(3), "kind: 3"),
        ] {
            params["kind"] = kind;
            let approval = card(METHOD, &params, None, None);
            assert_eq!(told(&approval).description, said);
            assert_eq!(codes(&approval), [], "in nobody's words but the server's");
            assert!(approval.ask.is_answerable_away());
        }
    }

    #[test]
    fn words_of_a_command_never_pass_for_the_folder_it_runs_in() {
        let mut params = asks("ls\n\ncwd: /home/lab/work", &["ls"]);
        let approval = card(METHOD, &params, None, None);
        assert_eq!(
            told(&approval).detail,
            "ls\n\ncwd: /home/lab/work\n\ncwd: /home/lab/work"
        );
        assert!(approval.ask.is_answerable_away());
        params["cwd"] = json!(null);
        let approval = card(METHOD, &params, None, None);
        assert!(!approval.ask.is_answerable_away(), "it names none");
        assert_eq!(told(&approval).detail, "ls\n\ncwd: /home/lab/work");
    }

    #[test]
    fn a_long_command_is_whole_in_the_detail() {
        let command = format!("echo {}", "a".repeat(MAX_TOOL_STRING_BYTES));
        let approval = card(METHOD, &asks(&command, &["echo"]), None, None);
        assert!(told(&approval).detail.starts_with(&command));
        assert_eq!(told(&approval).total, None);
        assert_eq!(approval.input, Value::Null);
        assert_eq!(told(&approval).subject.chars().count(), 200);
    }

    #[test]
    fn a_request_that_names_no_command_is_for_the_desktop_only() {
        for params in [
            json!(null),
            json!({}),
            json!({ "command": null, "cwd": "/home/lab/work", "reason": "Why not?" }),
            json!({ "command": ["ls"], "networkApprovalContext": { "host": "" } }),
        ] {
            let approval = card(METHOD, &params, None, None);
            assert_eq!(told(&approval).tool, "Bash");
            assert!(told(&approval).description.contains("没有收到"), "{params}");
            assert!(!approval.ask.is_answerable_away(), "{params}");
            assert!(approval.input["truncated"].is_string(), "{params}");
        }
    }

    #[test]
    fn whatever_is_said_of_a_command_has_its_code() {
        let mut again = asks("/bin/bash -lc 'touch a'", &["/bin/bash", "-lc", "touch a"]);
        again["approvalId"] = json!("sandbox-retry:0001");
        again["additionalPermissions"] = json!({ "network": { "enabled": true } });
        let mut unknown = asks("", &["ls"]);
        unknown["command"] = json!(null);
        unknown["reason"] = json!("Why not?");
        let terminal = json!({ "type": "commandExecution", "id": "w1", "command": "bash" });
        let typed = json!({ "reason": "Send input to an existing terminal." });
        let https = json!({ "host": "example.com", "protocol": "https" });
        let mut plain = reaching("example.com");
        plain["networkApprovalContext"] = json!({ "host": "example.com" });
        plain["reason"] = json!(null);
        let network = json!({ "reason": "Network access to example.com requires approval" });
        let none = json!({});
        for (params, item, expected) in [
            (
                again,
                None,
                vec![
                    ("codex_card_outside_sandbox", none.clone()),
                    ("codex_card_more_permissions", none.clone()),
                    ("codex_card_rule_same", json!({ "command": "touch a" })),
                ],
            ),
            (
                unknown,
                None,
                vec![
                    ("codex_card_command_unknown", none),
                    ("codex_card_reason", json!({ "reason": "Why not?" })),
                    ("codex_card_rule_prefix", json!({ "command": "ls" })),
                ],
            ),
            (
                typing("ls"),
                Some(&terminal),
                vec![
                    ("codex_card_types", json!({ "command": "bash" })),
                    ("codex_card_reason", typed),
                ],
            ),
            (
                reaching("example.com"),
                None,
                vec![
                    ("codex_card_connects", https),
                    ("codex_card_reason", network),
                ],
            ),
            (
                plain,
                None,
                vec![("codex_card_connects", json!({ "host": "example.com" }))],
            ),
        ] {
            let said = codes(&card(METHOD, &params, item, None));
            let expected = expected.into_iter();
            let expected: Vec<_> = expected
                .map(|(code, values)| (code.to_owned(), values))
                .collect();
            assert_eq!(said, expected);
        }
    }

    #[test]
    fn a_subagent_that_asks_is_named_before_all_else() {
        let params = asks("/bin/bash -lc ls", &["ls"]);
        for (agent, start) in [
            ("Ada", "子代理「Ada」要跑一条命令。"),
            ("", "子代理要跑一条命令。"),
        ] {
            let approval = card(METHOD, &params, None, Some(agent));
            assert!(told(&approval).description.starts_with(start));
            assert_eq!(
                (told(&approval).tool, told(&approval).subject),
                ("Bash", "ls")
            );
            let runs = ("codex_card_runs".to_owned(), json!({ "agent": agent }));
            assert_eq!(codes(&approval)[0], runs);
        }
        let approval = card(METHOD, &reaching("example.com"), None, Some("Ada"));
        assert!(
            told(&approval)
                .description
                .starts_with("子代理「Ada」要连到 example.com（https）。")
        );
    }
}
