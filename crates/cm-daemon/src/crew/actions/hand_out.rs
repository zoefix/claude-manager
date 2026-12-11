//! Handing tasks out: each to the member named, never to another.

use std::sync::Arc;

use cm_proto::{
    ApiError, CrewEventKind, CrewSpeaker, CrewTask, CrewTaskState, CrewWorkspace,
    MAX_CREW_HANDBOOK_SECTIONS, MAX_CREW_SCOPE_CHARS, MAX_CREW_SECTION_BYTES, MAX_CREW_SPEC_BYTES,
    MAX_CREW_TITLE_CHARS,
};
use jiff::Timestamp;
use serde::Deserialize;

use super::links::{capacities_named, check_links, checked_scope, first_rank};
use crate::crew::board::{Live, Task};
use crate::crew::directory::sections::{missing_parts, sections};
use crate::crew::directory::validate::{self, invalid};
use crate::crew::ids;
use crate::crew::review::VerifyArg;
use crate::crew::{Crew, State};

const MAX_PER_MINUTE: usize = 60;
/// Most tasks of one project that are not closed.
const MAX_OPEN: usize = 2000;
const MAX_REFERENCE_CHARS: usize = 64;

/// One task of `start`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::crew) struct NewTask {
    pub(in crate::crew) title: String,
    pub(in crate::crew) spec: String,
    /// A card's name or id.
    #[serde(default)]
    pub(in crate::crew) member: String,
    /// Two or three cards that each do the same spec, instead of `member`.
    #[serde(default)]
    pub(in crate::crew) members: Vec<String>,
    /// Path prefixes it is meant to change.
    #[serde(default)]
    pub(in crate::crew) scope: Vec<String>,
    /// Handbook sections that go with it, besides the card's.
    #[serde(default)]
    pub(in crate::crew) sections: Vec<String>,
    /// A done task it reviews.
    #[serde(default)]
    pub(in crate::crew) review_of: Option<String>,
    #[serde(default)]
    pub(in crate::crew) depends_on: Vec<String>,
    #[serde(default)]
    pub(in crate::crew) uses: Vec<String>,
    #[serde(default)]
    pub(in crate::crew) workspace: Option<CrewWorkspace>,
    #[serde(default)]
    pub(in crate::crew) model: Option<String>,
    #[serde(default)]
    pub(in crate::crew) effort: Option<String>,
    #[serde(default)]
    pub(in crate::crew) tier: Option<String>,
    #[serde(default, rename = "ref")]
    pub(in crate::crew) reference: Option<String>,
    /// Ahead of everything that waits.
    #[serde(default)]
    pub(in crate::crew) first: bool,
    /// Who verifies it once it is done: a verifier card, or `false` for nobody; the project's
    /// default verifier when left out.
    #[serde(default)]
    pub(in crate::crew) verify: Option<VerifyArg>,
}

/// A task ready to be added.
pub(in crate::crew) struct Draft {
    pub(in crate::crew) task: Task,
    /// The spec it is handed with.
    pub(in crate::crew) spec: String,
    /// What `start` is to warn the lead of.
    pub(in crate::crew) warnings: Vec<String>,
}

impl Crew {
    /// Hands one task out, or one spec to several members; refused in words that say what to do.
    /// Of several, the first is answered with.
    pub(in crate::crew) async fn hand_out(
        self: &Arc<Self>,
        goal: &str,
        new: NewTask,
    ) -> Result<CrewTask, ApiError> {
        self.within_rate(goal)?;
        let spec = checked_spec(&new.spec)?;
        if !new.members.is_empty() {
            return self.fan_out(goal, new, &spec).await;
        }
        if new.member.trim().is_empty() {
            return Err(invalid(
                "member",
                "empty",
                "name the member the task is for",
            ));
        }
        let draft = self.draft(goal, new, &spec).await?;
        let id = draft.task.id.clone();
        self.add(vec![draft], CrewSpeaker::Lead).await?;
        self.task_view(&id).await
    }

    pub(super) fn within_rate(&self, goal: &str) -> Result<(), ApiError> {
        if self.limits.within(&format!("start {goal}"), MAX_PER_MINUTE) {
            return Ok(());
        }
        Err(invalid(
            "start",
            "too_fast",
            format!("at most {MAX_PER_MINUTE} tasks a minute for one goal; wait a little"),
        ))
    }

