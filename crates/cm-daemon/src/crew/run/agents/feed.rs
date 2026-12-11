//! How the crew keeps a task's subagents from what its run says, and tells the task list.

use cm_proto::{CrewAgent, TeamJobItem};
use jiff::Timestamp;
use tokio::time::Instant;

use crate::crew::Crew;

impl Crew {
    /// A program's items: its subagents' calls and results.
    pub(in crate::crew) fn heard_agents(&self, id: &str, items: &[TeamJobItem]) {
        let at = Timestamp::now();
        if self.edit(id, |task| task.live.agents.heard(items, at)) == Some(true) {
            self.tell_agents(id);
        }
    }

    /// An account's conversation's subagents, as its task panel has them now.
    pub(in crate::crew) fn said_agents(&self, id: &str, agents: Vec<CrewAgent>) {
        if self.edit(id, |task| task.live.agents.said(agents)) == Some(true) {
            self.tell_agents(id);
        }
    }

    /// A run starts: one of another member's starts the list anew.
    pub(in crate::crew) fn agents_of_run(&self, id: &str) {
        let had = self.edit(id, |task| {
            let member = task.member.clone();
            task.live.agents.run_of(member.as_deref())
        });
        if had == Some(true) {
            self.tell_agents(id);
        }
    }

    /// The task was handed to another member: what the last one's runs did is not its own,
    /// neither their subagents nor how long they got nowhere.
    pub(in crate::crew) fn started_over(&self, id: &str) {
        self.forget_stall(id);
        let had = self.edit(id, |task| {
            let had = task.live.agents.view().is_some();
            task.live.agents.anew();
            had
        });
        if had == Some(true) {
            self.tell_agents(id);
        }
    }

    /// A run ended: what still ran of it stopped.
    pub(in crate::crew) fn ended_agents(&self, id: &str) {
        let at = Timestamp::now();
        if self.edit(id, |task| task.live.agents.ended(at)) == Some(true) {
            self.tell_agents(id);
        }
    }

    /// Tells the task list, at most twice a second; what changed meanwhile goes with the next
    /// update, which is always made.
    fn tell_agents(&self, id: &str) {
        let Some(may) = self.edit(id, |task| task.live.agents.may_tell(Instant::now())) else {
            return;
        };
        match may {
            Ok(()) => self.publish_task(id),
            Err(None) => {}
            Err(Some(wait)) => {
                let (Some(crew), id) = (self.arc(), id.to_owned()) else {
                    return;
                };
                crew.clone().spawn(async move {
                    tokio::time::sleep(wait).await;
                    let was_due = crew.edit(&id, |task| task.live.agents.take_due(Instant::now()));
                    if was_due == Some(true) {
                        crew.publish_task(&id);
                    }
                });
            }
        }
    }
}
