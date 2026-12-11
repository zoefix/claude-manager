//! What a lead's tools are, as its Claude Code sees them.

use serde_json::{Value, json};

/// What is empty is left out, as is what the tools enforce anyway (an unknown field is refused
/// by name): the lead reads every byte of it.
fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    let mut schema = json!({"type": "object"});
    if properties
        .as_object()
        .is_some_and(|properties| !properties.is_empty())
    {
        schema["properties"] = properties;
    }
    if !required.is_empty() {
        schema["required"] = json!(required);
    }
    json!({"name": name, "description": description, "inputSchema": schema})
}

pub(super) fn definitions() -> Value {
    let text = || json!({"type": "string"});
    let task = || json!({"type": "string"});
    let tasks = || json!({"type": "array", "items": {"type": "string"}});
    Value::Array(vec![
        tool(
            "members",
            "Members (who does what, free seats, state, usage left), capacities, other accounts and agents a lineup could add.",
            json!({"wake": {"type": "string", "description": "Try a resting member now."}}),
            &[],
        ),
        tool(
            "start",
            "Hands out 1 to 20 tasks, each to the member named; no other ever takes it. Each gets its own branch and worktree from the goal's branch. spec is all the member knows: what to do, what not to touch, when it is done. One bad item stops no other.",
            json!({
                "tasks": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": 20,
                    "items": {
                        "type": "object",
                        "properties": {
                            "title": {"type": "string", "description": "About 15 characters."},
                            "spec": {"type": "string", "description": "At most 32 KiB."},
                            "member": {"type": "string", "description": "A member's name."},
                            "members": {"type": "array", "items": text(), "minItems": 2, "maxItems": 3, "description": "Instead of member: variants."},
                            "scope": {"type": "array", "items": text(), "description": "Path prefixes it is to change."},
                            "sections": {"type": "array", "items": text(), "description": "Handbook ## headings to add."},
                            "review_of": {"type": "string", "description": "A done task to review."},
                            "depends_on": {"type": "array", "items": text(), "description": "Tasks to be merged or closed first; #1 is this call's first."},
                            "uses": {"type": "array", "items": text(), "description": "Capacities it takes while it works."},
                            "workspace": {"type": "string", "enum": ["own", "goal"], "description": "goal: in the goal's worktree, for work that changes nothing (research, review)."},
                            "model": text(),
                            "effort": text(),
                            "tier": {"type": "string", "description": "A speed its model lists, or default; instead of the card's."},
                            "ref": {"type": "string", "description": "The project's own number for it, e.g. an issue."},
                            "first": {"type": "boolean", "description": "Ahead of everything that waits."},
                        },
                        "required": ["title", "spec"],
                        "additionalProperties": false,
                    },
                },
            }),
            &["tasks"],
        ),
        tool(
            "tasks",
            "The goal's tasks, newest first. Without state: not closed. news: instead, updates not yet told.",
            json!({
                "state": {"type": "array", "items": {"type": "string", "enum": ["waiting", "working", "asking", "stopped", "done", "closed"]}},
                "member": text(),
                "query": {"type": "string", "description": "In ref, title, summary, spec, report, scope, changed files."},
                "ref": text(),
                "after": {"type": "string", "description": "The last next_page."},
                "limit": {"type": "integer", "minimum": 1, "maximum": 100},
                "news": {"type": "boolean"},
            }),
            &[],
        ),
        tool(
            "read",
            "A task whole: spec, report, question, last words, files, history; tasks: up to 10, short.",
            json!({"task": task(), "tasks": tasks()}),
            &[],
        ),
        tool(
            "send",
            "A message to a task in any state: one at work reads it at its next step or turn; one stopped, done or closed goes on with it unless wake is false. The answer says when it is read. interrupt ends the turn under way.",
            json!({"task": task(), "tasks": tasks(), "text": text(), "interrupt": {"type": "boolean"}, "wake": {"type": "boolean"}, "from_review": {"type": "string", "description": "A review whose comments go to its author, with text."}}),
            &["text"],
        ),
        tool(
            "answer",
            "Answers a task's question; a command: approve, with question, its id (answer: a note). always: also when asked again. to_person: the person decides, approve is advice. decisions: ≤20 commands with these fields. rule: exact:/prefix:/read:/tool:… proposes one (answer: why); empty lists.",
            json!({"task": task(), "answer": text(), "approve": {"type": "boolean"}, "question": text(), "always": {"type": "boolean"}, "to_person": {"type": "boolean"}, "decisions": {"type": "array", "items": {"type": "object"}}, "rule": text()}),
            &[],
        ),
        tool(
            "stop",
            "Stops a task; its conversation, branch and worktree stay.",
            json!({"task": task(), "tasks": tasks()}),
            &[],
        ),
        tool(
            "move",
            "Gives a task to another member, who goes on from its branch in a new conversation; or, with goal, to another goal.",
            json!({"task": task(), "tasks": tasks(), "member": text(), "goal": text(), "tier": text()}),
            &[],
        ),
        tool(
            "goals",
            "The project's goals. With title and brief: opens one (lead: pilot card, else yours; base: local branch to start from); the person is told.",
            json!({"title": text(), "brief": text(), "lead": text(), "base": text()}),
            &[],
        ),
        tool(
            "fork",
            "A new task: same spec plus a direction, from the task's branch; the original goes on.",
            json!({"task": task(), "direction": text(), "member": text()}),
            &["task", "direction"],
        ),
        tool(
            "merge",
            "Takes done (or stopped) tasks into the goal's branch, in order; leftovers are committed first. A conflict names the files and changes nothing: have the task merge the goal's branch into its own and resolve it.",
            json!({"tasks": {"type": "array", "items": text(), "minItems": 1, "maxItems": 50}}),
            &["tasks"],
        ),
        tool(
            "close",
            "Ends a task unmerged: accepted (nothing to merge, e.g. research), kept (its branch stays) or discarded (its branch goes).",
            json!({"task": task(), "tasks": tasks(), "how": {"type": "string", "enum": ["accepted", "kept", "discarded"]}, "keep_worktree": {"type": "boolean"}}),
            &["how"],
        ),
        tool(
            "update",
            "Changes what a waiting or stopped task waits for; the rest stays. Or, alone, a hand-in step.",
            json!({
                "task": task(),
                "depends_on": {"type": "array", "items": text(), "description": "All of them; [] for none."},
                "uses": {"type": "array", "items": text()},
                "first": {"type": "boolean", "description": "Before all that waits."},
                "hand_in": {"type": "string", "enum": ["merged", "rejected", "withdraw", "release", "check"], "description": "merged, rejected: without a status command; check: run it now. release: dependents need not wait."},
                "reason": text(),
                "commit": text(),
            }),
            &["task"],
        ),
        tool(
            "land",
            "Puts the goal's branch on the branch its folder is on. Never pushes or touches what the person has not committed; says what is in the way. Where the person wants to be asked first, ask in this conversation.",
            json!({"agreed": {"type": "boolean", "description": "The person's latest message, after everything was done, clearly agrees to land it."}}),
            &[],
        ),
        tool(
            "propose_lineup",
            "Shows the person a card with the members the goal needs; they apply, edit or dismiss it and you hear which. A card with a member's name changes that member.",
            json!({
                "intro": {"type": "string", "description": "One or two sentences, in the person's language."},
                "cards": {
                    "type": "array",
                    "minItems": 1,
                    "maxItems": 24,
                    "items": {
                        "type": "object",
                        "properties": {
                            "name": {"type": "string", "description": "The duty, such as 前端."},
                            "worker": {"type": "string", "description": "account:<id> or agent:<id>, as members lists them."},
                            "reason": {"type": "string", "description": "Why, one sentence."},
                            "lead": {"type": "boolean"},
                            "model": text(),
                            "effort": text(),
                            "tier": text(),
                            "seats": {"type": "integer", "minimum": 1, "maximum": 256},
                            "note": {"type": "string", "description": "What to know when handing it work."},
                        },
                        "required": ["name", "worker", "reason"],
                        "additionalProperties": false,
                    },
                },
            }),
            &["intro", "cards"],
        ),
        tool(
            "apply_lineup",
            "Applies a lineup you proposed, as is, only when the person says so. One that adds an account or agent new to the project, or changes who pilots, is the person's to apply.",
            json!({"lineup": text()}),
            &["lineup"],
        ),
        tool(
            "notes",
            "The project's handbook, which each of its pilots reads on taking up a goal. With text: replaces it (at most 32 KiB, no secrets); the person is told and can undo it.",
            json!({"text": text()}),
            &[],
        ),
        tool(
            "watch",
            "Tells you when something outside the crew happens or times out. add (default): at (RFC 3339), after_minutes, file, files (any), log+contains, job or its pid; hours ≤168 (24); repeat: file/log go on, ≥every_minutes (5) apart; then_send {task,text}: sent as yours. list. cancel: id or ids.",
            json!({
                "op": {"enum": ["add", "list", "cancel"]},
                "id": text(),
                "label": text(),
                "at": text(),
                "after_minutes": {"type": "integer"},
                "file": text(),
                "files": {"type": "array"},
                "log": text(),
                "contains": text(),
                "pid": {"type": "integer"},
                "job": text(),
                "hours": {"type": "integer"},
                "repeat": {"type": "boolean"},
                "then_send": {},
            }),
            &[],
        ),
        tool(
            "ask_user",
            "Asks the person without waiting: a card here and in their list; the answer comes as a message. For what only they can decide. Instead, past lists what they decided before.",
            json!({
                "question": text(),
                "options": {"type": "array", "items": text(), "minItems": 2, "maxItems": 4},
                "recommended": text(),
                "urgency": {"type": "string", "enum": ["high", "normal", "low"]},
                "due_minutes": {"type": "integer"},
                "past": {"type": "string", "description": "Words to find; \"\" for the latest."},
            }),
            &[],
        ),
        tool(
            "machines",
            "Build slots, machines, disks: use and queue.",
            json!({}),
            &[],
        ),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [&str; 20] = [
        "members",
        "start",
        "tasks",
        "read",
        "send",
        "answer",
        "stop",
        "move",
        "goals",
        "fork",
        "merge",
        "close",
        "update",
        "land",
        "propose_lineup",
        "apply_lineup",
        "notes",
        "watch",
        "ask_user",
        "machines",
    ];

    #[test]
    fn the_tools_are_those_of_the_design_and_small() {
        let definitions = definitions();
        let names: Vec<&str> = definitions
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, NAMES);
        let bytes = definitions.to_string().len();
        assert!(bytes < 10 * 1024, "{bytes} bytes");
        let task = super::super::member_schema::definitions().to_string().len();
        assert!(task < 4 * 1024, "{task} bytes");
    }
}
