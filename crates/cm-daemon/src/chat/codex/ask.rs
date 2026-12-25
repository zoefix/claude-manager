//! The service's questions (`chat.ask`) about a conversation with Codex. The relay itself answers
//! those about files, notes, worktrees and old images, as Claude's bridge does. The MCP servers
//! and a copy of the conversation are asked of the official server, by requests of our own, and
//! what it says is told as the bridge would tell it. Which others there are the daemon
//! says itself (`recent`), and nobody answers the rest.

use std::collections::HashMap;

use cm_chat::codex::typed_in;
use cm_chat::wire::{BridgeCommand, BridgeMessage, CopyMode, HistoryMessage, parse_line};
use serde_json::{Map, Value, json};

use crate::chat::handle::{Answers, AskRefused, Question};
use crate::chat::runner::questions::{MAX_OPEN, Questions};

/// Pages of MCP servers read on; the server gives all of them in one unless it is told not to.
const MAX_PAGES: usize = 10;
/// How many items of a turn are read for the message that opened it: a compaction or the start
/// of a review may come before it.
const FIRST_ITEMS: u32 = 5;

/// A request of our own the official server has yet to answer, and what it is for.
enum Asked {
    Servers(Servers),
    /// What the person said where a copy ends.
    Words(Copying),
    Fork(Copying),
}

/// The conversation's MCP servers, page by page.
struct Servers {
    question: String,
    found: Vec<Value>,
    pages: usize,
}

/// A copy of a conversation on its way.
struct Copying {
    question: String,
    thread: String,
    /// The turn it ends before; the whole of it without one.
    before: Option<String>,
    /// What the person said there, for the box again, and with how many images.
    prompt: String,
    images: usize,
}

/// A question on its way.
pub(super) struct Put {
    /// To write to the relay, each with its newline.
    pub(super) lines: Vec<String>,
    /// Where the answers come.
    pub(super) answers: Answers,
    /// The conversation's tab closes with it: it is for its relay to see to once nothing of the
    /// conversation runs any more.
    pub(super) is_last: bool,
}

pub(super) struct Asking {
    /// Starts every id of our own; one letter sets them apart from the engine's.
    prefix: String,
    next: u64,
    questions: Questions,
    asked: HashMap<String, Asked>,
    /// The conversation, by the server's own id, once the server has it open.
    thread: Option<String>,
}

impl Asking {
    /// `prefix` starts the engine's ids too, each of which goes on with a number.
    pub(super) fn new(prefix: &str) -> Self {
        Self {
            prefix: format!("{prefix}q"),
            next: 0,
            questions: Questions::default(),
            asked: HashMap::new(),
            thread: None,
        }
    }

    pub(super) fn ask(&mut self, question: Question) -> Result<Put, AskRefused> {
        if self.questions.is_full() || self.asked.len() >= MAX_OPEN {
            return Err(AskRefused::Busy);
        }
        let id = self.own_id();
        let command = question(id.clone());
        let line = match &command {
            BridgeCommand::ListFiles { .. }
            | BridgeCommand::NotesFolder { .. }
            | BridgeCommand::NotesMember { .. }
            | BridgeCommand::ReadImage { .. }
            | BridgeCommand::RepoInfo { .. }
            | BridgeCommand::ListWorktrees { .. }
            | BridgeCommand::WorktreeStatus { .. }
            | BridgeCommand::WorktreeRemove { .. }
            | BridgeCommand::WorktreeIgnore { .. }
            | BridgeCommand::WorktreeRelease { .. } => {
                command.encode().map_err(|_| AskRefused::Unsupported)?
            }
            BridgeCommand::ReadMcp => {
                let servers = Servers {
                    question: id.clone(),
                    found: Vec::new(),
                    pages: 0,
                };
                self.ask_servers(servers, None)
                    .ok_or(AskRefused::NotRunning)?
            }
            BridgeCommand::CopySession {
                id: thread,
                at,
                mode,
                ..
            } => {
                let before = match (mode, at) {
                    (CopyMode::All, _) => None,
                    (CopyMode::Before, Some(at)) => Some(at.clone()),
                    // Never the whole of it for want of where to end.
                    (CopyMode::Before, None) => {
                        let answers = self.questions.listen(id.clone(), &command);
                        self.fail_copy(id);
                        return Ok(Put {
                            lines: Vec::new(),
                            answers,
                            is_last: false,
                        });
                    }
                };
                self.begin_copy(Copying {
                    question: id.clone(),
                    thread: thread.clone(),
                    before,
                    prompt: String::new(),
                    images: 0,
                })
            }
            _ => return Err(AskRefused::Unsupported),
        };
        let is_last = matches!(
            command,
            BridgeCommand::WorktreeRemove { wait: true, .. }
                | BridgeCommand::WorktreeRelease { wait: true, .. }
        );
        Ok(Put {
            lines: vec![line],
            answers: self.questions.listen(id, &command),
            is_last,
        })
    }

