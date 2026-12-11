//! What the third phone version reads of 協作 (remote.md, 第三期契約) that no older one does: a
//! goal's handover page and flow, a project's dashboard and decisions. Only a phone given `crew3`
//! asks for any of them. What a model or a command wrote is read as untrusted words.

use cm_proto as local;
use cm_remote::api as phone;
use cm_remote::api::limits::{
    CREW_ASK_BYTES, CREW_ASK_OPTION_BYTES, CREW_HANDOVER_NOTE_BYTES, CREW_LINE_BYTES,
    MAX_CREW_ASK_OPTIONS, MAX_CREW_HANDOVER_NOTES, MAX_CREW_METRICS,
};
use serde_json::Number;

use super::{View, name_of, words};

/// Longest metric key, label and unit, in characters, as the computer keeps them.
const MAX_METRIC_KEY_CHARS: usize = 40;
const MAX_METRIC_LABEL_CHARS: usize = 40;
const MAX_METRIC_UNIT_CHARS: usize = 12;
/// Days of a metric's trend, and problems of one run.
const MAX_METRIC_DAYS: usize = 30;
const MAX_PROBLEMS: usize = 8;
/// What each list of a handover page holds at most beside its tasks.
const MAX_LISTED: usize = 50;

impl View {
    /// A goal's handover page whole; the method leaves tasks out until it fits.
    pub(crate) fn handover(&self, page: &local::CrewHandover) -> phone::CrewHandover {
        let local::CrewHandover {
            goal,
            at,
            tasks,
            watches,
            jobs,
            asks,
            answered,
            merged,
            notes,
            planned,
            // The board is not on the phone yet (`docs/crew-board.md`, 第二期).
            threads: _,
            decisions: _,
        } = page;
        let places = match self.crew.goal_view(goal) {
            Ok(found) => self.places_of_goal(&found.project, &found.folder),
            Err(_) => self.places(),
        };
        phone::CrewHandover {
            goal: goal.clone(),
            at: *at,
            tasks: tasks
                .iter()
                .map(|task| phone::CrewTask {
                    notes: phone::CrewTaskNotes::default(),
                    ..self.task(task)
                })
                .collect(),
            more: None,
            watches: watches
                .iter()
                .take(MAX_LISTED)
                .map(|watch| self.watch(watch))
                .collect(),
            // As `crew.jobs` reads them, without where each runs on this computer.
            jobs: jobs
                .iter()
                .take(MAX_LISTED)
                .map(|job| phone::CrewJob {
                    pid: None,
                    ..self.job(job)
                })
                .collect(),
            asks: asks
                .iter()
                .take(MAX_LISTED)
                .map(|ask| self.ask(ask, &places))
                .collect(),
            answered: answered
                .iter()
                .take(MAX_LISTED)
                .map(|answer| phone::CrewHandoverAnswer {
                    id: answer.id.clone(),
                    kind: words::ask_kind(answer.kind),
                    text: places.line(&answer.text, CREW_ASK_BYTES),
                    answer: answer
                        .answer
                        .as_deref()
                        .map(|said| places.line(said, CREW_ASK_BYTES)),
                    at: answer.at,
                })
                .collect(),
            merged: merged
                .iter()
                .take(MAX_LISTED)
                .map(|merge| phone::CrewHandoverMerge {
                    task: merge.task.clone(),
                    title: places.line(&merge.title, CREW_LINE_BYTES),
                    member_name: name_of(&merge.member_name),
                    at: merge.at,
                })
                .collect(),
            // A model's words: lines that look like they hold a secret go.
            notes: notes
                .iter()
                .take(MAX_CREW_HANDOVER_NOTES)
                .map(|note| phone::CrewHandoverNote {
                    text: places.said(&note.text, CREW_HANDOVER_NOTE_BYTES),
                    by: name_of(&note.by),
                    at: note.at,
                    cause: words::handover_as_is(note.cause),
                })
                .collect(),
            planned: planned.as_ref().map(|plan| phone::CrewHandoverPlan {
                cause: words::handover_as_is(plan.cause),
                since: plan.since,
                is_asked: plan.is_asked,
                until: plan.until,
                to: plan.to.as_deref().map(name_of),
            }),
        }
    }

