//! What the second phone version added to a task (`crew2`): the marks of its row, how its wait
//! and its question stand, its report card, its hand-in and the conditions it waits for. Paths
//! read relative to the repository or the folder they are in; a command is shown verbatim, each
//! hidden character named, and only where the person decides on it.

use cm_proto as local;
use cm_remote::api as phone;
use cm_remote::api::limits::{
    CREW_LINE_BYTES, CREW_PATH_BYTES, MAX_CREW_CONDITION_FILES, MAX_CREW_EVIDENCE,
    MAX_CREW_HOLDERS, MAX_CREW_REPORT_FILES, MAX_CREW_SCOPE,
};

use super::text::Places;
use super::{View, name_of, words};

/// Longest id of a project's own, or a commit's.
const MAX_ID_BYTES: usize = 128;

impl View {
    pub(super) fn notes(&self, task: &local::CrewTask, places: &Places) -> phone::CrewTaskNotes {
        let path = |path: &String| self.relative(&task.project, task.worktree.as_deref(), path);
        phone::CrewTaskNotes {
            variant: task.variant.as_ref().map(|variant| phone::CrewVariant {
                group: name_of(&variant.group),
                index: variant.index,
                of: variant.of,
            }),
            forked_from: task.forked_from.clone(),
            review: task.review.as_ref().map(review),
            standing: task.standing.map(words::standing),
            hand_in: task
                .hand_in
                .as_ref()
                .map(|hand_in| self.hand_in(hand_in, places)),
            last_tool_at: task.last_tool.as_ref().map(|tool| tool.at),
            last_output_at: task.last_output_at,
            build_queue: task.build_queue,
            is_restricted: task.is_restricted,
            scope: task.scope.iter().take(MAX_CREW_SCOPE).map(&path).collect(),
            overlaps: task.overlaps.iter().take(MAX_CREW_SCOPE).cloned().collect(),
            outside_scope: task
                .outside_scope
                .iter()
                .take(MAX_CREW_SCOPE)
                .map(&path)
                .collect(),
        }
    }

    /// What a wait gained: the reason as it is, its place in the queue, and its condition.
    pub(super) fn wait_more(
        &self,
        task: &local::CrewTask,
        wait: &local::CrewWait,
        mut shown: phone::CrewWait,
    ) -> phone::CrewWait {
        shown.actual_reason = Some(words::wait_as_is(wait.reason));
        shown.position = wait.position;
        shown.queue = wait.queue;
        shown.holders = wait
            .holders
            .iter()
            .take(MAX_CREW_HOLDERS)
            .cloned()
            .collect();
        shown.eta = wait.eta;
        shown.condition = wait
            .condition
            .as_ref()
            .map(|condition| self.condition(&task.project, task.worktree.as_deref(), condition));
        shown.watch = wait.watch.clone();
        shown
    }

    /// What Claude Manager asked, and the command it asks to run, verbatim.
    pub(super) fn question_more(
        question: &local::CrewQuestion,
        mut shown: phone::CrewQuestion,
    ) -> phone::CrewQuestion {
        shown.kind = question.kind.map(words::question_kind);
        shown.command = question
            .command
            .as_deref()
            .filter(|_| question.kind == Some(local::CrewQuestionKind::Command))
            .map(phone::CrewCommandText::of);
        shown
    }

    pub(super) fn hand_in(
        &self,
        hand_in: &local::CrewHandIn,
        places: &Places,
    ) -> phone::CrewHandIn {
        let local::CrewHandIn {
            state,
            id,
            position,
            reason,
            commit,
            merged_commit,
            by_hand,
            is_released,
            at,
            checked_at,
        } = hand_in;
        phone::CrewHandIn {
            state: words::hand_in_state(*state),
            id: id.as_deref().map(|id| places.plain(id, MAX_ID_BYTES)),
            position: *position,
            reason: reason
                .as_deref()
                .map(|reason| places.plain(reason, CREW_LINE_BYTES)),
            commit: commit.as_deref().map(name_of),
            merged_commit: merged_commit.as_deref().map(name_of),
            by_hand: *by_hand,
            is_released: *is_released,
            at: *at,
            checked_at: *checked_at,
        }
    }

    pub(super) fn report_card(
        &self,
        task: &local::CrewTask,
        card: &local::CrewReportCard,
        places: &Places,
    ) -> phone::CrewReportCard {
        let local::CrewReportCard {
            standing,
            conclusion,
            evidence,
            next_step,
            for_lead,
            for_boss,
            verdict,
            comments,
            files,
            at,
        } = card;
        let path = |path: &String| self.relative(&task.project, task.worktree.as_deref(), path);
        let line = |text: &String| places.line(text, CREW_LINE_BYTES);
        phone::CrewReportCard {
            standing: words::standing(*standing),
            conclusion: line(conclusion),
            evidence: evidence
                .iter()
                .take(MAX_CREW_EVIDENCE)
                .map(|evidence| {
                    if is_link(evidence) {
                        places.plain(evidence, CREW_PATH_BYTES)
                    } else {
                        path(evidence)
                    }
                })
                .collect(),
            next_step: next_step.as_ref().map(line),
            for_lead: for_lead.as_ref().map(line),
            for_boss: for_boss.as_ref().map(line),
            verdict: verdict.map(words::verdict),
            comments: u32::try_from(comments.len()).unwrap_or(u32::MAX),
            files: files
                .iter()
                .take(MAX_CREW_REPORT_FILES)
                .map(&path)
                .collect(),
            at: *at,
        }
    }

