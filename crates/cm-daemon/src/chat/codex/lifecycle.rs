//! The relay's life, and the conversation's with it: opened once the account's Codex is ready,
//! given its program and `init` as it runs, read until it ends. A conversation that is let go
//! has what it runs stopped before its relay goes, since the server would run it on.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_chat::codex::{CodexFact, CodexInput, CodexWaiting};
use cm_chat::conversation::{SwitchPart, WaitingMessage, WantedSwitch};
use cm_proto::chat::Timestamp;
use cm_proto::{ApiError, ChatHostRole, ErrorCode, WORKTREE_REMOVE_TIMEOUT};
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::breakage::unseen_folder;
use super::program::{self, RelayRole};
use super::runner::{CodexRunner, Reached};
use super::settings;
use crate::chat::follow::LineFollower;
use crate::chat::handle::RoleSpec;
use crate::chat::recovery::Breakage;
use crate::chat_host::{Owned, TapRole};
use crate::mcp::codex::{self, Given};
use crate::mcp::session::{NoTools, is_tools_late, tools_late};
use crate::runtime::SessionInput;

/// How long a conversation that is let go may take to stop what it runs.
const CLOSE_WAIT: Duration = Duration::from_secs(5);
/// How long its relay then has for what it was asked last: a little longer than whoever asked
/// waits for the answer.
const LAST_WORDS_WAIT: Duration = Duration::from_secs(WORKTREE_REMOVE_TIMEOUT.as_secs() + 5);

/// The relay this runner opened; none until then.
#[derive(Default)]
pub(super) struct Relay {
    open: Option<Open>,
    /// Its program and `init` were written.
    is_greeted: bool,
    is_input_over: bool,
}

struct Open {
    generation: u64,
    lines: LineFollower,
    /// What it is given, in order; nobody waits for it to take that.
    input: mpsc::UnboundedSender<SessionInput>,
    stop: CancellationToken,
}

impl Relay {
    fn new(owned: Owned) -> Self {
        let Owned {
            generation,
            input: role,
            stop,
        } = owned;
        let (input, mut given) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Some(next) = given.recv().await {
                if role.send(next).await.is_err() {
                    break;
                }
            }
        });
        Self {
            open: Some(Open {
                generation,
                lines: LineFollower::new(generation),
                input,
                stop,
            }),
            is_greeted: false,
            is_input_over: false,
        }
    }

    /// Whether it was opened, and did not end yet or was given up.
    pub(super) fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Whether it takes what is written to it.
    pub(super) fn is_greeted(&self) -> bool {
        self.is_open() && self.is_greeted && !self.is_input_over
    }

    fn is_of(&self, generation: u64) -> bool {
        let open = self.open.as_ref();
        open.is_some_and(|open| open.generation == generation)
    }

    fn give(&self, input: SessionInput) {
        if let Some(open) = &self.open {
            let _ = open.input.send(input);
        }
    }

    /// Writes one line, its newline included, after everything written before.
    pub(super) fn write(&self, line: impl Into<Bytes>) {
        self.give(SessionInput::Data(line.into()));
    }

    /// Nothing more is written to it: it sees to what was written last, tidies up and ends by
    /// itself.
    pub(super) fn end_input(&mut self) {
        if !std::mem::replace(&mut self.is_input_over, true) {
            self.give(SessionInput::Eof);
        }
    }

    /// Ends it now, though what was written last may not have reached it.
    pub(super) fn stop(&self) {
        if let Some(open) = &self.open {
            open.stop.cancel();
        }
    }

    /// Nothing more is read of it or written to it.
    pub(super) fn give_up(&mut self) {
        self.stop();
        *self = Self::default();
    }
}

impl CodexRunner {
    pub(super) async fn begin(&mut self) {
        let rebuild = self.config.rebuild.as_ref();
        match rebuild.map(|rebuild| (rebuild.is_given_up, rebuild.cause, rebuild.delay)) {
            None => self.open_relay(),
            Some((false, _, delay)) => self.open_at = Some(Instant::now() + delay),
            Some((true, cause, _)) => self.park(cause).await,
        }
    }

