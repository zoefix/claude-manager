//! What makes news: tasks that ask, report, stop or wait in vain, workers that rest, pauses.

use std::collections::{BTreeMap, HashMap, HashSet};

use cm_model::Provider;
use cm_proto::{CrewQuestionKind, CrewQuestionTo, CrewReportCard, CrewTaskState};
use jiff::Timestamp;

use super::kinds::Held;
use super::{News, text};
use crate::crew::Crew;
use crate::crew::allow::ToldScript;
use crate::crew::board::Task;
use crate::crew::board::record::{from_json, word};
use crate::crew::engine::CLOSE_MENU;
use crate::crew::schedule::stuck::Stuck;
use crate::crew::workers::{Kind, SignIn};

impl Crew {
    /// News of a task, for its goal's 駕駛員.
    async fn tell_of(&self, id: &str, wakes: bool, news: impl FnOnce(&Task) -> Option<News>) {
        let found = {
            let state = self.state();
            state
                .tasks
                .get(id)
                .and_then(|task| Some((task.goal.clone(), news(task)?)))
        };
        if let Some((goal, news)) = found {
            self.tell(&goal, news, wakes).await;
        }
    }

    /// The person took the task's hand-in back (`waits` none), or its merge cannot be taken in
    /// here yet.
    pub(in crate::crew) async fn tell_hand_in_note(&self, id: &str, waits: Option<String>) {
        self.tell_of(id, true, |task| {
            Some(News::HandInNote {
                task: task.id.clone(),
                title: task.title.clone(),
                waits,
            })
        })
        .await;
    }

    /// The task asked: 駕駛員 hears of it unless only the person can answer.
    pub(in crate::crew) async fn tell_asked(&self, id: &str, script: Option<ToldScript>) {
        self.tell_of(id, true, |task| {
            let question = task.question.as_ref()?;
            (question.to == CrewQuestionTo::Lead).then(|| News::Question {
                task: task.id.clone(),
                title: task.title.clone(),
                member: task.member_name.clone(),
                question: question.text.clone(),
                options: question.options.clone(),
                command: question.command.clone(),
                asked: question.command.as_ref().map(|_| question.id.clone()),
                summary: question.summary.clone(),
                held: None,
                script,
            })
        })
        .await;
    }

    /// The task's terminal has held its conversation since `since`, the one question it asks
    /// still open: 駕駛員 hears of it once, with what it shows and what can be done about it.
    pub(in crate::crew) async fn tell_held(&self, id: &str, since: Timestamp) {
        self.tell_of(id, true, |task| {
            task.live.held.as_ref().filter(|held| held.since == since)?;
            let question = task.question.as_ref().filter(|question| {
                task.state == CrewTaskState::Asking
                    && question.kind == Some(CrewQuestionKind::Terminal)
            })?;
            let is_menu = question.options.iter().any(|option| option == CLOSE_MENU);
            Some(News::Question {
                task: task.id.clone(),
                title: task.title.clone(),
                member: task.member_name.clone(),
                question: question.text.clone(),
                options: question.options.clone(),
                command: None,
                asked: None,
                summary: None,
                held: Some(if is_menu { Held::Menu } else { Held::Person }),
                script: None,
            })
        })
        .await;
    }