    /// What a phone with `crew2` reads of it; a phone with `crew3` reads it whole.
    pub(crate) fn watch(&self, watch: &local::CrewWatch) -> phone::CrewWatch {
        self.shown_to_crew2(self.watch_made(watch))
    }

    fn watch_made(&self, watch: &local::CrewWatch) -> phone::CrewWatch {
        let local::CrewWatch {
            id,
            project,
            goal,
            task,
            condition,
            note,
            deadline,
            state,
            detail,
            at,
            ended_at,
        } = watch;
        let worktree = task
            .as_deref()
            .and_then(|task| self.crew.open_view(task))
            .and_then(|task| task.worktree);
        let places = self.places_in(project).and_worktree(worktree.as_deref());
        phone::CrewWatch {
            id: id.clone(),
            project: project.clone(),
            goal: goal.clone(),
            task: task.clone(),
            condition: self.condition(project, worktree.as_deref(), condition),
            note: note
                .as_deref()
                .map(|note| places.line(note, CREW_LINE_BYTES)),
            deadline: *deadline,
            state: words::watch_state(*state),
            detail: detail
                .as_deref()
                .map(|detail| places.plain(detail, CREW_LINE_BYTES)),
            at: *at,
            ended_at: *ended_at,
        }
    }

    pub(super) fn condition(
        &self,
        project: &str,
        worktree: Option<&str>,
        condition: &local::CrewCondition,
    ) -> phone::CrewCondition {
        match condition {
            local::CrewCondition::Time { at } => phone::CrewCondition::Time { at: *at },
            local::CrewCondition::File { path } => phone::CrewCondition::File {
                path: self.relative(project, worktree, path),
            },
            local::CrewCondition::Log { path, contains } => phone::CrewCondition::Log {
                path: self.relative(project, worktree, path),
                contains: self
                    .places_in(project)
                    .and_worktree(worktree)
                    .line(contains, CREW_LINE_BYTES),
            },
            local::CrewCondition::Process { pid } => phone::CrewCondition::Process { pid: *pid },
            local::CrewCondition::Job { job } => phone::CrewCondition::Job {
                job: super::work::job_id(job),
            },
            // A phone without `crew3` reads them as one, named together (`ForCrew2Phone`).
            local::CrewCondition::Files { paths } => phone::CrewCondition::Files {
                paths: paths
                    .iter()
                    .take(MAX_CREW_CONDITION_FILES)
                    .map(|path| self.relative(project, worktree, path))
                    .collect(),
            },
            // A phone without `crew4` reads it as a wait it does not know.
            local::CrewCondition::Answer { .. } if !self.crew4 => phone::CrewCondition::Unknown,
            local::CrewCondition::Answer { thread, from } => phone::CrewCondition::Answer {
                thread: name_of(thread),
                from: from.clone(),
            },
        }
    }

    /// `path` relative to the worktree or project folder it is in; elsewhere, its last name.
    pub(crate) fn relative(&self, project: &str, worktree: Option<&str>, path: &str) -> String {
        let is_absolute = path.starts_with(['/', '\\', '~'])
            || path.as_bytes().get(1).is_some_and(|byte| *byte == b':');
        if !is_absolute {
            return Places::default().line(path, CREW_PATH_BYTES);
        }
        let within = worktree
            .into_iter()
            .map(str::to_owned)
            .chain(self.crew.folders_of(project))
            .find_map(|root| inside(path, &root).map(str::to_owned));
        match within {
            Some(rest) => cm_chat_proto::limits::cut_bytes(&rest, CREW_PATH_BYTES).to_owned(),
            None => self.places().plain(path, CREW_PATH_BYTES),
        }
    }
}

fn review(review: &local::CrewReview) -> phone::CrewReview {
    phone::CrewReview {
        of: review.of.clone(),
        round: review.round,
        verdict: review.verdict.map(words::verdict),
        is_sent_back: review.is_sent_back,
    }
}

fn is_link(text: &str) -> bool {
    text.starts_with("https://") || text.starts_with("http://")
}

/// What of `path` is below `root`, either way a path is written.
fn inside<'a>(path: &'a str, root: &str) -> Option<&'a str> {
    let root = root.trim_end_matches(['/', '\\']);
    if root.len() < 2 {
        return None;
    }
    let rest = path
        .strip_prefix(root)
        .or_else(|| {
            let forward = root.replace('\\', "/");
            path.strip_prefix(forward.as_str())
        })?
        .strip_prefix(['/', '\\'])?;
    (!rest.is_empty()).then_some(rest)
}
