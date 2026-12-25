//! What the tools take: how they are described to the model, in the words Claude's plugin has for
//! its own (`apps/desktop/guest/claude-gui/plugin/hooks/sessions.ts`) as far as they hold for
//! Codex, and the check of what it gives, for the rules to read by the plugin's names.

use cm_chat::codex::START_SESSION;
use cm_chat::translate::{MAX_SUB_SESSION_TASK_CHARS, MAX_SUB_SESSION_TITLE_CHARS, title_line};
use cm_model::Provider;
use serde_json::{Value, json};

use super::{LIST_SESSIONS, SEND_TO_SESSION};

const MAX_FOLDER_CHARS: usize = 4096;
const MAX_ID_CHARS: usize = 64;

const START: &str = "Starts a sub-session: a new, separate conversation in this same account, \
     which the person sees in the Claude Manager sidebar nested under this conversation and can \
     open, talk to and stop like any other. It starts from the task (prompt) and the background \
     you give it (context), since it sees nothing of this conversation, and works on its own; \
     each time it finishes a turn, a short report of its last reply comes back here as a message. \
     This conversation and its sub-sessions may share a notes folder outside the repository, for \
     hand-over notes and large findings; the result names it when there is one. Use it to split \
     off a substantial, self-contained piece of work that deserves its own conversation. It is no \
     subagent (a subagent works inside this conversation and only returns a result). Set \
     person_asked to true only when the person's latest message explicitly asked to start a \
     separate session or split the work off. Even then Claude Manager starts at most one at once \
     for that message, and none at once in a sub-session; otherwise the person is asked first and \
     the call waits for their answer.";
const SEND: &str = "Sends a message to one of the sub-sessions this conversation started, as its \
     next prompt. It waits while that session is busy or the person is typing there, then goes in \
     as an ordinary message.";
const LIST: &str = "Lists the sub-sessions this conversation started that are still open, with \
     their id, title, folder, status, model and effort.";

/// Whom a sub-session can be with, where the account has more than one agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Choice {
    /// The words `agent` takes.
    pub(super) words: Vec<String>,
    /// What there is to say of them.
    pub(super) about: String,
}

/// The tools as the model is told of them; of the account's agents only where there is a choice.
pub(super) fn definitions(choice: Option<&Choice>) -> Value {
    let kind = |kind: &str, about: &str| json!({ "type": kind, "description": about });
    let title =
        format!("A short title for the sidebar, at most {MAX_SUB_SESSION_TITLE_CHARS} characters.");
    let context = format!(
        "Background the new conversation needs, because it sees nothing of this one: which memory \
         entries and files to read first; the working environment (folders, how to run and check \
         things); and the hard rules this conversation has been following (language, commit and \
         push rules, subagent limits and the like). Always fill it from what this conversation \
         knows: its memory, the project's rules (AGENTS.md, CLAUDE.md) it has been following, \
         facts about the environment. At most {MAX_SUB_SESSION_TASK_CHARS} characters."
    );
    let mut start = json!({
        "title": kind("string", &title),
        "prompt": kind(
            "string",
            "The task alone: what the new conversation is to do and when it is done. Background \
             goes in context.",
        ),
        "context": kind("string", &context),
        "worktree": kind("boolean", "Run it in a new git worktree of the folder's repository."),
        "folder": kind(
            "string",
            "Absolute folder to work in; this conversation's folder when left out.",
        ),
        "person_asked": kind(
            "boolean",
            "True only when the person's latest message explicitly asked for a separate session.",
        ),
    });
    let mut about = START.to_owned();
    if let Some(choice) = choice {
        about = format!("{about} {}", choice.about);
        start["agent"] = json!({
            "type": "string",
            "enum": choice.words,
            "description": "Whose agent it is with; the one this conversation is with when left out.",
        });
    }
    json!([
        {
            "name": START_SESSION,
            "description": about,
            "inputSchema": {
                "type": "object",
                "required": ["title", "prompt", "context"],
                "properties": start,
            },
        },
        {
            "name": SEND_TO_SESSION,
            "description": SEND,
            "inputSchema": {
                "type": "object",
                "required": ["session", "message"],
                "properties": {
                    "session": kind("string", "The id start_session or list_sessions gave."),
                    "message": { "type": "string" },
                },
            },
        },
        {
            "name": LIST_SESSIONS,
            "description": LIST,
            "inputSchema": { "type": "object", "properties": {} },
        },
    ])
}

