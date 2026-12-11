//! What moves a task from one state to another, and what never does.

use cm_proto::{CrewClosed, CrewOutcome, CrewQuestion, CrewStop, CrewTaskState as State};
use jiff::Timestamp;

use super::Task;

#[derive(Debug, Clone)]
pub(in crate::crew) enum Event {
    /// The scheduler starts it, or lets it go on.
    Start,
    Ask(Box<CrewQuestion>),
    Report(CrewOutcome),
    Stop(CrewStop),
    /// It waits for its next start: a message for it, a limit, a pause, another member.
    Wait,
    /// The person spoke to it in its own conversation, which still runs.
    Speak,
    Close(CrewClosed),
}

/// Why an event cannot happen in the task's state, with what to do instead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::crew) struct Refused(pub(in crate::crew) &'static str);

impl Task {
    pub(in crate::crew) fn apply(&mut self, event: Event, now: Timestamp) -> Result<(), Refused> {
        if self.is_read_only {
            return Err(Refused(
                "the task is a record from before 協作 was rewritten and can only be read",
            ));
        }
        let next = next_state(self.state, &event)?;
        self.leave();
        match event {
            Event::Start => {
                self.started_at.get_or_insert(now);
                self.live.wait = None;
            }
            Event::Ask(question) => self.question = Some(*question),
            Event::Report(outcome) => {
                self.outcome = Some(outcome);
                self.settled_at = Some(now);
            }
            Event::Stop(stop) => {
                self.stop = Some(stop);
                self.settled_at = Some(now);
            }
            Event::Wait | Event::Speak => {
                self.outcome = None;
                self.settled_at = None;
                self.standing = None;
            }
            Event::Close(closed) => {
                self.closed = Some(closed);
                self.settled_at.get_or_insert(now);
                // What was approved for the rest of it ends with it.
                self.live.allowed.clear();
            }
        }
        if next != State::Working {
            self.live.activity = None;
            self.live.retry_at = None;
        }
        if next != State::Waiting {
            self.live.wait = None;
            self.live.hold = None;
        }
        if matches!(next, State::Waiting | State::Working) {
            self.take_up_later();
        }
        if next != self.state {
            self.state = next;
            self.since = now;
        }
        Ok(())
    }

    /// What only belongs to the state it leaves; a command it asked about is remembered until
    /// an answer to it is taken.
    fn leave(&mut self) {
        if let Some(question) = self.question.take() {
            self.remember_asked(&question);
        }
        self.stop = None;
        self.closed = None;
    }
}

const NOT_RUNNING: Refused = Refused("the task does not work now");