    /// Checks one task of one member and makes its record, nothing kept yet.
    pub(super) async fn draft(
        &self,
        goal: &str,
        new: NewTask,
        spec: &str,
    ) -> Result<Draft, ApiError> {
        let review = match &new.review_of {
            Some(of) => Some(self.review_of(goal, of).await?),
            None => None,
        };
        let named = section_names(&new.sections)?;
        let has_tier = new.tier.is_some();
        let verify = new.verify.clone();
        let id = self.new_task_id().await?;
        let mut task = self.new_task(goal, id, new)?;
        task.verification = Some(self.verifier_for(&task, verify.as_ref(), review.is_some())?);
        let mut handed = spec.to_owned();
        let mut warnings = Vec::new();
        if let Some(review) = review {
            handed.push_str("\n\n");
            handed.push_str(&review.instructions);
            task.review = Some(review.review);
        } else if let Some(warning) = self.template_warning(&task, spec) {
            warnings.push(warning);
        }
        let (handbook, unknown) = self.handbook_for(&task, &named);
        if let Some(handbook) = handbook {
            handed.push_str("\n\n");
            handed.push_str(&handbook);
        }
        warnings.extend(unknown.iter().map(|name| {
            format!("the handbook has no section “{name}”, so none went with the task")
        }));
        if has_tier {
            self.offered_tier(&task.worker, task.model.as_deref(), task.tier.as_deref())
                .await?;
        }
        for dependency in &task.depends_on {
            self.known_dependency(&task, dependency).await?;
        }
        Ok(Draft {
            task,
            spec: handed,
            warnings,
        })
    }

