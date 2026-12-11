//! One run of a program: its turns, the messages between and during them, pausing and stopping.

mod heard;

use std::collections::VecDeque;
use std::time::Duration;

use cm_proto::{CrewActivityKind, HostAgentKind, Signal};
use serde_json::json;
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::super::host::Host;
use super::super::steps::Steps;
use super::super::{End, Input, Message, Output, RunSpec, Start, frame};
use super::launch::{self, From, StartWith, Words};
use super::process::{Heard, INTERRUPT_GRACE, Program, until};
use crate::team::agents::{Agent, command};
use crate::team::output::Parser;
use crate::team::watchdog::{Patience, Quiet, patience};

/// How long Claude Code may take to end a turn it was asked to interrupt.
const INTERRUPT_ANSWER: Duration = Duration::from_secs(10);
/// How long a program that gave its answer may take to end, and once a message waits for it.
const LAST_WORD_GRACE: Duration = Duration::from_secs(120);
const HURRIED_GRACE: Duration = Duration::from_secs(5);
/// A plain program's latest line is shown at most this often.
const LINE_EVERY: Duration = Duration::from_secs(1);

/// The turn under way.
#[derive(Default)]
struct Turn {
    is_interrupted: bool,
}

/// A line written to Claude Code and not yet taken; its acknowledgement repeats the words.
struct Written {
    messages: Vec<Message>,
    words: String,
}

pub(super) struct Run<'a> {
    host: &'a Host,
    agent: Agent,
    spec: &'a RunSpec,
    output: mpsc::Sender<Output>,
    program: Option<Program>,
    parser: Parser,
    turn: Option<Turn>,
    session: Option<String>,
    is_announced: bool,
    /// The task of a program without conversations, which runs it again.
    kept: Option<String>,
    /// What the run begins with, until its conversation began and has it.
    first: Option<String>,
    /// What the turn under way was started with, until its conversation began.
    asked: Option<String>,
    /// What it answered last.
    previous: Option<String>,
    /// Messages for the next turn.
    waiting: VecDeque<Message>,
    /// Messages the program was started with, delivered once it says anything.
    starting: Vec<Message>,
    /// Of the spec, until the worker has what the run begins with.
    carried: Vec<String>,
    /// So long a new conversation is not said either.
    untold: Option<String>,
    has_begun: bool,
    written: VecDeque<Written>,
    steps: Steps,
    quiet: Quiet,
    patience: Patience,
    /// A pause: when the turn under way is cut short.
    pause_at: Option<Instant>,
    /// Claude Code did not end the turn it was asked to interrupt by then.
    interrupt_at: Option<Instant>,
    line_said_at: Option<Instant>,
    /// The service tier a Codex is asked for; forgotten once it was refused.
    tier: Option<String>,
    has_turned: bool,
    /// The text a catalog CLI reads from a file.
    written_text: Option<tempfile::TempPath>,
    interrupts: u32,
}

impl<'a> Run<'a> {
    pub(super) fn new(
        host: &'a Host,
        agent: Agent,
        spec: &'a RunSpec,
        output: mpsc::Sender<Output>,
    ) -> Self {
        let session = match &spec.start {
            Start::Resume { session, .. } if !agent.is_rerun() => Some(session.clone()),
            _ => None,
        };
        Self {
            parser: Parser::of(agent.kind),
            host,
            agent,
            spec,
            output,
            program: None,
            turn: None,
            session,
            is_announced: false,
            kept: None,
            first: None,
            asked: None,
            previous: None,
            waiting: VecDeque::new(),
            starting: Vec::new(),
            carried: spec.carried.clone(),
            untold: None,
            has_begun: false,
            written: VecDeque::new(),
            steps: Steps::default(),
            quiet: Quiet::new(),
            patience: patience(),
            pause_at: None,
            interrupt_at: None,
            line_said_at: None,
            tier: command::value(spec.tier.as_deref())
                .filter(|tier| crate::team::models::is_tier(tier))
                .map(str::to_owned),
            has_turned: false,
            written_text: None,
            interrupts: 0,
        }
    }

    /// Messages for the turn after the first.
    pub(super) fn wait(&mut self, messages: VecDeque<Message>) {
        self.waiting.extend(messages);
    }

