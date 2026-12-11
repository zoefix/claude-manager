//! What waits for the person without blocking anyone (`docs/crew.md`): the lead's `ask_user`
//! questions, reports' lines for the person and the notice of a goal another lead opened (all on
//! the goal), and members' commands that wait for approval.

#[cfg(test)]
mod approvals_tests;
mod approve;
mod approve_many;
mod decisions;
mod due;
pub(super) mod kept_back;
pub(super) mod lead_first;
pub(super) mod notice;
#[cfg(test)]
mod tests;
mod turn;

pub(in crate::crew) use approve::Kept;
pub(crate) use decisions::cursor_after;

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use cm_proto::{
    AnswerCrewAsk, ApiError, CrewAsk, CrewAskKind, CrewAskTarget, CrewDueReminder, CrewGoal,
    CrewUrgency, MAX_CREW_ASK_CHARS, MAX_CREW_ASK_DUE_MINUTES, MAX_CREW_ASK_OPTIONS, MAX_CREW_ASKS,
    MAX_CREW_MESSAGE_BYTES, MAX_CREW_OPTION_CHARS, MIN_CREW_ASK_DUE_MINUTES, MIN_CREW_ASK_OPTIONS,
};
use cm_store::{CrewAskRecord, CrewHistoryRecord};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::Crew;
use super::board::record::{from_json, from_word, json as to_json, word};
use super::directory::validate::{self, invalid};
use super::goals::goal_not_found;
use super::messages::answered_already;
use super::news::News;

#[derive(Default)]
pub(super) struct Asks {
    /// Asks change one at a time, so that the store and the goals agree.
    changing: tokio::sync::Mutex<()>,
    /// Goals whose lead has a turn under way.
    on_turn: Mutex<HashSet<String>>,
}

/// The lead's `ask_user`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AskUserArgs {
    #[serde(default)]
    pub(super) question: String,
    #[serde(default)]
    pub(super) options: Vec<String>,
    #[serde(default)]
    pub(super) recommended: Option<String>,
    #[serde(default)]
    pub(super) urgency: Option<CrewUrgency>,
    #[serde(default)]
    pub(super) due_minutes: Option<i64>,
    /// Instead of asking: the project's decisions with these words, `""` for the latest.
    #[serde(default)]
    pub(super) past: Option<String>,
}

impl AskUserArgs {
    /// `past` lists, alone.
    pub(super) fn is_only_past(&self) -> bool {
        self.question.is_empty()
            && self.options.is_empty()
            && self.recommended.is_none()
            && self.urgency.is_none()
            && self.due_minutes.is_none()
    }
}

/// What of an ask is kept as JSON.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Body {
    text: String,
    #[serde(default)]
    options: Vec<String>,
    #[serde(default)]
    recommended: Option<String>,
    #[serde(default, skip_serializing_if = "CrewUrgency::is_normal")]
    urgency: CrewUrgency,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    due: Option<Timestamp>,
    /// The latest reminder of `due` the person had.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    reminded: Option<CrewDueReminder>,
}

impl Body {
    fn line(text: String) -> Self {
        Self {
            text,
            options: Vec::new(),
            recommended: None,
            urgency: CrewUrgency::Normal,
            due: None,
            reminded: None,
        }
    }

    fn of(ask: &CrewAsk) -> Self {
        Self {
            text: ask.text.clone(),
            options: ask.options.clone(),
            recommended: ask.recommended.clone(),
            urgency: ask.urgency,
            due: ask.due,
            reminded: ask.reminded,
        }
    }

    fn into_ask(self, record: &CrewAskRecord, kind: CrewAskKind) -> CrewAsk {
        CrewAsk {
            id: record.id.clone(),
            goal: record.goal.clone(),
            task: record.task.clone(),
            kind,
            text: self.text,
            options: self.options,
            recommended: self.recommended,
            at: record.created_at,
            urgency: self.urgency,
            due: self.due,
            reminded: self.reminded,
        }
    }
}

/// By when, `minutes` from `now`.
fn due_in(minutes: Option<i64>, now: Timestamp) -> Result<Option<Timestamp>, ApiError> {
    let Some(minutes) = minutes else {
        return Ok(None);
    };
    let range = i64::from(MIN_CREW_ASK_DUE_MINUTES)..=i64::from(MAX_CREW_ASK_DUE_MINUTES);
    if !range.contains(&minutes) {
        return Err(invalid(
            "due_minutes",
            "range",
            format!("due_minutes is {MIN_CREW_ASK_DUE_MINUTES} to {MAX_CREW_ASK_DUE_MINUTES}"),
        ));
    }
    Ok(Timestamp::from_second(now.as_second() + minutes * 60).ok())
}

