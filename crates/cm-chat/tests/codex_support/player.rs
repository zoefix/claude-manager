//! A recording played to the engine: the server's lines as they came, and what the client did as
//! what a person does. What the engine asks is answered as [`super::answers`] says.

use std::collections::{BTreeMap, BTreeSet};

use cm_chat::codex::CodexFact;
use cm_chat::conversation::CommandOutcome;
use cm_chat_proto::{ChatCommandResult, ConversationState};
use serde_json::Value;

use super::ours::{Said, names_a_skill};
use super::parts::Part;
use super::record::{Records, told_in};
use super::sample::{Line, Sample};
use super::start::config_of;
use super::{Harness, START_MS};

/// Long after the engine gave up waiting for whatever may still come right after the last line.
const AFTERWARDS_MS: i64 = 3_000;

pub struct Player<'a> {
    pub harness: Harness,
    pub records: Records,
    pub(super) sample: &'a Sample,
    pub(super) part: &'a Part,
    /// The last line that happened.
    pub(super) current: usize,
    pub is_open: bool,
    /// Lines went astray: what the client did may not be possible.
    pub(super) is_shaken: bool,
    /// Requests of the engine's whose answers come further on, by the place of the answer.
    pub(super) awaited: BTreeMap<usize, Value>,
    /// The client's line being acted out.
    pub(super) acting: Option<usize>,
    pub(super) said: Vec<Said>,
    /// The card each question of the server's became, and what the engine answered it.
    pub(super) cards: BTreeMap<String, String>,
    pub(super) replies: BTreeMap<String, Value>,
    /// The processes the engine ended.
    pub ended: BTreeSet<String>,
    /// Subagents nobody took up on this connection yet, or the conversation itself: the server
    /// tells nothing of them.
    pub(super) silent: BTreeSet<String>,
    /// Rows the server's history had nothing of as the engine read it last, nor had that heard
    /// of them before.
    pub(super) untold: Vec<String>,
    /// The conversation is taken up only to be ended.
    pub(super) is_ending: bool,
    /// The threads whose turn the engine asked to stop.
    pub(super) stopped: BTreeSet<String>,
    /// Turns the server gave to messages the recording has none for.
    pub(super) own_turns: u32,
    /// Single lines went astray, as none of a real connection does: what the server has the
    /// engine may not know of.
    pub(super) loses_lines: bool,
    base: i64,
}

impl<'a> Player<'a> {
    pub fn new(sample: &'a Sample, part: &'a Part) -> Self {
        let mut records = Records::default();
        records.go_on_with(&part.link);
        for at in 0..part.request {
            records.play(sample, at);
        }
        Self::with(sample, part, records)
    }

    /// `records` is what the server has before the part begins.
    pub fn with(sample: &'a Sample, part: &'a Part, mut records: Records) -> Self {
        records.go_on_with(&part.link);
        let opening = &sample.lines[part.request];
        let source = opening.params()["threadId"].as_str().unwrap_or_default();
        let next_turn = |last: &str| {
            let from = records.of(source).iter().skip_while(|turn| turn.id != last);
            from.map(|turn| turn.id.clone()).nth(1)
        };
        let config = config_of(opening, next_turn);
        let base = base_of(sample);
        let mut player = Self {
            harness: Harness::starting_at(base + opening.ms, config),
            records,
            sample,
            part,
            current: part.request,
            is_open: false,
            is_shaken: false,
            awaited: BTreeMap::new(),
            acting: None,
            said: Vec::new(),
            cards: BTreeMap::new(),
            replies: BTreeMap::new(),
            ended: BTreeSet::new(),
            silent: BTreeSet::new(),
            untold: Vec::new(),
            is_ending: false,
            stopped: BTreeSet::new(),
            own_turns: 0,
            loses_lines: false,
            base,
        };
        player.harness.connect();
        player.serve();
        player
    }

    /// The part to its end, and a while beyond.
    pub fn play(&mut self) {
        self.play_to(self.part.last);
        self.wait(AFTERWARDS_MS);
    }

    /// Up to and with the line at `last`; nothing goes on where the server refused to begin.
    pub fn play_to(&mut self, last: usize) {
        for at in self.current + 1..=last {
            let is_over = self.part.thread.is_none() && at > self.part.answer;
            if !is_over {
                self.step(at);
            }
        }
    }