    /// A line of the relay's: hands on what answers a question; the lines that calls for in turn.
    pub(super) fn hear(&mut self, line: &str, value: &Value) -> Vec<String> {
        if value.get("type").is_some() {
            // The relay's own, in the bridge's words; of them only an answer names a request.
            if value.get("requestId").is_some()
                && let Ok(message) = parse_line(line)
            {
                self.questions.route(&message);
            }
            return Vec::new();
        }
        if value.get("method").is_some() {
            return Vec::new();
        }
        let id = value.get("id").and_then(Value::as_str);
        let Some(asked) = id.and_then(|id| self.asked.remove(id)) else {
            self.note_thread(value);
            return Vec::new();
        };
        let error = value.get("error").filter(|error| !error.is_null());
        if let Some(error) = error {
            // Its code alone: its words may name files and addresses.
            let code = error.get("code").and_then(Value::as_i64);
            tracing::warn!(
                code,
                "Codex refused what a question about a conversation needs"
            );
        }
        let result = value.get("result").filter(|_| error.is_none());
        let next = match asked {
            Asked::Servers(servers) => self.on_servers(servers, result),
            Asked::Words(copy) => Some(self.on_words(copy, result)),
            Asked::Fork(copy) => self.on_fork(copy, result),
        };
        next.into_iter().collect()
    }

    fn own_id(&mut self) -> String {
        let id = format!("{}-{}", self.prefix, self.next);
        self.next += 1;
        id
    }

    /// The line that asks the official server for `method`, whose answer `asked` waits for.
    fn request(&mut self, method: &str, params: Value, asked: Option<Asked>) -> String {
        let id = self.own_id();
        let line = format!(
            "{}\n",
            json!({ "id": id, "method": method, "params": params })
        );
        if let Some(asked) = asked {
            self.asked.insert(id, asked);
        }
        line
    }

    /// The engine's request that opened the conversation tells its id.
    fn note_thread(&mut self, value: &Value) {
        if let Some(id) = named_by(value) {
            self.thread = Some(id.to_owned());
        }
    }

    /// Asks for the MCP servers, on from `cursor`. Only of a conversation it has open does the
    /// server say how they stand, and name those that are the conversation's own: none before.
    fn ask_servers(&mut self, servers: Servers, cursor: Option<&str>) -> Option<String> {
        let thread = self.thread.as_deref()?;
        let mut params = json!({ "threadId": thread, "detail": "toolsAndAuthOnly" });
        if let Some(cursor) = cursor {
            params["cursor"] = json!(cursor);
        }
        Some(self.request(
            "mcpServerStatus/list",
            params,
            Some(Asked::Servers(servers)),
        ))
    }

    fn on_servers(&mut self, mut servers: Servers, result: Option<&Value>) -> Option<String> {
        let page = result.and_then(|page| page.get("data")?.as_array());
        let Some(page) = page else {
            self.give_up(servers.question);
            return None;
        };
        servers.found.extend(page.iter().map(server_of));
        servers.pages += 1;
        let cursor = result.and_then(|page| text(page, "nextCursor"));
        if cursor.is_some() && servers.pages < MAX_PAGES {
            return self.ask_servers(servers, cursor);
        }
        self.tell(&json!({
            "type": "event",
            "event": { "kind": "mcp", "servers": servers.found },
        }));
        None
    }