pub(super) fn text<'a>(given: &'a Value, key: &str) -> Option<&'a str> {
    given.get(key)?.as_str()
}

/// A text as given, unless it is empty or too long.
fn body<'a>(given: &'a Value, key: &str) -> Option<&'a str> {
    text(given, key).filter(|text| {
        !text.trim().is_empty() && text.chars().count() <= MAX_SUB_SESSION_TASK_CHARS
    })
}

fn is_folder(path: &str) -> bool {
    path.starts_with('/')
        && path.chars().count() <= MAX_FOLDER_CHARS
        && !path.chars().any(char::is_control)
        && !path.split('/').any(|part| part == "..")
}

/// What the rules are asked for a start; why not, where the model gave what cannot be asked.
pub(super) fn start(given: &Value, choice: Option<&Choice>) -> Result<Value, String> {
    let title = text(given, "title").and_then(title_line);
    let title = title.ok_or("Give the sub-session a short title.")?;
    let prompt = body(given, "prompt").ok_or_else(|| {
        format!(
            "Give the sub-session its task as prompt, 1 to {MAX_SUB_SESSION_TASK_CHARS} characters."
        )
    })?;
    let context = body(given, "context").ok_or_else(|| {
        format!(
            "Give the sub-session its background as context, 1 to {MAX_SUB_SESSION_TASK_CHARS} \
             characters: what to read first, the working environment and the rules this \
             conversation follows."
        )
    })?;
    let named = |key: &str| given.get(key).filter(|value| !value.is_null());
    let folder = match named("folder") {
        None => None,
        Some(folder) => {
            let folder = folder.as_str().filter(|folder| is_folder(folder));
            Some(folder.ok_or("folder must be an absolute path without \"..\".")?)
        }
    };
    let own = [Provider::Codex.as_str().to_owned()];
    let known = choice.map_or(&own[..], |choice| choice.words.as_slice());
    let agent = named("agent").and_then(Value::as_str);
    if agent.is_some_and(|agent| known.iter().all(|word| word != agent)) {
        let known = known.join(", ");
        return Err(format!("agent must be one this account has: {known}."));
    }
    let is_true = |key: &str| given.get(key) == Some(&Value::Bool(true));
    let mut input = json!({
        "title": title,
        "prompt": prompt,
        "context": context,
        "worktree": is_true("worktree"),
        "folder": folder,
        "isAsked": is_true("person_asked"),
    });
    if let Some(agent) = agent.filter(|_| choice.is_some()) {
        input["agent"] = json!(agent);
    }
    Ok(input)
}

