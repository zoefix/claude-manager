//! What a notification of 協作 is about, read from the crew as it stands when it goes: its title,
//! its ids, what it waits for and the words that go with it.

use cm_chat_proto::{ChatRef, Provider};
use cm_proto::{
    CrewAskKind, CrewDueStage, CrewGoal, CrewNext, CrewQuestionKind, CrewTask, CrewTaskState,
    CrewWaitReason, TeamMemberRef,
};
use cm_remote::api::CrewGoalNeed;
use cm_remote::{PushCrewNeed, PushTrigger};

use super::crew::Subject;
use super::crew_alerts::Alert;
use super::crew_news::waits_for_records;
use super::crew_words::{Own, command_waits};
use crate::remote::crew::view::{View, account, need_of};

/// Whose account a notification names, and which of its two it is about.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Whose {
    pub(crate) account: [u8; 16],
    pub(crate) provider: Provider,
}

impl Whose {
    fn of(worker: &TeamMemberRef) -> Self {
        let provider = worker.provider().map(cm_proto::provider::wire);
        Self {
            account: account_bytes(worker.account()),
            provider: provider.unwrap_or_default(),
        }
    }
}

/// What a notification says, before the phone has its say.
pub(crate) struct Said {
    pub(crate) title: String,
    pub(crate) whose: Whose,
    project: String,
    goal: String,
    task: String,
    member: String,
    need: PushCrewNeed,
    words: Option<String>,
    /// What the computer words itself, as `need` does not say it.
    pub(crate) own: Option<Own>,
    /// With it, `title` is the account's name, or empty.
    pub(crate) alert: Option<Alert>,
    /// Whose agent cannot work, where `title` is its account's own name and does not say.
    pub(crate) agent: Option<cm_model::Provider>,
}

/// Every open task that needs the person, and every goal not archived.
pub(crate) fn standing(view: &View) -> (Vec<CrewTask>, Vec<CrewGoal>) {
    let goals = view
        .crew
        .projects()
        .iter()
        .flat_map(|project| view.crew.goals(&project.id).unwrap_or_default())
        .filter(|goal| !goal.is_archived)
        .collect();
    (view.crew.needing_person(), goals)
}

pub(crate) fn is_member(view: &View, worker: &TeamMemberRef) -> bool {
    view.crew.projects().iter().any(|project| {
        project
            .members
            .iter()
            .any(|member| member.worker == *worker)
    })
}

/// The conversation that shows what `subject` is about, while it runs.
pub(crate) fn chat_of(view: &View, subject: &Subject) -> Option<ChatRef> {
    match subject {
        Subject::Task(id) => view.crew.open_view(id)?.chat,
        Subject::Goal(id) | Subject::Reply(id) | Subject::Decision(id) | Subject::Thread(id) => {
            view.crew.goal_view(id).ok()?.chat
        }
        Subject::Worker(_) | Subject::Alert(_) => None,
    }
}

fn account_bytes(id: Option<cm_model::InstanceId>) -> [u8; 16] {
    id.map_or([0; 16], |id| account(id).as_uuid().into_bytes())
}

