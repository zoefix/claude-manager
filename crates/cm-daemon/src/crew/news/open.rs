//! A goal's open items, built from what Claude Manager keeps (`docs/crew.md`): its lead gets them
//! as it starts, and again after its context was compacted or cleared.

use cm_proto::{
    CrewAsk, CrewAskKind, CrewCondition, CrewHandInState, CrewLanding, CrewLandingState, CrewNext,
    CrewOutcome, CrewPost, CrewQuestionKind, CrewQuestionTo, CrewStanding, CrewTask, CrewTaskState,
    CrewThread, CrewWaitReason, CrewWatch, CrewWatchState, TeamLineupState,
};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::board_lines::{decision_line, thread_line};
use super::text::{boundary, stop_words};
use crate::crew::Crew;
use crate::crew::board::record::word;
use crate::crew::waits::condition_words;

/// Most bytes of the list.
const MAX_BYTES: usize = 6 * 1024;
const MAX_TITLE_CHARS: usize = 60;

impl Crew {
    /// What is open in `goal`, one thing a line, grouped by whose move it is; empty when nothing
    /// is.
    pub(in crate::crew) async fn open_items_text(&self, goal: &str) -> String {
        let Ok(view) = self.goal_view(goal) else {
            return String::new();
        };
        let mut tasks: Vec<CrewTask> = {
            let state = self.state();
            state
                .tasks
                .values()
                .filter(|task| task.goal == goal && task.state != CrewTaskState::Closed)
                .map(|task| task.view(state.about(task, self.is_live(&task.worker))))
                .collect()
        };
        tasks.sort_by(|left, right| left.since.cmp(&right.since).then(left.id.cmp(&right.id)));
        let (project, wanted) = (view.project.clone(), goal.to_owned());
        let lineups: Vec<Timestamp> = self
            .store
            .call(move |store| store.crew_lineups(&project, Timestamp::now()))
            .await
            .map(|records| {
                records
                    .into_iter()
                    .filter(|record| {
                        record.goal == wanted && record.state == word(&TeamLineupState::Pending)
                    })
                    .map(|record| record.created_at)
                    .collect()
            })
            .unwrap_or_default();
        let watches: Vec<CrewWatch> = self
            .watches(&view.project)
            .await
            .unwrap_or_default()
            .into_iter()
            .filter(|watch| {
                watch.goal == goal && watch.task.is_none() && watch.state == CrewWatchState::Pending
            })
            .collect();
        compose(&Open {
            tasks,
            asks: view.asks,
            lineups,
            // A project with its own queue lands nothing here.
            landing: view.landing.filter(|_| !self.goal_hands_in(goal)),
            watches,
            threads: self.passed_threads(goal).await,
            decisions: self.board_decisions(goal),
        })
    }
}

struct Open {
    tasks: Vec<CrewTask>,
    asks: Vec<CrewAsk>,
    lineups: Vec<Timestamp>,
    landing: Option<CrewLanding>,
    watches: Vec<CrewWatch>,
    /// Board threads passed up to the lead or the person, the oldest first.
    threads: Vec<CrewThread>,
    /// The goal's pinned decisions, newest first.
    decisions: Vec<CrewPost>,
}

fn compose(open: &Open) -> String {
    let mark = boundary();
    let (mut yours, mut persons, mut under_way) = (Vec::new(), Vec::new(), Vec::new());
    for task in &open.tasks {
        let line = task_line(task, &open.tasks);
        match task.next {
            CrewNext::Lead => yours.push(line),
            CrewNext::You => persons.push(line),
            CrewNext::Itself | CrewNext::Member | CrewNext::Nobody => under_way.push(line),
        }
    }
    for thread in &open.threads {
        let line = thread_line(thread, &mark);
        if thread.is_for_you {
            persons.push(line);
        } else {
            yours.push(line);
        }
    }
    for ask in &open.asks {
        persons.push(ask_line(ask, &mark));
    }
    for made in &open.lineups {
        persons.push(format!("- a lineup you proposed (since {})", at(*made)));
    }
    if let Some(landing) = &open.landing {
        let into = &landing.into;
        match landing.state {
            CrewLandingState::Open if landing.ahead > 0 => yours.push(format!(
                "- the goal's branch is {} commits ahead of {into}, not landed",
                landing.ahead
            )),
            CrewLandingState::Blocked => persons.push(format!(
                "- landing into {into} is blocked{}",
                landing
                    .problem
                    .map(|problem| format!(" ({})", word(&problem)))
                    .unwrap_or_default()
            )),
            CrewLandingState::Landing => under_way.push(format!("- landing into {into}")),
            CrewLandingState::Open | CrewLandingState::Landed => {}
        }
    }
    let watching = open.watches.iter().map(watch_line).collect();
    let decisions = open
        .decisions
        .iter()
        .map(|post| decision_line(post, &mark))
        .collect();
    listed(
        &[
            ("Your move:", yours),
            ("The person's move:", persons),
            ("Under way:", under_way),
            ("You watch:", watching),
            ("Decisions pinned on the board (keep to them):", decisions),
        ],
        MAX_BYTES,
    )
}

