//! A lead's tools. Every answer is compact JSON that ends with `next`, what to do now; an error
//! says what to do instead.

use std::sync::Arc;

use cm_proto::{
    AnswerCrewTask, ApiError, ApproveCrewCommand, CrewBatch, CrewBatchAction, CrewMerge,
    CrewMergeResult, CrewQuestionKind, CrewSpeaker, CrewTask, CrewTaskState, MAX_CREW_START,
    MoveCrewTask, TeamActor, TeamMemberRef,
};
use serde_json::{Value, json};

use super::lead_answers as answers;
use super::lead_args::{
    Answer, ApplyLineup, Close, Goals, Land, Members, Merge, Move, Notes, OneTask, Send, Start,
    Tasks, Update, read,
};
use super::lead_more::{Target, of, target};
use super::lead_verify as verify;
use super::unknown_tool;
use crate::crew::Crew;
use crate::crew::actions::{Besides, By, Change, NewTask, Query};
use crate::crew::directory::validate::invalid;
use crate::crew::lineup::Proposal;
use crate::crew::stops::Call;

const DEFAULT_LIMIT: u32 = 50;
const MAX_LIMIT: u32 = 100;
const MAX_MERGES: usize = 50;

/// `token` is the run's: a lineup names the conversation it was proposed in.
pub(super) async fn call(
    crew: &Arc<Crew>,
    goal: &str,
    token: &str,
    name: &str,
    arguments: Value,
) -> Result<Value, String> {
    call_as(crew, (goal, token), name, arguments, crew.stops.call(goal)).await
}

pub(super) async fn call_as(
    crew: &Arc<Crew>,
    (goal, token): (&str, &str),
    name: &str,
    arguments: Value,
    call: Call,
) -> Result<Value, String> {
    let lead = Lead {
        crew,
        goal,
        token,
        call,
    };
    let answered = match name {
        "members" => {
            lead.members(read(arguments).map_err(|error| error.message)?)
                .await
        }
        "start" => {
            lead.start(read(arguments).map_err(|error| error.message)?)
                .await
        }
        "tasks" => {
            lead.tasks(read(arguments).map_err(|error| error.message)?)
                .await
        }
        "read" => {
            lead.read(read(arguments).map_err(|error| error.message)?)
                .await
        }
        "send" => {
            lead.send(read(arguments).map_err(|error| error.message)?)
                .await
        }
        "answer" => {
            lead.answer_any(read(arguments).map_err(|error| error.message)?)
                .await
        }
        "stop" => {
            lead.stop(read(arguments).map_err(|error| error.message)?)
                .await
        }
        "move" => {
            lead.move_task(read(arguments).map_err(|error| error.message)?)
                .await
        }
        "goals" => {
            let goals = if arguments.is_null() {
                Goals::default()
            } else {
                read(arguments).map_err(|error| error.message)?
            };
            lead.goals(goals).await
        }
        "fork" => {
            lead.fork(read(arguments).map_err(|error| error.message)?)
                .await
        }
        "watch" => {
            lead.watch(read(arguments).map_err(|error| error.message)?)
                .await
        }
        "ask_user" => {
            lead.ask_user(read(arguments).map_err(|error| error.message)?)
                .await
        }
        "machines" => lead.machines().await,
        "merge" => {
            lead.merge(read(arguments).map_err(|error| error.message)?)
                .await
        }
        "close" => {
            lead.close(read(arguments).map_err(|error| error.message)?)
                .await
        }
        "update" => {
            lead.update(read(arguments).map_err(|error| error.message)?)
                .await
        }
        "land" => {
            let land = if arguments.is_null() {
                Land::default()
            } else {
                read(arguments).map_err(|error| error.message)?
            };
            lead.land(land).await
        }
        "propose_lineup" => {
            lead.propose(read(arguments).map_err(|error| error.message)?)
                .await
        }
        "apply_lineup" => {
            lead.apply(read(arguments).map_err(|error| error.message)?)
                .await
        }
        "notes" => {
            lead.notes(read(arguments).map_err(|error| error.message)?)
                .await
        }
        "board" => {
            lead.board(read(arguments).map_err(|error| error.message)?)
                .await
        }
        _ => return Err(unknown_tool(name)),
    };
    answered.map_err(|error| error.message)
}

