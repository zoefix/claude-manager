//! What the model is told came of its calls: what the rules answer, in the words Claude's plugin
//! has for the same (`apps/desktop/guest/claude-gui/plugin/hooks/sessions.ts`).

use cm_chat::translate::MAX_SUB_SESSION_TITLE_CHARS;
use serde_json::{Map, Value};

const MAX_LINE_CHARS: usize = 4096;

/// What is told; an error of the tool's, for a call that was refused.
pub(super) type Reply = Result<String, String>;

/// What the rules said to a call.
pub(super) struct Heard<'a> {
    pub(super) is_allowed: bool,
    pub(super) answers: &'a Map<String, Value>,
    /// Why not, in words for the model.
    pub(super) message: Option<&'a str>,
}

impl Heard<'_> {
    fn line(&self, key: &str) -> Option<String> {
        line(self.answers, key)
    }

    fn title(&self) -> Option<String> {
        title(self.answers)
    }

    fn outcome(&self) -> &str {
        let outcome = self.answers.get("outcome").and_then(Value::as_str);
        outcome.unwrap_or_default()
    }

    fn refusal(&self, otherwise: &str) -> String {
        let why = self.message.and_then(|why| one_line(why, MAX_LINE_CHARS));
        why.unwrap_or_else(|| otherwise.to_owned())
    }
}

/// `text` as one line of at most `longest` characters; none when nothing is left.
fn one_line(text: &str, longest: usize) -> Option<String> {
    let words = text.split(char::is_control).filter(|part| !part.is_empty());
    let line = words.collect::<Vec<_>>().join(" ");
    let line: String = line.trim().chars().take(longest).collect();
    (!line.is_empty()).then_some(line)
}

fn line(row: &Map<String, Value>, key: &str) -> Option<String> {
    one_line(row.get(key)?.as_str()?, MAX_LINE_CHARS)
}

fn title(row: &Map<String, Value>) -> Option<String> {
    one_line(row.get("title")?.as_str()?, MAX_SUB_SESSION_TITLE_CHARS)
}

/// `before`, the words under `key` and `after`; nothing where there are none.
fn with(row: &Map<String, Value>, key: &str, before: &str, after: &str) -> String {
    line(row, key).map_or_else(String::new, |words| format!("{before}{words}{after}"))
}

/// `start_session`, which was given the title `given`.
pub(super) fn start(heard: &Heard<'_>, given: &str) -> Reply {
    let answers = heard.answers;
    if heard.is_allowed && heard.outcome() == "started" {
        let title = heard.title().unwrap_or_else(|| given.to_owned());
        let id = heard.line("id").unwrap_or_default();
        let whose = with(answers, "agent", "with ", " ");
        let folder = heard.line("folder").unwrap_or_default();
        let worktree = match answers.get("worktree") {
            Some(Value::Bool(true)) => ", in a new git worktree of it",
            _ => "",
        };
        let notes = with(
            answers,
            "notes",
            " The shared notes folder for this group of sessions is ",
            " (outside the repository); the sub-session is told of it too. Read its notes there, \
             and leave your own hand-over notes or large findings there instead of pasting them \
             into messages.",
        );
        if answers.get("waits") == Some(&Value::Bool(true)) {
            return Ok(format!(
                "Opened the sub-session \"{title}\" (id {id}) {whose}in {folder}{worktree}, but it \
                 has not begun: Claude Code asks in its terminal whether to trust that folder, \
                 which only the person can answer. Tell them to open it, under this conversation, \
                 and answer there; its task then goes in by itself. Do not start it again. Each \
                 time it finishes a turn, a short report of its last reply comes back here as a \
                 message.{notes}"
            ));
        }
        return Ok(format!(
            "Started the sub-session \"{title}\" (id {id}) {whose}in {folder}{worktree}. It works \
             on its own, and the person sees it under this conversation. Each time it finishes a \
             turn, a short report of its last reply comes back here as a message; there is no \
             need to wait or check on it. Reach it with send_to_session, and see how your \
             sub-sessions are doing with list_sessions.{notes}"
        ));
    }
    if heard.outcome() == "skipped" {
        return Ok(format!(
            "The person chose Skip: the sub-session \"{given}\" was not started. Do not start it \
             again unless they ask for it."
        ));
    }
    Err(heard.refusal("The chat view could not start the sub-session."))
}