    /// The same engine goes on over the connection of another part, which takes up the
    /// conversation it has. What happens before that only the server knows.
    pub fn go_on_as(&mut self, part: &'a Part) {
        assert_eq!(part.thread, self.part.thread, "another conversation");
        for at in self.current + 1..=part.request {
            self.come_to(at);
        }
        self.part = part;
        self.records.go_on_with(&part.link);
        self.is_open = false;
        self.reconnect();
    }

    pub(super) fn reconnect(&mut self) {
        self.awaited.clear();
        self.acting = None;
        self.replies.clear();
        self.harness.connect();
        self.serve();
    }

    /// The line at `at` happens, for everybody it concerns.
    pub fn step(&mut self, at: usize) {
        let sample = self.sample;
        self.come_to(at);
        let line = &sample.lines[at];
        if line.link != self.part.link {
            return;
        }
        match (line.is_servers, line.is_answer()) {
            (true, true) => self.hear_answer(at),
            (true, false) => self.hear(at),
            (false, true) => self.press(at),
            (false, false) => self.act(at),
        }
        self.serve();
    }

    /// The time of the line at `at` comes, and what it says is so; the engine hears nothing.
    pub fn come_to(&mut self, at: usize) {
        self.wait_until(self.base + self.sample.lines[at].ms);
        self.current = at;
        self.records.play(self.sample, at);
        self.find_ours(at);
    }

    pub fn wait(&mut self, ms: i64) {
        self.wait_until(self.harness.now + ms);
    }

    fn wait_until(&mut self, until: i64) {
        while let Some(due) = self.harness.next_timer().filter(|due| *due <= until) {
            self.harness.advance_to(due);
            self.serve();
        }
        self.harness.advance_to(until);
    }

    /// Answers whatever the engine asks, and what it asks upon that.
    pub(super) fn serve(&mut self) {
        for _ in 0..200 {
            let images = std::mem::take(&mut self.harness.images);
            let sent = self.harness.take_sent();
            if images.is_empty() && sent.is_empty() {
                return;
            }
            for image in images {
                let path = format!("/home/lab/cm/codex-images/t1/{}.png", image.id);
                let image = image.id;
                self.harness.fact(CodexFact::ImageStored { image, path });
            }
            for line in &sent {
                self.respond(line);
            }
        }
        panic!("the engine never stops asking");
    }

    /// The server tells or asks something.
    pub fn hear(&mut self, at: usize) {
        let sample = self.sample;
        let line = &sample.lines[at];
        let is_silent = line
            .thread()
            .is_some_and(|thread| self.silent.contains(thread));
        if !self.part.feeds(line) || (is_silent && !line.is_told_to_all()) {
            return;
        }
        let message = self.as_ours(&line.message);
        if line.is_question() {
            self.ask(message);
        } else {
            self.harness.feed(message);
        }
    }

    fn hear_answer(&mut self, at: usize) {
        let Some(id) = self.awaited.remove(&at) else {
            return;
        };
        if at == self.part.answer {
            self.open(&id);
            return;
        }
        let mut answer = self.as_ours(&self.sample.lines[at].message);
        answer["id"] = id;
        self.harness.feed(answer);
    }

    /// What the client asked for, done by a person. Whatever the engine never asks for by itself
    /// happens as if someone else had asked.
    fn act(&mut self, at: usize) {
        let sample = self.sample;
        let line = &sample.lines[at];
        if !line
            .thread()
            .is_some_and(|thread| self.part.is_main(thread))
        {
            return;
        }
        match line.method() {
            // The engine would have it wait: it is there as if someone else had sent it.
            Some("turn/start") if self.is_server_busy() => {}
            Some("turn/steer") if names_a_skill(&line.params()["input"]) => {}
            Some("turn/start" | "turn/steer") if sample.is_taken(at) => self.say(at),
            Some("thread/compact/start" | "review/start")
                if sample.is_taken(at) && !self.is_server_busy() =>
            {
                self.order(at);
            }
            // A stop is refused in the middle of a turn only where it names another one, or one
            // that has not begun: the engine does neither.
            Some("turn/interrupt") if sample.is_taken(at) || !self.is_busy() => {
                self.acting = Some(at);
                let outcome = self.harness.stop();
                self.expect_done(line, &outcome);
            }
            _ => {}
        }
    }

