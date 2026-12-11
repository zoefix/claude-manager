use cm_remote::api as phone;
use cm_remote::api::limits::CREW_LINE_BYTES;

use super::project::draft;
use super::{View, name_of, words};

impl View {
    pub(crate) fn lineup(&self, lineup: &cm_proto::CrewLineup) -> phone::CrewLineup {
        let cm_proto::CrewLineup {
            id,
            project,
            goal,
            conversation: _,
            intro,
            cards,
            workers,
            state,
            created_at,
            decided_at,
            decided_by,
            applied,
        } = lineup;
        // A note stays as its card's is read, so that it can be kept as it was.
        let notes = self.places();
        let places = self.places_in(project);
        phone::CrewLineup {
            id: id.clone(),
            project: project.clone(),
            goal: goal.clone(),
            intro: places.line(intro, CREW_LINE_BYTES),
            cards: cards
                .iter()
                .map(|card| phone::CrewLineupCard {
                    member: draft(&card.member, &notes, self.crew4),
                    worker_name: workers
                        .iter()
                        .find(|worker| worker.worker == card.member.worker)
                        .map(|worker| name_of(&worker.name))
                        .unwrap_or_default(),
                    reason: places.line(&card.reason, CREW_LINE_BYTES),
                    exists: card.exists,
                })
                .collect(),
            state: words::lineup_state(*state),
            created_at: *created_at,
            decided_at: *decided_at,
            decided_by: decided_by.map(words::actor),
            applied: applied.as_ref().map(|cards| {
                cards
                    .iter()
                    .map(|card| draft(card, &notes, self.crew4))
                    .collect()
            }),
        }
    }
}