/// A question of the lead's, checked.
fn question(args: &AskUserArgs, now: Timestamp) -> Result<Body, ApiError> {
    let one_line = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text = validate::line("question", &one_line(&args.question), MAX_CREW_ASK_CHARS)?;
    if !(MIN_CREW_ASK_OPTIONS..=MAX_CREW_ASK_OPTIONS).contains(&args.options.len()) {
        return Err(invalid(
            "options",
            "count",
            format!("give {MIN_CREW_ASK_OPTIONS} to {MAX_CREW_ASK_OPTIONS} options"),
        ));
    }
    let mut options: Vec<String> = Vec::with_capacity(args.options.len());
    for option in &args.options {
        let option = validate::line("options", &one_line(option), MAX_CREW_OPTION_CHARS)?;
        if options
            .iter()
            .any(|other| validate::is_same_name(other, &option))
        {
            return Err(invalid("options", "same", "two options are the same"));
        }
        options.push(option);
    }
    let recommended = match args.recommended.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(wanted) => Some(
            options
                .iter()
                .find(|option| validate::is_same_name(option, wanted))
                .cloned()
                .ok_or_else(|| {
                    invalid(
                        "recommended",
                        "unknown",
                        "recommended is one of the options",
                    )
                })?,
        ),
    };
    validate::no_secret("question", &text)?;
    for option in &options {
        validate::no_secret("options", option)?;
    }
    Ok(Body {
        options,
        recommended,
        urgency: args.urgency.unwrap_or_default(),
        due: due_in(args.due_minutes, now)?,
        ..Body::line(text)
    })
}

impl Crew {
    /// The lead asks the person without waiting.
    pub(super) async fn ask_user(
        self: &Arc<Self>,
        goal: &str,
        args: AskUserArgs,
    ) -> Result<Value, ApiError> {
        let body = question(&args, Timestamp::now())?;
        let _changing = self.asks.changing.lock().await;
        let open: Vec<CrewAsk> = self
            .state()
            .goals
            .get(goal)
            .ok_or_else(|| goal_not_found(goal))?
            .asks
            .iter()
            .filter(|ask| ask.kind == CrewAskKind::Question)
            .cloned()
            .collect();
        let id = match open
            .iter()
            .find(|ask| ask.text == body.text && ask.options == body.options)
        {
            // Asked again, it may come sooner or later.
            Some(same) => {
                let mut changed = same.clone();
                if args.urgency.is_some() {
                    changed.urgency = body.urgency;
                }
                if args.due_minutes.is_some() {
                    changed.due = body.due;
                    changed.reminded = None;
                }
                if changed != *same {
                    self.change_ask(changed).await?;
                }
                same.id.clone()
            }
            None if open.len() >= MAX_CREW_ASKS => {
                return Err(invalid(
                    "question",
                    "too_many",
                    format!("{MAX_CREW_ASKS} questions are open already; wait for their answers"),
                ));
            }
            None => {
                self.add_ask(goal, None, CrewAskKind::Question, body)
                    .await?
            }
        };
        Ok(json!({
            "asked": id,
            "next": "Do not wait: the answer comes as a message. Go on with what does not depend on it.",
        }))
    }

    /// `crew.answerAsk`.
    pub(super) async fn answer_ask(
        self: &Arc<Self>,
        params: AnswerCrewAsk,
    ) -> Result<CrewGoal, ApiError> {
        let answer = validate::text("answer", &params.answer, MAX_CREW_MESSAGE_BYTES)?;
        if answer.is_empty() {
            return Err(invalid("answer", "empty", "the answer is empty"));
        }
        let _changing = self.asks.changing.lock().await;
        let ask = self.open_ask(&params.goal, &params.ask)?;
        if ask.kind == CrewAskKind::NewGoal {
            return Err(invalid(
                "ask",
                "notice",
                "it only tells of a new goal: dismiss it, or talk to the goal",
            ));
        }
        let settled = self
            .settle_ask(
                &params.goal,
                &ask.id,
                "answered",
                Some(&answer),
                Some("user"),
            )
            .await?;
        if !settled {
            return Err(answered_already());
        }
        let news = News::UserAnswered {
            question: asked(&ask),
            answer: Some(answer),
        };
        self.tell(&params.goal, news, true).await;
        self.goal_view(&params.goal)
    }