    /// A task settled with a report: its status and conclusion; `read` has the rest.
    pub(in crate::crew) async fn tell_done(&self, id: &str) {
        let wanted = id.to_owned();
        let kept = self
            .store
            .call(move |store| {
                Ok((
                    store.crew_task_texts(&wanted)?,
                    store.crew_task_card(&wanted)?,
                ))
            })
            .await;
        let (texts, card) = kept.unwrap_or_else(|error| {
            tracing::warn!(task = id, code = %error.code, "could not read a report for the lead");
            (None, None)
        });
        let card: Option<CrewReportCard> = card.as_deref().and_then(from_json);
        let report = texts
            .and_then(|(_, report)| report)
            .unwrap_or_default()
            .chars()
            // One more than is told says that there is more.
            .take(text::MAX_REPORT_CHARS + 1)
            .collect::<String>();
        let verdict = card.as_ref().and_then(|card| card.verdict);
        let next = self.done_next(id, verdict);
        self.tell_of(id, true, |task| {
            let card = card.as_ref();
            let conclusion = card
                .map(|card| card.conclusion.clone())
                .or_else(|| task.summary.clone());
            Some(News::Done {
                task: task.id.clone(),
                title: task.title.clone(),
                member: task.member_name.clone(),
                failed: task.outcome == Some(cm_proto::CrewOutcome::Failed),
                report: if conclusion.is_some() {
                    String::new()
                } else {
                    report
                },
                standing: card
                    .map(|card| card.standing)
                    .or(task.standing)
                    .as_ref()
                    .map(word),
                conclusion,
                for_lead: card.and_then(|card| card.for_lead.clone()),
                for_boss: card.and_then(|card| card.for_boss.clone()),
                variant: task
                    .variant
                    .as_ref()
                    .map(|variant| format!("{} of {}", variant.index, variant.of)),
                next: Some(next),
                verdict: verdict.as_ref().map(word),
                comments: card.map_or(0, |card| card.comments.len()),
            })
        })
        .await;
    }

    pub(in crate::crew) async fn tell_stopped(&self, id: &str) {
        self.tell_stopped_with(id, true).await;
    }

    pub(in crate::crew) async fn tell_stopped_quietly(&self, id: &str) {
        self.tell_stopped_with(id, false).await;
    }

    async fn tell_stopped_with(&self, id: &str, wakes: bool) {
        self.tell_of(id, wakes, |task| {
            let stop = task.stop.as_ref()?;
            Some(News::Stopped {
                task: task.id.clone(),
                title: task.title.clone(),
                member: task.member_name.clone(),
                reason: word(&stop.reason),
                detail: stop.detail.clone(),
                plugin: stop.plugin.as_ref().map(crate::plugins::said::who),
            })
        })
        .await;
    }

    pub(in crate::crew) async fn tell_stuck(&self, id: &str, why: Stuck) {
        let discarded = match why {
            Stuck::NoMember => Vec::new(),
            Stuck::Discarded(tasks) => tasks,
        };
        self.tell_of(id, true, |task| {
            Some(News::Stuck {
                task: task.id.clone(),
                title: task.title.clone(),
                member: task.member_name.clone(),
                discarded,
            })
        })
        .await;
    }

    /// A worker rests or cannot work: each goal with work for it hears once. A limit of one
    /// model family names the goal's cards of the worker that go on.
    pub(in crate::crew) async fn tell_resting(&self, sign_in: &SignIn) {
        let worker = &sign_in.worker;
        let news: Vec<(String, News)> = {
            let mut state = self.state();
            let state = &mut *state;
            // Trouble is kept for the whole agent, whatever model the task ran.
            let sign_in = if state.workers.contains_key(sign_in) {
                sign_in.clone()
            } else {
                sign_in.base()
            };
            let affected: HashSet<String> = state
                .tasks
                .values()
                .filter(|task| {
                    let of = state.sign_in(task);
                    of == sign_in || (sign_in.family.is_none() && of.base() == sign_in)
                })
                .map(|task| task.id.clone())
                .collect();
            let mut others: HashMap<String, Vec<String>> = HashMap::new();
            if let Some(family) = &sign_in.family {
                for goal in state.goals.values() {
                    let cards = state
                        .project(&goal.project)
                        .into_iter()
                        .flat_map(|project| &project.view.members)
                        .filter(|card| {
                            card.worker == *worker
                                && state
                                    .family_of(&card.worker, card.model.as_deref())
                                    .is_some_and(|other| other != *family)
                        });
                    others.insert(
                        goal.id.clone(),
                        cards.map(|card| card.name.clone()).collect(),
                    );
                }
            }
            let left_to_user: HashMap<String, Provider> = state
                .goals
                .values()
                .filter_map(|goal| {
                    let project = state.project(&goal.project)?;
                    Some((goal.id.clone(), project.left_to_user(worker)?))
                })
                .collect();
            let Some(found) = state.workers.get_mut(&sign_in) else {
                return;
            };
            let (resting, until) = match found.kind {
                Kind::Resting { shown, .. } => (true, shown),
                Kind::Unavailable { .. } => (false, None),
                Kind::Trying => return,
            };
            let mut waiting: BTreeMap<String, Vec<&Task>> = BTreeMap::new();
            for task in state.tasks.values().filter(|task| {
                affected.contains(&task.id)
                    && matches!(task.state, CrewTaskState::Waiting | CrewTaskState::Working)
            }) {
                waiting.entry(task.goal.clone()).or_default().push(task);
            }
            waiting
                .into_iter()
                .filter(|(goal, _)| found.told.insert(goal.clone()))
                .map(|(goal, tasks)| {
                    let mut members: Vec<String> =
                        tasks.iter().map(|task| task.member_name.clone()).collect();
                    members.sort();
                    members.dedup();
                    let name = state.names.get(worker).cloned();
                    let news = News::MemberUnavailable {
                        worker: name.unwrap_or_else(|| tasks[0].worker_name.clone()),
                        members,
                        tasks: tasks.iter().map(|task| task.id.clone()).collect(),
                        resting,
                        until,
                        why: found.detail.clone(),
                        family: sign_in.family.clone(),
                        others: others.remove(&goal).unwrap_or_default(),
                        // Only a limit has it wait for that: trouble gets around nothing.
                        left_to_user: left_to_user.get(&goal).copied().filter(|_| resting),
                    };
                    (goal, news)
                })
                .collect()
        };
        for (goal, news) in news {
            self.tell(&goal, news, true).await;
        }
    }

