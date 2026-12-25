//! Whether a held conversation is at work, read from its bridge's lines with cm-chat's parser:
//! from a turn's start to its end, while a request waits for an answer (until it is answered,
//! withdrawn or settled) or Claude Code waits in the terminal, and while background tasks it
//! left at the end of a turn run. A line the parser does not take counts as work until the next
//! turn ends, so an unknown state never lets the idle rule end a conversation. The session the
//! plugin last named (its `hello`, or a turn's start) is kept too: on the app's engine it is how
//! the daemon knows which conversation the tab runs. A fork's `hello` may name the session it
//! came from; its first turn names its own.
//!
//! A Codex conversation is judged by its own messages instead (`codex_turns`), and by whether the
//! daemon's engine asks the person about a plan: its turn is over by then, and no line says so.

use std::collections::BTreeSet;

use cm_chat::wire::{BridgeEvent, BridgeMessage, RateLimit, parse_line};
use cm_model::Provider;

use super::codex_turns;

/// More waiting requests than this are not told apart: the conversation is just busy.
const MAX_TRACKED: usize = 64;

/// What one line says about the conversation's work.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Effect {
    TurnStarted,
    /// A turn started in the session it names.
    TurnStartedIn(String),
    TurnEnded,
    Waiting(String),
    Settled(String),
    Attention,
    Tasks(Vec<String>),
    TaskEnded(String),
    /// The plugin named the session `claude` runs in.
    Session(String),
    /// The rate limits Claude Code reported; nothing about the work.
    Usage(Vec<RateLimit>),
    Unknown,
    /// What a line of a Codex conversation says.
    Codex(codex_turns::Step),
}

/// The effect of a line, newline left out; `None` for lines about anything else. Blocking:
/// a line can be a megabyte of JSON.
pub(crate) fn effect(line: &[u8]) -> Option<Effect> {
    let Ok(text) = std::str::from_utf8(line) else {
        return Some(Effect::Unknown);
    };
    let Ok(message) = parse_line(text) else {
        return Some(Effect::Unknown);
    };
    Some(match message {
        BridgeMessage::Permission(request) => Effect::Waiting(request.id),
        BridgeMessage::PermissionCancel { id, .. } | BridgeMessage::Answered { id, .. } => {
            Effect::Settled(id)
        }
        BridgeMessage::Hello(hello) => Effect::Session(session_of(&hello.session?)?),
        BridgeMessage::Event { event } => match event {
            BridgeEvent::TurnStart {
                session: Some(session),
                ..
            } => match session_of(&session) {
                Some(session) => Effect::TurnStartedIn(session),
                None => Effect::TurnStarted,
            },
            BridgeEvent::TurnStart { .. } => Effect::TurnStarted,
            BridgeEvent::TurnEnd { .. } => Effect::TurnEnded,
            BridgeEvent::PermissionSettled { id, .. } => Effect::Settled(id),
            BridgeEvent::Attention { .. } => Effect::Attention,
            BridgeEvent::TasksInflight { tasks } => {
                Effect::Tasks(tasks.into_iter().map(|task| task.id).collect())
            }
            BridgeEvent::TaskEnd {
                task: Some(task), ..
            } => Effect::TaskEnded(task),
            BridgeEvent::Usage { usage } if !usage.rate_limits.is_empty() => {
                Effect::Usage(usage.rate_limits)
            }
            _ => return None,
        },
        _ => return None,
    })
}

/// A session id as Claude Code writes it, lower case; `None` for anything else.
fn session_of(session: &str) -> Option<String> {
    let session = session.to_ascii_lowercase();
    cm_proto::chat::is_session_id(&session).then_some(session)
}

/// The effects of every line in `lines`, each ending with a newline, by whose agent wrote them.
pub(crate) fn effects(provider: Provider, lines: &[u8]) -> Vec<Effect> {
    lines
        .split(|&byte| byte == b'\n')
        .filter(|line| !line.is_empty())
        .filter_map(|line| match provider {
            Provider::Claude => effect(line),
            Provider::Codex => codex_turns::step(line).map(Effect::Codex),
        })
        .collect()
}

#[derive(Debug, Default)]
pub(crate) struct Turns {
    is_turn_running: bool,
    waiting: BTreeSet<String>,
    is_attention: bool,
    tasks: BTreeSet<String>,
    is_unknown: bool,
    session: Option<String>,
    codex: codex_turns::Work,
    /// The person is asked about a plan of Codex's.
    is_plan_open: bool,
}

impl Turns {
    pub(crate) fn is_busy(&self) -> bool {
        self.is_turn_running
            || self.is_attention
            || self.is_unknown
            || !self.waiting.is_empty()
            || !self.tasks.is_empty()
            || self.codex.is_busy()
            || self.is_plan_open
    }

