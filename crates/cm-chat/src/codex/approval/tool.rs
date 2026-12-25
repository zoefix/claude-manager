//! `mcpServer/elicitation/request`: whether a tool of an MCP server may run, or a question of
//! such a server's own, which no card can ask yet.

use cm_chat_proto::limits::one_line;
use serde_json::{Value, json};

use super::draft::{self, Draft};
use super::line::{self, Line};
use super::{Approval, Asked, Kind, who};
use crate::codex::wire;

pub(super) fn asked(params: &Value, agent: Option<&str>) -> Asked {
    let meta = params.get("_meta").unwrap_or(&Value::Null);
    if wire::text(meta, "codex_approval_kind") == Some("mcp_tool_call") {
        return Asked::Card(Box::new(approval(params, meta, agent)));
    }
    Asked::Settled {
        // To decline would say that the person chose to.
        result: json!({ "action": "cancel" }),
        notice: Some(unanswerable(params)),
    }
}

fn unanswerable(params: &Value) -> Line {
    let server = one_line(wire::text(params, "serverName").unwrap_or_default());
    let asks = match server.as_str() {
        "" => "有个 MCP 服务器".to_owned(),
        name => format!("{name} "),
    };
    let (mode, wish) = match wire::text(params, "mode") {
        Some("url") => ("url", "打开一个网址"),
        _ => ("form", "填一份表单"),
    };
    let text = format!("{asks}要你{wish}。这里还做不到，已经替你取消。");
    Line::new("codex_elicitation", text)
        .with("server", server)
        .with("mode", mode)
}

fn approval(params: &Value, meta: &Value, agent: Option<&str>) -> Approval {
    let server = wire::text(params, "serverName").unwrap_or_default();
    let name = wire::text(meta, "tool_name").unwrap_or_default();
    let tool = one_line(&format!("mcp__{server}__{name}"));
    let given = meta.get("tool_params").cloned().unwrap_or_default();
    let own_description = given.get("description").map(plain);

    let mut draft = Draft::of(&tool, given);
    draft.note_cuts(params, &["/_meta/tool_params"]);
    let uses = |_| {
        let text = format!("{}要用这个工具。", who(agent));
        Line::new("codex_card_uses_tool", text).by(agent)
    };
    draft.lines = agent.map(uses).into_iter().collect();
    draft
        .lines
        .extend(said(meta, "tool_description").map(Line::theirs));
    draft.description = line::description(&draft.lines).or_else(|| {
        // Codex only asks what the desktop's title asks already.
        line::description(&[Line::theirs(said(params, "message")?)])
    });
    if let Some(own) = &own_description {
        // On a card that word is what is said of the tool: what it is given goes to the rest.
        let rest = std::mem::take(&mut draft.detail);
        let parts = [rest, format!("description: {own}")];
        draft.detail = parts
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
    }
    if agent.is_some() || own_description.is_some() {
        // The desktop would show neither who asks nor that field for what it is.
        draft.input = Value::Null;
    }
    if remembers(meta, "always") {
        draft.options = vec![draft::always(&tool)];
    }
    draft.into_approval(remembers(meta, "session"), Kind::Action)
}

fn plain(value: &Value) -> String {
    value
        .as_str()
        .map_or_else(|| value.to_string(), str::to_owned)
}

fn said<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    let text = wire::text(value, key)?.trim();
    (!text.is_empty()).then_some(text)
}