    /// What the client was told of the history right after it took the conversation up is what
    /// the server has: the recording may lack some of what came before.
    pub(super) fn learn_history(&mut self, thread: &str) {
        let sample = self.sample;
        for at in self.part.answer + 1..sample.lines.len() {
            let line = &sample.lines[at];
            if line.link != self.part.link || line.is_servers || line.thread() != Some(thread) {
                continue;
            }
            if line.method() == Some("turn/start") {
                return;
            }
            let answer = sample.other_half(at).map(|answer| &sample.lines[answer]);
            let told = answer.and_then(|answer| told_in(line, answer));
            if let Some(told) = told.filter(|told| told.is_whole) {
                self.records.believe(&told, &line.link, false);
                return;
            }
        }
    }

    pub(super) fn expect_done(&self, line: &Line, outcome: &CommandOutcome) {
        if !self.is_shaken {
            assert_done(line, outcome);
        }
    }

    /// Whether the conversation, as the viewers see it, is in the middle of a turn.
    pub fn is_busy(&self) -> bool {
        matches!(
            self.harness.state(),
            ConversationState::NeedsApproval
                | ConversationState::NeedsAnswer
                | ConversationState::Replying
        )
    }

    /// Whether a turn runs at the server, or a message of ours is about to begin one there.
    fn is_server_busy(&self) -> bool {
        self.is_on_its_way() || self.is_unfinished()
    }

    /// Whether the server took our last message, and has not begun its turn.
    fn is_on_its_way(&self) -> bool {
        let thread = self.thread();
        let (kept, reverted) = (self.records.of(thread), self.records.reverted(thread));
        let has_begun = |said: &Said| {
            let mut turns = kept.iter().chain(reverted);
            turns.any(|turn| turn.id == said.turn)
        };
        self.said.last().is_some_and(|said| !has_begun(said))
    }

    /// Whether the recording ends in the middle of a turn: our message is about to begin one, or
    /// one runs at the server and nobody was told since it began that the conversation is idle.
    pub fn is_left_in_a_turn(&self) -> bool {
        let about_it = |line: &&Line| line.is_note() && line.thread() == Some(self.thread());
        let is_idle = |line: &Line| match line.method()? {
            "turn/started" => Some(false),
            "thread/status/changed" => Some(line.params()["status"]["type"] != "active"),
            _ => None,
        };
        let told = self.heard().filter(about_it).filter_map(is_idle);
        let is_told_idle = told.last() == Some(true);
        self.is_on_its_way() || (self.is_unfinished() && !is_told_idle)
    }

    /// Whether the recording ended before the last turn did.
    pub fn is_unfinished(&self) -> bool {
        let thread = self.part.thread.as_deref();
        thread.is_some_and(|thread| self.records.is_running(thread))
    }

    /// Whether the engine ended a turn by itself: the server told only that it is idle.
    pub(super) fn is_ended_here(&self) -> bool {
        !self.is_busy() && self.is_unfinished()
    }

    pub fn thread(&self) -> &str {
        self.part.thread.as_deref().unwrap_or_default()
    }

    /// How long after a turn ended, by the server's clock, the clients heard so at the latest.
    pub fn latest_end(&self) -> i64 {
        let lines = self.sample.lines.iter();
        let ends = lines.filter(|line| line.method() == Some("turn/completed"));
        let late = ends.filter_map(|line| {
            let ended = line.params()["turn"]["completedAt"].as_i64()?;
            Some(self.base + line.ms - ended * 1_000)
        });
        late.max().unwrap_or_default()
    }

    /// What the server told on this connection, and the engine heard.
    pub fn heard(&self) -> impl Iterator<Item = &'a Line> {
        let (link, sample) = (self.part.link.as_str(), self.sample);
        let lines = sample.lines[self.part.request..=self.current].iter();
        lines.filter(move |line| line.is_servers && line.link == link)
    }
}

/// When the recording began, by the server's clock.
fn base_of(sample: &Sample) -> i64 {
    let time = |line: &Line| {
        let params = line.params();
        let started = params["startedAtMs"].as_i64();
        Some(started.or_else(|| params["completedAtMs"].as_i64())? - line.ms)
    };
    let notes = sample.lines.iter().filter(|line| line.is_note());
    notes.filter_map(time).max().unwrap_or(START_MS)
}

pub(super) fn assert_done(line: &Line, outcome: &CommandOutcome) {
    let is_done = matches!(outcome, Ok(ChatCommandResult::Done));
    assert!(is_done, "line {}: {outcome:?}", line.number);
}