/// `send_to_session`.
pub(super) fn message(heard: &Heard<'_>) -> Reply {
    if !heard.is_allowed {
        return Err(heard.refusal("The message could not be sent."));
    }
    let title = heard.title().unwrap_or_default();
    Ok(match heard.outcome() {
        "delivered" => {
            format!("Sent to \"{title}\". Its reply comes back here when it finishes the turn.")
        }
        // The two have said enough to each other with nobody else's word in between.
        "held" => format!(
            "Held for \"{title}\": the two of you have gone back and forth many times with no \
             word from the person, so your message waits until they let you go on. A card asks \
             them now. End your turn here, and do not send it again."
        ),
        _ => format!(
            "Queued for \"{title}\": it goes in as soon as that session is free, and its reply \
             comes back here when it finishes the turn."
        ),
    })
}

/// What a conversation runs on: `on Opus 5.6 with effort xhigh`; none where nobody knows.
fn runs_on(row: &Map<String, Value>) -> Option<String> {
    let model = line(row, "model").map(|model| format!("on {model}"));
    let effort = line(row, "effort").map(|effort| format!("with effort {effort}"));
    let on: Vec<String> = model.into_iter().chain(effort).collect();
    (!on.is_empty()).then(|| on.join(" "))
}

fn row(row: &Map<String, Value>) -> Option<String> {
    let id = line(row, "id")?;
    let title = title(row).unwrap_or_default();
    let status = line(row, "status").unwrap_or_default();
    let whose = with(row, "agent", ", with ", "");
    let on = runs_on(row).map_or_else(String::new, |on| format!(", {on}"));
    let folder = with(row, "folder", ", in ", "");
    let worktree = with(row, "worktree", " (worktree ", ")");
    let switch = with(row, "switch", "; asked to switch: ", "");
    Some(format!(
        "- {id}: \"{title}\" — {status}{whose}{on}{folder}{worktree}{switch}"
    ))
}