    /// Reads what the person said where the copy ends before it is made: neither the copy nor the
    /// answer to it has that.
    fn begin_copy(&mut self, copy: Copying) -> String {
        let Some(turn) = &copy.before else {
            return self.fork(copy);
        };
        let params = json!({
            "threadId": copy.thread,
            "turnId": turn,
            "limit": FIRST_ITEMS,
            "deferImages": true,
        });
        self.request("thread/items/list", params, Some(Asked::Words(copy)))
    }

    /// A conversation from before the server kept items one by one has none to give: it is copied
    /// all the same, and the box stays empty.
    fn on_words(&mut self, mut copy: Copying, result: Option<&Value>) -> String {
        let items = result.and_then(|page| page.get("data")?.as_array());
        let opening = items
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.get("item"))
            .find(|item| text(item, "type") == Some("userMessage"));
        if let Some(message) = opening {
            copy.prompt = typed_in(message);
            let parts = message.get("content").and_then(Value::as_array);
            copy.images = parts
                .into_iter()
                .flatten()
                .filter(|part| matches!(text(part, "type"), Some("image" | "localImage")))
                .count();
        }
        self.fork(copy)
    }

    /// Whoever takes the copy up gives it the conversation's own settings, which count then.
    fn fork(&mut self, copy: Copying) -> String {
        let mut params = json!({
            "threadId": copy.thread,
            "excludeTurns": true,
            // A person answers in it, whoever else the account's settings may name.
            "approvalsReviewer": "user",
        });
        if let Some(turn) = &copy.before {
            params["beforeTurnId"] = json!(turn);
        }
        self.request("thread/fork", params, Some(Asked::Fork(copy)))
    }

    fn on_fork(&mut self, copy: Copying, result: Option<&Value>) -> Option<String> {
        let thread = result.and_then(|answer| answer.get("thread"));
        let Some((thread, id)) = thread.and_then(|thread| Some((thread, text(thread, "id")?)))
        else {
            self.fail_copy(copy.question);
            return None;
        };
        // Nothing was said before there: a new conversation takes its place, not an empty copy.
        let is_empty = copy.before.is_some() && text(thread, "preview") == Some("");
        self.tell(&json!({
            "type": "session_copied",
            "requestId": copy.question,
            "id": (!is_empty).then_some(id),
            "prompt": copy.prompt,
            "images": copy.images,
        }));
        let method = if is_empty {
            // It would stay with the server, which lists it nowhere.
            "thread/delete"
        } else {
            // It sends whoever made one all that happens in it from then on.
            "thread/unsubscribe"
        };
        Some(self.request(method, json!({ "threadId": id }), None))
    }

    fn fail_copy(&mut self, request_id: String) {
        let failed = HistoryMessage::HistoryFailed { request_id };
        self.questions.route(&BridgeMessage::History(failed));
    }

    /// Tells whoever asked what the bridge would have said, checked as its lines are.
    fn tell(&mut self, said: &Value) {
        if let Ok(message) = parse_line(&said.to_string()) {
            self.questions.route(&message);
        }
    }

    /// Ends `question` unanswered, which whoever asked hears at once: no MCP servers at all would
    /// read as the conversation having none. Listening again lets go of who listened before.
    fn give_up(&mut self, question: String) {
        drop(self.questions.listen(question, &BridgeCommand::ReadMcp));
    }
}

/// The conversation that an answer of the server's names, which it opened or made; a subagent's
/// has a parent.
pub(super) fn named_by(answer: &Value) -> Option<&str> {
    let thread = answer.pointer("/result/thread")?;
    text(thread, "id").filter(|_| text(thread, "parentThreadId").is_none())
}

fn text<'a>(value: &'a Value, field: &str) -> Option<&'a str> {
    value.get(field)?.as_str()
}