fn next_state(state: State, event: &Event) -> Result<State, Refused> {
    match (event, state) {
        (Event::Start, State::Waiting) => Ok(State::Working),
        (Event::Start, _) => Err(Refused("the task does not wait to start")),
        (Event::Ask(_), State::Working | State::Asking | State::Done) => Ok(State::Asking),
        (Event::Report(_), State::Working | State::Asking | State::Done) => Ok(State::Done),
        (Event::Ask(_) | Event::Report(_), _) => Err(NOT_RUNNING),
        (Event::Stop(_), State::Waiting | State::Working | State::Asking) => Ok(State::Stopped),
        (Event::Stop(_), State::Stopped) => Err(Refused("the task is stopped already")),
        (Event::Stop(_), State::Done) => Err(Refused(
            "the task is done: merge it, close it, or send it more",
        )),
        (Event::Stop(_), State::Closed) => Err(Refused("the task is closed")),
        (Event::Wait, _) => Ok(State::Waiting),
        (Event::Speak, State::Working | State::Asking | State::Done) => Ok(State::Working),
        (Event::Speak, _) => Err(NOT_RUNNING),
        (Event::Close(_), State::Closed) => Err(Refused("the task is closed already")),
        (Event::Close(_), _) => Ok(State::Closed),
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::{CrewClosedHow, CrewQuestionTo, CrewStopReason, TeamActor};
    use pretty_assertions::assert_eq;

    use super::super::record::tests::task;
    use super::*;

    const STATES: [State; 6] = [
        State::Waiting,
        State::Working,
        State::Asking,
        State::Stopped,
        State::Done,
        State::Closed,
    ];

    fn events() -> [(&'static str, Event); 7] {
        let at = Timestamp::UNIX_EPOCH;
        [
            ("start", Event::Start),
            (
                "ask",
                Event::Ask(Box::new(CrewQuestion {
                    id: "q1".into(),
                    text: "?".into(),
                    options: Vec::new(),
                    to: CrewQuestionTo::Lead,
                    at,
                    command: None,
                    kind: None,
                    summary: None,
                    passed_on: None,
                    reminded: None,
                    script: None,
                })),
            ),
            ("report", Event::Report(CrewOutcome::Succeeded)),
            (
                "stop",
                Event::Stop(CrewStop {
                    reason: CrewStopReason::ByYou,
                    detail: None,
                    cause: None,
                }),
            ),
            ("wait", Event::Wait),
            ("speak", Event::Speak),
            (
                "close",
                Event::Close(CrewClosed {
                    how: CrewClosedHow::Kept,
                    commit: None,
                    by: TeamActor::Lead,
                    at,
                    keeps_worktree: false,
                    landed_at: None,
                }),
            ),
        ]
    }

    /// Every event in every state: the state after it, or `None` when it cannot happen.
    #[test]
    fn every_event_in_every_state() {
        use State::{Asking, Closed, Done, Stopped, Waiting, Working};
        let table: [(&str, [Option<State>; 6]); 7] = [
            ("start", [Some(Working), None, None, None, None, None]),
            (
                "ask",
                [None, Some(Asking), Some(Asking), None, Some(Asking), None],
            ),
            (
                "report",
                [None, Some(Done), Some(Done), None, Some(Done), None],
            ),
            (
                "stop",
                [
                    Some(Stopped),
                    Some(Stopped),
                    Some(Stopped),
                    None,
                    None,
                    None,
                ],
            ),
            ("wait", [Some(Waiting); 6]),
            (
                "speak",
                [
                    None,
                    Some(Working),
                    Some(Working),
                    None,
                    Some(Working),
                    None,
                ],
            ),
            (
                "close",
                [
                    Some(Closed),
                    Some(Closed),
                    Some(Closed),
                    Some(Closed),
                    Some(Closed),
                    None,
                ],
            ),
        ];
        for ((name, event), (row, expected)) in events().into_iter().zip(table) {
            assert_eq!(name, row);
            for (state, expected) in STATES.into_iter().zip(expected) {
                let mut task = task("taaaaa");
                task.state = state;
                let applied = task.apply(event.clone(), Timestamp::now());
                let got = applied.is_ok().then_some(task.state);
                assert_eq!(got, expected, "{name} in {state:?}");
                if applied.is_err() {
                    assert_eq!(task.state, state, "a refused event changes nothing");
                }
            }
        }
    }

    #[test]
    fn a_state_keeps_only_what_belongs_to_it() {
        let now = Timestamp::now();
        let mut task = task("taaaaa");
        task.apply(Event::Start, now).unwrap();
        for (_, event) in events().into_iter().filter(|(name, _)| *name == "ask") {
            task.apply(event, now).unwrap();
        }
        assert!(task.question.is_some());
        let stop = CrewStop {
            reason: CrewStopReason::ByLead,
            detail: Some("why".into()),
            cause: None,
        };
        task.apply(Event::Stop(stop), now).unwrap();
        assert!(task.question.is_none() && task.stop.is_some());
        task.apply(Event::Wait, now).unwrap();
        assert!(task.stop.is_none() && task.settled_at.is_none());
        task.apply(Event::Start, now).unwrap();
        task.apply(Event::Report(CrewOutcome::Failed), now).unwrap();
        assert_eq!(task.outcome, Some(CrewOutcome::Failed));
        for (_, event) in events().into_iter().filter(|(name, _)| *name == "close") {
            task.apply(event, now).unwrap();
        }
        assert_eq!(task.outcome, Some(CrewOutcome::Failed), "kept once closed");
        task.apply(Event::Wait, now).unwrap();
        assert!(task.closed.is_none() && task.outcome.is_none());
    }

    #[test]
    fn what_is_kept_for_later_waits_until_it_goes_on_and_a_command_asked_again_is_known() {
        use cm_proto::{CrewQuestionKind, CrewSpeaker};

        use super::super::{Stage, Unread};

        let now = Timestamp::now();
        let ask = |id: &str| {
            Event::Ask(Box::new(CrewQuestion {
                id: id.into(),
                text: "?".into(),
                options: Vec::new(),
                to: CrewQuestionTo::Lead,
                at: now,
                command: Some("make".into()),
                kind: Some(CrewQuestionKind::Command),
                summary: None,
                passed_on: None,
                reminded: None,
                script: None,
            }))
        };
        let mut task = task("taaaaa");
        task.apply(Event::Start, now).unwrap();
        task.apply(ask("q1"), now).unwrap();
        task.apply(ask("q2"), now).unwrap();
        let again = task.asked_again("q1").map(|question| question.id.clone());
        assert_eq!(again.as_deref(), Some("q2"));
        assert!(task.asked_again("q2").is_none());
        task.live.unread.push(Unread {
            id: "s1".into(),
            from: CrewSpeaker::Lead,
            text: "later".into(),
            has_images: false,
            stage: Stage::Later,
        });
        assert!(!task.has_unread(), "it may be merged");
        assert!(task.blocks_settling(), "a report waits for the answer");
        let stop = CrewStop {
            reason: CrewStopReason::ByLead,
            detail: None,
            cause: None,
        };
        task.apply(Event::Stop(stop), now).unwrap();
        assert_eq!(task.live.unread[0].stage, Stage::Later);
        assert!(!task.blocks_settling());
        task.forget_asked("make");
        assert!(task.live.asked.is_empty());
        task.apply(Event::Wait, now).unwrap();
        assert_eq!(
            task.live.unread[0].stage,
            Stage::Held,
            "read once it goes on"
        );
        assert!(task.has_unread());
    }

    #[test]
    fn a_command_approved_for_the_task_is_that_very_one_only_until_it_closes() {
        use cm_proto::{CrewClosed, CrewSpeaker};

        let now = Timestamp::now();
        let mut task = task("taaaaa");
        task.allow(" cargo test\n", CrewSpeaker::Lead);
        task.allow(r#"rm -rf "a b""#, CrewSpeaker::You);
        assert_eq!(task.allowed_by("cargo test"), Some(CrewSpeaker::Lead));
        assert_eq!(task.allowed_by("\tcargo test "), Some(CrewSpeaker::Lead));
        // A blank inside may be part of what it names: another path is another command.
        for other in [
            "cargo  test",
            "cargo\ttest",
            "cargo test\nrm -rf /",
            r#"rm -rf "a  b""#,
            "rm -rf \"a\tb\"",
        ] {
            assert_eq!(task.allowed_by(other), None, "{other:?}");
        }
        assert_eq!(task.allowed_by(r#"rm -rf "a b""#), Some(CrewSpeaker::You));
        task.allow("cargo test", CrewSpeaker::You);
        assert_eq!(task.allowed_by("cargo test"), Some(CrewSpeaker::You));
        for number in 0..40 {
            task.allow(&format!("echo {number}"), CrewSpeaker::Lead);
        }
        assert_eq!(task.live.allowed.len(), 32, "the oldest go");
        assert!(task.allowed_by("echo 39").is_some());
        let closed = CrewClosed {
            how: CrewClosedHow::Kept,
            by: TeamActor::Lead,
            at: now,
            commit: None,
            keeps_worktree: false,
            landed_at: None,
        };
        task.apply(Event::Close(closed), now).unwrap();
        assert!(
            task.allowed_by("echo 39").is_none(),
            "it ends with the task"
        );
    }

    #[test]
    fn a_record_from_before_changes_nothing() {
        for (name, event) in events() {
            let mut task = task("taaaa");
            task.is_read_only = true;
            assert!(task.apply(event, Timestamp::now()).is_err(), "{name}");
        }
    }
}
