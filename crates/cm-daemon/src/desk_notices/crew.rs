//! What of 協作 waits for the person, a card each, from the inbox of a project (`crew.inbox`):
//! what a member or 駕駛員 asks, what waits for their yes, and what is decided on its own page.

use cm_model::Provider;
use cm_proto::{
    CrewAdvice, CrewAsk, CrewGoal, CrewHandInState, CrewInboxItem, CrewInboxKind, CrewMember,
    CrewPost, CrewPostKind, CrewPosterKind, CrewProblem, CrewProject, CrewQuestion,
    CrewQuestionKind, CrewTask, CrewThread, CrewWaitReason, DeskNoticeAnswer, DeskNoticeBody,
    DeskNoticeGroup, DeskNoticeMember, DeskNoticeMemberCard, DeskNoticeOpenFor, DeskNoticeOption,
    DeskNoticePlace, DeskNoticeQuestion, DeskNoticeReminder, DeskNoticeSource, TeamMemberRef,
};
use jiff::Timestamp;

use super::card::{Card, Owner, account};
use super::chats::{label_speaks_against, shown_label, sign_in};
use super::sight::About;
use super::{allow, text};

/// What is known around an item, as it stands now.
pub(super) struct Around<'a> {
    pub(super) project: &'a CrewProject,
    pub(super) goal: Option<CrewGoal>,
    pub(super) task: Option<CrewTask>,
    /// An item of the board: its thread.
    pub(super) thread: Option<CrewThread>,
    /// The first line of the menu that holds the task's terminal, once known.
    pub(super) menu: Option<String>,
}

pub(super) fn card_of(item: &CrewInboxItem, around: &Around) -> Option<Card> {
    let card = match item.kind {
        CrewInboxKind::SignIn | CrewInboxKind::Authorize | CrewInboxKind::OrgSettings => {
            return Some(trouble_of(item, around));
        }
        CrewInboxKind::Question => question(item, around),
        CrewInboxKind::Approval => approval(item)?,
        CrewInboxKind::Ask => ask(item)?,
        CrewInboxKind::Report => report(item)?,
        CrewInboxKind::Merge => merge(item, around)?,
        CrewInboxKind::HandIn => hand_in(item)?,
        CrewInboxKind::Thread => thread(item, around),
        CrewInboxKind::Lineup
        | CrewInboxKind::Folder
        | CrewInboxKind::LeadMenu
        | CrewInboxKind::ChatCard
        | CrewInboxKind::NewGoal
        | CrewInboxKind::Rule => waits(item),
    };
    let mut card = card.of(source_of(item, around), about(item, around));
    card.notice.opens = opens(item, around);
    card.notice.reminder = reminder(item, around);
    Some(card)
}

fn standing(item: &CrewInboxItem, body: DeskNoticeBody) -> Card {
    Card::standing(
        format!("crew:{}", item.key),
        DeskNoticeGroup::NeedsYou,
        item.at,
        body,
        DeskNoticePlace::App,
    )
}

/// It is decided where all of it shows.
fn waits(item: &CrewInboxItem) -> Card {
    let folder = item.folder.as_ref().map(|folder| folder.path.as_str());
    standing(
        item,
        DeskNoticeBody::Waits {
            what: item.kind,
            text: text::prose_of(folder.or(item.text.as_deref())),
        },
    )
    .only_in_app(DeskNoticeOpenFor::AppOnly)
}

/// A member's own question; one that its program itself asks is answered where it asks.
fn question(item: &CrewInboxItem, around: &Around) -> Card {
    let is_programs = asked_of(around)
        .and_then(|question| question.kind)
        .is_some_and(CrewQuestionKind::is_answered_there);
    if is_programs {
        let worker = around.task.as_ref().map(|task| &task.worker);
        let body = match worker.and_then(TeamMemberRef::provider) {
            // It has no terminal.
            Some(Provider::Codex) => DeskNoticeBody::Waits {
                what: CrewInboxKind::ChatCard,
                text: None,
            },
            Some(Provider::Claude) | None => DeskNoticeBody::Terminal {
                menu: around.menu.clone(),
            },
        };
        return standing(item, body).only_in_app(DeskNoticeOpenFor::AppOnly);
    }
    let answer = item
        .task
        .clone()
        .zip(item.id.clone())
        .map(|(task, question)| DeskNoticeAnswer::CrewQuestion { task, question });
    asks(item, item.text.as_deref().unwrap_or_default(), answer)
}

fn ask(item: &CrewInboxItem) -> Option<Card> {
    let answer = DeskNoticeAnswer::CrewAsk {
        goal: item.goal.clone()?,
        ask: item.id.clone()?,
    };
    Some(asks(item, item.text.as_deref()?, Some(answer)))
}