    fn is_live(&self) -> bool {
        self.agent.kind == HostAgentKind::ClaudeCode
    }

    async fn say(&mut self, output: Output) {
        let _ = self.output.send(output).await;
    }

    async fn activity(&mut self, kind: CrewActivityKind, text: Option<String>) {
        self.say(Output::Activity { kind, text }).await;
    }

    /// The first turn; an end when it could not start.
    pub(super) async fn begin(&mut self) -> Option<End> {
        self.activity(CrewActivityKind::Starting, None).await;
        match &self.spec.start {
            Start::Fresh { prompt } => {
                if self.agent.is_rerun() {
                    self.kept = Some(prompt.clone());
                } else {
                    self.first = Some(prompt.clone());
                }
                let words = Words::plain(if self.is_live() {
                    frame::no_command(prompt)
                } else {
                    prompt.clone()
                });
                self.launch(words, true).await.err()
            }
            Start::Resume { message, .. } => {
                if self.agent.is_rerun() {
                    return Some(End::ConversationGone {
                        detail: "this worker keeps no conversation to go on with".into(),
                    });
                }
                match message {
                    Some(message) => {
                        self.waiting.push_front(message.clone());
                        self.next_turn().await
                    }
                    None => {
                        let words = Words::plain(frame::CONTINUE.to_owned());
                        self.launch(words, false).await.err()
                    }
                }
            }
        }
    }

    /// Starts the program for a turn that says `words`.
    async fn launch(&mut self, words: Words, is_fresh: bool) -> Result<(), End> {
        let from = match (&self.session, &self.kept) {
            _ if is_fresh => From::Fresh,
            (Some(session), _) => From::Session(session),
            (None, Some(task)) => From::Rerun {
                task,
                previous: self.previous.as_deref(),
            },
            (None, None) => From::Fresh,
        };
        let start = StartWith {
            is_first: !self.has_turned,
            tier: self.tier.as_deref(),
        };
        let ready = launch::prepare(self.host, &self.agent, self.spec, &words, from, start).await?;
        let process = self.host.start(&self.agent, self.spec, ready.args).await?;
        tracing::info!(
            task = self.spec.task,
            kind = self.agent.what(),
            "an agent on this computer started on a task"
        );
        self.written_text = ready.written;
        self.asked = Some(words.text.clone());
        self.parser = Parser::of(self.agent.kind);
        let mut program = Program::new(process);
        program.write(ready.input).await;
        if !self.is_live() {
            program.close_input().await;
        } else {
            self.written.push_back(Written {
                messages: std::mem::take(&mut self.starting),
                words: words.text,
            });
        }
        self.program = Some(program);
        self.has_turned = true;
        self.turn_began().await;
        if self.agent.is_rerun() {
            self.announce(None, None).await;
        }
        Ok(())
    }

    async fn turn_began(&mut self) {
        self.turn = Some(Turn::default());
        self.quiet = Quiet::new();
        if let Some((kind, text)) = self.steps.turn_began() {
            self.activity(kind, text).await;
        }
    }

    /// Starts the next turn with the messages that wait, if any and once nothing is in the way.
    async fn next_turn(&mut self) -> Option<End> {
        if self.turn.is_some() || self.waiting.is_empty() || self.pause_at.is_some() {
            return None;
        }
        if self.program.is_some() && !self.is_live() {
            // It gave its answer and is ending: the next turn starts once it did.
            if let Some(program) = &mut self.program {
                program.expect_end(HURRIED_GRACE);
            }
            return None;
        }
        let messages: Vec<Message> = self.waiting.drain(..).collect();
        let has_session = self.session.is_some();
        let words = launch::words(&self.agent, &self.spec.worktree, has_session, &messages).await;
        if self.program.is_some() {
            self.write(words, messages).await;
            self.turn_began().await;
            return None;
        }
        self.starting = messages;
        self.launch(words, false).await.err()
    }

    /// Writes a message to the Claude Code that runs.
    async fn write(&mut self, words: Words, messages: Vec<Message>) {
        if let Some(program) = &mut self.program {
            program.write(words.claude_line()).await;
        }
        self.written.push_back(Written {
            messages,
            words: words.text,
        });
    }

