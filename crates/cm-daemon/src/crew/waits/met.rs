//! A watch that held, or whose time ran out: what is kept of it, what it sends, who hears.

use std::sync::Arc;

use cm_proto::{CrewWatch, CrewWatchState, Event};
use cm_store::CrewWatchRecord;
use jiff::Timestamp;

use super::check::{After, Found};
use super::condition::{self, Kept, words};
use crate::crew::Crew;
use crate::crew::board::record::json;
use crate::crew::news::{News, Sent};

impl Crew {
    /// The condition holds. One that goes on is kept with what it saw, compared with that from
    /// now on; the rest ends. What it was to send is sent, and whoever waits hears.
    pub(super) async fn watch_held(
        self: &Arc<Self>,
        record: CrewWatchRecord,
        mut kept: Kept,
        found: Found,
        now: Timestamp,
    ) {
        // Begun before the person stops the goal, or not at all: a stop ends it first.
        let call = kept
            .then_send
            .as_ref()
            .map(|_| self.stops.call(&record.goal));
        let begun = match &call {
            Some(call) => Some(call.begin().await),
            None => None,
        };
        let times = kept.repeat.as_mut().map(|repeat| {
            repeat.times = repeat.times.saturating_add(1);
            repeat.last = Some(now);
            if let After::Log(read) = found.after {
                repeat.read_to = Some(read);
            }
            repeat.times
        });
        let watch = if times.is_some() {
            match found.after {
                After::File(mark) => kept.mark = mark,
                After::OneOf(index, mark) => {
                    if let Some(slot) = kept.marks.get_mut(index) {
                        *slot = mark;
                    }
                }
                After::Same | After::Log(_) => {}
            }
            self.keep_watch(&record.id, &kept, &found.seen).await
        } else {
            self.end_watch(&record.id, CrewWatchState::Met, Some(&found.seen))
                .await
        };
        let Some(watch) = watch else { return };
        if let Some(task) = &watch.task {
            self.wake(task, &watch, true).await;
            return;
        }
        let sent = match (&kept.then_send, begun) {
            (Some(send), Some(Ok(_begun))) => Some(self.send_on(&watch.goal, send).await),
            (Some(send), Some(Err(stopped))) => Some(Sent::Not {
                task: send.task.clone(),
                why: stopped.message,
            }),
            _ => None,
        };
        self.tell_lead(&watch, true, times, sent).await;
    }

    /// Its time ran out: a member goes on; the lead hears, of one that went on how often it held.
    pub(super) async fn ran_out(&self, record: CrewWatchRecord, kept: Kept) {
        let times = kept
            .repeat
            .as_ref()
            .map(|repeat| repeat.times)
            .filter(|times| *times > 0);
        // What one that went on saw last stays with it.
        let seen = times.and(record.detail.as_deref());
        let Some(ended) = self
            .end_watch(&record.id, CrewWatchState::Expired, seen)
            .await
        else {
            return;
        };
        match &ended.task {
            Some(task) => self.wake(task, &ended, false).await,
            None => self.tell_lead(&ended, false, times, None).await,
        }
    }

    async fn tell_lead(
        &self,
        watch: &CrewWatch,
        met: bool,
        times: Option<u32>,
        sent: Option<Sent>,
    ) {
        let news = News::Watch {
            watch: watch.id.clone(),
            what: words(&watch.condition),
            met,
            is_cancelled: false,
            detail: watch.detail.clone(),
            note: watch.note.clone(),
            times,
            sent,
        };
        self.tell(&watch.goal, news, true).await;
    }

    /// Keeps what a watch that goes on saw; `None` when it is not pending any more.
    async fn keep_watch(&self, id: &str, kept: &Kept, seen: &str) -> Option<CrewWatch> {
        let (id, condition, seen) = (id.to_owned(), json(kept), seen.to_owned());
        let kept = self
            .store
            .call(move |store| {
                if store.keep_crew_watch(&id, &condition, Some(&seen))? {
                    store.crew_watch(&id)
                } else {
                    Ok(None)
                }
            })
            .await;
        match kept {
            Ok(record) => {
                let view = record.and_then(condition::view)?;
                self.events
                    .publish(Event::CrewWatch(Box::new(view.clone())));
                Some(view)
            }
            Err(error) => {
                tracing::warn!(code = %error.code, "could not keep what a watch saw");
                None
            }
        }
    }
}