/// One question with the options it came with.
fn asks(item: &CrewInboxItem, said: &str, answer: Option<DeskNoticeAnswer>) -> Card {
    let against = item
        .options
        .iter()
        .find_map(|label| label_speaks_against(label))
        .or_else(|| text::is_cut(said).then_some(DeskNoticeOpenFor::TooLong));
    let options = item
        .options
        .iter()
        .map(|label| DeskNoticeOption {
            label: shown_label(label),
            description: None,
            is_recommended: item.recommended.as_ref() == Some(label),
        })
        .collect();
    let card = standing(
        item,
        DeskNoticeBody::Question {
            questions: vec![DeskNoticeQuestion {
                text: text::prose(said),
                header: None,
                options,
                is_multi: false,
            }],
            words: Vec::new(),
        },
    );
    match (against, answer) {
        (Some(against), _) => card.only_in_app(against),
        (None, Some(answer)) => card.answered_by(answer),
        (None, None) => card.only_in_app(DeskNoticeOpenFor::AppOnly),
    }
}

/// A member's command. What runs a script of the project is judged beside the script.
fn approval(item: &CrewInboxItem) -> Option<Card> {
    let command = item.detail.as_deref()?;
    let fitted = text::verbatim(command);
    let open_for = item
        .script
        .is_some()
        .then_some(DeskNoticeOpenFor::AppOnly)
        .or_else(|| allow::of_text(command, true, &fitted));
    let why: Vec<&str> = [item.text.as_deref(), item.summary.as_deref()]
        .into_iter()
        .flatten()
        .filter(|said| !said.trim().is_empty())
        .collect();
    let card = standing(
        item,
        DeskNoticeBody::Approval {
            tool: None,
            text: fitted.text,
            is_cut: fitted.is_cut,
            why: text::prose_of(Some(&why.join("\n"))),
            advice: item
                .passed_on
                .as_ref()
                .and_then(|passed| passed.advice.as_ref())
                .map(|advice| CrewAdvice {
                    approve: advice.approve,
                    note: text::prose_of(advice.note.as_deref()),
                }),
        },
    );
    Some(
        card.answered_by(DeskNoticeAnswer::CrewApproval {
            task: item.task.clone()?,
            question: item.id.clone()?,
        })
        .allowed_unless(open_for),
    )
}

fn report(item: &CrewInboxItem) -> Option<Card> {
    let text = text::prose(item.text.as_deref()?);
    Some(
        standing(item, DeskNoticeBody::Report { text }).answered_by(DeskNoticeAnswer::CrewAsk {
            goal: item.goal.clone()?,
            ask: item.id.clone()?,
        }),
    )
}

/// A yes lands the goal's branch.
fn merge(item: &CrewInboxItem, around: &Around) -> Option<Card> {
    let landing = around.goal.as_ref().and_then(|goal| goal.landing.as_ref());
    let into = landing.and_then(|landing| text::title_of(Some(&landing.into)));
    Some(
        standing(item, DeskNoticeBody::Merge { into })
            .answered_by(DeskNoticeAnswer::CrewMerge {
                goal: item.goal.clone()?,
            })
            .allowed_unless(None),
    )
}

/// A yes runs the project's own command.
fn hand_in(item: &CrewInboxItem) -> Option<Card> {
    let command = item.detail.as_deref()?;
    let fitted = text::verbatim(command);
    let open_for = allow::of_text(command, true, &fitted);
    let card = standing(
        item,
        DeskNoticeBody::HandIn {
            text: fitted.text,
            is_cut: fitted.is_cut,
        },
    );
    Some(
        card.answered_by(DeskNoticeAnswer::CrewHandIn {
            task: item.task.clone()?,
        })
        .allowed_unless(open_for),
    )
}

/// The question of a thread an answer of the person's goes to.
fn asked_in(thread: &CrewThread) -> Option<&CrewPost> {
    thread
        .posts
        .iter()
        .rev()
        .find(|post| post.kind == CrewPostKind::Question && post.by.kind != CrewPosterKind::You)
}

/// Each question of a thread has a card of its own: what was begun on one, or put away with it,
/// is not the next one's.
fn thread(item: &CrewInboxItem, around: &Around) -> Card {
    let Some(asked) = around.thread.as_ref().and_then(asked_in) else {
        return waits(item);
    };
    let answer = item
        .goal
        .clone()
        .zip(item.id.clone())
        .map(|(goal, thread)| DeskNoticeAnswer::CrewThread { goal, thread });
    let mut card = asks(item, &asked.text, answer);
    card.notice.id = format!("{}:{}", card.notice.id, asked.id);
    card
}

pub(super) fn task_id(task: &str) -> String {
    format!("crew:task:{task}")
}

