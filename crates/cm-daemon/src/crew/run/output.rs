//! What a run says while it goes on.

use std::sync::Arc;

use cm_proto::{
    CrewActivityKind, CrewEventKind, CrewQuestionKind, CrewQuestionTo, CrewSpeaker, CrewTaskState,
};
use tokio::time::Instant;

use crate::crew::Crew;
use crate::crew::board::state::Event;
use crate::crew::board::{Run, Task};
use crate::crew::engine::Output;

/// Longest activity text shown, in characters.
const MAX_ACTIVITY_CHARS: usize = 200;
/// Longest model and effort a program's word is taken for, in characters.
const MAX_MODEL_CHARS: usize = 100;
const MAX_EFFORT_CHARS: usize = 20;

/// Whether a run that says it has taken in what it began with.
fn takes_in(said: &Output) -> bool {
    match said {
        Output::Session(_)
        | Output::Items(_)
        | Output::Delivered { .. }
        | Output::TurnEnded { .. } => true,
        Output::Activity { kind, .. } => !matches!(
            kind,
            CrewActivityKind::Starting | CrewActivityKind::Retrying
        ),
        _ => false,
    }
}

impl Crew {
    /// Changes run `run` of the task while it is the task's.
    pub(super) fn edit_run<T>(
        &self,
        id: &str,
        run: u64,
        edit: impl FnOnce(&mut Run) -> T,
    ) -> Option<T> {
        self.edit(id, |task| {
            task.live
                .run
                .as_mut()
                .filter(|found| found.id == run)
                .map(edit)
        })
        .flatten()
    }

    /// Its model called a tool: it took the request.
    fn answers(&self, id: &str) {
        if let Some(sign_in) = self.task_sign_in(id) {
            self.worker_answers(&sign_in);
        }
    }

    pub(super) async fn heard(self: &Arc<Self>, id: &str, run: u64, said: Output) {
        let Some((is_ending, is_replaced)) =
            self.edit_run(id, run, |run| (run.is_ending, run.is_replaced))
        else {
            return;
        };
        // Told to end, it says what it still did, and nothing of where the task stands: that is
        // decided. What another member's conversation read, and its id, are not the task's.
        let is_heard = match said {
            Output::Items(_) | Output::Agents(_) => true,
            Output::Session(_) | Output::Delivered { .. } => !is_replaced,
            _ => !is_ending,
        };
        if !is_heard {
            return;
        }
        if takes_in(&said) {
            self.accepted(id, run).await;
        }
        match said {
            Output::Started {
                session,
                chat,
                host,
                model,
            } => {
                self.edit_run(id, run, |run| {
                    run.is_started = true;
                    run.chat = chat;
                    run.host = host;
                });
                self.edit(id, |task| {
                    task.live.is_chat_busy = false;
                    task.live.is_restricted = false;
                    task.live.is_unsandboxed = false;
                    task.live.last_tool = None;
                    task.live.last_output_at = None;
                    if task.session.is_some() && session.is_some() {
                        task.session = session;
                    } else if let Some(run) = &mut task.live.run {
                        run.session = session;
                    }
                    if model.is_some() {
                        task.live.said.model.clone_from(&model);
                    }
                    if task.model.is_none() {
                        task.model = model;
                    }
                });
                self.keep(id).await;
                self.deliver_held(id, false).await;
            }
            Output::Session(session) => {
                self.edit(id, |task| task.session = Some(session));
                self.keep(id).await;
            }
            Output::Settings { model, effort } => self.said_settings(id, model, effort),
            Output::Items(items) => {
                if self.edit(id, |task| {
                    !std::mem::replace(&mut task.has_transcript, true)
                }) == Some(true)
                {
                    self.keep(id).await;
                }
                self.heard_agents(id, &items);
                self.record_items(id, items);
            }
            Output::Agents(agents) => self.said_agents(id, agents),
            Output::Activity { kind, text } => {
                self.edit_run(id, run, |run| run.is_in_turn = true);
                self.answered_there(id).await;
                let is_call = matches!(kind, CrewActivityKind::Command | CrewActivityKind::Tool);
                if is_call {
                    self.answers(id);
                }
                let text = text
                    .map(|text| crate::team::stream::clean(&text, MAX_ACTIVITY_CHARS))
                    .filter(|text| !text.is_empty());
                if let Some(text) = text.as_deref().filter(|_| is_call) {
                    self.called(id, text);
                }
                self.set_activity(id, kind, text);
            }
            Output::Delivered { id: message } => self.was_read(id, run, &message).await,
            Output::Undelivered {
                id: message,
                reason,
            } => self.was_not_read(id, &message, &reason).await,
            Output::Watched(is_watched) => {
                self.edit_run(id, run, |run| run.is_watched = is_watched);
            }
            Output::PersonSpoke { text } => self.person_spoke(id, run, &text).await,
            Output::Asked {
                text,
                options,
                to,
                is_open,
            } => {
                if is_open {
                    self.edit_run(id, run, |run| run.is_in_turn = false);
                }
                self.asked_itself(id, &text, options, to, None, is_open)
                    .await;
            }
            Output::Needs {
                kind,
                text,
                options,
            } => {
                self.edit_run(id, run, |run| run.is_in_turn = false);
                self.needs_person(id, kind, &text, options).await;
            }
            Output::Held(hold) => self.held(id, hold).await,
            Output::TurnEnded { text } => self.turn_ended(id, run, text).await,
            Output::Quota(readings) => {
                if let Some(sign_in) = self.task_sign_in(id) {
                    self.heard_quota(&sign_in, readings);
                }
            }
            Output::Heard => self.heard_from(id),
            Output::Silent { minutes } => self.fell_silent(id, minutes).await,
            Output::Restricted(is_restricted) => self.restricted(id, is_restricted),
            Output::Sandboxed(is_sandboxed) => {
                self.edit(id, |task| task.live.is_unsandboxed = !is_sandboxed);
            }
        }
    }