    pub(crate) fn flow(flow: &local::CrewFlow) -> phone::CrewFlow {
        let local::CrewFlow {
            goal,
            landed_today,
            landed_yesterday,
            queue,
            queue_since,
            branch,
            stages,
        } = flow;
        phone::CrewFlow {
            goal: goal.clone(),
            landed_today: *landed_today,
            landed_yesterday: *landed_yesterday,
            queue: *queue,
            queue_since: *queue_since,
            branch: branch.map(|branch| phone::CrewBranchHealth {
                state: words::branch_state(branch.state),
                at: branch.at,
            }),
            stages: stages
                .iter()
                .map(|stage| phone::CrewFlowStage {
                    step: words::flow_step(stage.step),
                    count: stage.count,
                    oldest: stage.oldest,
                })
                .collect(),
        }
    }

    /// What the command printed is the command's: each word of it is read as untrusted.
    pub(crate) fn dashboard(&self, dashboard: &local::CrewDashboard) -> phone::CrewDashboard {
        let local::CrewDashboard {
            project,
            has_command,
            metrics,
            status,
            read_at,
            checked_at,
            problems,
            is_checking,
        } = dashboard;
        let places = self.places_in(project);
        phone::CrewDashboard {
            project: project.clone(),
            has_command: *has_command,
            metrics: metrics
                .iter()
                .filter_map(|metric| {
                    Some(phone::CrewMetric {
                        key: places.plain_line(&metric.key, MAX_METRIC_KEY_CHARS),
                        label: places.plain_line(&metric.label, MAX_METRIC_LABEL_CHARS),
                        value: Number::from_f64(metric.value)?,
                        unit: metric
                            .unit
                            .as_deref()
                            .map(|unit| places.plain_line(unit, MAX_METRIC_UNIT_CHARS)),
                        better: metric.better.map(words::metric_better),
                        days: metric
                            .days
                            .iter()
                            .rev()
                            .take(MAX_METRIC_DAYS)
                            .rev()
                            .filter_map(|day| {
                                Some(phone::CrewMetricDay {
                                    day: day.day.to_string(),
                                    value: Number::from_f64(day.value)?,
                                })
                            })
                            .collect(),
                    })
                })
                .take(MAX_CREW_METRICS)
                .collect(),
            status: status.map(words::dashboard_status),
            read_at: *read_at,
            checked_at: *checked_at,
            problems: problems
                .iter()
                .take(MAX_PROBLEMS)
                .map(|problem| phone::CrewDashboardProblem {
                    kind: words::dashboard_problem(problem.kind),
                    code: problem.code,
                    metric: problem.metric,
                    fault: problem.fault.map(words::metric_fault),
                    count: problem.count,
                    detail: problem
                        .detail
                        .as_deref()
                        .map(|detail| places.plain(detail, CREW_LINE_BYTES)),
                })
                .collect(),
            is_checking: *is_checking,
        }
    }

    pub(crate) fn decision(&self, decision: &local::CrewDecision) -> phone::CrewDecision {
        let local::CrewDecision {
            id,
            goal,
            title,
            task,
            kind,
            text,
            options,
            recommended,
            urgency,
            due,
            answer,
            by,
            asked_at,
            at,
        } = decision;
        let places = match self.crew.goal_view(goal) {
            Ok(found) => self.places_of_goal(&found.project, &found.folder),
            Err(_) => self.places(),
        };
        phone::CrewDecision {
            id: id.clone(),
            goal: goal.clone(),
            title: places.line(title, CREW_LINE_BYTES),
            task: task.clone(),
            kind: words::ask_kind(*kind),
            text: places.line(text, CREW_ASK_BYTES),
            options: options
                .iter()
                .take(MAX_CREW_ASK_OPTIONS)
                .map(|option| places.line(option, CREW_ASK_OPTION_BYTES))
                .collect(),
            recommended: recommended
                .as_deref()
                .map(|option| places.line(option, CREW_ASK_OPTION_BYTES)),
            urgency: (!urgency.is_normal()).then(|| words::urgency(*urgency)),
            due: *due,
            answer: answer
                .as_deref()
                .map(|said| places.line(said, CREW_ASK_BYTES)),
            by: words::speaker(*by),
            asked_at: *asked_at,
            at: *at,
        }
    }
}