pub(super) struct Lead<'a> {
    pub(super) crew: &'a Arc<Crew>,
    pub(super) goal: &'a str,
    token: &'a str,
    pub(super) call: Call,
}

impl Lead<'_> {
    /// The task is one of the goal's.
    pub(super) async fn own(&self, task: &str) -> Result<CrewTask, ApiError> {
        let view = self.crew.task_view(task).await.map_err(|_| {
            ApiError::invalid_request(format!(
                "the goal has no task {}; tasks lists them",
                crate::team::stream::clean(task, 20)
            ))
        })?;
        if view.goal == self.goal {
            Ok(view)
        } else {
            Err(ApiError::invalid_request(format!(
                "{} is a task of another goal",
                view.id
            )))
        }
    }

    pub(super) fn project(&self) -> Result<String, ApiError> {
        Ok(self.crew.goal_view(self.goal)?.project)
    }

    async fn members(&self, members: Members) -> Result<Value, ApiError> {
        let project = self.crew.project(&self.project()?)?;
        if let Some(name) = members.wake.as_deref() {
            let card = project
                .view
                .members
                .iter()
                .find(|member| member.name == name)
                .ok_or_else(|| invalid("wake", "unknown", format!("no member here is {name}")))?;
            if !self.crew.wake_worker(&card.worker).await {
                return Err(invalid(
                    "wake",
                    "not_resting",
                    format!("{name} is at no usage limit"),
                ));
            }
        }
        let workers = self.crew.workers().await?;
        let running = {
            let state = self.crew.state();
            let mut running = std::collections::HashMap::new();
            for task in state.tasks.values().filter(|task| {
                task.state == CrewTaskState::Working && task.project == project.view.id
            }) {
                for key in task.member.iter().chain(&task.uses) {
                    *running.entry(key.clone()).or_insert(0_u32) += 1;
                }
            }
            running
        };
        let mut tiers = std::collections::HashMap::new();
        for member in &project.view.members {
            if let TeamMemberRef::Agent(agent) = &member.worker
                && let Some(listed) = self
                    .crew
                    .team
                    .agent_tiers(agent, member.model.as_deref())
                    .await
            {
                tiers.insert(member.id.clone(), listed);
            }
        }
        // Cards that work with their account's second sign-in.
        let seconds = {
            let state = self.crew.state();
            project
                .view
                .members
                .iter()
                .filter(|member| state.sign_in_of(&member.worker, member.engine).is_second)
                .map(|member| member.id.clone())
                .collect()
        };
        // Cards whose model family rests while their agent as a whole does not.
        let family_rests = {
            let state = self.crew.state();
            let now = jiff::Timestamp::now();
            project
                .view
                .members
                .iter()
                .filter_map(|member| {
                    let sign_in = state.card_sign_in(member);
                    sign_in.family.as_ref()?;
                    let until = self.crew.rest_of(&state, &sign_in, now)?;
                    Some((member.id.clone(), until))
                })
                .collect()
        };
        Ok(answers::members(
            &project.view,
            &workers,
            &seconds,
            &running,
            &tiers,
            &family_rests,
        ))
    }

    async fn start(&self, start: Start) -> Result<Value, ApiError> {
        if start.tasks.is_empty() || start.tasks.len() > MAX_CREW_START {
            return Err(invalid(
                "tasks",
                "count",
                format!("hand out 1 to {MAX_CREW_START} tasks at once"),
            ));
        }
        let titles: Vec<String> = start
            .tasks
            .iter()
            .map(|item| crate::team::stream::clean(item["title"].as_str().unwrap_or("?"), 120))
            .collect();
        let mut made: Vec<Option<String>> = Vec::with_capacity(start.tasks.len());
        let mut items = Vec::with_capacity(start.tasks.len());
        for item in start.tasks {
            match self.start_one(item, &made).await {
                Ok(task) => {
                    made.push(Some(task.id.clone()));
                    items.push(task.id);
                }
                Err(error) => {
                    made.push(None);
                    items.push(error.message);
                }
            }
        }
        self.crew.pass().await;
        let has_verifiers = self
            .crew
            .project(&self.project()?)
            .is_ok_and(|project| project.view.members.iter().any(|member| member.is_verifier));
        let mut rows = Vec::with_capacity(items.len());
        let mut tasks = Vec::with_capacity(items.len());
        for ((item, title), made) in items.into_iter().zip(titles).zip(&made) {
            rows.push(match made {
                Some(id) => {
                    let task = self.crew.task_view(id).await?;
                    let mut row = answers::row(&task);
                    let mut warnings = self.crew.start_warnings(id);
                    // Owners are found by scope only where members post to each other.
                    if self.crew.goal_board(self.goal) == cm_proto::CrewBoardMode::On {
                        warnings.extend(answers::scope_warning(&task).map(str::to_owned));
                    }
                    if let Some(verification) = &task.verification {
                        if let Some(line) = verify::verify_line(verification, has_verifiers) {
                            row["verify"] = json!(line);
                        }
                        // The app's card shows who verifies it from this.
                        row["verification"] = json!(verification);
                        warnings.extend(verify::same_family(verification));
                    }
                    if !warnings.is_empty() {
                        row["warnings"] = json!(warnings);
                    }
                    tasks.push(task);
                    row
                }
                None => json!({"error": item, "title": title}),
            });
        }
        let failed = made.iter().filter(|made| made.is_none()).count();
        Ok(json!({"tasks": rows, "next": answers::after_start(&tasks, failed)}))
    }

    async fn start_one(&self, item: Value, made: &[Option<String>]) -> Result<CrewTask, ApiError> {
        let mut new: NewTask = read(item)?;
        for dependency in &mut new.depends_on {
            if let Some(number) = dependency.strip_prefix('#') {
                let earlier = number
                    .parse::<usize>()
                    .ok()
                    .and_then(|number| made.get(number.checked_sub(1)?))
                    .ok_or_else(|| {
                        invalid(
                            "depends_on",
                            "unknown_task",
                            format!("#{number} is not an earlier task of this call"),
                        )
                    })?;
                *dependency = earlier.clone().ok_or_else(|| {
                    invalid(
                        "depends_on",
                        "unknown_task",
                        format!("#{number} was not made, so this was not either"),
                    )
                })?;
            }
        }
        let _begun = self.call.begin().await?;
        self.crew.hand_out(self.goal, new).await
    }

    async fn tasks(&self, query: Tasks) -> Result<Value, ApiError> {
        let member = match &query.member {
            None => None,
            Some(named) => {
                let project = self.crew.project(&self.project()?)?;
                let found = project.member_named(named).ok_or_else(|| {
                    invalid(
                        "member",
                        "unknown_member",
                        "the project has no such member; members lists them",
                    )
                })?;
                Some(found.id.clone())
            }
        };
        let states = if query.state.is_empty() {
            vec![
                CrewTaskState::Waiting,
                CrewTaskState::Working,
                CrewTaskState::Asking,
                CrewTaskState::Stopped,
                CrewTaskState::Done,
            ]
        } else {
            query.state
        };
        let page = self
            .crew
            .list(Query {
                project: None,
                goal: Some(self.goal.to_owned()),
                states,
                member,
                reference: query.reference,
                text: query.query,
                after: query.after,
                limit: Some(query.limit.unwrap_or(DEFAULT_LIMIT).min(MAX_LIMIT)),
            })
            .await?;
        let data = answers::Data::new();
        Ok(json!({
            "tasks": page.tasks.iter().map(|task| answers::row_in(task, &data)).collect::<Vec<_>>(),
            "total": page.total,
            "next_page": page.next,
            "about_text": answers::ABOUT_DATA,
            "next": answers::after_list(&page.tasks),
        }))
    }

    async fn read(&self, one: OneTask) -> Result<Value, ApiError> {
        let view = self.own(&one.task).await?;
        let detail = self.crew.task_detail(&one.task).await?;
        let words = if view.has_transcript {
            self.crew.recent_words(&one.task, &view.project).await
        } else {
            self.crew
                .edit(&one.task, |task| task.live.last_words.clone())
                .flatten()
                .into_iter()
                .collect()
        };
        let done = (detail.task.state == CrewTaskState::Done).then(|| {
            let verdict = detail.report_card.as_ref().and_then(|card| card.verdict);
            self.crew.done_next(&one.task, verdict)
        });
        let mut answer = answers::whole(&detail, &words, done);
        let jobs = self.crew.task_jobs(&one.task).await;
        if !jobs.is_empty() {
            answer["jobs"] = answers::jobs(&jobs);
        }
        Ok(answer)
    }

    async fn send(&self, send: Send) -> Result<Value, ApiError> {
        if let Some(review) = send.from_review {
            if send.tasks.is_some() {
                return Err(invalid(
                    "tasks",
                    "one_task",
                    "from_review sends to the author alone",
                ));
            }
            return self.send_back(review, send.task, &send.text).await;
        }
        if send.text.trim().is_empty() {
            return Err(invalid("text", "empty", "the message is empty"));
        }
        let wakes = send.wake != Some(false);
        if !wakes && send.interrupt {
            return Err(invalid(
                "interrupt",
                "invalid",
                "a message that wakes nothing interrupts nothing: leave out interrupt or wake",
            ));
        }
        let task = match target(send.task, send.tasks)? {
            Target::Many(tasks) => {
                let params = CrewBatch {
                    text: Some(send.text),
                    ..of(CrewBatchAction::Send)
                };
                let besides = Besides {
                    is_left: !wakes,
                    ..Besides::default()
                };
                return self.many(tasks, params, besides).await;
            }
            Target::One(task) => task,
        };
        self.own(&task).await?;
        let _begun = self.call.begin().await?;
        let sent = if wakes {
            self.crew
                .send(&task, CrewSpeaker::Lead, &send.text, &[], send.interrupt)
                .await?
        } else {
            self.crew
                .leave_message(&task, CrewSpeaker::Lead, &send.text)
                .await?
        };
        Ok(answers::sent(&sent, !wakes))
    }

    /// One task's question; `answer_any` takes several commands too.
    pub(super) async fn answer(&self, answer: Answer) -> Result<Value, ApiError> {
        let task = answer
            .task
            .clone()
            .ok_or_else(|| invalid("task", "empty", "name the task, or give decisions"))?;
        let view = self.own(&task).await?;
        let Some(question) = view.question.clone() else {
            return self.answer_without_question(answer, &view).await;
        };
        if answer.to_person {
            return self.pass_to_person(&task, &answer, &question).await;
        }
        let is_command = question.kind == Some(CrewQuestionKind::Command);
        if answer.always && (!is_command || answer.approve != Some(true)) {
            return Err(invalid(
                "always",
                "needs_approval",
                "always goes with approve true on a command",
            ));
        }
        let begun = self.call.begin().await?;
        let words = answer.answer.clone();
        let answered = if is_command {
            let approve = answer.approve.ok_or_else(|| {
                invalid(
                    "approve",
                    "empty",
                    "it asks to run a command: say approve true or false",
                )
            })?;
            // The task may ask for another command than the one the lead read; one asked
            // again for the same command is the one read.
            let is_other = match &answer.question {
                Some(read) => !self.crew.counts_for(&task, read, &question.id),
                None => approve,
            };
            if is_other {
                return Err(invalid(
                    "question",
                    "unread",
                    answers::unread_command(&question),
                ));
            }
            let params = ApproveCrewCommand {
                task: task.clone(),
                question: question.id,
                approve,
                note: words,
                always: answer.always,
            };
            self.crew.approve(params, CrewSpeaker::Lead).await
        } else {
            let words = words.ok_or_else(|| invalid("answer", "empty", "say your answer"))?;
            let params = AnswerCrewTask {
                task: task.clone(),
                question: question.id,
                answer: words,
            };
            self.crew.answer(params, CrewSpeaker::Lead).await
        };
        match answered {
            Ok(task) => Ok(json!({"task": answers::row(&task), "next": answers::WAIT})),
            // Answered meanwhile, or it went on: as if it had asked nothing.
            Err(error) if error.param("reason") == Some("answered") => {
                drop(begun);
                let view = self.own(&task).await?;
                self.answer_without_question(answer, &view).await
            }
            Err(error) => Err(error),
        }
    }

    /// An answer for a task that asks nothing now: its words go to it as a message; a decision
    /// has nothing to decide. Neither fails, so that the person sees no failure for it.
    async fn answer_without_question(
        &self,
        answer: Answer,
        view: &CrewTask,
    ) -> Result<Value, ApiError> {
        let is_decision = answer.approve.is_some();
        let words = answer
            .answer
            .filter(|words| !words.trim().is_empty() && !is_decision);
        let Some(words) = words else {
            let why = if is_decision {
                "it asks nothing now (answered, or it went on): nothing was approved or denied"
            } else {
                "it asks nothing now (answered, or it went on): nothing was answered"
            };
            return Ok(json!({
                "task": answers::row(view),
                "answered": false,
                "why": why,
                "next": "Read the task's state. To say something to it, use send.",
            }));
        };
        let _begun = self.call.begin().await?;
        // A late answer wakes nothing: one that does not work keeps it for when it goes on.
        let sent = self
            .crew
            .leave_message(&view.id, CrewSpeaker::Lead, &words)
            .await?;
        let mut said = answers::sent(&sent, true);
        said["answered"] = json!(false);
        said["as"] = json!("message");
        said["why"] = json!("it asked nothing now: your words went to it as a message");
        Ok(said)
    }

    async fn move_task(&self, moving: Move) -> Result<Value, ApiError> {
        if moving.goal.is_some() {
            return self.move_to_goal(moving).await;
        }
        let member = moving
            .member
            .ok_or_else(|| invalid("member", "one_of", "give member, or goal"))?;
        let task = match target(moving.task, moving.tasks)? {
            Target::Many(tasks) => {
                if moving.tier.is_some() {
                    return Err(invalid("tier", "one_task", "tier goes with one task"));
                }
                let params = CrewBatch {
                    member: Some(member),
                    ..of(CrewBatchAction::Move)
                };
                return self.many(tasks, params, Besides::default()).await;
            }
            Target::One(task) => task,
        };
        self.own(&task).await?;
        let _begun = self.call.begin().await?;
        let params = MoveCrewTask { task, member };
        let task = self
            .crew
            .move_task_by(&params, moving.tier, By::Lead)
            .await?;
        Ok(json!({"task": answers::row(&task), "next": answers::WAIT}))
    }

    async fn merge(&self, merge: Merge) -> Result<Value, ApiError> {
        if merge.tasks.is_empty() || merge.tasks.len() > MAX_MERGES {
            return Err(invalid(
                "tasks",
                "count",
                format!("merge 1 to {MAX_MERGES} tasks at once"),
            ));
        }
        let mut rows = Vec::with_capacity(merge.tasks.len());
        let mut unread = Vec::new();
        let mut worst = CrewMergeResult::Merged;
        let mut is_by_hand = false;
        for id in &merge.tasks {
            // What it never read of the board, as it was before it was taken in.
            let warnings = self.crew.unread_warnings(id).await;
            match self.merge_one(id).await {
                Ok(merges) => {
                    for merge in merges {
                        if merge.result == CrewMergeResult::Merged
                            && let Some(told) =
                                super::report_board::unread_warnings(&merge.task.id, &warnings)
                        {
                            unread.push(told);
                        }
                        is_by_hand |= merge.result == CrewMergeResult::HandedIn
                            && merge
                                .task
                                .hand_in
                                .as_ref()
                                .is_some_and(|hand_in| hand_in.by_hand);
                        match merge.result {
                            CrewMergeResult::Conflict | CrewMergeResult::Refused => {
                                worst = merge.result;
                            }
                            CrewMergeResult::HandedIn if worst == CrewMergeResult::Merged => {
                                worst = merge.result;
                            }
                            _ => {}
                        }
                        rows.push(answers::merged(&merge));
                    }
                }
                Err(error) => {
                    worst = CrewMergeResult::Refused;
                    rows.push(json!({
                        "task": {"id": crate::team::stream::clean(id, 20)},
                        "result": CrewMergeResult::Refused,
                        "reason": error.message,
                    }));
                }
            }
        }
        let goal = self.crew.goal_view(self.goal)?;
        let mut answer = json!({
            "results": rows,
            "ahead": goal.landing.map(|landing| landing.ahead),
            "next": answers::after_merge(worst, is_by_hand),
        });
        if !unread.is_empty() {
            answer["about"] = json!(super::board_words::ABOUT_POSTS);
            answer["unread_warnings"] = Value::Array(unread);
        }
        Ok(answer)
    }

    async fn merge_one(&self, task: &str) -> Result<Vec<CrewMerge>, ApiError> {
        self.own(task).await?;
        let _begun = self.call.begin().await?;
        self.crew.merge_tasks_by(&[task.to_owned()], By::Lead).await
    }

    async fn close(&self, close: Close) -> Result<Value, ApiError> {
        let id = match target(close.task, close.tasks)? {
            Target::Many(tasks) => {
                let params = CrewBatch {
                    how: Some(close.how),
                    ..of(CrewBatchAction::Close)
                };
                // Several are closed as accepted or kept only: none leaves a task stuck.
                let besides = Besides {
                    keeps_worktree: close.keep_worktree,
                    ..Besides::default()
                };
                return self.many(tasks, params, besides).await;
            }
            Target::One(task) => task,
        };
        self.own(&id).await?;
        let _begun = self.call.begin().await?;
        let task = self
            .crew
            .close_task_by(&id, close.how, close.keep_worktree, By::Lead)
            .await?;
        let left = self.crew.left_waiting(&id);
        let next = if left.is_empty() {
            answers::WAIT.to_owned()
        } else {
            format!(
                "These wait for it and never start now: {}. Change what they depend on (update), or close them.",
                left.join(", ")
            )
        };
        Ok(json!({"task": answers::row(&task), "next": next}))
    }

    async fn update(&self, update: Update) -> Result<Value, ApiError> {
        self.own(&update.task).await?;
        if let Some(step) = update.hand_in {
            return self.hand_in_step(update, step).await;
        }
        let _begun = self.call.begin().await?;
        let change = Change {
            depends_on: update.depends_on,
            uses: update.uses,
            first: update.first,
        };
        let task = self.crew.update_task(&update.task, change).await?;
        Ok(json!({"task": answers::row(&task), "next": answers::WAIT}))
    }

    async fn land(&self, land: Land) -> Result<Value, ApiError> {
        let _begun = self.call.begin().await?;
        let goal = self
            .crew
            .land_goal_by(self.goal, By::Lead, land.agreed)
            .await?;
        Ok(answers::landed(&goal))
    }

    async fn propose(&self, proposal: Proposal) -> Result<Value, ApiError> {
        let _begun = self.call.begin().await?;
        let conversation = self
            .crew
            .goal_view(self.goal)?
            .session
            .or_else(|| self.crew.grants.lead_session(self.token))
            .unwrap_or_default();
        let lineup = self
            .crew
            .propose_lineup(self.goal, conversation, proposal)
            .await?;
        Ok(json!({
            "lineup": lineup.id,
            "next": "The person sees the card. Say in a sentence what you propose and end your turn; you hear what they decide.",
        }))
    }

    async fn apply(&self, apply: ApplyLineup) -> Result<Value, ApiError> {
        let _begun = self.call.begin().await?;
        let lineup = self
            .crew
            .apply_lineup(&apply.lineup, None, TeamActor::Lead, Some(self.goal))
            .await?;
        let cards: Vec<String> = lineup
            .applied
            .unwrap_or_default()
            .into_iter()
            .map(|card| card.name)
            .collect();
        Ok(json!({
            "applied": cards,
            "next": "Call members for the project's members now, then hand out work with start.",
        }))
    }

    async fn notes(&self, notes: Notes) -> Result<Value, ApiError> {
        let project = self.project()?;
        match notes.text {
            None => {
                let handbook = self.crew.handbook(&project)?;
                Ok(json!({
                    "text": handbook.text,
                    "next": "To change it, call notes with the whole new text.",
                }))
            }
            Some(text) => {
                let _begun = self.call.begin().await?;
                self.crew
                    .set_handbook(&project, &text, TeamActor::Lead)
                    .await?;
                Ok(json!({"saved": true, "next": "Go on."}))
            }
        }
    }
}