/// An MCP server of the official server's list as the bridge tells of one. How it stands is not
/// said once the settings changed: what was got from it then tells. Of where it is set only a
/// plugin is.
fn server_of(server: &Value) -> Value {
    let error = text(server, "toolsError");
    let has_answered = server.get("serverInfo").is_some_and(|info| !info.is_null());
    let status = match text(server, "runtimeStatus") {
        Some("connected") => "connected",
        Some("authenticationRequired") => "needs_auth",
        Some("failed" | "cancelled") => "failed",
        Some("disabled") => "disabled",
        Some(_) => "pending",
        None if text(server, "authStatus") == Some("notLoggedIn") => "needs_auth",
        None if error.is_some() => "failed",
        None if has_answered => "connected",
        None => "pending",
    };
    json!({
        "name": server.get("name"),
        "status": status,
        "source": text(server, "pluginId").map(|_| "plugin"),
        "tools": server.get("tools").and_then(Value::as_object).map(Map::len),
        "error": error,
    })
}

#[cfg(test)]
mod tests {
    use cm_chat::wire::{BridgeEvent, WorktreeMessage};
    use tokio::sync::mpsc::error::TryRecvError;

    use super::*;

    const TALK: &str = "01a2a349-c3c7-78f2-82f0-ce4f381b2391";
    const FIRST_TURN: &str = "01a2a349-c7c2-7bb2-a43a-ef9aa64fdd4f";
    const SECOND_TURN: &str = "01a2a349-e49b-74c3-8ee4-7cc0b090cf07";
    const COPY: &str = "01a2a349-e949-76c2-9a09-a23022c04b4d";
    const EMPTY_COPY: &str = "01a2a349-ea65-7f72-822d-4b38607a4760";

    /// Of a conversation the engine just opened, by its first request.
    fn asking() -> Asking {
        let mut asking = Asking::new("0a1b2c3d");
        let thread = json!({ "id": TALK, "parentThreadId": null, "preview": "" });
        let opened = json!({ "id": "0a1b2c3d-1", "result": { "thread": thread } });
        assert!(hear(&mut asking, &opened).is_empty());
        asking
    }

    fn written(lines: Vec<String>) -> Vec<Value> {
        let read = |line: &String| {
            let line = line.strip_suffix('\n').unwrap();
            assert!(!line.contains('\n'));
            serde_json::from_str(line).unwrap()
        };
        lines.iter().map(read).collect()
    }

    fn hear(asking: &mut Asking, line: &Value) -> Vec<Value> {
        written(asking.hear(&line.to_string(), line))
    }

    fn ask(asking: &mut Asking, question: Question) -> (Vec<Value>, Answers) {
        let put = asking.ask(question).unwrap();
        (written(put.lines), put.answers)
    }

    /// The server's answer to the one request of `lines`; what is written next.
    fn answer(asking: &mut Asking, lines: &[Value], mut said: Value) -> Vec<Value> {
        assert_eq!(lines.len(), 1);
        said["id"] = lines[0]["id"].clone();
        hear(asking, &said)
    }

    fn read_mcp() -> Question {
        Box::new(|_| BridgeCommand::ReadMcp)
    }

    fn repo_info() -> Question {
        Box::new(|request_id| BridgeCommand::RepoInfo { request_id })
    }

    fn copy(at: Option<&str>, mode: CopyMode) -> Question {
        let at = at.map(str::to_owned);
        Box::new(move |request_id| BridgeCommand::CopySession {
            request_id,
            id: TALK.into(),
            at,
            mode,
        })
    }

    fn notes() -> Value {
        json!({
            "name": "notes",
            "runtimeStatus": "connected",
            "pluginId": null,
            "serverInfo": { "name": "notes", "title": "Notes", "version": "1" },
            "tools": { "form": { "name": "form" }, "slow": { "name": "slow" } },
            "toolsError": null,
            "authStatus": "unsupported",
        })
    }

    fn servers(answers: &mut Answers) -> Value {
        match answers.try_recv().unwrap() {
            BridgeMessage::Event {
                event: BridgeEvent::Mcp { servers },
            } => serde_json::to_value(servers).unwrap(),
            other => panic!("not the servers: {other:?}"),
        }
    }

    fn copied(answers: &mut Answers) -> (Option<String>, String, u32) {
        match answers.try_recv().unwrap() {
            BridgeMessage::History(HistoryMessage::SessionCopied {
                id, prompt, images, ..
            }) => (id, prompt, images),
            other => panic!("not a copy: {other:?}"),
        }
    }

