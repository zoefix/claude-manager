//! Adding drafted tasks: kept all or none, then told of.

use cm_proto::{ApiError, CrewEventKind, CrewSpeaker};

use super::hand_out::Draft;
use crate::crew::Crew;
use crate::crew::board::Task;
use crate::crew::board::record::json;
use crate::crew::persist::task_not_found;
use crate::crew::review::Verify;

impl Crew {
    /// Adds drafted tasks, all or none, and tells of them.
    pub(in crate::crew) async fn add(
        &self,
        drafts: Vec<Draft>,
        by: CrewSpeaker,
    ) -> Result<(), ApiError> {
        self.add_saving(drafts, by, None).await
    }

    /// Like [`Self::add`], with an open task's verification changed in the same step: a
    /// verification review is there with its author waiting for it, or neither is.
    pub(in crate::crew) async fn add_saving(
        &self,
        drafts: Vec<Draft>,
        by: CrewSpeaker,
        saving: Option<(String, Verify)>,
    ) -> Result<(), ApiError> {
        let records: Vec<_> = drafts
            .iter()
            .map(|draft| (draft.task.record(), draft.spec.clone()))
            .collect();
        // Changed here first, so that whatever keeps the task meanwhile keeps the change too.
        let before = match &saving {
            Some((id, verify)) => {
                let before = self
                    .edit(id, |task| task.verification.replace(verify.clone()))
                    .ok_or_else(|| task_not_found(id))?;
                Some((id.clone(), before))
            }
            None => None,
        };
        let saved = saving.as_ref().and_then(|(id, verify)| {
            let mut record = self.state().tasks.get(id)?.record();
            record.verification = Some(json(verify));
            Some(record)
        });
        let added = self
            .store
            .call(move |store| store.add_crew_tasks_saving(&records, saved.as_ref()))
            .await;
        let seqs = match added {
            Ok(seqs) => seqs,
            Err(error) => {
                if let Some((id, before)) = before {
                    self.edit(&id, |task| task.verification = before);
                    self.keep(&id).await;
                }
                return Err(error);
            }
        };
        if let Some((id, _)) = &before {
            self.publish_task(id);
        }
        let mut added = Vec::with_capacity(drafts.len());
        for (draft, seq) in drafts.into_iter().zip(seqs) {
            let Draft { task, warnings, .. } = draft;
            added.push((task.id.clone(), task.project.clone()));
            self.note_warnings(&task.id, warnings);
            self.state()
                .tasks
                .insert(task.id.clone(), Task { seq, ..task });
        }
        // The tasks are there: ones that cannot be read now only wait a little longer.
        if let Err(error) = self.recall_closed().await {
            tracing::warn!(code = %error.code, "could not read how the tasks they wait for were closed");
        }
        for (id, _) in &added {
            self.note(id, CrewEventKind::Created, Some(by), None).await;
        }
        if let Some((_, project)) = added.first() {
            self.refresh_overlaps(project);
        }
        for (id, _) in &added {
            self.publish_task(id);
        }
        self.kick();
        Ok(())
    }
}
