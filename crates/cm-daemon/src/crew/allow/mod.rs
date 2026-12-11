//! Fewer approvals (`docs/crew.md`〈指令核准〉): what lets a command a member asks to run go
//! without a question. A command approved for the rest of its task, which a restart keeps; a
//! project's script approved in its goal while its content stays the same; and the goal's rules,
//! which 駕駛員 proposes and only the person makes active. Whatever is not certain is asked.

mod diff;
mod hits;
mod keep;
mod propose;
mod read_rule;
#[cfg(test)]
mod rule_flow_tests;
mod rules;
mod script;
mod shell;
#[cfg(test)]
mod tests;

use std::path::PathBuf;

use cm_proto::{CrewQuestionTo, CrewRule, CrewRuleState, CrewSpeaker, CrewTaskState};

pub(in crate::crew) use keep::ToldScript;
pub(in crate::crew) use script::Seen;
pub(in crate::crew) use shell::runs_script;

use crate::crew::Crew;

/// Why a command a member asks to run goes without a question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::crew) enum Allowed {
    /// It was approved for the rest of the task.
    Task(CrewSpeaker),
    /// Its script, as it is now, was approved in the goal.
    Script(CrewSpeaker),
    /// A rule the person confirmed covers it.
    Rule(CrewRule),
}

/// What is known of a command a member asks to run.
#[derive(Debug, Default)]
pub(in crate::crew) struct Checked {
    pub(in crate::crew) allowed: Option<Allowed>,
    /// The project's script it runs, as it is now.
    pub(in crate::crew) script: Option<Seen>,
}

/// A rule as 駕駛員 writes it and the person reads it: `prefix:cargo test`.
pub(in crate::crew) fn written(rule: &CrewRule) -> String {
    format!("{}:{}", rules::word(rule.kind), rule.value)
}

/// What of the task a command is checked with.
struct Facts {
    is_working: bool,
    goal: String,
    project: String,
    /// The task's own folder, which a command's relative paths are from.
    base: PathBuf,
    by_task: Option<CrewSpeaker>,
    rules: Vec<CrewRule>,
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Option<T> + Send + 'static,
) -> Option<T> {
    tokio::task::spawn_blocking(work).await.ok().flatten()
}

impl Crew {
    /// What holds for `command`, which task `id` asks to run while it works: an approval for the
    /// rest of the task, its script approved in the goal as it is now, or an active rule. The
    /// person's approval and a rule answer anything; 駕駛員's, only what is put to it. A command
    /// that runs a script holds only by what the script is.
    pub(in crate::crew) async fn check_command(
        &self,
        id: &str,
        command: &str,
        to: CrewQuestionTo,
    ) -> Checked {
        let Some(facts) = self.facts(id, command) else {
            return Checked::default();
        };
        let lets = |by: CrewSpeaker| by == CrewSpeaker::You || to == CrewQuestionTo::Lead;
        let mut checked = Checked::default();
        if let Some(named) = shell::script_of(command) {
            let roots = self
                .watched_roots(&facts.project, &facts.goal, Some(id))
                .await;
            let (named, base) = (named.to_owned(), facts.base.clone());
            checked.script = blocking(move || script::read(&named, &base, &roots)).await;
        }
        if !facts.is_working {
            return checked;
        }
        if let Some(seen) = &checked.script {
            let by = self
                .script_allowed_by(&facts.goal, command, &seen.sha256)
                .await;
            checked.allowed = by.filter(|by| lets(*by)).map(Allowed::Script);
            return checked;
        }
        if shell::runs_script(command) {
            return checked;
        }
        if let Some(by) = facts.by_task.filter(|by| lets(*by)) {
            checked.allowed = Some(Allowed::Task(by));
            return checked;
        }
        if !facts.rules.is_empty() {
            let (command, base, active) = (command.to_owned(), facts.base, facts.rules);
            checked.allowed = blocking(move || {
                let context = rules::Context { base: &base };
                active
                    .into_iter()
                    .find(|rule| rules::covers(rule.kind, &rule.value, &command, &context))
            })
            .await
            .map(Allowed::Rule);
        }
        checked
    }

    fn facts(&self, id: &str, command: &str) -> Option<Facts> {
        let state = self.state();
        let task = state.tasks.get(id)?;
        let goal = state.goals.get(&task.goal);
        let base = task
            .worktree
            .clone()
            .or_else(|| goal.map(|goal| goal.folder.clone()))?;
        let rules = goal
            .into_iter()
            .flat_map(|goal| &goal.rules)
            .filter(|rule| rule.state == CrewRuleState::Active)
            .cloned()
            .collect();
        Some(Facts {
            is_working: task.state == CrewTaskState::Working,
            goal: task.goal.clone(),
            project: task.project.clone(),
            base: PathBuf::from(base),
            by_task: task.allowed_by(command),
            rules,
        })
    }
}