    fn has_failed(answers: &mut Answers) -> bool {
        let failed = answers.try_recv().unwrap();
        matches!(
            failed,
            BridgeMessage::History(HistoryMessage::HistoryFailed { .. })
        )
    }

    #[test]
    fn the_relay_is_asked_in_the_bridges_own_words() {
        let questions: [fn(String) -> BridgeCommand; 10] = [
            |request_id| BridgeCommand::ListFiles {
                request_id,
                query: "src".into(),
                root: None,
                limit: 20,
            },
            |request_id| BridgeCommand::NotesFolder {
                request_id,
                group: TALK.into(),
            },
            |_| BridgeCommand::NotesMember {
                group: TALK.into(),
                session: COPY.into(),
            },
            |request_id| BridgeCommand::ReadImage {
                request_id,
                id: TALK.into(),
                reference: "img-1".into(),
                index: 0,
            },
            |request_id| BridgeCommand::RepoInfo { request_id },
            |request_id| BridgeCommand::ListWorktrees {
                request_id,
                detail: true,
            },
            |request_id| BridgeCommand::WorktreeStatus {
                request_id,
                path: "/w/tree".into(),
                detail: true,
            },
            |request_id| BridgeCommand::WorktreeRemove {
                request_id,
                path: "/w/tree".into(),
                force: false,
                wait: true,
            },
            |request_id| BridgeCommand::WorktreeIgnore { request_id },
            |request_id| BridgeCommand::WorktreeRelease {
                request_id,
                path: "/w/tree".into(),
                wait: true,
            },
        ];
        // They need no conversation: a new one has none yet.
        let mut asking = Asking::new("0a1b2c3d");
        for (index, question) in questions.into_iter().enumerate() {
            let put = asking.ask(Box::new(question)).unwrap();
            let expected = question(format!("0a1b2c3dq-{index}")).encode().unwrap();
            assert_eq!(put.lines, [expected]);
        }
    }

    #[test]
    fn an_answer_of_the_relays_goes_to_the_question_it_names() {
        let mut asking = asking();
        let (lines, mut first) = ask(&mut asking, repo_info());
        let (_, mut second) = ask(&mut asking, repo_info());
        let id = &lines[0]["requestId"];
        let told = json!({ "type": "repo_info", "requestId": id, "state": "no_git" });
        assert!(hear(&mut asking, &told).is_empty());
        let BridgeMessage::Worktree(WorktreeMessage::RepoInfo { request_id, .. }) =
            first.try_recv().unwrap()
        else {
            panic!("not the repository");
        };
        assert_eq!(&request_id, id.as_str().unwrap());
        assert_eq!(second.try_recv(), Err(TryRecvError::Empty));
    }

    #[test]
    fn nobody_answers_the_rest() {
        let questions: [fn(String) -> BridgeCommand; 4] = [
            |request_id| BridgeCommand::ListSessions { request_id },
            |request_id| BridgeCommand::ReadSession {
                request_id,
                id: TALK.into(),
            },
            |request_id| BridgeCommand::ReadTitle {
                request_id,
                id: TALK.into(),
            },
            |_| BridgeCommand::ReadTaskOutput { task: "c1".into() },
        ];
        for question in questions {
            let refused = asking().ask(Box::new(question)).err();
            assert_eq!(refused, Some(AskRefused::Unsupported));
        }
    }

    #[test]
    fn an_answer_names_the_conversation_that_was_opened_or_made() {
        let thread = json!({ "id": COPY, "parentThreadId": null });
        let made = json!({ "id": "1", "result": { "thread": thread } });
        assert_eq!(named_by(&made), Some(COPY));
        for other in [
            json!({ "id": "1", "result": { "thread": { "id": COPY, "parentThreadId": TALK } } }),
            json!({ "id": "1", "result": { "data": [{ "id": COPY }] } }),
            json!({ "id": "1", "error": { "code": -32600, "message": "no rollout found" } }),
            json!({ "method": "thread/started", "params": { "thread": { "id": COPY } } }),
        ] {
            assert_eq!(named_by(&other), None, "{other}");
        }
    }