    /// The wait before the relay is opened again is over, or that before the server is asked once
    /// more. An account somebody stopped meanwhile stays stopped.
    pub(super) async fn open_again(&mut self) {
        self.open_at = None;
        if let Some(request) = self.open_request.clone().filter(|_| self.relay.is_open()) {
            self.send(&request);
        } else if self.accounts.is_up(self.host.instance) {
            self.open_relay();
        } else {
            self.account_stopped().await;
        }
    }

    async fn account_stopped(&mut self) {
        self.is_account_told = true;
        self.host.set_recovery(None);
        self.feed(CodexInput::Fact(CodexFact::AccountStopping))
            .await;
    }

    /// Sets out to open the relay; [`Self::on_opened`] hears how that went.
    pub(super) fn open_relay(&mut self) {
        self.open_at = None;
        if self.conversation.is_ended() || self.is_done {
            return;
        }
        let host = Arc::clone(&self.host);
        let (accounts, opener) = (Arc::clone(&self.accounts), Arc::clone(&self.opener));
        let servers = Arc::clone(&self.servers);
        let folder = self.folder.clone();
        let token = self.config.mcp_token.clone();
        let thread = (!self.is_stand_in).then(|| self.known_as.session.clone());
        let is_rejoined = self.config.rebuild.is_some();
        let owned = self.config.owned.as_ref();
        let own = owned.map(|owned| owned.server.clone());
        // Not after a break: whoever took it off the list again since meant it.
        let brings_back = self.config.brings_back && self.config.rebuild.is_none();
        let role = RoleSpec {
            sub_session: self.config.is_sub_session,
            ..program::role()
        };
        let archived = brings_back.then(|| self.config.start.session().to_owned());
        self.opening = Some(Box::pin(async move {
            let Some(cwd) = folder else {
                return Err(unseen_folder(&host.cwd));
            };
            accounts.ready_in(host.instance, &cwd).await?;
            if let Some(thread) = archived {
                accounts.bring_back(host.instance, &thread).await?;
            }
            let given = match &token {
                Some(token) => {
                    let opening = codex::Opening {
                        account: host.instance,
                        token,
                        folder: Path::new(&host.cwd),
                        cwd: &cwd,
                        thread: thread.as_deref(),
                        is_rejoined,
                        own: own.as_ref(),
                    };
                    let given = servers.servers(opening).await;
                    given.map_err(|NoTools| tools_late())?
                }
                // It is opened only to stop what it left running.
                None => Given::default(),
            };
            let relay = opener.open(&host, ChatHostRole::Bridge, role);
            Ok((relay.await?, given))
        }));
    }

    pub(super) async fn on_opened(&mut self, opened: Result<Reached, ApiError>) {
        match opened {
            Ok((owned, given)) => {
                let mut settings = settings::settings(&self.config);
                settings.extend(given.settings);
                self.conversation.opens_with(settings, given.is_kept);
                self.lacks_tools = given.lacks_tools;
                self.relay = Relay::new(owned);
                // The relay's role now keeps the host.
                self.hold = None;
                // It may run by now, of which the tap tells only once.
                self.follow().await;
            }
            Err(error) => {
                tracing::warn!(host = %self.host.id, code = %error.code, "could not open the relay of a conversation with Codex");
                // One of the crew's without its tools is over, also after a break: the crew
                // starts it again later.
                if is_tools_late(&error) {
                    self.host.set_recovery(None);
                } else if self.config.rebuild.is_some() {
                    if matches!(error.code, ErrorCode::InstanceNotRunning | ErrorCode::Busy) {
                        self.account_stopped().await;
                        return;
                    }
                    if self.break_off(Breakage::StartFailed) {
                        return;
                    }
                }
                self.refuse(error);
                self.feed(CodexInput::Fact(CodexFact::RelayExited)).await;
            }
        }
    }

