//! What waits for the person in a project (`crew.inbox`), one item for each thing to act on,
//! with what acting on it needs. Told anew when it changes.

mod items;

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_proto::{
    ApiError, CrewInbox, CrewInboxItem, CrewLineup, Event, MAX_CREW_INBOX, TeamLineupState,
};
use jiff::Timestamp;

use super::Crew;

/// Changes that come close together are told as one.
const SETTLE: Duration = Duration::from_millis(200);

#[derive(Default)]
pub(super) struct Inboxes {
    due: Mutex<Due>,
    /// Each project's inbox as last told.
    told: Mutex<HashMap<String, Vec<CrewInboxItem>>>,
    /// Of each project, since when each of its items waits.
    since: Mutex<HashMap<String, HashMap<String, Timestamp>>>,
}

/// The projects whose inbox is to be looked at again.
#[derive(Default)]
struct Due {
    projects: BTreeSet<String>,
    is_all: bool,
    is_scheduled: bool,
}

/// A lineup that waits for the person.
#[derive(Debug, Clone)]
pub(super) struct PendingLineup {
    pub(super) id: String,
    pub(super) intro: String,
    pub(super) at: Timestamp,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Crew {
    /// `crew.inbox`.
    pub(crate) async fn inbox(&self, project: &str) -> Result<CrewInbox, ApiError> {
        self.project(project)?;
        Ok(CrewInbox {
            project: project.to_owned(),
            items: self.inbox_now(project),
        })
    }

    /// Something that may be in a project's inbox changed (`None`: any project's). Called very
    /// often, also from inside async chains: work that goes on is debounced and spawned.
    pub(super) fn inbox_changed(&self, project: Option<&str>) {
        // Without a runtime nothing listens either.
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let Some(crew) = self.arc() else { return };
        {
            let mut due = lock(&self.inboxes.due);
            match project {
                Some(project) => {
                    due.projects.insert(project.to_owned());
                }
                None => due.is_all = true,
            }
            if std::mem::replace(&mut due.is_scheduled, true) {
                return;
            }
        }
        let spawner = Arc::clone(&crew);
        spawner.spawn(async move {
            tokio::time::sleep(SETTLE).await;
            crew.tell_inboxes();
        });
    }

    fn tell_inboxes(&self) {
        let due = std::mem::take(&mut *lock(&self.inboxes.due));
        let projects: BTreeSet<String> = if due.is_all {
            self.projects()
                .into_iter()
                .map(|project| project.id)
                .collect()
        } else {
            due.projects
        };
        for project in projects {
            // A goal counts what waits for the person, so a change of its inbox (a thread
            // handed to the person or taken back, an ask, a lineup) is a change of the goal.
            let goals: Vec<String> = {
                let state = self.state();
                state
                    .goals
                    .values()
                    .filter(|goal| goal.project == project)
                    .map(|goal| goal.id.clone())
                    .collect()
            };
            for goal in goals {
                self.publish_counts(&goal);
            }
            let items = self.inbox_now(&project);
            let is_new = {
                let mut told = lock(&self.inboxes.told);
                let is_new = told
                    .get(&project)
                    .map_or(!items.is_empty(), |before| *before != items);
                if is_new {
                    told.insert(project.clone(), items.clone());
                }
                is_new
            };
            if is_new {
                let inbox = CrewInbox { project, items };
                self.events.publish(Event::CrewInbox(Box::new(inbox)));
            }
        }
    }

    /// The project's inbox, the most urgent first, then the oldest. An item keeps the time it
    /// was first seen with.
    fn inbox_now(&self, project: &str) -> Vec<CrewInboxItem> {
        let mut items = self.state().project_inbox(project);
        {
            let mut since = lock(&self.inboxes.since);
            let before = since.remove(project).unwrap_or_default();
            let mut kept = HashMap::with_capacity(items.len());
            for item in &mut items {
                if let Some(first) = before.get(&item.key) {
                    item.at = item.at.min(*first);
                }
                kept.insert(item.key.clone(), item.at);
            }
            since.insert(project.to_owned(), kept);
        }
        items.sort_by(|left, right| {
            left.urgency
                .cmp(&right.urgency)
                .then_with(|| left.at.cmp(&right.at))
                .then_with(|| left.key.cmp(&right.key))
        });
        items.truncate(MAX_CREW_INBOX);
        items
    }

    /// A lineup was proposed or decided: the goal's inbox has it while it waits.
    pub(super) fn note_lineup(&self, lineup: &CrewLineup) {
        {
            let mut state = self.state();
            let Some(goal) = state.goals.get_mut(&lineup.goal) else {
                return;
            };
            goal.lineups.retain(|found| found.id != lineup.id);
            if lineup.state == TeamLineupState::Pending {
                goal.lineups.push(PendingLineup {
                    id: lineup.id.clone(),
                    intro: lineup.intro.clone(),
                    at: lineup.created_at,
                });
            }
        }
        self.publish_counts(&lineup.goal);
        self.inbox_changed(Some(&lineup.project));
    }

    /// The lineups that waited for the person when Claude Manager closed.
    pub(super) async fn restore_lineups(&self) {
        match self.pending_lineups().await {
            Ok(lineups) => {
                for lineup in lineups {
                    self.note_lineup(&lineup);
                }
            }
            Err(error) => {
                tracing::warn!(code = %error.code, "could not read the proposed lineups");
            }
        }
    }
}