    /// Writes `message` to the Claude Code that runs, for its next step.
    async fn write_message(&mut self, message: Message) {
        let words = launch::words(
            &self.agent,
            &self.spec.worktree,
            true,
            std::slice::from_ref(&message),
        )
        .await;
        self.write(words, vec![message]).await;
    }

    pub(super) async fn follow(&mut self, input: &mut mpsc::Receiver<Input>) -> End {
        loop {
            let quiet_at = self.silence_due();
            let pause_at = self
                .pause_at
                .filter(|_| self.turn.as_ref().is_some_and(|turn| !turn.is_interrupted));
            let interrupt_at = self.interrupt_at;
            let ended = tokio::select! {
                heard = heard(&mut self.program) => self.heard(heard).await,
                given = input.recv() => match given {
                    Some(Input::Message { message, interrupt }) => {
                        self.message(message, interrupt).await
                    }
                    Some(Input::PauseSoon { deadline }) => self.pause(deadline),
                    // No terminal of Claude Code's holds it.
                    Some(Input::CloseMenu(_)) => None,
                    Some(Input::Stop) | None => Some(End::Stopped),
                },
                () = until(pause_at) => {
                    self.interrupt();
                    None
                }
                () = until(interrupt_at) => {
                    // It goes on in its conversation, in a program of its own.
                    self.interrupt_at = None;
                    self.signal(Signal::Int);
                    None
                }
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

    /// Ends whatever of it still runs.
    pub(super) async fn finish(&mut self) {
        if let Some(program) = self.program.take() {
            program.end().await;
        }
    }

    /// When the silence of the turn under way is to be told.
    fn silence_due(&self) -> Option<Instant> {
        let turn = self.turn.as_ref()?;
        if turn.is_interrupted {
            return None;
        }
        self.quiet
            .tell_at(&self.patience, self.parser.is_mid_step())
    }

    async fn message(&mut self, message: Message, interrupt: bool) -> Option<End> {
        if self.pause_at.is_some() {
            // Not read: it goes with the next start.
            return None;
        }
        let Some(turn) = &self.turn else {
            self.waiting.push_back(message);
            return self.next_turn().await;
        };
        if self.is_live() && !interrupt && !turn.is_interrupted {
            self.write_message(message).await;
            return None;
        }
        self.waiting.push_back(message);
        if interrupt && !turn.is_interrupted {
            if self.is_live() && self.session.is_some() {
                self.interrupt_claude().await;
            } else {
                self.interrupt();
            }
        }
        None
    }

    /// Asks Claude Code to end the turn; its program goes on.
    async fn interrupt_claude(&mut self) {
        self.interrupts += 1;
        let request = json!({
            "type": "control_request",
            "request_id": format!("cm-interrupt-{}", self.interrupts),
            "request": {"subtype": "interrupt"},
        });
        if let Some(program) = &mut self.program {
            program.write(format!("{request}\n")).await;
        }
        if let Some(turn) = &mut self.turn {
            turn.is_interrupted = true;
        }
        self.interrupt_at = Some(Instant::now() + INTERRUPT_ANSWER);
    }

    /// As Ctrl-C does: the program stops the turn and ends.
    fn interrupt(&mut self) {
        if let Some(turn) = &mut self.turn {
            turn.is_interrupted = true;
        }
        self.signal(Signal::Int);
    }

    fn signal(&mut self, signal: Signal) {
        if let Some(program) = &mut self.program {
            program.signal(signal, INTERRUPT_GRACE);
        }
    }

    fn pause(&mut self, deadline: Instant) -> Option<End> {
        if self.turn.is_none() {
            return Some(End::Paused);
        }
        self.pause_at = Some(self.pause_at.map_or(deadline, |at| at.min(deadline)));
        self.pause_if_free();
        None
    }

    /// A pause under way interrupts the turn once no step runs; never before its conversation
    /// began, as there would be nothing to go on from.
    fn pause_if_free(&mut self) {
        let may_go_on = self.session.is_some() || self.kept.is_some();
        let is_free = self.turn.as_ref().is_some_and(|turn| !turn.is_interrupted)
            && !self.parser.is_mid_step();
        if self.pause_at.is_some() && may_go_on && is_free {
            self.interrupt();
        }
    }
}

async fn heard(program: &mut Option<Program>) -> Heard {
    match program {
        Some(program) => program.next().await,
        None => std::future::pending().await,
    }
}