/// What a notification about `subject` says now; `None` once there is nothing to say.
pub(crate) fn said_of(view: &View, subject: &Subject, line: Option<&str>) -> Option<Said> {
    match subject {
        Subject::Task(id) => {
            let task = view.crew.open_view(id)?;
            let need = task_need(&task)?;
            let shown = view.task(&task);
            // A command is read whole only at the computer: nothing of it, nor of why, goes out.
            let is_command = need == PushCrewNeed::Question
                && task
                    .question
                    .as_ref()
                    .is_some_and(|question| question.kind == Some(CrewQuestionKind::Command));
            Some(Said {
                title: shown.title,
                whose: Whose::of(&task.worker),
                project: task.project,
                goal: task.goal,
                task: task.id,
                member: task.member_name,
                need,
                words: shown
                    .question
                    .filter(|_| need == PushCrewNeed::Question && !is_command)
                    .map(|question| question.text.text),
                own: is_command.then_some(Own::Command),
                alert: None,
                agent: None,
            })
        }
        // Only that a thread waits: nothing of what was posted goes out.
        Subject::Thread(id) => {
            let goal = view.crew.goal_view(id).ok()?;
            if goal.is_archived {
                return None;
            }
            let lead = goal.lead.as_ref().map(|lead| Whose::of(&lead.worker));
            Some(Said {
                title: view.goal(&goal).title,
                whose: lead.unwrap_or_default(),
                project: goal.project,
                goal: goal.id,
                task: String::new(),
                member: String::new(),
                need: PushCrewNeed::Thread,
                words: None,
                own: Some(Own::Thread),
                alert: None,
                agent: None,
            })
        }
        Subject::Decision(id) => {
            let goal = view.crew.goal_view(id).ok()?;
            if goal.is_archived {
                return None;
            }
            let has_ask = |kind| goal.asks.iter().any(|ask| ask.kind == kind);
            let is_reminded = |stage| {
                goal.asks
                    .iter()
                    .any(|ask| ask.reminded.is_some_and(|reminded| reminded.stage == stage))
            };
            let own = if is_reminded(CrewDueStage::Overdue) {
                Own::Overdue
            } else if is_reminded(CrewDueStage::Soon) {
                Own::DueSoon
            } else if goal.card_since.is_some() {
                Own::Card
            } else if has_ask(CrewAskKind::Question) {
                Own::Asked
            } else if has_ask(CrewAskKind::Report) {
                Own::Report
            } else if has_ask(CrewAskKind::NewGoal) {
                Own::NewGoal
            } else {
                Own::Lineup
            };
            let lead = goal.lead.as_ref().map(|lead| Whose::of(&lead.worker));
            Some(Said {
                title: view.goal(&goal).title,
                whose: lead.unwrap_or_default(),
                project: goal.project,
                goal: goal.id,
                task: String::new(),
                member: String::new(),
                need: decision_need(own),
                words: None,
                own: Some(own),
                alert: None,
                agent: None,
            })
        }
        Subject::Alert(alert) => {
            if !concerns_crew(view, *alert) {
                return None;
            }
            let id = alert.account();
            Some(Said {
                title: id
                    .and_then(|id| view.crew.account_name(id))
                    .unwrap_or_default(),
                whose: Whose {
                    account: account_bytes(id),
                    ..Whose::default()
                },
                project: String::new(),
                goal: String::new(),
                task: String::new(),
                member: String::new(),
                need: PushCrewNeed::Worker,
                words: None,
                own: None,
                alert: Some(*alert),
                agent: None,
            })
        }
        Subject::Goal(id) | Subject::Reply(id) => {
            let goal = view.crew.goal_view(id).ok()?;
            let is_reply = matches!(subject, Subject::Reply(_));
            let need = match need_of(&goal) {
                Some(need) => goal_need(need),
                None if is_reply => PushCrewNeed::NoLead,
                // Told as it took too long, though something else of the goal changed since.
                None if waits_for_records(&goal) => PushCrewNeed::NoLead,
                None => return None,
            };
            if is_reply && goal.is_archived {
                return None;
            }
            let lead = goal.lead.as_ref().map(|lead| Whose::of(&lead.worker));
            let places = view.places_of_goal(&goal.project, &goal.folder);
            Some(Said {
                title: view.goal(&goal).title,
                whose: lead.unwrap_or_default(),
                project: goal.project,
                goal: goal.id,
                task: String::new(),
                member: String::new(),
                need,
                words: line.map(|line| places.words(line)),
                own: None,
                alert: None,
                agent: None,
            })
        }
        Subject::Worker(worker) => {
            let name = view.crew.name_of(worker)?;
            let problem = view.crew.problem_of(worker)?;
            let account = worker
                .account()
                .and_then(|account| view.crew.account_name(account));
            let agent = worker
                .provider()
                .filter(|_| account.as_deref() == Some(name.as_str()));
            Some(Said {
                title: name,
                whose: Whose::of(worker),
                project: String::new(),
                goal: String::new(),
                task: String::new(),
                member: String::new(),
                need: worker_need(problem),
                words: None,
                own: None,
                alert: None,
                agent,
            })
        }
    }
}

/// Whether a goal that is not archived may be touched by `alert`: for an account's Linux, a goal
/// of a project that account is a member of.
fn concerns_crew(view: &View, alert: Alert) -> bool {
    view.crew.projects().iter().any(|project| {
        let is_concerned = match alert {
            Alert::LinuxStopped(account) => project
                .members
                .iter()
                .any(|member| member.worker.account() == Some(account)),
            Alert::Crashed | Alert::GitGuard(_) | Alert::FilesLow => true,
        };
        is_concerned
            && view
                .crew
                .goals(&project.id)
                .unwrap_or_default()
                .iter()
                .any(|goal| !goal.is_archived)
    })
}