    #[test]
    fn the_servers_are_asked_of_the_conversation_once_it_is_open() {
        let mut asking = Asking::new("0a1b2c3d");
        let subagent = json!({ "id": COPY, "parentThreadId": TALK });
        let read = json!({ "id": "0a1b2c3d-1", "result": { "thread": subagent } });
        assert!(hear(&mut asking, &read).is_empty());
        assert_eq!(asking.ask(read_mcp()).err(), Some(AskRefused::NotRunning));

        let mut asking = self::asking();
        let (lines, mut answers) = ask(&mut asking, read_mcp());
        assert_eq!(lines[0]["method"], "mcpServerStatus/list");
        assert_eq!(
            lines[0]["params"],
            json!({ "threadId": TALK, "detail": "toolsAndAuthOnly" })
        );
        let gone = json!({
            "name": "gone",
            "runtimeStatus": "failed",
            "pluginId": null,
            "serverInfo": null,
            "tools": {},
            "toolsError": "MCP startup failed: No such file or directory (os error 2)",
            "authStatus": "unsupported",
        });
        let listed = json!({ "result": { "data": [gone, notes()], "nextCursor": null } });
        assert!(answer(&mut asking, &lines, listed).is_empty());
        let expected = json!([
            {
                "name": "gone",
                "status": "failed",
                "source": null,
                "tools": null,
                "error": "MCP startup failed: No such file or directory (os error 2)",
            },
            { "name": "notes", "status": "connected", "source": null, "tools": 2, "error": "" },
        ]);
        assert_eq!(servers(&mut answers), expected);
    }

    #[test]
    fn the_servers_are_read_page_by_page_but_not_for_ever() {
        let mut asking = asking();
        let (mut lines, mut answers) = ask(&mut asking, read_mcp());
        for page in 1..MAX_PAGES {
            let server = json!({ "name": format!("s{page}"), "runtimeStatus": "connected" });
            let listed = json!({ "data": [server], "nextCursor": page.to_string() });
            lines = answer(&mut asking, &lines, json!({ "result": listed }));
            assert_eq!(lines[0]["params"]["threadId"], TALK);
            assert_eq!(lines[0]["params"]["cursor"], page.to_string());
        }
        assert_eq!(answers.try_recv(), Err(TryRecvError::Empty));
        let listed = json!({ "result": { "data": [notes()], "nextCursor": "more" } });
        assert!(answer(&mut asking, &lines, listed).is_empty());
        assert_eq!(servers(&mut answers).as_array().unwrap().len(), MAX_PAGES);
    }

    #[test]
    fn servers_that_cannot_be_read_are_never_told_as_none() {
        let mut asking = asking();
        let error = json!({ "code": -32000, "message": "the answer is too long to pass on" });
        let too_long = json!({ "error": error });
        let (lines, mut answers) = ask(&mut asking, read_mcp());
        assert!(answer(&mut asking, &lines, too_long.clone()).is_empty());
        assert_eq!(answers.try_recv(), Err(TryRecvError::Disconnected));

        let (lines, mut answers) = ask(&mut asking, read_mcp());
        let listed = json!({ "result": { "data": [notes()], "nextCursor": "1" } });
        let lines = answer(&mut asking, &lines, listed);
        assert!(answer(&mut asking, &lines, too_long).is_empty());
        assert_eq!(answers.try_recv(), Err(TryRecvError::Disconnected));
    }

    #[test]
    fn a_server_stands_as_it_is_said_to_else_by_what_was_got_from_it() {
        let cases = [
            (json!({ "runtimeStatus": "connected" }), "connected"),
            (json!({ "runtimeStatus": "failed" }), "failed"),
            (json!({ "runtimeStatus": "cancelled" }), "failed"),
            (json!({ "runtimeStatus": "disabled" }), "disabled"),
            (json!({ "runtimeStatus": "starting" }), "pending"),
            (json!({ "runtimeStatus": "notStarted" }), "pending"),
            (
                json!({ "runtimeStatus": "authenticationRequired" }),
                "needs_auth",
            ),
            (
                json!({ "runtimeStatus": null, "authStatus": "notLoggedIn", "toolsError": "401" }),
                "needs_auth",
            ),
            (
                json!({ "runtimeStatus": null, "toolsError": "gone" }),
                "failed",
            ),
            (
                json!({ "runtimeStatus": null, "serverInfo": { "name": "notes" } }),
                "connected",
            ),
            (
                json!({ "runtimeStatus": null, "serverInfo": null }),
                "pending",
            ),
        ];
        for (server, status) in cases {
            assert_eq!(server_of(&server)["status"], status, "{server}");
        }
        assert_eq!(server_of(&json!({ "pluginId": "a" }))["source"], "plugin");
    }

