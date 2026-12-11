//! A question of the lead's with a due time reminds the person once as that nears and once as it
//! passes unanswered, on this computer and on their phone (`docs/crew.md`〈問使用者〉).

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use cm_proto::{CrewAsk, CrewAskKind, CrewDueReminder, CrewDueStage, Event, Notice, NoticeCode};
use jiff::{SignedDuration, Timestamp};
use tokio_util::sync::CancellationToken;

use crate::crew::Crew;
use crate::crew::board::record::word;

/// How often due times are looked at.
const EVERY: Duration = Duration::from_secs(20);
/// The first reminder comes this long before the due time, or after three quarters of the time
/// the question had when that is shorter.
const SOON_BEFORE: SignedDuration = SignedDuration::from_hours(1);
/// Longest question a notice carries, in characters.
const NOTICE_CHARS: usize = 200;

/// How near its due time `ask` is by `now`.
pub(super) fn stage(ask: &CrewAsk, now: Timestamp) -> Option<CrewDueStage> {
    let due = ask.due?;
    if now >= due {
        return Some(CrewDueStage::Overdue);
    }
    let before = SOON_BEFORE.min(due.duration_since(ask.at) / 4);
    let soon = due.checked_sub(before).ok()?;
    (now >= soon).then_some(CrewDueStage::Soon)
}

/// The stage `ask` came to that the person was not reminded of yet.
fn new_stage(ask: &CrewAsk, now: Timestamp) -> Option<CrewDueStage> {
    let stage = stage(ask, now)?;
    let reminded = ask.reminded.map(|reminded| reminded.stage);
    (reminded < Some(stage)).then_some(stage)
}

impl Crew {
    pub(in crate::crew) fn start_reminders(self: &Arc<Self>, shutdown: CancellationToken) {
        let crew = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = shutdown.cancelled() => return,
                    () = tokio::time::sleep(EVERY) => {}
                }
                tokio::select! {
                    () = shutdown.cancelled() => return,
                    () = async {
                        crew.remind_due(Timestamp::now()).await;
                        crew.remind_held(Timestamp::now()).await;
                    } => {}
                }
            }
        });
    }

    /// Reminds the person of each question that came to a new stage by `now`; a stage skipped
    /// while Claude Manager was closed is not told.
    pub(in crate::crew) async fn remind_due(&self, now: Timestamp) {
        let due: Vec<(String, String)> = self
            .state()
            .goals
            .values()
            .filter(|goal| !goal.is_archived)
            .flat_map(|goal| &goal.asks)
            .filter(|ask| ask.kind == CrewAskKind::Question && new_stage(ask, now).is_some())
            .map(|ask| (ask.goal.clone(), ask.id.clone()))
            .collect();
        for (goal, id) in due {
            let _changing = self.asks.changing.lock().await;
            // Answered or asked anew meanwhile.
            let Ok(ask) = self.open_ask(&goal, &id) else {
                continue;
            };
            let Some(stage) = new_stage(&ask, now) else {
                continue;
            };
            let reminded = CrewAsk {
                reminded: Some(CrewDueReminder { stage, at: now }),
                ..ask
            };
            match self.change_ask(reminded.clone()).await {
                Ok(true) => self.tell_due(&reminded, stage),
                Ok(false) => {}
                Err(error) => {
                    tracing::warn!(code = %error.code, "could not keep a question's reminder");
                }
            }
        }
    }

    fn tell_due(&self, ask: &CrewAsk, stage: CrewDueStage) {
        let (project, title) = match self.state().goals.get(&ask.goal) {
            Some(goal) => (goal.project.clone(), goal.title.clone()),
            None => return,
        };
        let mut notice = Notice::new(NoticeCode::CrewAskDue, None);
        notice.params = BTreeMap::from([
            ("stage".to_owned(), word(&stage)),
            (
                "due".to_owned(),
                ask.due.map(|due| due.to_string()).unwrap_or_default(),
            ),
            ("project".to_owned(), project),
            ("goal".to_owned(), ask.goal.clone()),
            ("ask".to_owned(), ask.id.clone()),
            ("title".to_owned(), title),
            (
                "question".to_owned(),
                ask.text.chars().take(NOTICE_CHARS).collect(),
            ),
        ]);
        self.events.publish(Event::Notice(notice));
    }
}