    /// What it said it works with shows in its row from now on.
    fn said_settings(&self, id: &str, model: Option<String>, effort: Option<String>) {
        let bound = |value: Option<String>, most| {
            value
                .map(|value| crate::team::stream::clean(&value, most).trim().to_owned())
                .filter(|value| !value.is_empty())
        };
        let (model, effort) = (
            bound(model, MAX_MODEL_CHARS),
            bound(effort, MAX_EFFORT_CHARS),
        );
        let is_new = self.edit(id, |task| {
            let said = &mut task.live.said;
            let before = said.clone();
            if model.is_some() {
                said.model = model;
            }
            if effort.is_some() {
                said.effort = effort;
            }
            *said != before
        });
        if is_new == Some(true) {
            self.publish_task(id);
        }
    }

    /// The conversation took in what the run began with, and can be gone on with. The messages
    /// in it are said to be read one by one.
    async fn accepted(&self, id: &str, run: u64) {
        let is_its = self.edit(id, |task| {
            let found = task.live.run.as_mut().filter(|found| found.id == run);
            let Some(found) = found.filter(|found| !found.is_accepted) else {
                return false;
            };
            found.is_accepted = true;
            let session = found.session.take();
            let is_its = session.is_some() && task.session.is_none();
            if is_its {
                task.session = session;
            }
            is_its
        });
        if is_its == Some(true) {
            self.keep(id).await;
        }
    }

    /// The person typed in the conversation itself: it goes on, whatever it was; a report it
    /// made stays until another.
    async fn person_spoke(self: &Arc<Self>, id: &str, run: u64, text: &str) {
        self.edit_run(id, run, |run| {
            run.is_in_turn = true;
            run.settled = None;
        });
        let is_going_on = self.edit(id, |task: &mut Task| {
            let reported = task.outcome.filter(|_| task.state == CrewTaskState::Done);
            let moved = task.apply(Event::Speak, jiff::Timestamp::now()).is_ok();
            if moved && let Some(outcome) = reported {
                task.live.reported = Some(crate::crew::board::Reported {
                    outcome,
                    is_news: false,
                });
            }
            if moved {
                task.live.is_nudged = false;
            }
            moved
        });
        if is_going_on == Some(true) {
            self.keep(id).await;
            self.note(
                id,
                CrewEventKind::Messaged,
                Some(CrewSpeaker::You),
                Some(text.to_owned()),
            )
            .await;
        }
    }

    /// It asks in its program's own way; the next message is the answer, but to a `kind` that
    /// is answered where the program asks.
    pub(super) async fn asked_itself(
        self: &Arc<Self>,
        id: &str,
        text: &str,
        options: Vec<String>,
        to: CrewQuestionTo,
        kind: Option<CrewQuestionKind>,
        is_open: bool,
    ) {
        let text = crate::team::live::bound::text(text, cm_proto::MAX_CREW_MESSAGE_BYTES);
        let options = options
            .iter()
            .map(|option| crate::team::stream::clean(option, 200))
            .filter(|option| !option.is_empty())
            .take(6)
            .collect();
        let asked = self.take_question(id, &text, options, to, kind, None).await;
        if let Err(error) = asked {
            tracing::info!(task = id, code = %error.code, "a member's own question was not taken");
            return;
        }
        self.edit(id, |task| task.live.is_held_open = is_open);
        self.settle_run(id);
    }

    /// It goes on after a question it held open: the person answered it in the conversation.
    pub(super) async fn answered_there(self: &Arc<Self>, id: &str) {
        let is_answered = self.edit(id, |task| {
            let is_open = std::mem::take(&mut task.live.is_held_open);
            is_open
                && task.state == CrewTaskState::Asking
                && task.apply(Event::Speak, jiff::Timestamp::now()).is_ok()
        });
        if is_answered == Some(true) {
            self.edit(id, |task| {
                if let Some(run) = &mut task.live.run {
                    run.settled = None;
                }
            });
            self.keep(id).await;
        }
    }

    /// Now the run has nothing more to do for its task: it ends in a while.
    pub(super) fn settle_run(&self, id: &str) {
        self.edit(id, |task| {
            if let Some(run) = &mut task.live.run {
                run.settled.get_or_insert_with(Instant::now);
                run.poke.notify_one();
            }
        });
    }
}