    /// Claude waits on the person: a request to answer, or a dialog in the terminal.
    pub(crate) fn is_waiting(&self) -> bool {
        !self.waiting.is_empty()
            || self.is_attention
            || self.codex.is_waiting()
            || self.is_plan_open
    }

    /// Whether that is news.
    pub(crate) fn set_plan_open(&mut self, is_open: bool) -> bool {
        std::mem::replace(&mut self.is_plan_open, is_open) != is_open
    }

    /// The session the plugin last named, while the bridge that said so runs.
    pub(crate) fn session(&self) -> Option<&str> {
        self.session.as_deref()
    }

    pub(crate) fn apply(&mut self, effect: Effect) {
        match effect {
            Effect::TurnStarted => {
                self.is_turn_running = true;
                // The turn's end reports what still runs then.
                self.tasks.clear();
            }
            Effect::TurnStartedIn(session) => {
                self.apply(Effect::TurnStarted);
                self.session = Some(session);
            }
            Effect::TurnEnded => {
                self.is_turn_running = false;
                self.waiting.clear();
                self.is_attention = false;
                self.is_unknown = false;
            }
            Effect::Waiting(id) => {
                if self.waiting.len() < MAX_TRACKED {
                    self.waiting.insert(id);
                } else {
                    self.is_unknown = true;
                }
            }
            Effect::Settled(id) => {
                self.waiting.remove(&id);
            }
            Effect::Attention => self.is_attention = true,
            Effect::Tasks(tasks) => {
                self.tasks = tasks.into_iter().take(MAX_TRACKED).collect();
            }
            Effect::TaskEnded(task) => {
                self.tasks.remove(&task);
            }
            Effect::Session(session) => self.session = Some(session),
            Effect::Usage(_) => {}
            Effect::Unknown => self.is_unknown = true,
            Effect::Codex(step) => self.codex.apply(step),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn line(value: serde_json::Value) -> Vec<u8> {
        let mut line = serde_json::to_vec(&value).unwrap();
        line.push(b'\n');
        line
    }

    fn event(event: serde_json::Value) -> Vec<u8> {
        line(json!({"type": "event", "event": event}))
    }

    fn turns(lines: &[Vec<u8>]) -> Turns {
        let mut turns = Turns::default();
        for effect in effects(Provider::Claude, &lines.concat()) {
            turns.apply(effect);
        }
        turns
    }

    fn start() -> Vec<u8> {
        event(json!({"kind": "turn_start", "turn": "t1"}))
    }

    fn end() -> Vec<u8> {
        event(json!({"kind": "turn_end", "turn": "t1", "reason": "end_turn", "detail": ""}))
    }

    fn permission(id: &str, kind: &str) -> Vec<u8> {
        line(json!({
            "type": "permission", "id": id, "kind": kind, "tool": "Bash",
            "input": {"command": "ls"}, "canRemember": false, "suggestions": [],
        }))
    }

    #[test]
    fn a_conversation_works_from_a_turns_start_to_its_end() {
        assert!(!turns(&[]).is_busy());
        assert!(turns(&[start()]).is_busy());
        assert!(!turns(&[start(), end()]).is_busy());
    }

    #[test]
    fn waiting_requests_and_prompts_in_the_terminal_keep_it_busy() {
        for kind in ["permission", "question", "plan"] {
            let waiting = turns(&[permission("p1", kind)]);
            assert!(waiting.is_busy(), "{kind}");
        }
        let cancelled = line(json!({"type": "permission_cancel", "id": "p1"}));
        assert!(!turns(&[permission("p1", "permission"), cancelled]).is_busy());
        let attention = event(json!({"kind": "attention", "reason": "permission", "message": ""}));
        assert!(turns(std::slice::from_ref(&attention)).is_busy());
        assert!(!turns(&[attention, end()]).is_busy());
    }

    #[test]
    fn background_tasks_left_running_keep_it_busy() {
        let tasks = event(json!({"kind": "tasks_inflight", "tasks": [
            {"id": "b1", "type": "local_bash", "description": "build", "command": "make", "detail": ""}
        ]}));
        let left = turns(&[start(), tasks.clone(), end()]);
        assert!(left.is_busy());
        let ended = event(
            json!({"kind": "task_end", "task": "b1", "status": "completed",
            "summary": "", "result": ""}),
        );
        assert!(!turns(&[start(), tasks.clone(), end(), ended]).is_busy());
        assert!(!turns(&[start(), tasks, end(), start(), end()]).is_busy());
    }

    #[test]
    fn an_answer_the_bridge_took_settles_that_request_alone() {
        let answered = |id: &str| line(json!({"type": "answered", "id": id, "decision": "allow"}));
        let (p1, p2) = (permission("p1", "permission"), permission("p2", "question"));
        assert!(!turns(&[p1.clone(), answered("p1")]).is_busy());
        let one_left = turns(&[p1.clone(), p2.clone(), answered("p1")]);
        assert!(one_left.is_busy(), "p2 still waits");
        assert!(!one_left.is_unknown, "the answer was read");
        assert!(!turns(&[p1.clone(), p2, answered("p1"), answered("p2")]).is_busy());
        assert!(!turns(&[answered("p9")]).is_busy(), "one never asked");
        let unsound = line(json!({"type": "answered", "id": "p1", "decision": "always"}));
        assert!(turns(&[p1, unsound]).is_unknown);
    }

    #[test]
    fn a_line_nobody_can_read_counts_as_work_until_the_turn_ends() {
        let unread = b"{\"type\": \"unheard_of\", \"id\": \"p1\"}\n".to_vec();
        assert!(turns(std::slice::from_ref(&unread)).is_busy());
        assert!(turns(&[b"not json\n".to_vec()]).is_busy());
        assert!(turns(&[vec![0xff, b'\n']]).is_busy());
        assert!(!turns(&[unread, end()]).is_busy());
        let other = event(json!({"kind": "notice", "code": "x", "detail": ""}));
        assert!(!turns(&[other]).is_busy(), "known lines about other things");
    }

    #[test]
    fn keeps_the_session_the_plugin_named_last_without_counting_it_as_work() {
        let hello = |session: serde_json::Value| {
            line(
                json!({"type": "hello", "protocol": 2, "cli": "2.1.325", "model": null,
                "effort": null, "session": session, "plugin": "0.1.3", "tier": "user",
                "managed": null, "baseRef": null}),
            )
        };
        assert_eq!(turns(&[]).session(), None);
        let first = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
        let next = "1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
        let named = turns(&[hello(json!(first))]);
        assert_eq!(named.session(), Some(first));
        assert!(!named.is_busy());
        let cleared = turns(&[hello(json!(first)), hello(json!(next)), hello(json!(null))]);
        assert_eq!(
            cleared.session(),
            Some(next),
            "a hello without one keeps the last"
        );
    }

    /// A fork's `hello` names the session it came from, or none; its first turn names its own.
    #[test]
    fn a_turn_that_names_its_session_is_the_tabs_from_then_on() {
        let origin = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
        let own = "1F4E2C1A-7B3D-4E5F-8A9B-1C2D3E4F5A6B";
        let hello = line(
            json!({"type": "hello", "protocol": 2, "cli": "2.1.325", "model": null,
            "effort": null, "session": origin, "plugin": "0.1.3", "tier": "user",
            "managed": null, "baseRef": null}),
        );
        let named = event(json!({"kind": "turn_start", "turn": "t1", "session": own}));
        let forked = turns(&[hello.clone(), named]);
        assert_eq!(forked.session(), Some(own.to_ascii_lowercase().as_str()));
        assert!(forked.is_busy(), "and the turn runs");
        let unnamed = turns(&[hello, start()]);
        assert_eq!(
            unnamed.session(),
            Some(origin),
            "a turn naming none keeps it"
        );
        let odd = event(json!({"kind": "turn_start", "turn": "t1", "session": "../x"}));
        assert_eq!(turns(&[odd]).session(), None, "only a session id counts");
    }

    #[test]
    fn a_codex_conversation_is_judged_by_its_own_messages() {
        let codex = |lines: &[Vec<u8>]| {
            let mut turns = Turns::default();
            for effect in effects(Provider::Codex, &lines.concat()) {
                turns.apply(effect);
            }
            turns
        };
        let thread = json!({"id": "t1", "status": {"type": "idle"}});
        let answer = json!({"thread": thread, "approvalPolicy": "never"});
        let joined = line(json!({"id": 1, "result": answer}));
        let params = json!({"threadId": "t1"});
        let started = line(json!({"method": "turn/started", "params": params}));
        let asked = line(json!({"method": "ask", "id": 0, "params": params}));
        let ended = line(json!({"method": "turn/completed", "params": params}));
        let waiting = codex(&[joined, started.clone(), asked.clone()]);
        assert!(waiting.is_busy());
        assert!(waiting.is_waiting());
        let over = codex(&[started, asked, ended]);
        assert!(!over.is_busy());
        assert!(!over.is_waiting());
        assert!(!codex(&[start()]).is_busy(), "Claude's bridge is not read");
    }

    #[test]
    fn a_plan_the_person_is_asked_about_waits_until_they_said() {
        let mut turns = Turns::default();
        assert!(!turns.set_plan_open(false));
        assert!(turns.set_plan_open(true), "that is news");
        assert!(!turns.set_plan_open(true));
        assert!(turns.is_busy());
        assert!(turns.is_waiting());
        assert!(turns.set_plan_open(false));
        assert!(!turns.is_busy());
        assert!(!turns.is_waiting());
    }
}
