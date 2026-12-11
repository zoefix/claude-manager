//! The files tasks changed when last recorded and the paths they claimed, as notices read
//! them; what a task changed now is the board's `changed_now`.

use std::collections::HashMap;

use cm_store::CrewPathKind;

use crate::crew::Crew;

/// What the store keeps of one task's paths.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Kept {
    pub(super) changed: Vec<String>,
    pub(super) claimed: Vec<String>,
}

impl Crew {
    /// What the tasks changed when it was last recorded, and what they claimed on the board.
    pub(super) async fn kept_paths(&self, ids: Vec<String>) -> HashMap<String, Kept> {
        let read = self
            .store
            .call(move |store| {
                ids.into_iter()
                    .map(|id| {
                        let kept = Kept {
                            changed: store.crew_task_paths(&id)?,
                            claimed: store.crew_task_paths_of(&id, CrewPathKind::Claimed)?,
                        };
                        Ok((id, kept))
                    })
                    .collect::<Result<HashMap<_, _>, cm_store::StoreError>>()
            })
            .await;
        read.unwrap_or_else(|error| {
            tracing::warn!(code = %error.code, "could not read the paths of tasks");
            HashMap::new()
        })
    }
}