    /// Adds drafted tasks, all or none, and tells of them.
    pub(in crate::crew) async fn add(
        &self,
        drafts: Vec<Draft>,
        by: CrewSpeaker,
    ) -> Result<(), ApiError> {
        let records: Vec<_> = drafts
            .iter()
            .map(|draft| (draft.task.record(), draft.spec.clone()))
            .collect();
        let seqs = self
            .store
            .call(move |store| store.add_crew_tasks(&records))
            .await?;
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

    /// The handbook sections the card and the item name, to go with the spec, and the names
    /// there is no section for.
    fn handbook_for(&self, task: &Task, named: &[String]) -> (Option<String>, Vec<String>) {
        let state = self.state();
        let Some(project) = state.project(&task.project) else {
            return (None, Vec::new());
        };
        let mut wanted = state
            .card(task)
            .map(|card| card.handbook_sections.clone())
            .unwrap_or_default();
        for name in named {
            if !wanted
                .iter()
                .any(|found| validate::is_same_name(found, name))
            {
                wanted.push(name.clone());
            }
        }
        sections(&project.handbook.text, &wanted, MAX_CREW_SECTION_BYTES)
    }

    /// What of the member's template the spec has no part for.
    fn template_warning(&self, task: &Task, spec: &str) -> Option<String> {
        let template = self
            .state()
            .card(task)
            .map(|card| card.spec_template.clone())
            .unwrap_or_default();
        let missing = missing_parts(spec, &template);
        (!missing.is_empty()).then(|| {
            format!(
                "the spec has no part for: {} (give each a heading or a label, or tell {} what \
                 is missing)",
                missing.join(", "),
                task.member_name
            )
        })
    }

    fn new_task(&self, goal: &str, id: String, new: NewTask) -> Result<Task, ApiError> {
        let title = validate::line("title", &new.title, MAX_CREW_TITLE_CHARS)?;
        let reference = new
            .reference
            .as_deref()
            .map(|reference| validate::line("ref", reference, MAX_REFERENCE_CHARS))
            .transpose()?;
        let model = crate::teams::validate::option_name("model", new.model)?;
        let effort = validate::short_option("effort", new.effort)?;
        let tier = validate::tier(new.tier)?;
        check_links(&new.depends_on, &new.uses)?;
        let state = self.state();
        let found = state
            .goals
            .get(goal)
            .ok_or_else(|| crate::crew::goals::goal_not_found(goal))?;
        let project = state
            .project(&found.project)
            .ok_or_else(|| crate::crew::directory::project_not_found(&found.project))?;
        let names = || {
            project
                .view
                .members
                .iter()
                .filter(|member| !member.is_lead)
                .map(|member| member.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let member = project.member_named(&new.member).ok_or_else(|| {
            invalid(
                "member",
                "unknown_member",
                format!(
                    "the project has no member {}; its members are: {}",
                    crate::team::stream::clean(&new.member, 40),
                    names()
                ),
            )
        })?;
        if member.is_lead {
            return Err(invalid(
                "member",
                "lead",
                format!("{} is a pilot; name one of: {}", member.name, names()),
            ));
        }
        let roots: Vec<String> = [&found.worktree, &found.repository]
            .into_iter()
            .flatten()
            .chain([&found.folder])
            .chain(&project.view.folders)
            .cloned()
            .collect();
        let scope = checked_scope(&new.scope, &roots)?;
        let uses = capacities_named(&project.view, &new.uses)?;
        let open = state
            .tasks
            .values()
            .filter(|task| task.project == found.project)
            .count();
        if open >= MAX_OPEN {
            return Err(invalid(
                "start",
                "too_many",
                format!("the project has {open} open tasks; merge or close some first"),
            ));
        }
        let rank = rank_of(&state, new.first);
        let now = Timestamp::now();
        Ok(Task {
            seq: 0,
            id,
            goal: goal.to_owned(),
            project: found.project.clone(),
            title,
            reference,
            member: Some(member.id.clone()),
            member_name: member.name.clone(),
            worker: member.worker.clone(),
            worker_name: member.worker_name.clone(),
            model: model.or_else(|| member.model.clone()),
            effort: effort.or_else(|| member.effort.clone()),
            tier: tier.or_else(|| member.tier.clone()),
            state: CrewTaskState::Waiting,
            rank,
            question: None,
            stop: None,
            outcome: None,
            summary: None,
            closed: None,
            changes: None,
            depends_on: new.depends_on,
            uses,
            workspace: new.workspace.unwrap_or(CrewWorkspace::Own),
            branch: None,
            base: None,
            worktree: None,
            session: None,
            has_transcript: false,
            is_read_only: false,
            created_at: now,
            started_at: None,
            settled_at: None,
            since: now,
            scope,
            variant: None,
            forked_from: None,
            review: None,
            standing: None,
            hand_in: None,
            verification: None,
            live: Live::default(),
        })
    }

    pub(in crate::crew) async fn new_task_id(&self) -> Result<String, ApiError> {
        for _ in 0..8 {
            let id = ids::short(b't', |id| self.state().tasks.contains_key(id))?;
            let wanted = id.clone();
            let is_taken = self
                .store
                .call(move |store| store.is_crew_task_id_taken(&wanted))
                .await?;
            if !is_taken {
                return Ok(id);
            }
        }
        Err(ApiError::internal("could not make an id"))
    }
}

/// Behind every task there is, or ahead of them all.
pub(in crate::crew) fn rank_of(state: &State, is_first: bool) -> i64 {
    if is_first {
        return first_rank(state);
    }
    let last = state.tasks.values().map(|task| task.rank).max();
    last.unwrap_or(0).saturating_add(1)
}

pub(super) fn checked_spec(spec: &str) -> Result<String, ApiError> {
    let spec = validate::text("spec", spec, MAX_CREW_SPEC_BYTES)?;
    if spec.is_empty() {
        return Err(invalid(
            "spec",
            "empty",
            "spec is empty: say what to do and when it is done",
        ));
    }
    validate::no_secret("spec", &spec)?;
    Ok(spec)
}

fn section_names(named: &[String]) -> Result<Vec<String>, ApiError> {
    if named.len() > MAX_CREW_HANDBOOK_SECTIONS {
        return Err(invalid(
            "sections",
            "too_many",
            format!("sections names at most {MAX_CREW_HANDBOOK_SECTIONS}"),
        ));
    }
    named
        .iter()
        .map(|name| validate::line("sections", name, MAX_CREW_SCOPE_CHARS))
        .collect()
}