    /// `crew.dismissAsk`.
    pub(crate) async fn dismiss_ask(
        self: &Arc<Self>,
        params: CrewAskTarget,
    ) -> Result<CrewGoal, ApiError> {
        let _changing = self.asks.changing.lock().await;
        let ask = self.open_ask(&params.goal, &params.ask)?;
        let settled = self
            .settle_ask(&params.goal, &ask.id, "dismissed", None, Some("user"))
            .await?;
        if !settled {
            return Err(answered_already());
        }
        // A report's line only goes from the person's list; the lead's question gets a reply.
        if ask.kind == CrewAskKind::Question {
            let news = News::UserAnswered {
                question: asked(&ask),
                answer: None,
            };
            self.tell(&params.goal, news, true).await;
        }
        self.goal_view(&params.goal)
    }

    /// A report's line for the person goes on its goal; a later report of the task with another
    /// line replaces it.
    pub(super) async fn ask_from_report(&self, task: &str, for_boss: Option<&str>) {
        let Some(text) = for_boss else { return };
        let goal = self.state().tasks.get(task).map(|task| task.goal.clone());
        let Some(goal) = goal else { return };
        let _changing = self.asks.changing.lock().await;
        let reports: Vec<CrewAsk> = match self.state().goals.get(&goal) {
            Some(found) => found
                .asks
                .iter()
                .filter(|ask| ask.kind == CrewAskKind::Report)
                .cloned()
                .collect(),
            None => return,
        };
        let own = |ask: &CrewAsk| ask.task.as_deref() == Some(task);
        if reports.iter().any(|ask| own(ask) && ask.text == text) {
            return;
        }
        let kept = reports.iter().filter(|ask| !own(ask)).count();
        let replaced = reports.iter().filter(|ask| own(ask));
        // The oldest of others go once the goal holds as many as it may.
        let oldest = reports
            .iter()
            .filter(|ask| !own(ask))
            .take((kept + 1).saturating_sub(MAX_CREW_ASKS));
        for ask in replaced.chain(oldest) {
            if let Err(error) = self
                .settle_ask(&goal, &ask.id, "dismissed", None, None)
                .await
            {
                tracing::warn!(task, code = %error.code, "could not replace a report's line");
            }
        }
        let body = Body::line(text.to_owned());
        if let Err(error) = self
            .add_ask(&goal, Some(task.to_owned()), CrewAskKind::Report, body)
            .await
        {
            tracing::warn!(task, code = %error.code, "could not keep a report's line for the person");
        }
    }

    /// Tells the person that another goal's lead, of `from` (its title), opened `goal`.
    pub(super) async fn tell_new_goal(&self, goal: &str, from: &str) -> Result<(), ApiError> {
        let _changing = self.asks.changing.lock().await;
        let body = Body::line(from.to_owned());
        self.add_ask(goal, None, CrewAskKind::NewGoal, body)
            .await
            .map(drop)
    }

    /// The person changed a goal a lead opened, archived it or spoke to it: they know of it.
    /// Whether a notice of it was open.
    pub(super) async fn new_goal_seen(&self, goal: &str) -> bool {
        self.settle_new_goal(goal, Some("user")).await
    }

    /// Settles the notice of `goal` as `by` did (`None`: Claude Manager); whether one was open.
    pub(super) async fn settle_new_goal(&self, goal: &str, by: Option<&'static str>) -> bool {
        let notices = || -> Vec<String> {
            self.state().goals.get(goal).map_or_else(Vec::new, |found| {
                let notices = found
                    .asks
                    .iter()
                    .filter(|ask| ask.kind == CrewAskKind::NewGoal);
                notices.map(|ask| ask.id.clone()).collect()
            })
        };
        if notices().is_empty() {
            return false;
        }
        let _changing = self.asks.changing.lock().await;
        let notices = notices();
        let was_open = !notices.is_empty();
        for ask in notices {
            let settled = self.settle_ask(goal, &ask, "dismissed", None, by).await;
            if let Err(error) = settled {
                tracing::warn!(goal, code = %error.code, "could not settle a new goal's notice");
            }
        }
        was_open
    }

