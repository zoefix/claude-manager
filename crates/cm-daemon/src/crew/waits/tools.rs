//! The lead's `watch` and members' `wait`.

use std::collections::HashSet;
use std::sync::Arc;

use cm_proto::{ApiError, CrewEventKind, CrewSpeaker, CrewWatch, CrewWatchState};
use cm_store::CrewWatchRecord;
use jiff::Timestamp;
use serde_json::{Value, json};

use super::condition::{self, Kept, words};
use super::prepare::Asker;
use super::repeat;
use super::{CANCELLED_BY_LEAD, WaitArgs, WatchArgs, ended_already};
use crate::crew::Crew;
use crate::crew::board::Hold;
use crate::crew::board::record::{json as to_json, word};
use crate::crew::directory::validate::invalid;
use crate::team::live::token;
use crate::team::stream::clean;

/// Ended watches `watch list` shows besides the pending ones.
const LISTED_ENDED: u32 = 10;
/// Watches one `cancel` ends at most.
const MAX_CANCELLED: usize = 32;
/// Characters of what a watch sends that `watch list` shows.
const LISTED_TEXT_CHARS: usize = 80;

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
            "cancel" => self.cancel_watches(goal, &args).await,
            _ => Err(invalid("op", "unknown", "op is add, list or cancel")),
        }
    }

    /// A member's `wait`: registers the condition; the task then waits and its run ends.
    pub(in crate::crew) async fn member_wait(
        self: &Arc<Self>,
        task: &str,
        args: WaitArgs,
    ) -> Result<Value, ApiError> {
        let now = Timestamp::now();
        let wanted = condition::wanted(&args.fields(), now)?;
        let deadline = condition::deadline(&wanted, args.hours, now)?;
        let note = condition::note(args.note.as_deref());
        // One at a time: waiting ends its turn, and no other task's waits take its room.
        let asker = self.member_asker(task)?;
        let id = token("w");
        let prepared = self.prepare(&id, &asker, wanted, None, None).await?;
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
        let repeat = repeat::asked(&wanted, args.repeat, args.every_minutes)?;
        let then_send = match &args.then_send {
            Some(send) => Some(self.then_send(goal, send).await?),
            None => None,
        };
        let asker = self.lead_asker(goal)?;
        let id = token("w");
        let prepared = self.prepare(&id, &asker, wanted, repeat, then_send).await?;
        let note = condition::note(args.label.as_deref());
        // The same asked again takes no more room: the one there stays as it is.
        if let Some((record, same)) = self.same_watch(goal, &prepared.kept).await? {
            return Ok(watched_already(
                record,
                &same,
                &prepared.kept,
                note.as_deref(),
            ));
        }
        if let Some(seen) = prepared.already {
            let next = if prepared.kept.then_send.is_some() {
                "It holds already, so nothing was kept and nothing sent: act on it, and send the \
                 message yourself if it still makes sense."
            } else {
                "It holds already: act on it."
            };
            return Ok(json!({"met": true, "seen": seen, "next": next}));
        }
        self.check_room(&asker).await?;
        let record = record(&id, &asker, &prepared.kept, note, deadline, now);
        self.add_watch_record(record).await?;
        let next = match &prepared.kept.repeat {
            Some(repeat) => format!(
                "You are told each time it happens, {} minutes apart at least, until the time \
                 runs out or you cancel it; end your turn if there is nothing else to do.",
                repeat.every_minutes
            ),
            None => "You are told when it happens or the time runs out; end your turn if there \
                is nothing else to do."
                .to_owned(),
        };
        Ok(json!({
            "id": id,
            "waiting_for": words(&prepared.kept.condition),
            "until": deadline,
            "next": next,
        }))
    }

    /// The goal's pending watch of its lead's that waits for the very same, and how it is kept.
    async fn same_watch(
        &self,
        goal: &str,
        kept: &Kept,
    ) -> Result<Option<(CrewWatchRecord, Kept)>, ApiError> {
        let pending = self
            .store
            .call(|store| store.pending_crew_watches())
            .await?;
        Ok(pending
            .into_iter()
            .filter(|record| record.goal == goal && record.task.is_none())
            .find_map(|record| {
                let same = Kept::read(&record.condition)?;
                (same.condition == kept.condition).then_some((record, same))
            }))
    }

    /// The goal's watches, its members' waits too, the pending ones first.
    async fn list_watches(&self, goal: &str) -> Result<Value, ApiError> {
        let project = self.lead_asker(goal)?.project;
        let records = self
            .store
            .call(move |store| store.crew_project_watches(&project, LISTED_ENDED))
            .await?;
        let mut watches: Vec<(CrewWatch, Option<Kept>)> = records
            .into_iter()
            .filter(|record| record.goal == goal)
            .filter_map(|record| {
                let kept = Kept::read(&record.condition);
                Some((condition::view(record)?, kept))
            })
            .collect();
        watches.sort_by_key(|(watch, _)| watch.state != CrewWatchState::Pending);
        let rows: Vec<Value> = watches
            .into_iter()
            .map(|(watch, kept)| row(watch, kept))
            .collect();
        Ok(json!({"watches": rows}))
    }

    /// `cancel`: one of the goal's by `id`, or several by `ids`, each on its own.
    async fn cancel_watches(&self, goal: &str, args: &WatchArgs) -> Result<Value, ApiError> {
        if args.ids.is_empty() {
            let id = self.cancel_in(goal, args.id.as_deref()).await?;
            return Ok(json!({"cancelled": id}));
        }
        let mut named = HashSet::new();
        let ids: Vec<&str> = args
            .id
            .iter()
            .chain(&args.ids)
            .map(String::as_str)
            .filter(|id| named.insert(*id))
            .collect();
        if ids.len() > MAX_CANCELLED {
            return Err(invalid(
                "ids",
                "too_many",
                format!("cancel takes at most {MAX_CANCELLED} ids at once"),
            )
            .with_param("limit", MAX_CANCELLED));
        }
        let (mut cancelled, mut failed) = (Vec::new(), Vec::new());
        for id in ids {
            match self.cancel_in(goal, Some(id)).await {
                Ok(id) => cancelled.push(id),
                Err(error) => failed.push(json!({"id": clean(id, 20), "error": error.message})),
            }
        }
        let mut answer = json!({"cancelled": cancelled});
        if !failed.is_empty() {
            answer["failed"] = Value::Array(failed);
        }
        Ok(answer)
    }

    /// Cancels one of the goal's: the lead's own, or a member's wait, whose member goes on.
    async fn cancel_in(&self, goal: &str, id: Option<&str>) -> Result<String, ApiError> {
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
        Ok(record.id)
    }
}

