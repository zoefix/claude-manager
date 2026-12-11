//! What approvals the store keeps: a command approved for the rest of its task, which a restart
//! keeps until the task closes; a script approved in its goal while it stays the same; and each
//! script as it was asked to run, which the approval card shows and a changed one is compared
//! with.

use std::collections::BTreeSet;

use cm_proto::{
    ApiError, CrewApprovedScript, CrewCommandScript, CrewCommandScriptQuery, CrewScript,
    CrewScriptChange, CrewSpeaker,
};
use cm_store::{CrewScriptRecord, CrewTaskAllowedRecord};
use jiff::Timestamp;

use super::{Seen, diff};
use crate::crew::Crew;
use crate::crew::asks::notice::Held;
use crate::crew::messages::answered_already;
use crate::crew::persist::task_not_found;

fn speaker_word(by: CrewSpeaker) -> &'static str {
    match by {
        CrewSpeaker::You | CrewSpeaker::Member => "user",
        CrewSpeaker::Lead => "lead",
    }
}

fn speaker_of(word: &str) -> CrewSpeaker {
    match word {
        "user" => CrewSpeaker::You,
        _ => CrewSpeaker::Lead,
    }
}

/// What 駕駛員's news says of a command's script: how it stands, and its first lines or what
/// changed since it was approved.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(in crate::crew) struct ToldScript {
    pub(in crate::crew) path: String,
    pub(in crate::crew) change: CrewScriptChange,
    /// A new script's first lines, or what changed in one.
    #[serde(default)]
    pub(in crate::crew) lines: Option<String>,
}

/// What 駕駛員 is told of `seen`, compared with `approved`, the version approved last.
pub(in crate::crew) fn told_script(seen: &Seen, approved: Option<&CrewScriptRecord>) -> ToldScript {
    let change = change_of(&seen.sha256, approved);
    let lines = match change {
        CrewScriptChange::New => seen.text.as_deref().map(diff::told),
        CrewScriptChange::Same => None,
        CrewScriptChange::Changed => approved
            .and_then(|approved| approved.text.as_deref())
            .zip(seen.text.as_deref())
            .and_then(|(old, new)| diff::unified(old, new))
            .map(|changes| diff::told(&changes)),
    };
    ToldScript {
        path: seen.path.clone(),
        change,
        lines,
    }
}

fn change_of(sha256: &str, approved: Option<&CrewScriptRecord>) -> CrewScriptChange {
    match approved {
        None => CrewScriptChange::New,
        Some(approved) if approved.sha256 == sha256 => CrewScriptChange::Same,
        Some(_) => CrewScriptChange::Changed,
    }
}

impl Crew {
    /// Who approved `command` with the script of `sha256` in the goal, if anyone did.
    pub(super) async fn script_allowed_by(
        &self,
        goal: &str,
        command: &str,
        sha256: &str,
    ) -> Option<CrewSpeaker> {
        let (goal, command, sha256) = (goal.to_owned(), command.to_owned(), sha256.to_owned());
        let found = self
            .store
            .call(move |store| store.crew_goal_script_allowed_by(&goal, &command, &sha256))
            .await;
        match found {
            Ok(by) => by.as_deref().map(speaker_of),
            Err(error) => {
                tracing::warn!(code = %error.code, "could not read the scripts approved in a goal");
                None
            }
        }
    }

    /// Keeps the script a member asks to run as it is now, and says how it stands in the goal:
    /// what the question shows, and what 駕駛員's news says of it.
    pub(in crate::crew) async fn keep_script(
        &self,
        goal: &str,
        seen: &Seen,
    ) -> (CrewScript, ToldScript) {
        let record = CrewScriptRecord {
            goal: goal.to_owned(),
            path: seen.path.clone(),
            sha256: seen.sha256.clone(),
            bytes: seen.bytes,
            text: seen.text.clone(),
            asked_at: Timestamp::now(),
            approved_at: None,
        };
        let approved = self
            .store
            .call(move |store| {
                let approved = store.last_approved_crew_script(&record.goal, &record.path)?;
                store.keep_crew_script(&record)?;
                Ok(approved)
            })
            .await
            .unwrap_or_else(|error| {
                tracing::warn!(code = %error.code, "could not keep a script asked to run");
                None
            });
        let told = told_script(seen, approved.as_ref());
        let shown = CrewScript {
            path: seen.path.clone(),
            sha256: seen.sha256.clone(),
            bytes: seen.bytes,
            change: told.change,
        };
        (shown, told)
    }