/// A task that waits for the person with nothing in the inbox about it: how its hand-in went is
/// for them to say, or to look into. Its page has the rest.
pub(super) fn waiting_task(
    task: &CrewTask,
    goal: Option<&CrewGoal>,
    project: &CrewProject,
) -> Card {
    let wait = task.wait.as_ref();
    // What keeps its member from working is one thing to put right, whoever waits for it.
    if let Some(problem) = wait.and_then(|wait| wait.problem) {
        return trouble(&task.worker, &task.worker_name, problem, None, task.since);
    }
    // One that has yet to start or go on waits for something else than its last hand-in.
    let hand_in = task.hand_in.as_ref().filter(|_| wait.is_none());
    let body = match wait.map(|wait| wait.reason) {
        None => DeskNoticeBody::Waits {
            what: CrewInboxKind::HandIn,
            text: text::prose_of(
                hand_in
                    .filter(|hand_in| hand_in.state == CrewHandInState::Merged)
                    .and_then(|hand_in| hand_in.reason.as_deref()),
            ),
        },
        Some(CrewWaitReason::Folder) => DeskNoticeBody::Waits {
            what: CrewInboxKind::Folder,
            text: None,
        },
        Some(_) => DeskNoticeBody::MemberDown {
            provider: task.worker.provider(),
            problem: None,
            text: None,
        },
    };
    let source = DeskNoticeSource {
        member: Some(member(project, task.member.as_deref(), &task.member_name)),
        project: Some(project_name(project)).filter(|name| !name.is_empty()),
        goal: goal.and_then(|goal| text::title_of(Some(&goal.title))),
        task: text::title_of(Some(&task.title)),
        ..DeskNoticeSource::default()
    };
    let about = About {
        session: task.session.clone(),
        project: Some(project.id.clone()),
        goal: Some(task.goal.clone()),
        ..About::default()
    };
    Card::standing(
        task_id(&task.id),
        DeskNoticeGroup::NeedsYou,
        hand_in.map_or(task.since, |hand_in| hand_in.at),
        body,
        DeskNoticePlace::Goal {
            project: project.id.clone(),
            goal: task.goal.clone(),
            task: Some(task.id.clone()),
        },
    )
    .only_in_app(DeskNoticeOpenFor::AppOnly)
    .of(source, about)
}

/// What keeps a worker from working that only the person ends.
fn trouble_of(item: &CrewInboxItem, around: &Around) -> Card {
    let problem = match item.kind {
        CrewInboxKind::Authorize => CrewProblem::NeedsAuthorization,
        CrewInboxKind::OrgSettings => CrewProblem::OrgSettings,
        _ => CrewProblem::SignedOut,
    };
    match &item.worker {
        Some(worker) => trouble(&worker.worker, &worker.name, problem, None, item.at),
        None => down(format!("crew:{}", item.key), None, problem, None, item.at)
            .of(source_of(item, around), about(item, around)),
    }
}

pub(super) fn worker_id(worker: &TeamMemberRef) -> String {
    format!("worker:{}", worker.key())
}

/// `worker` cannot work since `at`: an account signs in where it is, everything else is put
/// right in 陣容.
pub(super) fn trouble(
    worker: &TeamMemberRef,
    name: &str,
    problem: CrewProblem,
    detail: Option<&str>,
    at: Timestamp,
) -> Card {
    let instance = worker.account();
    if let (Some(instance), CrewProblem::SignedOut) = (instance, problem) {
        return sign_in(instance, worker.provider().unwrap_or_default(), at, None);
    }
    let source = DeskNoticeSource {
        account: instance.map(account),
        member: instance.is_none().then(|| DeskNoticeMember {
            name: text::title(name),
            is_lead: false,
            card: None,
        }),
        ..DeskNoticeSource::default()
    };
    down(worker_id(worker), worker.provider(), problem, detail, at).of(source, About::default())
}

fn down(
    id: String,
    provider: Option<Provider>,
    problem: CrewProblem,
    detail: Option<&str>,
    at: Timestamp,
) -> Card {
    Card::standing(
        id,
        DeskNoticeGroup::Failed,
        at,
        DeskNoticeBody::MemberDown {
            provider,
            problem: Some(problem),
            text: text::prose_of(detail),
        },
        DeskNoticePlace::Lineup,
    )
    .only_in_app(DeskNoticeOpenFor::AppOnly)
}

/// The owner of what a project's inbox holds.
pub(super) fn owner(project: &str) -> Owner {
    Owner::Inbox(project.to_owned())
}

fn asked_of<'a>(around: &'a Around) -> Option<&'a CrewQuestion> {
    around.task.as_ref()?.question.as_ref()
}