/// What `add` answers when the goal watches the same already: that one, as it was.
fn watched_already(
    record: CrewWatchRecord,
    same: &Kept,
    asked: &Kept,
    note: Option<&str>,
) -> Value {
    let every = |kept: &Kept| kept.repeat.as_ref().map(|repeat| repeat.every_minutes);
    let is_other = every(same) != every(asked)
        || same.then_send != asked.then_send
        || record.note.as_deref() != note;
    let next = if is_other {
        "You watch this already, so nothing was added, and that watch was not changed: it keeps \
         its own repeat, then_send, label and hours. To change them, cancel it and add it again."
    } else {
        "You watch this already: nothing was added or changed."
    };
    json!({
        "id": record.id,
        "already": true,
        "waiting_for": words(&same.condition),
        "until": record.deadline,
        "next": next,
    })
}

fn record(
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

/// A watch as `watch list` shows it: of one that goes on, how often it held and when last.
fn row(watch: CrewWatch, kept: Option<Kept>) -> Value {
    let (repeat, then_send) = kept.map_or((None, None), |kept| (kept.repeat, kept.then_send));
    let mut row = json!({
        "id": watch.id,
        "task": watch.task,
        "waiting_for": words(&watch.condition),
        "state": watch.state,
        "until": watch.deadline,
        "note": watch.note,
        "seen": watch.detail,
    });
    if let Some(repeat) = repeat {
        let mut repeats = json!({"every_minutes": repeat.every_minutes, "times": repeat.times});
        if let Some(last) = repeat.last {
            repeats["last"] = json!(last);
        }
        row["repeats"] = repeats;
    }
    if let Some(send) = then_send {
        row["then_send"] = json!({
            "task": send.task,
            "text": clean(&send.text, LISTED_TEXT_CHARS),
        });
    }
    if let Some(fields) = row.as_object_mut() {
        fields.retain(|_, value| !value.is_null());
    }
    row
}
