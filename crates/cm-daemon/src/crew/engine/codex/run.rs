//! One run over the app server: its turns, steering, interrupting, pausing.

mod heard;

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use cm_proto::{CrewActivityKind, TeamJobItem, TeamQuotaReading};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::super::host::{self, Host};
use super::super::program::process::until;
use super::super::steps::Steps;
use super::super::{End, Input, Message, Output, RunSpec, Start, frame};
use super::items::Items;
use super::open::{self, Failed, Opened, Opening};
use super::requests::Question;
use super::rpc::{Incoming, Rpc};
use crate::team::agents::Agent;
use crate::team::watchdog::{Patience, Quiet, patience};

/// How long an interrupted turn may take to end before the program is.
const INTERRUPT_WAIT: Duration = Duration::from_secs(15);

/// The turn under way; its id once the server said it.
#[derive(Default)]
struct Turn {
    id: Option<String>,
    is_interrupted: bool,
}

/// A request for input, answered by the next message.
struct Asked {
    id: Value,
    question: Question,
}

/// What an incoming thing leads to.
enum Outcome {
    End(End),
    /// The turn was refused for its service tier: once more, without one.
    WithoutTier,
}

/// What an answer that is on its way is to.
enum Expecting {
    Turn,
    /// The message's id.
    Steer(String),
    Interrupt,
}

pub(super) struct Run<'a> {
    host: &'a Host,
    agent: &'a Agent,
    spec: &'a RunSpec,
    output: mpsc::Sender<Output>,
    /// `None` once it ended between turns: the next message starts another.
    rpc: Option<Rpc>,
    thread: String,
    model: Option<String>,
    effort: Option<String>,
    /// The service tier it asks for; forgotten once it was refused.
    tier: Option<String>,
    turn: Option<Turn>,
    expecting: HashMap<u64, Expecting>,
    /// Messages for the next turn.
    waiting: VecDeque<Message>,
    /// Messages on their way to the thread, which the server has not said it has.
    steered: Vec<Message>,
    asked: Option<Asked>,
    /// What the turn under way was started with, until the thread has it.
    turn_input: Option<Vec<Value>>,
    /// Of the spec, until the thread has what the run begins with.
    carried: Vec<String>,
    /// So long the thread, a new one, is not said either.
    is_untold: bool,
    items: Items,
    steps: Steps,
    last_words: String,
    tokens: (Option<u64>, Option<u64>),
    windows: Vec<TeamQuotaReading>,
    is_retrying: bool,
    pause_at: Option<Instant>,
    interrupt_until: Option<Instant>,
    quiet: Quiet,
    patience: Patience,
    /// Its sandbox keeps `.git` read-only.
    is_restricted: bool,
    /// Whether it runs commands in a sandbox; `None` until Codex says.
    is_sandboxed: Option<bool>,
    /// No turn has taken the words that say so yet.
    owes_no_commit: bool,
    /// `turn/start` says the sandbox and approvals; not once Codex refused that.
    sends_policy: bool,
}

impl<'a> Run<'a> {
    pub(super) fn new(
        host: &'a Host,
        agent: &'a Agent,
        spec: &'a RunSpec,
        output: mpsc::Sender<Output>,
        opened: Opened,
        waiting: VecDeque<Message>,
    ) -> Self {
        Self {
            host,
            agent,
            spec,
            output,
            rpc: Some(opened.rpc),
            thread: opened.thread,
            model: opened.model,
            effort: opened.effort,
            tier: None,
            turn: None,
            expecting: HashMap::new(),
            waiting,
            steered: Vec::new(),
            asked: None,
            turn_input: None,
            carried: spec.carried.clone(),
            is_untold: false,
            items: Items::default(),
            steps: Steps::default(),
            last_words: String::new(),
            tokens: (None, None),
            windows: Vec::new(),
            is_retrying: false,
            pause_at: None,
            interrupt_until: None,
            quiet: Quiet::new(),
            patience: patience(),
            is_restricted: opened.is_restricted,
            is_sandboxed: opened.is_sandboxed,
            owes_no_commit: opened.is_restricted,
            sends_policy: true,
        }
    }

    pub(super) fn ask_tier(&mut self, tier: Option<String>) {
        self.tier = tier;
    }