    #[test]
    fn a_copy_ends_before_a_turn_and_brings_back_what_was_said_in_it() {
        let mut asking = asking();
        let (lines, mut answers) = ask(&mut asking, copy(Some(SECOND_TURN), CopyMode::Before));
        assert_eq!(lines[0]["method"], "thread/items/list");
        assert_eq!(
            lines[0]["params"],
            json!({ "threadId": TALK, "turnId": SECOND_TURN, "limit": 5, "deferImages": true })
        );
        let words = json!([
            { "type": "text", "text": "second", "text_elements": [] },
            { "type": "text", "text": "line", "text_elements": [] },
        ]);
        let items = json!([
            { "turnId": SECOND_TURN, "item": { "type": "userMessage", "content": words } },
            { "turnId": SECOND_TURN, "item": { "type": "agentMessage", "text": "two" } },
        ]);
        let listed = json!({ "result": { "data": items, "nextCursor": null } });
        let lines = answer(&mut asking, &lines, listed);
        assert_eq!(lines[0]["method"], "thread/fork");
        assert_eq!(
            lines[0]["params"],
            json!({
                "threadId": TALK,
                "excludeTurns": true,
                "approvalsReviewer": "user",
                "beforeTurnId": SECOND_TURN,
            })
        );
        assert_eq!(answers.try_recv(), Err(TryRecvError::Empty));
        let thread = json!({ "id": COPY, "parentThreadId": null, "preview": "first" });
        let lines = answer(
            &mut asking,
            &lines,
            json!({ "result": { "thread": thread } }),
        );
        assert_eq!(lines[0]["method"], "thread/unsubscribe");
        assert_eq!(lines[0]["params"], json!({ "threadId": COPY }));
        assert_eq!(
            copied(&mut answers),
            (Some(COPY.to_owned()), "second\nline".to_owned(), 0)
        );
        let left = json!({ "result": { "status": "unsubscribed" } });
        assert!(answer(&mut asking, &lines, left).is_empty());
        let (lines, _answers) = ask(&mut asking, read_mcp());
        assert_eq!(lines[0]["params"]["threadId"], TALK, "never the copy");
    }

    /// The person pressed a button: the app's own words for it are not theirs.
    #[test]
    fn a_yes_to_a_plan_does_not_come_back_as_words() {
        let mut asking = asking();
        let (lines, mut answers) = ask(&mut asking, copy(Some(SECOND_TURN), CopyMode::Before));
        let yes = json!([{ "type": "text", "text": "Implement the plan.", "text_elements": [] }]);
        let item = json!({ "type": "userMessage", "content": yes });
        let items = json!([{ "turnId": SECOND_TURN, "item": item }]);
        let lines = answer(&mut asking, &lines, json!({ "result": { "data": items } }));
        assert_eq!(lines[0]["params"]["beforeTurnId"], SECOND_TURN);
        let thread = json!({ "id": COPY, "parentThreadId": null, "preview": "first" });
        let forked = json!({ "result": { "thread": thread } });
        answer(&mut asking, &lines, forked);
        let ends_at_the_plan = (Some(COPY.to_owned()), String::new(), 0);
        assert_eq!(copied(&mut answers), ends_at_the_plan);
    }