/// The sections that hold anything, as many lines as fit in `max` bytes.
pub(super) fn listed(sections: &[(&str, Vec<String>)], max: usize) -> String {
    let total: usize = sections.iter().map(|(_, lines)| lines.len()).sum();
    let mut text = String::new();
    let mut told = 0;
    'sections: for (head, lines) in sections {
        for (index, line) in lines.iter().enumerate() {
            let head = if index == 0 {
                format!("{head}\n")
            } else {
                String::new()
            };
            // Room is kept for the line that says how many more there are.
            if text.len() + head.len() + line.len() + 1 > max - 80 {
                break 'sections;
            }
            text.push_str(&head);
            text.push_str(line);
            text.push('\n');
            told += 1;
        }
    }
    if told < total {
        text.push_str(&format!(
            "…and {} more: `tasks` lists them all.\n",
            total - told
        ));
    }
    text.truncate(text.trim_end().len());
    text
}

pub(super) fn task_line(task: &CrewTask, tasks: &[CrewTask]) -> String {
    let mut parts = vec![state_words(task)];
    if let Some(review) = &task.review {
        let verdict = review
            .verdict
            .map(|verdict| format!(", verdict {}", word(&verdict)))
            .unwrap_or_default();
        let fix = if review.is_sent_back {
            ", waits for the fix"
        } else {
            ""
        };
        parts.push(format!("reviews {}{verdict}{fix}", review.of));
    }
    let reviewer = tasks.iter().find(|other| {
        other
            .review
            .as_ref()
            .is_some_and(|review| review.of == task.id && review.is_sent_back)
    });
    if let Some(reviewer) = reviewer {
        parts.push(format!("its fix goes back to {}", reviewer.id));
    }
    if let Some(variant) = &task.variant {
        parts.push(format!("variant {} of {}", variant.index, variant.of));
    }
    if let Some(hand_in) = &task.hand_in
        && hand_in.state != CrewHandInState::Withdrawn
    {
        parts.push(format!("hand-in {}", word(&hand_in.state)));
    }
    format!(
        "- {} “{}” ({}): {}; since {}",
        task.id,
        crate::team::stream::clean(&task.title, MAX_TITLE_CHARS),
        task.member_name,
        parts.join(", "),
        at(task.since)
    )
}

fn state_words(task: &CrewTask) -> String {
    match task.state {
        CrewTaskState::Waiting => waiting_words(task),
        CrewTaskState::Working => "working".to_owned(),
        CrewTaskState::Asking => match &task.question {
            Some(question) if question.kind == Some(CrewQuestionKind::Command) => {
                match question.passed_on {
                    Some(_) => "asks to run a command, which the person decides too (read it)",
                    None => "asks to run a command (read it)",
                }
                .to_owned()
            }
            Some(question) if question.to == CrewQuestionTo::You => "asks the person".to_owned(),
            _ => "asks".to_owned(),
        },
        CrewTaskState::Done => match task.standing {
            Some(CrewStanding::Unverified) => "done, not verified",
            Some(CrewStanding::WaitingExternal) => "waits for something outside it",
            Some(CrewStanding::NeedsDecision) => "needs a decision",
            Some(CrewStanding::Failed) => "could not do it",
            None if task.outcome == Some(CrewOutcome::Failed) => "could not do it",
            Some(CrewStanding::Done) | None => "done",
        }
        .to_owned(),
        CrewTaskState::Stopped => match &task.stop {
            Some(stop) => format!("stopped ({})", stop_words(&word(&stop.reason))),
            None => "stopped".to_owned(),
        },
        CrewTaskState::Closed => "closed".to_owned(),
    }
}