/// The same for a message.
pub(super) fn message(given: &Value) -> Result<Value, String> {
    let is_plain = |id: &&str| {
        let is_plain = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
        (1..=MAX_ID_CHARS).contains(&id.len()) && id.chars().all(is_plain)
    };
    let session = text(given, "session").map(str::trim).filter(is_plain);
    let session =
        session.ok_or("session must be an id that start_session or list_sessions gave.")?;
    let message = body(given, "message")
        .ok_or_else(|| format!("message must be 1 to {MAX_SUB_SESSION_TASK_CHARS} characters."))?;
    Ok(json!({ "session": session, "message": message }))
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn choice() -> Choice {
        Choice {
            words: vec!["claude".to_owned(), "codex".to_owned()],
            about: "This account has Claude and Codex.".to_owned(),
        }
    }

    fn given(fields: Value) -> Value {
        let mut given = json!({
            "title": "Fix the login",
            "prompt": "Find out why it fails.",
            "context": "Read AGENTS.md first.",
        });
        for (key, value) in fields.as_object().expect("fields") {
            given[key.as_str()] = value.clone();
        }
        given
    }

    fn names(definitions: &Value) -> Vec<&str> {
        let tools = definitions.as_array().expect("tools").iter();
        tools
            .map(|tool| tool["name"].as_str().expect("a name"))
            .collect()
    }

    #[test]
    fn an_account_with_codex_alone_hears_of_no_agents() {
        let told = definitions(None);
        assert_eq!(
            names(&told),
            ["start_session", "send_to_session", "list_sessions"]
        );
        assert_eq!(told[0]["description"], START);
        let takes = told[0]["inputSchema"]["properties"].as_object();
        let takes: Vec<&String> = takes.expect("properties").keys().collect();
        let mut expected = [
            "title",
            "prompt",
            "context",
            "worktree",
            "folder",
            "person_asked",
        ];
        expected.sort_unstable();
        let mut takes: Vec<&str> = takes.into_iter().map(String::as_str).collect();
        takes.sort_unstable();
        assert_eq!(takes, expected);
        let said = told.to_string();
        for other in ["Claude Code", "set_session_model", "\"agent\""] {
            assert!(!said.contains(other), "{other}: {said}");
        }
    }

    #[test]
    fn one_with_two_agents_names_them() {
        let (told, choice) = (definitions(Some(&choice())), choice());
        let about = told[0]["description"].as_str().expect("words");
        assert_eq!(about, format!("{START} {}", choice.about));
        let agent = &told[0]["inputSchema"]["properties"]["agent"];
        assert_eq!(agent["enum"], json!(["claude", "codex"]));
        let required = &told[0]["inputSchema"]["required"];
        assert_eq!(*required, json!(["title", "prompt", "context"]));
        let alone = definitions(None);
        assert_eq!((&told[1], &told[2]), (&alone[1], &alone[2]));
    }

    #[test]
    fn a_start_is_asked_for_by_the_plugins_names() {
        let plain = start(&given(json!({})), None).expect("sound");
        assert_eq!(
            plain,
            json!({
                "title": "Fix the login",
                "prompt": "Find out why it fails.",
                "context": "Read AGENTS.md first.",
                "worktree": false,
                "folder": null,
                "isAsked": false,
            })
        );
        let all = given(json!({
            "title": " Fix\nthe login ",
            "worktree": true,
            "folder": "/mnt/cm-host/c/Users/me/app",
            "person_asked": true,
            "agent": "claude",
        }));
        let all = start(&all, Some(&choice())).expect("sound");
        assert_eq!(
            all,
            json!({
                "title": "Fix the login",
                "prompt": "Find out why it fails.",
                "context": "Read AGENTS.md first.",
                "worktree": true,
                "folder": "/mnt/cm-host/c/Users/me/app",
                "isAsked": true,
                "agent": "claude",
            })
        );
        // Left out, in the ways a model leaves something out.
        let nothing = json!({ "folder": null, "agent": null, "worktree": null });
        assert_eq!(start(&given(nothing), Some(&choice())), Ok(plain));
    }

    #[test]
    fn a_start_out_of_bounds_is_refused_in_words() {
        let long = "x".repeat(MAX_SUB_SESSION_TASK_CHARS + 1);
        let folder = "folder must be an absolute path without \"..\".";
        for (fields, words) in [
            (
                json!({ "title": " \n" }),
                "Give the sub-session a short title.",
            ),
            (
                json!({ "prompt": "" }),
                "Give the sub-session its task as prompt, 1 to 20000 characters.",
            ),
            (
                json!({ "prompt": long }),
                "Give the sub-session its task as prompt, 1 to 20000 characters.",
            ),
            (
                json!({ "context": null }),
                "Give the sub-session its background as context, 1 to 20000 characters: what to \
                 read first, the working environment and the rules this conversation follows.",
            ),
            (json!({ "folder": "app" }), folder),
            (json!({ "folder": "/work/../etc" }), folder),
            (json!({ "folder": "C:\\Users\\me\\app" }), folder),
            (json!({ "folder": 7 }), folder),
            (
                json!({ "agent": "somebody" }),
                "agent must be one this account has: claude, codex.",
            ),
        ] {
            let asked = start(&given(fields.clone()), Some(&choice()));
            assert_eq!(asked, Err(words.to_owned()), "{fields}");
        }
        // Where there is Codex alone, its own name says nothing new.
        let codex = given(json!({ "agent": "codex" }));
        assert_eq!(start(&codex, None), start(&given(json!({})), None));
        let claude = start(&given(json!({ "agent": "claude" })), None);
        let words = "agent must be one this account has: codex.";
        assert_eq!(claude, Err(words.to_owned()));
    }

    #[test]
    fn a_message_names_its_sub_session_by_an_id() {
        let id = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
        let asked =
            |session: Value, words: &str| message(&json!({ "session": session, "message": words }));
        assert_eq!(
            asked(json!(id), " Go on.\n"),
            Ok(json!({ "session": id, "message": " Go on.\n" }))
        );
        let unknown = "session must be an id that start_session or list_sessions gave.";
        for session in [
            json!("the login one"),
            json!(""),
            json!(null),
            json!("x".repeat(65)),
        ] {
            assert_eq!(asked(session, "Go on."), Err(unknown.to_owned()));
        }
        let empty = "message must be 1 to 20000 characters.";
        assert_eq!(asked(json!(id), "  "), Err(empty.to_owned()));
    }
}