    /// An approval of `command` that holds beyond this once, kept: for the rest of the task, or
    /// for its goal while its script stays the same. Any approval of a script is the version a
    /// changed one is compared with next.
    pub(in crate::crew) async fn remember_approval(
        &self,
        goal: &str,
        task: &str,
        command: &str,
        script: Option<&CrewScript>,
        by: CrewSpeaker,
        held: Held,
    ) {
        let (goal, task, command) = (goal.to_owned(), task.to_owned(), command.to_owned());
        let script = script.cloned();
        let by = speaker_word(by);
        let now = Timestamp::now();
        let kept = self
            .store
            .call(move |store| {
                if let Some(script) = &script {
                    store.approve_crew_script(&goal, &script.path, &script.sha256, now)?;
                    if held == Held::Script {
                        store.allow_crew_goal_script(&goal, &command, &script.sha256, by, now)?;
                    }
                } else if held == Held::Task {
                    store.allow_crew_task_command(&CrewTaskAllowedRecord {
                        task,
                        command,
                        by: by.to_owned(),
                        at: now,
                    })?;
                }
                Ok(())
            })
            .await;
        if let Err(error) = kept {
            tracing::warn!(code = %error.code, "could not keep an approval");
        }
    }

    /// Puts back what an earlier daemon kept approved for the rest of the open tasks; what it
    /// kept for tasks that closed meanwhile goes.
    pub(in crate::crew) async fn recall_allowed(&self) -> Result<(), ApiError> {
        let kept = self.store.call(|store| store.crew_task_allowed()).await?;
        let mut closed = BTreeSet::new();
        for record in kept {
            let by = speaker_of(&record.by);
            if self
                .edit(&record.task, |task| task.allow(&record.command, by))
                .is_none()
            {
                closed.insert(record.task);
            }
        }
        for task in closed {
            self.forget_allowed(&task).await;
        }
        Ok(())
    }

    /// What was approved for the rest of a task that closed ends with it.
    pub(in crate::crew) async fn forget_allowed(&self, task: &str) {
        let wanted = task.to_owned();
        let forgotten = self
            .store
            .call(move |store| store.forget_crew_task_allowed(&wanted))
            .await;
        if let Err(error) = forgotten {
            tracing::warn!(task, code = %error.code, "could not forget what a task had approved");
        }
    }

    /// `crew.commandScript`: the script of a task's open question as it was asked, compared
    /// with the version approved last in its goal.
    pub(in crate::crew) async fn command_script(
        &self,
        query: CrewCommandScriptQuery,
    ) -> Result<CrewCommandScript, ApiError> {
        let (goal, script) = {
            let state = self.state();
            let task = state
                .tasks
                .get(&query.task)
                .ok_or_else(|| task_not_found(&query.task))?;
            let question = task
                .open_question(&query.question)
                .ok_or_else(answered_already)?;
            let script = question
                .script
                .clone()
                .ok_or_else(|| ApiError::not_found("script", &query.question))?;
            (task.goal.clone(), script)
        };
        let (wanted, path, sha256) = (goal.clone(), script.path.clone(), script.sha256.clone());
        let (asked, approved) = self
            .store
            .call(move |store| {
                Ok((
                    store.crew_script(&wanted, &path, &sha256)?,
                    store.last_approved_crew_script(&wanted, &path)?,
                ))
            })
            .await?;
        let text = asked.and_then(|asked| asked.text);
        let change = change_of(&script.sha256, approved.as_ref());
        let approved = approved
            .filter(|_| change == CrewScriptChange::Changed)
            .and_then(|approved| {
                Some(CrewApprovedScript {
                    diff: approved
                        .text
                        .as_deref()
                        .zip(text.as_deref())
                        .and_then(|(old, new)| diff::unified(old, new)),
                    sha256: approved.sha256,
                    at: approved.approved_at?,
                })
            });
        Ok(CrewCommandScript {
            script: CrewScript { change, ..script },
            text,
            approved,
        })
    }
}