/// `list_sessions`. The models a sub-session may be switched to are left out: nothing here
/// switches one.
pub(super) fn list(heard: &Heard<'_>) -> Reply {
    if !heard.is_allowed {
        return Err(heard.refusal("The sub-sessions could not be listed."));
    }
    let answers = heard.answers;
    let sessions = answers.get("sessions").and_then(Value::as_array);
    let sessions = sessions.into_iter().flatten().filter_map(Value::as_object);
    let rows: Vec<String> = sessions.filter_map(row).collect();
    let mut listed = Vec::new();
    if rows.is_empty() {
        listed.push("This conversation has no open sub-sessions.".to_owned());
    } else {
        listed.push("Open sub-sessions of this conversation:".to_owned());
        listed.extend(rows);
        let own = answers.get("own").and_then(Value::as_object);
        let on = own.and_then(runs_on);
        listed.extend(on.map(|on| format!("This conversation itself runs {on}.")));
    }
    let notes = heard.line("notes");
    listed.extend(notes.map(|notes| {
        format!("Shared notes folder for this group of sessions (outside the repository): {notes}")
    }));
    listed.extend(heard.line("agents"));
    Ok(listed.join("\n"))
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    const ID: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

    fn map(answers: Value) -> Map<String, Value> {
        match answers {
            Value::Object(answers) => answers,
            other => panic!("no answers: {other}"),
        }
    }

    fn allowed(tool: impl Fn(&Heard<'_>) -> Reply, answers: Value) -> String {
        let heard = Heard {
            is_allowed: true,
            answers: &map(answers),
            message: None,
        };
        tool(&heard).expect("it went")
    }

    fn denied(tool: impl Fn(&Heard<'_>) -> Reply, answers: Value, message: Option<&str>) -> Reply {
        let answers = map(answers);
        tool(&Heard {
            is_allowed: false,
            answers: &answers,
            message,
        })
    }

    #[test]
    fn a_start_says_where_it_went() {
        let start = |heard: &Heard<'_>| start(heard, "Fix the login");
        let said = allowed(
            start,
            json!({
                "outcome": "started",
                "id": ID,
                "title": "Fix the login",
                "folder": "/work/app",
                "worktree": false,
            }),
        );
        assert_eq!(
            said,
            format!(
                "Started the sub-session \"Fix the login\" (id {ID}) in /work/app. It works on its \
                 own, and the person sees it under this conversation. Each time it finishes a \
                 turn, a short report of its last reply comes back here as a message; there is no \
                 need to wait or check on it. Reach it with send_to_session, and see how your \
                 sub-sessions are doing with list_sessions."
            )
        );
        let said = allowed(
            start,
            json!({
                "outcome": "started",
                "id": ID,
                "title": "Fix the login",
                "folder": "/mnt/cm-host/c/Users/me/app",
                "worktree": true,
                "agent": "Claude",
                "notes": "/home/me/cm/notes/g1",
            }),
        );
        let begins = format!(
            "Started the sub-session \"Fix the login\" (id {ID}) with Claude in \
             /mnt/cm-host/c/Users/me/app, in a new git worktree of it. It works on its own"
        );
        assert!(said.starts_with(&begins), "{said}");
        let notes = "with list_sessions. The shared notes folder for this group of sessions is \
                     /home/me/cm/notes/g1 (outside the repository); the sub-session is told of it \
                     too.";
        assert!(said.contains(notes), "{said}");
    }

    #[test]
    fn one_that_waits_for_the_person_is_not_said_to_work() {
        let start = |heard: &Heard<'_>| start(heard, "Fix the login");
        let said = allowed(
            start,
            json!({
                "outcome": "started",
                "id": ID,
                "title": "Fix the login",
                "folder": "/mnt/cm-host/c/Users/me/app",
                "worktree": false,
                "agent": "Claude",
                "waits": true,
            }),
        );
        assert_eq!(
            said,
            format!(
                "Opened the sub-session \"Fix the login\" (id {ID}) with Claude in \
                 /mnt/cm-host/c/Users/me/app, but it has not begun: Claude Code asks in its \
                 terminal whether to trust that folder, which only the person can answer. Tell \
                 them to open it, under this conversation, and answer there; its task then goes \
                 in by itself. Do not start it again. Each time it finishes a turn, a short \
                 report of its last reply comes back here as a message."
            )
        );
    }

    #[test]
    fn a_start_that_did_not_go_says_why() {
        let start = |heard: &Heard<'_>| start(heard, "Fix the login");
        // Skip is the person's answer, no fault of the tool's.
        let skipped = "The person chose Skip: the sub-session \"Fix the login\" was not started. \
                       Do not start it again unless they ask for it.";
        assert_eq!(
            denied(start, json!({ "outcome": "skipped" }), None),
            Ok(skipped.to_owned())
        );
        let refused = json!({ "outcome": "refused" });
        let why = Some("Not that\nfolder.");
        assert_eq!(
            denied(start, refused.clone(), why),
            Err("Not that folder.".to_owned())
        );
        assert_eq!(
            denied(start, refused, None),
            Err("The chat view could not start the sub-session.".to_owned())
        );
    }

    #[test]
    fn a_message_says_when_it_goes_in() {
        for (outcome, begins) in [
            ("delivered", "Sent to \"Fix the login\". Its reply"),
            ("queued", "Queued for \"Fix the login\": it goes in"),
            ("held", "Held for \"Fix the login\": "),
        ] {
            let answers = json!({ "outcome": outcome, "id": ID, "title": "Fix the login" });
            let said = allowed(message, answers);
            assert!(said.starts_with(begins), "{said}");
        }
        assert_eq!(
            denied(message, json!({}), Some("That sub-session has ended.")),
            Err("That sub-session has ended.".to_owned())
        );
        assert_eq!(
            denied(message, json!({}), None),
            Err("The message could not be sent.".to_owned())
        );
    }

    #[test]
    fn the_list_names_what_each_is_and_runs_on() {
        let one = json!({
            "id": ID,
            "title": "Fix the login",
            "status": "working, 1 queued",
            "agent": "Claude",
            "folder": "/work/app",
            "worktree": "calm-otter",
            "model": "Opus 5.6",
            "effort": "xhigh",
        });
        let other = json!({ "id": "two", "title": "Docs", "status": "idle", "folder": "" });
        let said = allowed(
            list,
            json!({
                "sessions": [one, other, { "title": "of no id" }, 7],
                "own": { "id": "gpt-5.5", "model": "GPT-5.5" },
                "models": [{ "id": "gpt-5.5", "name": "GPT-5.5", "efforts": ["high"] }],
                "notes": "/home/me/cm/notes/g1",
                "agents": "This account has Claude and Codex.",
            }),
        );
        assert_eq!(
            said,
            format!(
                "Open sub-sessions of this conversation:\n\
                 - {ID}: \"Fix the login\" — working, 1 queued, with Claude, on Opus 5.6 with \
                 effort xhigh, in /work/app (worktree calm-otter)\n\
                 - two: \"Docs\" — idle\n\
                 This conversation itself runs on GPT-5.5.\n\
                 Shared notes folder for this group of sessions (outside the repository): \
                 /home/me/cm/notes/g1\n\
                 This account has Claude and Codex."
            )
        );
    }

    #[test]
    fn a_list_of_none_says_so() {
        let answers = json!({ "sessions": [], "own": { "model": "GPT-5.5" }, "models": [] });
        assert_eq!(
            allowed(list, answers),
            "This conversation has no open sub-sessions."
        );
        assert_eq!(
            denied(list, json!({}), None),
            Err("The sub-sessions could not be listed.".to_owned())
        );
    }
}
