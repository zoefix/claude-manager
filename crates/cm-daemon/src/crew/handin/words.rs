//! What happens next with a done task, and whose move it is, as the facts have it.

use cm_proto::{CrewHandInState, CrewNext, CrewWorkspace};

use super::is_pending;
use crate::crew::board::Task;

/// Whose move it is while a task is handed in; `None` when it is not.
pub(in crate::crew) fn waits_on(task: &Task) -> Option<CrewNext> {
    let hand_in = task.hand_in.as_ref().filter(|_| is_pending(task))?;
    Some(match hand_in.state {
        // The queue merged it and it cannot be taken in here: someone must look.
        CrewHandInState::Merged if hand_in.reason.is_some() => CrewNext::You,
        CrewHandInState::Merged | CrewHandInState::Sending => CrewNext::Itself,
        // No command reads the queue.
        _ if hand_in.by_hand => CrewNext::You,
        _ => CrewNext::Itself,
    })
}

/// `has_hand_in`: its project hands work in instead of merging.
pub(in crate::crew) fn next_step(task: &Task, has_hand_in: bool) -> String {
    let rejected = task
        .hand_in
        .as_ref()
        .is_some_and(|hand_in| hand_in.state == CrewHandInState::Rejected);
    let by_hand = task.hand_in.as_ref().is_some_and(|hand_in| hand_in.by_hand);
    let next = if is_pending(task) && by_hand {
        "it is handed in to the project's queue, which nothing here reads: once you know how it went, say so with update (hand_in merged or rejected), or leave that to the person."
    } else if is_pending(task) {
        "wait; it is handed in to the project's queue, and you hear when it merges or rejects it."
    } else if task.workspace == CrewWorkspace::Goal {
        "close it as accepted, or send it more; it worked on the goal's branch, so there is nothing to merge."
    } else if task.branch.is_none() {
        "close it, or send it more; it has no branch of its own to merge."
    } else if task.changes.is_some_and(|changes| changes.files == 0) {
        "it changed no files: close it, or send it more."
    } else if has_hand_in && rejected {
        "merge it to hand it in again once it is fixed, send it more, or close it. (The queue rejected it before.)"
    } else if has_hand_in {
        "merge it (that hands it in to the project's queue), send it more, or close it."
    } else {
        "merge it, send it more, or close it."
    };
    format!("Next: {next}")
}

#[cfg(test)]
mod tests {
    use cm_proto::{CrewChanges, CrewHandIn, CrewTaskState};
    use jiff::Timestamp;
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::crew::board::record::tests::task;

    fn hand_in(state: CrewHandInState) -> CrewHandIn {
        CrewHandIn {
            state,
            id: None,
            position: None,
            reason: None,
            commit: None,
            merged_commit: None,
            by_hand: false,
            is_released: false,
            at: Timestamp::now(),
            checked_at: None,
            returned: 0,
        }
    }

    #[test]
    fn the_next_step_follows_the_facts() {
        let mut done = task("t00001");
        done.workspace = CrewWorkspace::Own;
        done.branch = Some("cm/a-t00001".into());
        done.changes = Some(CrewChanges {
            files: 2,
            insertions: 3,
            deletions: 0,
        });
        assert_eq!(
            next_step(&done, false),
            "Next: merge it, send it more, or close it."
        );
        assert!(next_step(&done, true).contains("hands it in"));
        done.hand_in = Some(hand_in(CrewHandInState::Rejected));
        assert!(next_step(&done, true).ends_with("(The queue rejected it before.)"));
        done.hand_in = Some(hand_in(CrewHandInState::Verifying));
        assert!(next_step(&done, true).starts_with("Next: wait;"));
        if let Some(found) = &mut done.hand_in {
            found.by_hand = true;
        }
        assert!(next_step(&done, true).contains("hand_in merged or rejected"));
        done.hand_in = None;
        done.changes = Some(CrewChanges {
            files: 0,
            insertions: 0,
            deletions: 0,
        });
        assert!(next_step(&done, true).contains("changed no files"));
        done.branch = None;
        assert!(next_step(&done, true).contains("no branch of its own"));
        done.workspace = CrewWorkspace::Goal;
        assert!(next_step(&done, false).contains("nothing to merge"));
    }

    #[test]
    fn a_handed_in_task_waits_on_the_queue_or_on_whoever_must_look() {
        let mut found = task("t00001");
        found.state = CrewTaskState::Done;
        assert_eq!(waits_on(&found), None);
        let mut waiting = hand_in(CrewHandInState::Queued);
        found.hand_in = Some(waiting.clone());
        assert_eq!(waits_on(&found), Some(CrewNext::Itself));
        waiting.by_hand = true;
        found.hand_in = Some(waiting.clone());
        assert_eq!(waits_on(&found), Some(CrewNext::You));
        waiting.state = CrewHandInState::Rejected;
        found.hand_in = Some(waiting);
        assert_eq!(waits_on(&found), None);
    }
}
