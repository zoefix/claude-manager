//! The lead's `watch` and members' `wait`.

use std::sync::Arc;

use cm_proto::{ApiError, CrewEventKind, CrewSpeaker, CrewWatch, CrewWatchState};
use cm_store::CrewWatchRecord;
use jiff::Timestamp;
use serde_json::{Value, json};

use super::condition::{self, Kept, words};
use super::prepare::Asker;
use super::{CANCELLED_BY_LEAD, WaitArgs, WatchArgs, ended_already};
use crate::crew::Crew;
use crate::crew::board::Hold;
use crate::crew::board::record::{json as to_json, word};
use crate::crew::directory::validate::invalid;
use crate::team::live::token;

/// Ended watches `watch list` shows besides the pending ones.
const LISTED_ENDED: u32 = 10;

impl Crew {
    /// The lead's `watch`: registers, lists or cancels a condition of the goal's.
    pub(in crate::crew) async fn watch_tool(
        self: &Arc<Self>,
        goal: &str,
        args: WatchArgs,
    ) -> Result<Value, ApiError> {
        let op = args.op.as_deref().filter(|op| !op.is_empty());
        match op.unwrap_or("add") {
            "add" => self.add_watch(goal, &args).await,
            "list" => self.list_watches(goal).await,
            "cancel" => self.cancel_in(goal, args.id.as_deref()).await,
            _ => Err(invalid("op", "unknown", "op is add, list or cancel")),
        }
    }

    /// A member's `wait`: registers the condition; the task then waits and its run ends.
    pub(in crate::crew) async fn member_wait(
        self: &Arc<Self>,
        task: &str,
        args: WaitArgs,
    ) -> Result<Value, ApiError> {
        if let Some(answer) = args.answer.clone() {
            return self.wait_for_answer(task, &answer, &args).await;
        }
        let now = Timestamp::now();
        let wanted = condition::wanted(&args.fields(), now)?;
        let deadline = condition::deadline(&wanted, args.hours, now)?;
        let note = condition::note(args.note.as_deref());
        // One at a time: waiting ends its turn, and no other task's waits take its room.
        let asker = self.member_asker(task)?;
        let id = token("w");
        let prepared = self.prepare(&id, &asker, wanted).await?;
        if let Some(seen) = prepared.already {
            return Ok(json!({"met": true, "seen": seen, "next": "It holds already: go on."}));
        }
        let what = words(&prepared.kept.condition);
        let warning = self.jobs_lost_with(task).await;
        let hold = Hold {
            watch: id.clone(),
            condition: prepared.kept.condition.clone(),
            deadline,
        };
        self.hold_for(task, hold).await?;
        let record = record(&id, &asker, &prepared.kept, note.clone(), deadline, now);
        if let Err(error) = self.add_watch_record(record).await {
            self.undo_hold(task, &id).await;
            return Err(error);
        }
        let history = match &note {
            Some(note) => format!("{what}: {note}"),
            None => what.clone(),
        };
        self.note(
            task,
            CrewEventKind::Waits,
            Some(CrewSpeaker::Member),
            Some(history),
        )
        .await;
        // Its seat is free.
        self.kick();
        let mut answer = json!({
            "waiting_for": what,
            "until": deadline,
            "next": "End your turn now. You go on when it happens or the time runs out; a \
                message to you ends the wait early.",
        });
        if let Some(warning) = warning {
            answer["warning"] = Value::String(warning);
        }
        Ok(answer)
    }

    async fn add_watch(&self, goal: &str, args: &WatchArgs) -> Result<Value, ApiError> {
        let now = Timestamp::now();
        let wanted = condition::wanted(&args.fields(), now)?;
        let deadline = condition::deadline(&wanted, args.hours, now)?;
        let asker = self.lead_asker(goal)?;
        self.check_room(goal).await?;
        let id = token("w");
        let prepared = self.prepare(&id, &asker, wanted).await?;
        if let Some(seen) = prepared.already {
            return Ok(json!({"met": true, "seen": seen, "next": "It holds already: act on it."}));
        }
        let note = condition::note(args.label.as_deref());
        let record = record(&id, &asker, &prepared.kept, note, deadline, now);
        self.add_watch_record(record).await?;
        Ok(json!({
            "id": id,
            "waiting_for": words(&prepared.kept.condition),
            "until": deadline,
            "next": "You are told when it happens or the time runs out; end your turn if there \
                is nothing else to do.",
        }))
    }

    /// The goal's watches, its members' waits too, the pending ones first.
    async fn list_watches(&self, goal: &str) -> Result<Value, ApiError> {
        let project = self.lead_asker(goal)?.project;
        let records = self
            .store
            .call(move |store| store.crew_project_watches(&project, LISTED_ENDED))
            .await?;
        let mut watches: Vec<CrewWatch> = records
            .into_iter()
            .filter(|record| record.goal == goal)
            .filter_map(condition::view)
            .collect();
        watches.sort_by_key(|watch| watch.state != CrewWatchState::Pending);
        let rows: Vec<Value> = watches.into_iter().map(row).collect();
        Ok(json!({"watches": rows}))
    }

    /// Cancels one of the goal's: the lead's own, or a member's wait, whose member goes on.
    async fn cancel_in(&self, goal: &str, id: Option<&str>) -> Result<Value, ApiError> {
        let Some(id) = id.filter(|id| !id.is_empty()) else {
            return Err(invalid("id", "empty", "cancel needs the watch's id"));
        };
        let record = self
            .watch_record(id)
            .await
            .ok()
            .filter(|record| record.goal == goal)
            .ok_or_else(|| {
                invalid(
                    "id",
                    "unknown",
                    "the goal has no such watch: op list lists them",
                )
            })?;
        let why = match record.task {
            Some(_) => CANCELLED_BY_LEAD,
            None => "you cancelled it",
        };
        let ended = self
            .end_watch(&record.id, CrewWatchState::Cancelled, Some(why))
            .await
            .ok_or_else(ended_already)?;
        if ended.task.is_some() {
            self.tell_cancelled(&ended, why).await;
        }
        Ok(json!({"cancelled": record.id}))
    }
}

pub(super) fn record(
    id: &str,
    asker: &Asker,
    kept: &Kept,
    note: Option<String>,
    deadline: Timestamp,
    now: Timestamp,
) -> CrewWatchRecord {
    CrewWatchRecord {
        id: id.to_owned(),
        project: asker.project.clone(),
        goal: asker.goal.clone(),
        task: asker.task.clone(),
        condition: to_json(kept),
        note,
        deadline,
        state: word(&CrewWatchState::Pending),
        detail: None,
        created_at: now,
        ended_at: None,
    }
}

/// A watch as `watch list` shows it.
fn row(watch: CrewWatch) -> Value {
    let mut row = json!({
        "id": watch.id,
        "task": watch.task,
        "waiting_for": words(&watch.condition),
        "state": watch.state,
        "until": watch.deadline,
        "note": watch.note,
        "seen": watch.detail,
    });
    if let Some(fields) = row.as_object_mut() {
        fields.retain(|_, value| !value.is_null());
    }
    row
}