    /// The relay runs: its program, then `init`.
    async fn greet(&mut self) {
        let worktree = self.worktree_to_open().await;
        self.relay.is_greeted = true;
        let images = program::images_folder(&self.host.id);
        let folder = self.folder.as_deref().unwrap_or_default();
        for line in program::opening(RelayRole::Chat, folder, Some(&images), worktree.as_ref()) {
            self.relay.write(line);
        }
        self.feed(CodexInput::Fact(CodexFact::RelayOpened)).await;
    }

    /// What the tap says changed: how the host and its account fare, then the relay's lines and
    /// its end.
    pub(super) async fn follow(&mut self) {
        let tap = self.tap.borrow_and_update().clone();
        if tap.is_removed {
            // Gone for good: every viewer still on it hears that it ended.
            self.feed(CodexInput::Fact(CodexFact::RelayExited)).await;
            if self.closing_until.is_none() {
                self.stop_what_is_left().await;
            }
            self.done();
            return;
        }
        if tap.is_account_stopping && !self.is_account_told {
            self.is_account_told = true;
            self.feed(CodexInput::Fact(CodexFact::AccountStopping))
                .await;
        }
        if tap.is_leaving {
            self.begin_closing().await;
            if self.is_done {
                return;
            }
        }
        let is_host_going = tap.is_ending || tap.ended.is_some();
        if is_host_going && !self.relay.is_open() && !self.conversation.is_ended() {
            // A relay that waits its turn never gets it.
            self.feed(CodexInput::Fact(CodexFact::RelayExited)).await;
            return;
        }
        let Some(role) = tap.bridge.filter(|role| self.relay.is_of(role.generation)) else {
            return;
        };
        if role.state == TapRole::Running && !self.relay.is_greeted {
            self.greet().await;
        }
        self.read_lines(role.next).await;
        if role.state.is_over() && self.relay.is_of(role.generation) && !self.is_done {
            // Every line it wrote was read: the host keeps none of them in memory past it.
            self.host.tap.forget_lines(role.generation);
            self.relay_ended().await;
        }
    }

    async fn read_lines(&mut self, until: u64) {
        let host = Arc::clone(&self.host);
        loop {
            let Some(open) = self.relay.open.as_mut() else {
                return;
            };
            let read = open.lines.read(&host, until).await;
            if open.lines.lost > 0 && self.closing_until.is_none() {
                // Nobody knows what they said: another relay has the server tell it all again.
                tracing::warn!(host = %self.host.id, "the relay of a conversation with Codex wrote more than was kept before it was read");
                self.relay_ended().await;
                return;
            }
            if read.is_empty() {
                return;
            }
            for (number, line) in read {
                self.on_line(number, &line).await;
                if self.is_done || !self.relay.is_open() {
                    return;
                }
            }
        }
    }

    async fn relay_ended(&mut self) {
        self.relay.give_up();
        if self.closing_until.is_some() {
            if self.last_words.is_some() && !self.is_closing_told {
                // It never had the conversation open, to stop what that runs.
                self.stop_what_is_left().await;
            }
            self.let_go().await;
            return;
        }
        if !self.break_off(Breakage::BridgeEnded) {
            self.feed(CodexInput::Fact(CodexFact::RelayExited)).await;
        }
    }

    /// The conversation is let go: what it runs is stopped first, as far as [`CLOSE_WAIT`]
    /// allows.
    pub(super) async fn begin_closing(&mut self) {
        if self.closing_until.is_some() || self.is_done {
            return;
        }
        // Where the relay was asked for more, there is time to open the conversation first: what
        // it runs has to end before that.
        let may_stop = self.is_linked || self.last_words.is_some();
        if self.gives_way || !may_stop || self.conversation.is_ended() {
            self.stop_what_is_left().await;
            self.let_go().await;
            return;
        }
        self.closing_until = Some(Instant::now() + CLOSE_WAIT);
        self.tell_closing().await;
    }

    /// The engine stops what runs, once it has the conversation open to do so.
    pub(super) async fn tell_closing(&mut self) {
        if self.closing_until.is_some() && self.is_linked && !self.is_closing_told {
            self.is_closing_told = true;
            self.feed(CodexInput::Fact(CodexFact::Closing)).await;
        }
    }