    async fn say(&mut self, output: Output) {
        let _ = self.output.send(output).await;
    }

    async fn activity(&mut self, kind: CrewActivityKind, text: Option<String>) {
        self.say(Output::Activity { kind, text }).await;
    }

    pub(super) async fn follow(&mut self, input: &mut mpsc::Receiver<Input>) -> End {
        tracing::info!(task = self.spec.task, "codex started on a task");
        let is_fresh = matches!(self.spec.start, Start::Fresh { .. });
        self.is_untold = is_fresh;
        let started = Output::Started {
            session: (!is_fresh).then(|| self.thread.clone()),
            chat: None,
            host: None,
            model: self.model.clone(),
        };
        self.say(started).await;
        if self.effort.is_some() {
            self.say(Output::Settings {
                model: None,
                effort: self.effort.clone(),
            })
            .await;
        }
        self.say(Output::Items(vec![TeamJobItem::Started {
            model: self.model.clone(),
            session: Some(self.thread.clone()),
        }]))
        .await;
        if self.is_restricted {
            self.say(Output::Restricted(true)).await;
        }
        if let Some(is_sandboxed) = self.is_sandboxed {
            self.say(Output::Sandboxed(is_sandboxed)).await;
        }
        match &self.spec.start {
            Start::Fresh { prompt } => {
                let first = vec![text_input(&frame::from_crew(prompt))];
                self.start_turn(first, None).await;
            }
            Start::Resume {
                message: Some(message),
                ..
            } => {
                self.waiting.push_front(message.clone());
                self.next_turn().await;
            }
            Start::Resume { message: None, .. } => {
                let first = vec![text_input(frame::CONTINUE)];
                self.start_turn(first, None).await;
            }
        }
        loop {
            let quiet_at = self.silence_due();
            let pause_at = self
                .pause_at
                .filter(|_| self.turn.as_ref().is_some_and(|turn| !turn.is_interrupted));
            let interrupt_until = self.interrupt_until;
            let ended = tokio::select! {
                incoming = next(&mut self.rpc) => {
                    match self.heard(incoming).await {
                        Some(Outcome::End(end)) => Some(end),
                        Some(Outcome::WithoutTier) => self.without_tier(input).await,
                        None => None,
                    }
                }
                given = input.recv() => match given {
                    Some(Input::Message { message, interrupt }) => {
                        self.message(message, interrupt, input).await
                    }
                    Some(Input::PauseSoon { deadline }) => self.pause(deadline).await,
                    // No terminal of Claude Code's holds it.
                    Some(Input::CloseMenu(_)) => None,
                    Some(Input::Stop) | None => Some(End::Stopped),
                },
                () = until(pause_at) => {
                    self.interrupt().await;
                    None
                }
                () = until(interrupt_until) => self.would_not_stop(input).await,
                () = until(quiet_at) => {
                    let minutes = self.quiet.tell();
                    self.say(Output::Silent { minutes }).await;
                    None
                }
            };
            if let Some(end) = ended {
                return end;
            }
        }
    }

    /// Ends the program, the turn under way first.
    pub(super) async fn finish(&mut self) {
        if self.turn.as_ref().is_some_and(|turn| !turn.is_interrupted) {
            self.interrupt().await;
        }
        if let Some(rpc) = self.rpc.take() {
            rpc.end().await;
        }
    }

    /// When the silence of the turn under way is to be told; `None` while it waits on anybody.
    fn silence_due(&self) -> Option<Instant> {
        let turn = self.turn.as_ref()?;
        if turn.is_interrupted || self.asked.is_some() {
            return None;
        }
        self.quiet.tell_at(&self.patience, self.steps.is_mid_step())
    }

    /// The person's own Codex app lists the thread too: its name says where it came from.
    async fn name_thread(&mut self) {
        let name = frame::crew_thread_name(&self.spec.title);
        let params = json!({"threadId": self.thread, "name": name});
        if let Some(rpc) = &mut self.rpc {
            // Its answer, or a Codex without the method, changes nothing.
            rpc.ask("thread/name/set", params).await;
        }
    }