    /// Moves `task` from goal `from` to `to` with its open asks, `entry` in its history, all at
    /// once in the store; whether it moved. The task itself is the caller's to change.
    pub(super) async fn move_with_asks(
        &self,
        task: &str,
        from: &str,
        to: &str,
        entry: CrewHistoryRecord,
    ) -> Result<bool, ApiError> {
        let _changing = self.asks.changing.lock().await;
        let (id, goal) = (task.to_owned(), to.to_owned());
        let moved = self
            .store
            .call(move |store| store.set_crew_task_goal(&id, &goal, &entry))
            .await?;
        if !moved {
            return Ok(false);
        }
        {
            let mut state = self.state();
            let going = state.goals.get_mut(from).map_or_else(Vec::new, |found| {
                let asks = std::mem::take(&mut found.asks);
                let (going, staying): (Vec<CrewAsk>, Vec<CrewAsk>) = asks
                    .into_iter()
                    .partition(|ask| ask.task.as_deref() == Some(task));
                found.asks = staying;
                going
            });
            if let Some(found) = state.goals.get_mut(to) {
                let going = going.into_iter().map(|ask| CrewAsk {
                    goal: to.to_owned(),
                    ..ask
                });
                found.asks.extend(going);
                // As the store gives them back.
                found.asks.sort_by_key(|ask| ask.at);
            }
        }
        self.publish_goal(from);
        self.publish_goal(to);
        Ok(true)
    }

    /// Puts the open questions back on their goals, as the crew is read.
    pub(super) async fn load_asks(&self) -> Result<(), ApiError> {
        let records = self.store.call(|store| store.open_crew_asks()).await?;
        let mut state = self.state();
        for record in records {
            let Some(kind) = from_word::<CrewAskKind>(&record.kind) else {
                continue;
            };
            let Some(body) = from_json::<Body>(&record.body) else {
                continue;
            };
            if let Some(goal) = state.goals.get_mut(&record.goal) {
                goal.asks.push(body.into_ask(&record, kind));
            }
        }
        Ok(())
    }

    fn open_ask(&self, goal: &str, ask: &str) -> Result<CrewAsk, ApiError> {
        self.state()
            .goals
            .get(goal)
            .ok_or_else(|| goal_not_found(goal))?
            .asks
            .iter()
            .find(|open| open.id == ask)
            .cloned()
            .ok_or_else(answered_already)
    }

    async fn add_ask(
        &self,
        goal: &str,
        task: Option<String>,
        kind: CrewAskKind,
        body: Body,
    ) -> Result<String, ApiError> {
        let now = Timestamp::now();
        let record = CrewAskRecord {
            id: crate::team::live::token("k"),
            goal: goal.to_owned(),
            task,
            kind: word(&kind),
            body: to_json(&body),
            state: "open".to_owned(),
            answer: None,
            answered_by: None,
            // To the millisecond, as it is kept.
            created_at: Timestamp::from_millisecond(now.as_millisecond()).unwrap_or(now),
            answered_at: None,
        };
        let kept = record.clone();
        self.store
            .call(move |store| store.add_crew_ask(&kept))
            .await?;
        if let Some(found) = self.state().goals.get_mut(goal) {
            found.asks.push(body.into_ask(&record, kind));
        }
        self.publish_goal(goal);
        Ok(record.id)
    }

    /// Keeps what changed of an open ask; whether it was still open.
    async fn change_ask(&self, ask: CrewAsk) -> Result<bool, ApiError> {
        let (id, body) = (ask.id.clone(), to_json(&Body::of(&ask)));
        let is_open = self
            .store
            .call(move |store| store.set_crew_ask_body(&id, &body))
            .await?;
        if is_open {
            let goal = ask.goal.clone();
            if let Some(found) = self
                .state()
                .goals
                .get_mut(&goal)
                .and_then(|found| found.asks.iter_mut().find(|open| open.id == ask.id))
            {
                *found = ask;
            }
            self.publish_goal(&goal);
        }
        Ok(is_open)
    }

    /// Answers or dismisses an open ask; whether it was open.
    async fn settle_ask(
        &self,
        goal: &str,
        ask: &str,
        state: &'static str,
        answer: Option<&str>,
        by: Option<&'static str>,
    ) -> Result<bool, ApiError> {
        let (id, answer) = (ask.to_owned(), answer.map(str::to_owned));
        let was_open = self
            .store
            .call(move |store| {
                store.settle_crew_ask(&id, state, answer.as_deref(), by, Timestamp::now())
            })
            .await?;
        if let Some(found) = self.state().goals.get_mut(goal) {
            found.asks.retain(|open| open.id != ask);
        }
        self.publish_goal(goal);
        Ok(was_open)
    }
}

/// An ask's words as the lead hears of them.
fn asked(ask: &CrewAsk) -> String {
    match (&ask.kind, &ask.task) {
        (CrewAskKind::Report, Some(task)) => {
            format!("(task {task}'s report asked the person) {}", ask.text)
        }
        _ => ask.text.clone(),
    }
}
