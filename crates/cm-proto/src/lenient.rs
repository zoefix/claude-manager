//! Reading what a later version may have added: a window may be older than the daemon it operates
//! on another computer (`docs/desktop.md`, 外接視窗).

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

/// Reads a value this version does not know as left out, so that what holds it still reads.
pub(crate) fn or_none<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(value.and_then(|value| serde_json::from_value(value).ok()))
}

/// Reads a value this version does not know as the usual one, as a field left out reads.
pub(crate) fn or_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned + Default,
{
    Ok(or_none(deserializer)?.unwrap_or_default())
}

/// Reads a list without the entries this version does not know, so that the others still read.
pub(crate) fn known<'de, D, T>(deserializer: D) -> Result<Vec<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let values = Vec::<Value>::deserialize(deserializer)?;
    Ok(values
        .into_iter()
        .filter_map(|value| serde_json::from_value(value).ok())
        .collect())
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde::Serialize;
    use serde::de::DeserializeOwned;
    use serde_json::{Value, json};

    use crate::{
        CrewDigest, CrewGoal, CrewInbox, CrewStop, CrewStopCause, CrewStopReason, CrewTask,
        CrewTaskPage, CrewTaskState, TeamHandoverCause,
    };

    const AT: &str = "2026-12-23T06:00:00Z";

    /// A field as this version writes it, as a later one may, and what is left of that.
    type Row = (&'static str, Value, Value, Value);

    fn stopped(id: &str, stop: &Value) -> Value {
        json!({
            "id": id, "goal": "o1a2b3", "project": "g1a2b3", "title": "Do it",
            "memberName": "Front", "worker": {"agent": "a7k2"}, "workerName": "Codex",
            "state": "stopped", "next": "lead", "stop": stop, "workspace": "own",
            "input": {"isLive": false, "canContinue": true}, "createdAt": AT, "since": AT,
        })
    }

    fn read_and_written<T: DeserializeOwned + Serialize>(value: &Value) -> Value {
        let read: T = serde_json::from_value(value.clone())
            .unwrap_or_else(|error| panic!("{error}: {value}"));
        serde_json::to_value(read).unwrap()
    }

    /// `base` with each row's field reads: that field as the row says, the rest as it was.
    fn read_with_each<T: DeserializeOwned + Serialize>(base: &Value, rows: &[Row]) {
        let rest = read_and_written::<T>(base);
        for (field, known, later, left) in rows {
            for (value, stays) in [(known, known), (later, left)] {
                let mut whole = base.clone();
                whole[*field] = value.clone();
                let mut read = read_and_written::<T>(&whole);
                let found = read.as_object_mut().and_then(|read| read.remove(*field));
                assert_eq!(&found.unwrap_or_default(), stays, "{field}: {value}");
                assert_eq!(read, rest, "{field}: {value}");
            }
        }
    }

    #[test]
    fn tasks_stopped_for_what_a_later_version_added_still_read() {
        let page = json!({
            "tasks": [
                stopped("t00001", &json!({"reason": "error", "detail": "Gone", "cause": "network"})),
                stopped("t00002", &json!({"reason": "error", "detail": "Wet", "cause": "flooded"})),
                stopped("t00003", &json!({"reason": "by_the_tide", "detail": "Wet"})),
            ],
            "total": 3,
        });
        let page: CrewTaskPage = serde_json::from_value(page).unwrap();
        let stop = |detail: &str, cause| {
            Some(CrewStop {
                reason: CrewStopReason::Error,
                detail: Some(detail.into()),
                cause,
                plugin: None,
            })
        };
        let stops: Vec<Option<CrewStop>> =
            page.tasks.iter().map(|task| task.stop.clone()).collect();
        assert_eq!(
            stops,
            [
                stop("Gone", Some(CrewStopCause::Network)),
                stop("Wet", None),
                None
            ]
        );
        assert!(
            page.tasks
                .iter()
                .all(|task| task.state == CrewTaskState::Stopped)
        );
    }

    #[test]
    fn a_goal_that_changed_leads_for_a_later_versions_cause_still_reads() {
        let lead = json!({"worker": {"agent": "a7k2"}, "name": "Work"});
        let goal: CrewGoal = serde_json::from_value(json!({
            "id": "o1a2b3", "project": "g1a2b3", "title": "Do it", "folder": "/Users/me/app",
            "state": "idle", "createdAt": AT, "updatedAt": AT,
            "counts": {"needsYou": 0, "working": 0, "waiting": 0, "forLead": 0, "closed": 0},
            "delay": {"reason": "handover", "since": AT, "cause": "flooded"},
            "leadChanges": [
                {"to": lead, "cause": "usage_limit", "at": AT},
                {"to": lead, "cause": "flooded", "at": AT},
            ],
        }))
        .unwrap();
        let causes: Vec<_> = goal
            .lead_changes
            .iter()
            .map(|change| change.cause)
            .collect();
        assert_eq!(causes, [Some(TeamHandoverCause::UsageLimit), None]);
        assert_eq!(goal.delay.map(|delay| delay.cause), Some(None));
    }

    #[test]
    fn a_task_reads_without_what_a_later_version_added_to_it() {
        let none = Value::Null;
        let question = json!({
            "id": "q1", "text": "May I?", "to": "you", "at": AT, "command": "./check.sh",
        });
        let asks = |field: &str, value: Value| {
            let mut question = question.clone();
            question[field] = value;
            question
        };
        let script = |change: &str| {
            asks(
                "script",
                json!({"path": "check.sh", "sha256": "ab12", "bytes": 120, "change": change}),
            )
        };
        let closed = |how: &str, by: &str| json!({"how": how, "by": by, "at": AT});
        let agents = |state: &str| {
            json!({"running": 1, "done": 0, "failed": 0, "items": [
                {"id": "toolu_01", "title": "Look", "state": state, "started": AT, "steps": 2},
            ]})
        };
        let rows = [
            (
                "activity",
                json!({"kind": "command", "text": "ls", "since": AT}),
                json!({"kind": "swimming", "text": "ls", "since": AT}),
                none.clone(),
            ),
            (
                "wait",
                json!({"reason": "dependency", "tasks": ["t00002"]}),
                json!({"reason": "tide", "tasks": ["t00002"]}),
                none.clone(),
            ),
            (
                "wait",
                json!({"reason": "resting", "problem": "signed_out"}),
                json!({"reason": "resting", "problem": "flooded"}),
                json!({"reason": "resting"}),
            ),
            (
                "wait",
                json!({"reason": "memory", "short": "linux"}),
                json!({"reason": "memory", "short": "harbour"}),
                json!({"reason": "memory"}),
            ),
            (
                "wait",
                json!({"reason": "condition", "condition": {"kind": "time", "at": AT}}),
                json!({"reason": "condition", "condition": {"kind": "tide", "at": AT}}),
                json!({"reason": "condition"}),
            ),
            (
                "question",
                asks("to", json!("lead")),
                asks("to", json!("harbour")),
                none.clone(),
            ),
            (
                "question",
                asks("kind", json!("command")),
                asks("kind", json!("tide")),
                question.clone(),
            ),
            (
                "question",
                script("new"),
                script("flooded"),
                question.clone(),
            ),
            (
                "outcome",
                json!("succeeded"),
                json!("washed_up"),
                none.clone(),
            ),
            (
                "closed",
                closed("merged", "lead"),
                closed("sunk", "lead"),
                none.clone(),
            ),
            (
                "closed",
                closed("kept", "user"),
                closed("kept", "harbour"),
                none.clone(),
            ),
            (
                "review",
                json!({"of": "t00002", "round": 1, "verdict": "ready"}),
                json!({"of": "t00002", "round": 1, "verdict": "seaworthy"}),
                none.clone(),
            ),
            ("standing", json!("done"), json!("afloat"), none.clone()),
            (
                "handIn",
                json!({"state": "queued", "at": AT}),
                json!({"state": "moored", "at": AT}),
                none.clone(),
            ),
            ("result", json!("landed"), json!("afloat"), none.clone()),
            (
                "verification",
                json!({"state": "passed", "round": 1}),
                json!({"state": "seaworthy", "round": 1}),
                none.clone(),
            ),
            ("agents", agents("running"), agents("swimming"), none),
        ];
        read_with_each::<CrewTask>(&stopped("t00001", &json!({"reason": "quiet"})), &rows);
    }

    #[test]
    fn a_task_whose_worker_only_a_later_version_knows_still_reads() {
        let mut task = stopped("t00001", &json!({"reason": "quiet"}));
        let mut left = read_and_written::<CrewTask>(&task);
        task["worker"] = json!({"boat": "b1"});
        left["worker"] = json!({"unknown": null});
        assert_eq!(read_and_written::<CrewTask>(&task), left);
    }

    #[test]
    fn a_goal_reads_without_what_a_later_version_added_to_it() {
        let none = Value::Null;
        let lead = json!({"worker": {"agent": "a7k2"}, "name": "Work"});
        let boat = json!({"worker": {"boat": "b1"}, "name": "Work"});
        let landing = json!({"state": "blocked", "into": "main", "ahead": 2});
        let lands = |field: &str, value: Value| {
            let mut landing = landing.clone();
            landing[field] = value;
            landing
        };
        let set_aside = |problem: &str| lands("dismissed", json!({"problem": problem, "at": AT}));
        let took_over = |lead: &Value| json!({"to": lead, "at": AT});
        let ask = |kind: &str| {
            json!({
                "id": "a1", "goal": "o1a2b3", "kind": kind, "text": "Which?", "at": AT,
            })
        };
        let urgent = |urgency: &str| {
            let mut ask = ask("question");
            ask["urgency"] = json!(urgency);
            ask
        };
        let rule = |kind: &str| {
            json!({
                "id": "r1", "goal": "o1a2b3", "kind": kind, "value": "ls", "state": "active",
                "proposedAt": AT,
            })
        };
        let rows = [
            (
                "waiting",
                json!({"reason": "seats_full"}),
                json!({"reason": "tide"}),
                none.clone(),
            ),
            (
                "waiting",
                json!({"reason": "claude_not_ready", "why": "timed_out"}),
                json!({"reason": "claude_not_ready", "why": "flooded"}),
                json!({"reason": "claude_not_ready"}),
            ),
            (
                "waiting",
                json!({"reason": "memory", "short": "computer"}),
                json!({"reason": "memory", "short": "harbour"}),
                json!({"reason": "memory"}),
            ),
            (
                "waiting",
                json!({"reason": "held", "worker": lead}),
                json!({"reason": "held", "worker": boat}),
                json!({"reason": "held"}),
            ),
            ("lead", lead.clone(), boat.clone(), none.clone()),
            (
                "delay",
                json!({"reason": "claude", "since": AT}),
                json!({"reason": "tide", "since": AT}),
                none.clone(),
            ),
            (
                "delay",
                json!({"reason": "linux", "since": AT, "worker": lead}),
                json!({"reason": "linux", "since": AT, "worker": boat}),
                json!({"reason": "linux", "since": AT}),
            ),
            (
                "landing",
                lands("state", json!("open")),
                lands("state", json!("moored")),
                none,
            ),
            (
                "landing",
                lands("by", json!("lead")),
                lands("by", json!("harbour")),
                landing.clone(),
            ),
            (
                "landing",
                lands("problem", json!("conflict")),
                lands("problem", json!("flooded")),
                landing.clone(),
            ),
            (
                "landing",
                set_aside("conflict"),
                set_aside("flooded"),
                landing.clone(),
            ),
            (
                "leadChanges",
                json!([took_over(&lead)]),
                json!([took_over(&boat), took_over(&lead)]),
                json!([took_over(&lead)]),
            ),
            (
                "asks",
                json!([ask("question"), ask("report")]),
                json!([ask("question"), ask("tide"), ask("report")]),
                json!([ask("question"), ask("report")]),
            ),
            (
                "asks",
                json!([urgent("high")]),
                json!([urgent("tidal")]),
                json!([ask("question")]),
            ),
            (
                "rules",
                json!([rule("exact"), rule("tool")]),
                json!([rule("exact"), rule("tide"), rule("tool")]),
                json!([rule("exact"), rule("tool")]),
            ),
        ];
        let waiting = json!({
            "id": "o1a2b3", "project": "g1a2b3", "title": "Do it", "folder": "/Users/me/app",
            "state": "waiting", "createdAt": AT, "updatedAt": AT,
            "counts": {"needsYou": 0, "working": 0, "waiting": 0, "forLead": 0, "closed": 0},
        });
        read_with_each::<CrewGoal>(&waiting, &rows);
    }

    #[test]
    fn what_waits_for_the_person_reads_without_what_a_later_version_added() {
        let item = |kind: &str, field: Option<(&str, Value)>| {
            let mut item = json!({"key": kind, "kind": kind, "at": AT});
            if let Some((field, value)) = field {
                item[field] = value;
            }
            item
        };
        let rule = json!({
            "id": "r1", "goal": "o1a2b3", "kind": "tide", "value": "ls", "state": "proposed",
            "proposedAt": AT,
        });
        let script = json!({"path": "check.sh", "sha256": "ab12", "bytes": 120, "change": "wet"});
        let boat = json!({"worker": {"boat": "b1"}, "name": "Work"});
        // As a later version may write one, and what is left of it.
        let rows = [
            (item("tide", None), None),
            (item("rule", Some(("rule", rule))), None),
            (
                item("ask", Some(("urgency", json!("tidal")))),
                Some(item("ask", None)),
            ),
            (
                item("approval", Some(("script", script))),
                Some(item("approval", None)),
            ),
            (
                item("sign_in", Some(("worker", boat))),
                Some(item("sign_in", None)),
            ),
        ];
        let known = item("question", Some(("text", json!("Which?"))));
        for (later, left) in rows {
            let written = json!([known, later, known]);
            let read: Vec<Value> = [Some(known.clone()), left, Some(known.clone())]
                .into_iter()
                .flatten()
                .collect();
            let inbox = json!({"project": "g1a2b3", "items": written});
            assert_eq!(read_and_written::<CrewInbox>(&inbox)["items"], json!(read));
            let day = json!({
                "project": "g1a2b3", "day": "today", "from": AT, "to": AT, "merged": [],
                "returned": [], "working": [], "waiting": [], "boss": written, "quota": [],
            });
            assert_eq!(read_and_written::<CrewDigest>(&day)["boss"], json!(read));
        }
    }

    #[test]
    fn a_day_reads_without_a_later_versions_way_to_close() {
        let closed = |how: Option<&str>| {
            let mut entry = json!({
                "task": "t00001", "goal": "o1a2b3", "title": "Do it", "memberName": "Front",
                "at": AT,
            });
            if let Some(how) = how {
                entry["how"] = json!(how);
            }
            entry
        };
        let day = json!({
            "project": "g1a2b3", "day": "today", "from": AT, "to": AT,
            "merged": [closed(Some("merged")), closed(Some("sunk"))], "returned": [],
            "working": [], "waiting": [], "boss": [], "quota": [],
        });
        assert_eq!(
            read_and_written::<CrewDigest>(&day)["merged"],
            json!([closed(Some("merged")), closed(None)])
        );
    }
}