fn reminder(item: &CrewInboxItem, around: &Around) -> Option<DeskNoticeReminder> {
    match item.kind {
        CrewInboxKind::Ask => {
            let ask = ask_of(item, around)?;
            Some(DeskNoticeReminder::Due {
                stage: ask.reminded?.stage,
                due: ask.due?,
            })
        }
        CrewInboxKind::Question => {
            let question =
                asked_of(around).filter(|question| item.id.as_ref() == Some(&question.id))?;
            Some(DeskNoticeReminder::Waited {
                minutes: question.reminded?.minutes,
            })
        }
        _ => None,
    }
}

fn ask_of<'a>(item: &CrewInboxItem, around: &'a Around) -> Option<&'a CrewAsk> {
    let asks = &around.goal.as_ref()?.asks;
    asks.iter().find(|ask| item.id.as_ref() == Some(&ask.id))
}

fn opens(item: &CrewInboxItem, around: &Around) -> DeskNoticePlace {
    match &item.goal {
        Some(goal) => DeskNoticePlace::Goal {
            project: around.project.id.clone(),
            goal: goal.clone(),
            task: item.task.clone(),
        },
        None => DeskNoticePlace::Crew {
            project: Some(around.project.id.clone()),
        },
    }
}

fn about(item: &CrewInboxItem, around: &Around) -> About {
    let of_task = around.task.as_ref().and_then(|task| task.session.clone());
    let of_lead = around
        .goal
        .as_ref()
        .filter(|_| item.task.is_none())
        .and_then(|goal| goal.session.clone());
    About {
        session: of_task.or(of_lead),
        project: Some(around.project.id.clone()),
        goal: item.goal.clone(),
        ..About::default()
    }
}

fn source_of(item: &CrewInboxItem, around: &Around) -> DeskNoticeSource {
    let (project, goal) = (around.project, around.goal.as_ref());
    let asker = around
        .thread
        .as_ref()
        .filter(|_| item.kind == CrewInboxKind::Thread)
        .and_then(asked_in);
    let member = match (asker, &around.task) {
        (Some(post), _) if post.by.kind == CrewPosterKind::Task => post
            .by
            .name
            .as_deref()
            .map(|name| member(project, post.by.member.as_deref(), name)),
        (None, Some(task)) => Some(member(project, task.member.as_deref(), &task.member_name)),
        _ => goal.and_then(|goal| lead(project, goal)),
    };
    DeskNoticeSource {
        member,
        project: Some(project_name(project)).filter(|name| !name.is_empty()),
        goal: goal.and_then(|goal| text::title_of(Some(&goal.title))),
        task: around
            .task
            .as_ref()
            .and_then(|task| text::title_of(Some(&task.title))),
        ..DeskNoticeSource::default()
    }
}

/// The project's name: the person's, else its first folder's.
pub(super) fn project_name(project: &CrewProject) -> String {
    let folder = || {
        let first = project.folders.first()?;
        first.split(['/', '\\']).rfind(|part| !part.is_empty())
    };
    let name = project.name.as_deref().filter(|name| !name.is_empty());
    text::title(name.or_else(folder).unwrap_or_default())
}

/// A member by its card, or by the name it had once the card is gone.
fn member(project: &CrewProject, card: Option<&str>, name: &str) -> DeskNoticeMember {
    let found = card.and_then(|id| project.members.iter().find(|member| member.id == id));
    match found {
        Some(found) => carded(project, found),
        None => DeskNoticeMember {
            name: text::title(name),
            is_lead: false,
            card: None,
        },
    }
}

fn carded(project: &CrewProject, member: &CrewMember) -> DeskNoticeMember {
    DeskNoticeMember {
        name: text::title(&member.name),
        is_lead: member.is_lead,
        card: Some(DeskNoticeMemberCard {
            project: project.id.clone(),
            member: member.id.clone(),
            avatar: member.avatar.clone(),
        }),
    }
}

/// The goal's 駕駛員.
pub(super) fn lead(project: &CrewProject, goal: &CrewGoal) -> Option<DeskNoticeMember> {
    let lead = goal.lead.as_ref()?;
    let card = project
        .members
        .iter()
        .find(|member| member.is_lead && member.worker == lead.worker);
    Some(match card {
        Some(card) => carded(project, card),
        None => DeskNoticeMember {
            name: text::title(&lead.name),
            is_lead: true,
            card: None,
        },
    })
}

/// Whether `worker` works for any project.
pub(super) fn has_member(projects: &[CrewProject], worker: &TeamMemberRef) -> bool {
    projects
        .iter()
        .flat_map(|project| &project.members)
        .any(|member| member.worker == *worker)
}

#[cfg(test)]
#[path = "crew_tests.rs"]
mod tests;