    #[test]
    fn a_copy_with_nothing_in_it_is_none_and_does_not_stay() {
        let mut asking = asking();
        let (lines, mut answers) = ask(&mut asking, copy(Some(FIRST_TURN), CopyMode::Before));
        let words = json!([
            { "type": "localImage", "detail": null, "path": "/w/words.png" },
            { "type": "text", "text": "broken", "text_elements": [] },
        ]);
        let items = json!([
            { "turnId": FIRST_TURN, "item": { "type": "enteredReviewMode" } },
            { "turnId": FIRST_TURN, "item": { "type": "userMessage", "content": words } },
        ]);
        let lines = answer(&mut asking, &lines, json!({ "result": { "data": items } }));
        let thread = json!({ "id": EMPTY_COPY, "parentThreadId": null, "preview": "" });
        let lines = answer(
            &mut asking,
            &lines,
            json!({ "result": { "thread": thread } }),
        );
        assert_eq!(copied(&mut answers), (None, "broken".to_owned(), 1));
        assert_eq!(lines[0]["method"], "thread/delete");
        assert_eq!(lines[0]["params"], json!({ "threadId": EMPTY_COPY }));
        assert!(answer(&mut asking, &lines, json!({ "result": {} })).is_empty());
    }

    #[test]
    fn the_whole_of_a_conversation_is_copied_at_once() {
        let mut asking = asking();
        let (lines, mut answers) = ask(&mut asking, copy(None, CopyMode::All));
        assert_eq!(lines[0]["method"], "thread/fork");
        assert_eq!(
            lines[0]["params"],
            json!({ "threadId": TALK, "excludeTurns": true, "approvalsReviewer": "user" })
        );
        // Of one where nobody said anything there is a copy all the same.
        let thread = json!({ "id": COPY, "parentThreadId": null, "preview": "" });
        let lines = answer(
            &mut asking,
            &lines,
            json!({ "result": { "thread": thread } }),
        );
        assert_eq!(lines[0]["method"], "thread/unsubscribe");
        assert_eq!(
            copied(&mut answers),
            (Some(COPY.to_owned()), String::new(), 0)
        );
    }

    #[test]
    fn a_copy_goes_on_without_the_words_and_fails_without_a_place_to_end() {
        let mut asking = asking();
        let (lines, mut answers) = ask(&mut asking, copy(Some("nope"), CopyMode::Before));
        let error = json!({ "code": -32600, "message": "turn not found: nope" });
        let lines = answer(&mut asking, &lines, json!({ "error": error }));
        assert_eq!(lines[0]["method"], "thread/fork");
        assert!(answer(&mut asking, &lines, json!({ "error": error })).is_empty());
        assert!(has_failed(&mut answers));

        let (lines, mut answers) = ask(&mut asking, copy(None, CopyMode::Before));
        assert!(lines.is_empty(), "never the whole of it");
        assert!(has_failed(&mut answers));
    }

    #[test]
    fn only_so_many_wait_at_once() {
        let mut asking = asking();
        let open: Vec<Answers> = (0..MAX_OPEN)
            .map(|_| ask(&mut asking, repo_info()).1)
            .collect();
        assert_eq!(asking.ask(repo_info()).err(), Some(AskRefused::Busy));
        drop(open);
        // Whoever asked may be gone: the server has still to answer.
        for _ in 0..MAX_OPEN {
            drop(ask(&mut asking, copy(None, CopyMode::All)));
        }
        assert_eq!(asking.ask(repo_info()).err(), Some(AskRefused::Busy));
    }

    #[test]
    fn a_line_that_answers_none_of_its_own_is_left_alone() {
        let mut asking = asking();
        let (lines, mut answers) = ask(&mut asking, read_mcp());
        let empty = json!({ "data": [], "nextCursor": null });
        for line in [
            json!({ "id": "0a1b2c3d-2", "result": empty }),
            json!({ "id": 1, "result": empty }),
            json!({ "id": lines[0]["id"], "method": "item/tool/requestUserInput", "params": {} }),
            json!({ "method": "thread/started", "params": { "thread": { "id": COPY } } }),
            json!({ "type": "ready", "version": "0.180.0" }),
            json!({ "type": "files_failed", "requestId": "0a1b2c3d-2" }),
        ] {
            assert!(hear(&mut asking, &line).is_empty(), "{line}");
        }
        assert_eq!(answers.try_recv(), Err(TryRecvError::Empty));
        assert!(answer(&mut asking, &lines, json!({ "result": empty })).is_empty());
        assert_eq!(servers(&mut answers), json!([]));
    }
}