    async fn sandbox_is(&mut self, is_restricted: bool, is_sandboxed: Option<bool>) {
        if std::mem::replace(&mut self.is_restricted, is_restricted) != is_restricted {
            self.owes_no_commit = is_restricted;
            self.say(Output::Restricted(is_restricted)).await;
        }
        // One that no longer says may have a sandbox now.
        let is_sandboxed = is_sandboxed.or(self.is_sandboxed.map(|_| true));
        if std::mem::replace(&mut self.is_sandboxed, is_sandboxed) != is_sandboxed
            && let Some(is_sandboxed) = is_sandboxed
        {
            self.say(Output::Sandboxed(is_sandboxed)).await;
        }
    }

    async fn start_turn(&mut self, input: Vec<Value>, client_id: Option<&str>) {
        let mut said = input.clone();
        if self.owes_no_commit {
            said.push(text_input(frame::NO_COMMIT));
        }
        let mut params = json!({"threadId": self.thread, "input": said});
        self.turn_input = Some(input);
        if self.sends_policy {
            params["approvalPolicy"] = json!("never");
            params["sandboxPolicy"] = json!({"type": "dangerFullAccess"});
        }
        if let Some(id) = client_id {
            params["clientUserMessageId"] = json!(id);
        }
        if let Some(tier) = &self.tier {
            params["serviceTier"] = json!(tier);
        }
        let Some(rpc) = &mut self.rpc else {
            return;
        };
        let id = rpc.ask("turn/start", params).await;
        self.expecting.insert(id, Expecting::Turn);
        self.turn = Some(Turn::default());
        self.quiet = Quiet::new();
        self.last_words.clear();
        if let Some((kind, text)) = self.steps.turn_began() {
            self.activity(kind, text).await;
        }
    }

    /// Starts the next turn with the first message that waits; the rest is steered into it, so
    /// that each is said to be read by itself.
    async fn next_turn(&mut self) {
        if self.turn.is_some() || self.pause_at.is_some() || self.rpc.is_none() {
            return;
        }
        let Some(message) = self.waiting.pop_front() else {
            return;
        };
        let input = message_input(self.spec, &message).await;
        let id = message.id.clone();
        self.steered.push(message);
        self.start_turn(input, Some(&id)).await;
    }

    /// Steers the messages that wait into the turn under way.
    async fn steer_waiting(&mut self) {
        loop {
            let turn = match &self.turn {
                Some(Turn {
                    id: Some(id),
                    is_interrupted: false,
                }) if self.asked.is_none() && self.pause_at.is_none() => id.clone(),
                _ => return,
            };
            let Some(message) = self.waiting.pop_front() else {
                return;
            };
            let input = message_input(self.spec, &message).await;
            let params = json!({
                "threadId": self.thread,
                "expectedTurnId": turn,
                "clientUserMessageId": message.id,
                "input": input,
            });
            let Some(rpc) = &mut self.rpc else {
                return;
            };
            let id = rpc.ask("turn/steer", params).await;
            self.expecting
                .insert(id, Expecting::Steer(message.id.clone()));
            self.steered.push(message);
        }
    }

    async fn message(
        &mut self,
        message: Message,
        interrupt: bool,
        input: &mut mpsc::Receiver<Input>,
    ) -> Option<End> {
        if self.pause_at.is_some() {
            // Not read: it goes with the next start.
            return None;
        }
        if !interrupt && let Some(asked) = self.asked.take() {
            let answer = asked.question.answer(message.text.trim());
            if let Some(rpc) = &mut self.rpc {
                rpc.answer(&asked.id, answer).await;
            }
            self.quiet = Quiet::new();
            self.say(Output::Delivered { id: message.id }).await;
            return None;
        }
        self.waiting.push_back(message);
        if self.rpc.is_none()
            && let Some(end) = self.reopen(input).await
        {
            return Some(end);
        }
        if self.turn.is_none() {
            self.next_turn().await;
        } else if interrupt {
            self.interrupt().await;
        } else {
            self.steer_waiting().await;
        }
        None
    }

    /// The server ended between turns: another one takes the thread up.
    async fn reopen(&mut self, input: &mut mpsc::Receiver<Input>) -> Option<End> {
        let thread = self.thread.clone();
        let mut opening = Opening {
            host: self.host,
            agent: self.agent,
            spec: self.spec,
            session: Some(&thread),
            input,
            waiting: &mut self.waiting,
            output: &self.output,
        };
        match opening.open(&mut self.tier).await {
            Ok(opened) => {
                self.rpc = Some(opened.rpc);
                self.thread = opened.thread;
                self.sandbox_is(opened.is_restricted, opened.is_sandboxed)
                    .await;
                None
            }
            Err(Failed::End(end)) => Some(end),
            Err(Failed::Unsupported(detail) | Failed::Refused(detail)) => {
                Some(End::Exited { detail })
            }
            Err(Failed::Tier) => None,
        }
    }