/// What `said` is told as, to a phone in `language`.
pub(crate) fn trigger_of<'a>(subject: &Subject, said: &'a Said, language: &str) -> PushTrigger<'a> {
    match subject {
        Subject::Task(_) => PushTrigger::CrewTask {
            project: &said.project,
            goal: &said.goal,
            task: &said.task,
            member: &said.member,
            need: said.need,
            question: match said.own {
                Some(Own::Command) => Some(command_waits(language)),
                _ => said.words.as_deref(),
            },
        },
        Subject::Goal(_) | Subject::Decision(_) | Subject::Thread(_) => PushTrigger::CrewGoal {
            project: &said.project,
            goal: &said.goal,
            need: said.need,
        },
        Subject::Alert(_) => PushTrigger::NeedsYou,
        Subject::Reply(_) => PushTrigger::CrewReply {
            project: &said.project,
            goal: &said.goal,
            summary: said.words.as_deref(),
        },
        Subject::Worker(_) => PushTrigger::CrewWorker { need: said.need },
    }
}

pub(crate) fn task_need(task: &CrewTask) -> Option<PushCrewNeed> {
    if task.next != CrewNext::You {
        return None;
    }
    let reason = task.wait.as_ref().map(|wait| wait.reason);
    Some(match (task.state, reason) {
        (CrewTaskState::Asking, _) => PushCrewNeed::Question,
        (_, Some(CrewWaitReason::Folder)) => PushCrewNeed::TaskFolder,
        _ => PushCrewNeed::Worker,
    })
}

/// What a goal's decision waits for, as the computer words it: an older phone reads each but a
/// question as any need.
fn decision_need(own: Own) -> PushCrewNeed {
    match own {
        Own::Overdue => PushCrewNeed::AskOverdue,
        Own::DueSoon => PushCrewNeed::AskDueSoon,
        Own::Card => PushCrewNeed::Card,
        Own::Report => PushCrewNeed::Report,
        Own::NewGoal => PushCrewNeed::NewGoal,
        Own::Lineup => PushCrewNeed::Lineup,
        Own::Asked | Own::Command => PushCrewNeed::Question,
        Own::Thread => PushCrewNeed::Thread,
    }
}

pub(crate) fn goal_need(need: CrewGoalNeed) -> PushCrewNeed {
    match need {
        CrewGoalNeed::AskFirst => PushCrewNeed::AskFirst,
        CrewGoalNeed::Menu => PushCrewNeed::Menu,
        CrewGoalNeed::Authorize => PushCrewNeed::Authorize,
        CrewGoalNeed::Folder => PushCrewNeed::GoalFolder,
        CrewGoalNeed::Landing => PushCrewNeed::Landing,
        CrewGoalNeed::NoLead | CrewGoalNeed::Unknown => PushCrewNeed::NoLead,
    }
}

fn worker_need(problem: cm_proto::CrewProblem) -> PushCrewNeed {
    use cm_proto::CrewProblem as Problem;
    match problem {
        Problem::SignedOut => PushCrewNeed::SignedOut,
        Problem::ProgramMissing => PushCrewNeed::ProgramMissing,
        Problem::VersionNotAllowed => PushCrewNeed::VersionNotAllowed,
        Problem::NeedsAuthorization => PushCrewNeed::NeedsAuthorization,
        Problem::CannotStart | Problem::OrgSettings => PushCrewNeed::CannotStart,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notification_says_which_of_an_accounts_two_it_is_about() {
        let id = cm_model::InstanceId::generate();
        let bytes = id.as_uuid().into_bytes();
        for (worker, account, provider) in [
            (TeamMemberRef::Account(id), bytes, Provider::Claude),
            (TeamMemberRef::Codex(id), bytes, Provider::Codex),
            (
                TeamMemberRef::Agent("codex".to_owned()),
                [0; 16],
                Provider::Claude,
            ),
        ] {
            assert_eq!(Whose::of(&worker), Whose { account, provider });
        }
    }

    /// A phone of the third version words a goal's decision as the computer does; an older one
    /// reads each need but a question as one it does not know, and words it as any.
    #[test]
    fn a_decision_says_what_it_waits_for() {
        let needs = [
            (Own::Overdue, PushCrewNeed::AskOverdue),
            (Own::DueSoon, PushCrewNeed::AskDueSoon),
            (Own::Card, PushCrewNeed::Card),
            (Own::Asked, PushCrewNeed::Question),
            (Own::Report, PushCrewNeed::Report),
            (Own::NewGoal, PushCrewNeed::NewGoal),
            (Own::Lineup, PushCrewNeed::Lineup),
            (Own::Thread, PushCrewNeed::Thread),
        ];
        for (own, need) in needs {
            assert_eq!(decision_need(own), need, "{own:?}");
        }
    }
}