    /// A worker the goals in `told` heard rests or cannot work can again: each hears it,
    /// without being woken for it, with its tasks there that go on.
    pub(in crate::crew) async fn tell_back(&self, sign_in: &SignIn, told: HashSet<String>) {
        let news: Vec<(String, News)> = {
            let state = self.state();
            let worker = &sign_in.worker;
            let is_its = |task: &Task| {
                let of = state.sign_in(task);
                of == *sign_in || (sign_in.family.is_none() && of.base() == *sign_in)
            };
            told.into_iter()
                .filter_map(|goal| {
                    let project = state.goals.get(&goal)?.project.clone();
                    let mut tasks: Vec<String> = state
                        .tasks
                        .values()
                        .filter(|task| {
                            task.goal == goal
                                && matches!(
                                    task.state,
                                    CrewTaskState::Waiting | CrewTaskState::Working
                                )
                                && is_its(task)
                        })
                        .map(|task| task.id.clone())
                        .collect();
                    tasks.sort();
                    let mut members: Vec<String> = state
                        .project(&project)
                        .into_iter()
                        .flat_map(|project| &project.view.members)
                        .filter(|card| {
                            card.worker == *worker
                                && !card.is_lead
                                && (sign_in.family.is_none()
                                    || state.family_of(&card.worker, card.model.as_deref())
                                        == sign_in.family)
                        })
                        .map(|card| card.name.clone())
                        .collect();
                    members.sort();
                    members.dedup();
                    let news = News::MemberBack {
                        worker: state
                            .names
                            .get(worker)
                            .cloned()
                            .unwrap_or_else(|| worker.key()),
                        members,
                        tasks,
                        family: sign_in.family.clone(),
                    };
                    Some((goal, news))
                })
                .collect()
        };
        for (goal, news) in news {
            self.tell(&goal, news, false).await;
        }
    }

    /// Every goal with a task under way hears that all work was paused, or goes on: by the
    /// person, or by `plugin` (`plugin “Tidy”`).
    pub(in crate::crew) async fn tell_paused(&self, paused: bool, plugin: Option<String>) {
        let goals: Vec<String> = {
            let state = self.state();
            let mut goals: Vec<String> = state
                .tasks
                .values()
                .filter(|task| {
                    matches!(task.state, CrewTaskState::Waiting | CrewTaskState::Working)
                })
                .map(|task| task.goal.clone())
                .collect();
            goals.sort();
            goals.dedup();
            goals
        };
        for goal in goals {
            // Nobody is woken to hear that nothing happens.
            let news = News::Paused {
                paused,
                plugin: plugin.clone(),
            };
            self.tell(&goal, news, false).await;
        }
    }
}