    /// Ends the turn under way; the server goes on.
    async fn interrupt(&mut self) {
        // Whatever it asked is not asked any more.
        self.asked = None;
        let Some(turn) = &mut self.turn else {
            return;
        };
        if turn.is_interrupted {
            return;
        }
        // One whose id is not known yet is interrupted once it is.
        let Some(id) = turn.id.clone() else {
            turn.is_interrupted = true;
            return;
        };
        turn.is_interrupted = true;
        self.ask_to_interrupt(&id).await;
    }

    async fn ask_to_interrupt(&mut self, turn: &str) {
        self.interrupt_until = Some(Instant::now() + INTERRUPT_WAIT);
        let params = json!({"threadId": self.thread, "turnId": turn});
        if let Some(rpc) = &mut self.rpc {
            let id = rpc.ask("turn/interrupt", params).await;
            self.expecting.insert(id, Expecting::Interrupt);
        }
    }

    /// Messages that did not reach the thread go first into the next turn.
    fn steered_wait(&mut self) {
        for message in std::mem::take(&mut self.steered).into_iter().rev() {
            self.waiting.push_front(message);
        }
    }

    /// The interrupted turn did not end in time: its program does.
    async fn would_not_stop(&mut self, input: &mut mpsc::Receiver<Input>) -> Option<End> {
        self.interrupt_until = None;
        if let Some(rpc) = self.rpc.take() {
            rpc.end().await;
        }
        if self.pause_at.is_some() {
            return Some(End::Paused);
        }
        self.turn = None;
        self.steps.clear();
        self.expecting.clear();
        self.steered_wait();
        if let Some(end) = self.reopen(input).await {
            return Some(end);
        }
        self.next_turn().await;
        None
    }

    async fn pause(&mut self, deadline: Instant) -> Option<End> {
        if self.turn.is_none() {
            return Some(End::Paused);
        }
        self.pause_at = Some(self.pause_at.map_or(deadline, |at| at.min(deadline)));
        self.pause_if_free().await;
        None
    }

    async fn pause_if_free(&mut self) {
        if self.pause_at.is_some() && !self.steps.is_mid_step() {
            self.interrupt().await;
        }
    }

    /// The refused turn's words again.
    async fn turn_again(&mut self) {
        let input = self.turn_input.take();
        if self.steered.is_empty() {
            let again = input.unwrap_or_else(|| vec![text_input(frame::AGAIN)]);
            self.start_turn(again, None).await;
        } else {
            self.steered_wait();
            self.next_turn().await;
        }
    }

    /// The service tier was refused: the thread goes on in another server without one, with what
    /// the turn was to read when it has not got that.
    async fn without_tier(&mut self, input: &mut mpsc::Receiver<Input>) -> Option<End> {
        if let Some(tier) = self.tier.take() {
            open::say_without_tier(&self.output, &tier).await;
        }
        if let Some(rpc) = self.rpc.take() {
            rpc.end().await;
        }
        self.turn = None;
        self.steps.clear();
        self.expecting.clear();
        if let Some(end) = self.reopen(input).await {
            return Some(end);
        }
        self.turn_again().await;
        None
    }
}

async fn message_input(spec: &RunSpec, message: &Message) -> Vec<Value> {
    let images = message.images.iter().map(host::image).collect();
    let paths = host::save_images(&spec.worktree, &message.id, images).await;
    let mut input = vec![text_input(&frame::words(message))];
    input.extend(
        paths
            .into_iter()
            .map(|path| json!({"type": "localImage", "path": path})),
    );
    input
}

fn text_input(text: &str) -> Value {
    json!({"type": "text", "text": text, "text_elements": []})
}

async fn next(rpc: &mut Option<Rpc>) -> Incoming {
    match rpc {
        Some(rpc) => rpc.next().await,
        None => std::future::pending().await,
    }
}