fn waiting_words(task: &CrewTask) -> String {
    let Some(wait) = &task.wait else {
        return "waiting to start".to_owned();
    };
    let until = wait
        .until
        .map(|until| format!(" until {}", at(until)))
        .unwrap_or_default();
    let tasks = wait.tasks.join(", ");
    match wait.reason {
        CrewWaitReason::Dependency => format!("waiting for {tasks}"),
        CrewWaitReason::HandIn => format!("waiting for {tasks} to be merged"),
        CrewWaitReason::Seat => "waiting for a seat".to_owned(),
        CrewWaitReason::Resting => format!("waiting while its worker rests{until}"),
        CrewWaitReason::Quota => format!("waiting, its worker's limit is nearly used{until}"),
        CrewWaitReason::Memory => "waiting for room on this computer".to_owned(),
        CrewWaitReason::Capacity => format!(
            "waiting for capacity {}",
            wait.capacity.as_deref().unwrap_or_default()
        ),
        CrewWaitReason::Paused => "waiting, all work is paused".to_owned(),
        CrewWaitReason::Folder => "waiting for a folder the person must give".to_owned(),
        CrewWaitReason::Chats => match (wait.position, wait.queue) {
            (Some(position), Some(queue)) => {
                format!("waiting for a free conversation, {position} of {queue} in line")
            }
            _ => "waiting for a free conversation".to_owned(),
        },
        CrewWaitReason::Condition => match &wait.condition {
            Some(condition) => format!("waiting for {}{until}", condition_words(condition)),
            None => format!("waiting for what it watches{until}"),
        },
    }
}

pub(super) fn ask_line(ask: &CrewAsk, mark: &str) -> String {
    match (ask.kind, &ask.task) {
        (CrewAskKind::Report, Some(task)) => format!(
            "- for the person, from {task}'s report (since {}):\n<data {mark}>\n{}\n</data {mark}>",
            at(ask.at),
            ask.text.replace(mark, "·")
        ),
        (CrewAskKind::NewGoal, _) => format!(
            "- the person was told another goal's pilot opened this one (since {}); they may rename or archive it",
            at(ask.at)
        ),
        _ => {
            let mut since = at(ask.at);
            if !ask.urgency.is_normal() {
                since = format!("{since}, {}", word(&ask.urgency));
            }
            if let Some(due) = ask.due {
                since = format!("{since}, due {}", at(due));
            }
            format!("- you asked with ask_user (since {since}): “{}”", ask.text)
        }
    }
}

pub(super) fn watch_line(watch: &CrewWatch) -> String {
    let what = match &watch.condition {
        CrewCondition::Time { at: time } => format!("the time {}", at(*time)),
        CrewCondition::File { path } => format!("the file {path} appears or changes"),
        CrewCondition::Files { paths } => {
            format!("one of the files {} appears or changes", paths.join(", "))
        }
        CrewCondition::Log { path, contains } => format!("{path} contains “{contains}”"),
        CrewCondition::Process { pid } => format!("process {pid} ends"),
        CrewCondition::Job { job } => format!("job {job} ends"),
        CrewCondition::Answer { thread, .. } => format!("the answer in board thread {thread}"),
    };
    let note = watch
        .note
        .as_deref()
        .map(|note| {
            format!(
                "; your note: {}",
                crate::team::stream::clean(note, MAX_TITLE_CHARS * 2)
            )
        })
        .unwrap_or_default();
    format!(
        "- {}: {what} (until {}){note}",
        watch.id,
        at(watch.deadline)
    )
}

pub(super) fn at(time: Timestamp) -> String {
    time.to_zoned(TimeZone::system())
        .strftime("%m-%d %H:%M")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_list_is_cut_and_says_how_many_more_there_are() {
        let lines: Vec<String> = (0..200)
            .map(|number| format!("- t{number:04} {}", "長".repeat(20)))
            .collect();
        let text = listed(
            &[
                ("Your move:", lines),
                ("The person's move:", vec!["- a lineup".to_owned()]),
                ("Under way:", Vec::new()),
                ("You watch:", Vec::new()),
            ],
            MAX_BYTES,
        );
        assert!(text.len() <= MAX_BYTES, "{}", text.len());
        assert!(text.starts_with("Your move:\n- t0000"));
        let told = text.matches("\n- t").count();
        let end = format!("…and {} more: `tasks` lists them all.", 201 - told);
        assert!(text.ends_with(&end), "{text}");
        assert!(!text.contains("The person's move"));
    }

    #[test]
    fn nothing_open_is_nothing_said() {
        let open = Open {
            tasks: Vec::new(),
            asks: Vec::new(),
            lineups: Vec::new(),
            landing: None,
            watches: Vec::new(),
            threads: Vec::new(),
            decisions: Vec::new(),
        };
        assert_eq!(compose(&open), "");
    }
}