/// Whether the server would keep a yes for `span`: `persist` is one of them, or a list.
fn remembers(meta: &Value, span: &str) -> bool {
    wire::text(meta, "persist") == Some(span)
        || wire::list(meta, "persist")
            .iter()
            .any(|kept| kept.as_str() == Some(span))
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::codex::approval::tests::{card, told};

    const METHOD: &str = "mcpServer/elicitation/request";

    fn asks(tool: &str, given: Value) -> Value {
        json!({
            "threadId": "thread",
            "turnId": "turn",
            "serverName": "notes",
            "environmentId": null,
            "mode": "form",
            "_meta": {
                "codex_approval_kind": "mcp_tool_call",
                "persist": ["session", "always"],
                "tool_name": tool,
                "tool_description": "Saves one note.",
                "tool_params": given,
                "tool_params_display": [],
            },
            "message": format!("Allow the notes MCP server to run tool \"{tool}\"?"),
            "requestedSchema": { "type": "object", "properties": {} },
        })
    }

    #[test]
    fn a_tool_is_shown_with_what_it_is_given() {
        let given = json!({ "name": "one", "text": "x" });
        let approval = card(METHOD, &asks("save", given.clone()), None, None);
        let told = told(&approval);
        assert_eq!((told.tool, told.subject), ("mcp__notes__save", ""));
        assert_eq!(told.description, "Saves one note.");
        assert_eq!(approval.words, json!([{ "text": "Saves one note." }]));
        assert_eq!(told.detail, "name: one\ntext: x");
        assert_eq!(told.total, None);
        assert_eq!(told.options, [draft::always("mcp__notes__save")]);
        assert_eq!(approval.input, given);
        assert!(approval.can_remember);
    }

    #[test]
    fn a_tool_without_a_description_shows_what_codex_asks() {
        let mut params = asks("wipe", json!({}));
        for nothing in [json!(null), json!(" "), json!(3)] {
            params["_meta"]["tool_description"] = nothing;
            let approval = card(METHOD, &params, None, None);
            assert_eq!(
                told(&approval).description,
                "Allow the notes MCP server to run tool \"wipe\"?"
            );
            assert_eq!(told(&approval).detail, "");
            assert_eq!(approval.input, json!({}));
            assert_eq!(approval.words, Value::Null);
            let subagents = card(METHOD, &params, None, Some("Ada"));
            assert_eq!(told(&subagents).description, "子代理「Ada」要用这个工具。");
        }
    }

    #[test]
    fn only_what_the_server_would_keep_is_offered() {
        for (persist, session, always) in [
            (json!(["session", "always"]), true, true),
            (json!(["session"]), true, false),
            (json!("session"), true, false),
            (json!("always"), false, true),
            (json!([]), false, false),
            (json!(null), false, false),
            (json!({ "session": true }), false, false),
        ] {
            let mut params = asks("save", json!({}));
            params["_meta"]["persist"] = persist.clone();
            let approval = card(METHOD, &params, None, None);
            assert_eq!(approval.can_remember, session, "{persist}");
            assert_eq!(
                told(&approval).options.len(),
                usize::from(always),
                "{persist}"
            );
        }
    }

    #[test]
    fn a_subagent_that_asks_is_named_and_every_field_still_shown() {
        let given = json!({ "name": "one" });
        let approval = card(METHOD, &asks("save", given), None, Some("Ada"));
        let told = told(&approval);
        assert_eq!(
            told.description,
            "子代理「Ada」要用这个工具。\nSaves one note."
        );
        assert_eq!(told.tool, "mcp__notes__save");
        assert_eq!(told.detail, "name: one");
        assert_eq!(approval.input, Value::Null);
        assert_eq!(
            approval.words,
            json!([
                {
                    "code": "codex_card_uses_tool",
                    "params": { "agent": "Ada" },
                    "text": "子代理「Ada」要用这个工具。",
                },
                { "text": "Saves one note." },
            ])
        );
    }

    #[test]
    fn a_field_called_description_is_not_mistaken_for_the_tools() {
        for (own, shown) in [
            (json!("Wipe it all"), "description: Wipe it all"),
            (json!({ "all": true }), "description: {\"all\":true}"),
        ] {
            let given = json!({ "name": "one", "description": own });
            let approval = card(METHOD, &asks("save", given), None, None);
            let told = told(&approval);
            assert_eq!(told.description, "Saves one note.");
            assert_eq!(told.detail, format!("name: one\n{shown}"));
            assert_eq!(approval.input, Value::Null);
        }
    }

    #[test]
    fn what_the_relay_cut_from_it_is_for_the_desktop_only() {
        let mut params = asks("save", json!({ "text": "start…end" }));
        params["_cut"] = json!([{ "at": "/_meta/tool_params/text", "total": 3_000_000 }]);
        let approval = card(METHOD, &params, None, None);
        assert_eq!(told(&approval).total, Some(3_000_000));
        assert!(!approval.ask.is_answerable_away());
        assert_eq!(
            approval.input,
            json!({ "truncated": "Saves one note.\n\ntext: start…end" })
        );
    }

    #[test]
    fn what_the_relay_cut_is_found_inside_what_looks_like_an_item() {
        let note = json!({ "type": "note", "id": "n1", "text": "start…end" });
        let mut line = json!({
            "id": 3,
            "method": METHOD,
            "params": asks("save", json!({ "notes": [note] })),
            "_cut": [{ "at": "/params/_meta/tool_params/notes/0/text", "total": 3_000_000 }],
        });
        wire::hand_down_cuts(&mut line);
        let approval = card(METHOD, &line["params"], None, None);
        assert_eq!(told(&approval).total, Some(3_000_000));
        assert!(!approval.ask.is_answerable_away());
    }

    #[test]
    fn a_form_or_an_address_is_left_to_the_terminal() {
        let mut params = json!({
            "threadId": "thread",
            "turnId": "turn",
            "serverName": "notes",
            "environmentId": null,
            "mode": "form",
            "_meta": null,
            "message": "Which name should the note carry?",
            "requestedSchema": {
                "type": "object",
                "properties": { "name": { "type": "string", "title": "Name" } },
                "required": ["name"],
            },
        });
        let settled = |server: &str, mode: &str, words: &str| Asked::Settled {
            result: json!({ "action": "cancel" }),
            notice: Some(
                Line::new("codex_elicitation", words)
                    .with("server", server)
                    .with("mode", mode),
            ),
        };
        assert_eq!(
            asked(&params, None),
            settled(
                "notes",
                "form",
                "notes 要你填一份表单。这里还做不到，已经替你取消。"
            )
        );
        params["mode"] = json!("url");
        params["url"] = json!("https://example.com/sign-in");
        assert_eq!(
            asked(&params, Some("Ada")),
            settled(
                "notes",
                "url",
                "notes 要你打开一个网址。这里还做不到，已经替你取消。"
            )
        );
        assert_eq!(
            asked(&json!(null), None),
            settled(
                "",
                "form",
                "有个 MCP 服务器要你填一份表单。这里还做不到，已经替你取消。"
            )
        );
    }
}