    pub(super) async fn closing_overdue(&mut self) {
        tracing::warn!(host = %self.host.id, "a conversation with Codex did not stop what it runs in time; it is let go anyway");
        if !self.say_last_words() {
            self.let_go().await;
        }
    }

    /// Writes what the relay was asked as the conversation was let go, which waits for all that
    /// runs in its worktree to end. The relay does that, answers and ends; false for nothing to
    /// write.
    fn say_last_words(&mut self) -> bool {
        let words = self.last_words.as_mut().map(std::mem::take);
        let Some(words) = words.filter(|words| !words.is_empty()) else {
            return false;
        };
        for line in words {
            self.relay.write(line);
        }
        self.relay.end_input();
        self.closing_until = Some(Instant::now() + LAST_WORDS_WAIT);
        true
    }

    /// Nothing is left to stop, or no time: the relay ends, and the runner with it.
    async fn let_go(&mut self) {
        self.relay.stop();
        let is_host_leaving = self.tap.borrow().is_leaving;
        if is_host_leaving || self.last_words.is_some() {
            // Viewers hear that it ended before its host goes.
            self.feed(CodexInput::Fact(CodexFact::RelayExited)).await;
        }
        self.done();
    }

    /// What the end of an input leaves to do.
    pub(super) async fn settle(&mut self) {
        let is_close_asked = std::mem::take(&mut self.is_close_asked);
        if self.closing_until.is_none() {
            if is_close_asked {
                self.relay.stop();
            }
        } else if !self.is_done {
            if self.conversation.is_ended() || (is_close_asked && !self.relay.is_open()) {
                self.let_go().await;
            } else if is_close_asked && !self.say_last_words() {
                // Its end lets go of the conversation, too.
                self.relay.end_input();
            }
        }
        if self.conversation.is_ended() {
            self.open_at = None;
            self.opening = None;
            if !self.relay.is_open() {
                // Its log stays readable; the host has nothing more to run.
                self.hold = None;
                self.seat = None;
            }
        }
    }

    /// What a restart or an earlier runner kept goes back to the engine: a switch, which goes
    /// before anything else, what was taken back, which stays so, the messages that wait, the
    /// turn the server was left with, and that the last end was not seen.
    pub(super) async fn restore(&mut self) {
        if let Some(switch) = self.config.switch.take() {
            let value = |part: Option<SwitchPart>| part.map(|part| part.value);
            let wanted = WantedSwitch {
                model: value(switch.model),
                effort: value(switch.effort),
                is_from_menu: false,
            };
            self.feed(CodexInput::SwitchWhenIdle(wanted)).await;
        }
        let withdrawn = std::mem::take(&mut self.config.withdrawn);
        self.conversation
            .take_up_withdrawn(Timestamp::now(), withdrawn);
        let mut waiting = Vec::new();
        for saved in std::mem::take(&mut self.config.queue) {
            self.images.adopt(&self.host, &saved.images);
            waiting.push(CodexWaiting {
                message: WaitingMessage {
                    key: saved.key,
                    text: saved.text,
                    images: saved.images.into_iter().map(|image| image.image).collect(),
                    is_held: saved.is_held,
                },
                is_handed: saved.is_handed,
            });
        }
        // The server went on with it only while the relay was gone: with the daemon, or its account,
        // it stops too, and what that cut off is no news.
        let is_rebuilt = self.config.rebuild.is_some();
        let turn = self.config.running_turn.take().filter(|_| is_rebuilt);
        let limit = self.config.limit.take();
        // Until now the status kept it unseen (`refresh_status`); from here the engine does.
        let is_unseen = std::mem::take(&mut self.config.is_unseen);
        if waiting.is_empty() && turn.is_none() && !is_unseen {
            return;
        }
        let effects = self
            .conversation
            .restore(Timestamp::now(), waiting, turn, limit, is_unseen);
        self.apply(effects).await;
        self.drain().await;
    }
}
