//! The roles' lives as the engine hears of them (stage2.md, 誰餵它): the daemon opens the bridge,
//! writes its program and `init` once it runs (`BridgeOpened`), starts `claude` when the engine
//! asks, and tells the engine when either ends or the account stops. The tap says how they fare.

use cm_chat::conversation::{Fact, Input, WaitingMessage};
use cm_proto::chat::{PermissionModeId, Timestamp};
use cm_proto::{ChatHostRole, ExitStatus};
use secrecy::SecretString;

use super::config::{LaunchChoice, LaunchStart};
use super::{RoleLink, RoleSpec, Runner, std_now};
use crate::chat::launch::{self, random_hex};
use crate::chat::recovery::Breakage;
use crate::chat::worktree::WorktreeFollow;
use crate::chat::worktree_paths::is_surely_worktree;
use crate::chat_host::{DEFAULT_SIZE, TapRole, clamp_size};
use crate::engines::{EngineUse, SessionEngine};

/// What is kept of a terminal whose `claude` would not start.
const LAST_WORDS_ROWS: usize = 40;
const MAX_LAST_WORDS: usize = 2048;

impl Runner {
    pub(super) async fn open_bridge(&mut self) {
        // A rebuild that waited for its turn opens nothing once the conversation is over.
        if self.config.rebuild.is_some() && (self.conversation.is_ended() || self.is_done) {
            self.hold = None;
            return;
        }
        // Nor in an account somebody stopped meanwhile, which stays stopped.
        if self.end_with_account() {
            return;
        }
        let spec = RoleSpec {
            program: launch::bridge_program(),
            tty: None,
            env: cm_proto::TerminalEnv::default(),
            clipboard: false,
            sub_session: false,
            server: None,
            own_env: Vec::new(),
            engine: SessionEngine::default(),
        };
        match self
            .opener
            .open(&self.host, ChatHostRole::Bridge, spec)
            .await
        {
            Ok(owned) => {
                self.lines = Some(crate::chat::follow::LineFollower::new(owned.generation));
                self.bridge = Some(RoleLink::new(owned));
            }
            Err(error) => {
                tracing::warn!(host = %self.host.id, code = %error.code, "could not open a chat's bridge");
                if self.config.rebuild.is_some() && self.break_off(Breakage::StartFailed) {
                    return;
                }
                self.is_bridge_told = true;
                self.feed(Input::Fact(Fact::BridgeExited)).await;
                self.hold = None;
                // Nothing ever ran in it, so nothing ends it: it says why, and the next try gets
                // another.
                if self.host.lock().roles().next().is_none() {
                    self.host.refuse_bridge(error);
                }
            }
        }
    }

    /// The bridge runs: its program, then `init` with a token only the daemon knows, and whom a
    /// sub-session of the conversation can be with, for the tools its plugin offers.
    async fn greet(&mut self) {
        let Some(bridge) = &self.bridge else {
            return;
        };
        self.is_greeted = true;
        // Its role now keeps the host.
        self.hold = None;
        let program = cm_chat::wire::encode_source(crate::chat::guest::bridge_source());
        let token = SecretString::from(random_hex(32));
        // A plugin's conversation gets none of the account's plugins.
        let account_text = if self.config.launch.plugin.is_some() {
            Vec::new()
        } else {
            self.opener.account_text(&self.host)
        };
        let init = launch::init_line(
            token,
            random_hex(16),
            self.config.start.claim(),
            &account_text,
        );
        match (program, init) {
            (Ok(program), Ok(init)) => {
                bridge.write(program);
                bridge.write(init);
            }
            _ => tracing::error!(host = %self.host.id, "could not write a bridge's program"),
        }
        // Neither a team's nor a plugin's starts any.
        if self.config.owned.is_none()
            && self.config.launch.plugin.is_none()
            && let Some(agents) = self.opener.session_agents(&self.host).await
        {
            self.write_bridge(&agents);
        }
    }

    /// What the tap says changed, in order: the bridge's lines, its end; the terminal's output,
    /// its end; the account stopping before either.
    pub(super) async fn follow(&mut self) {
        let tap = self.tap.borrow_and_update().clone();
        if tap.is_removed {
            if !self.conversation.is_ended() {
                // Gone for good (`chatHost.end`, its account deleted): every viewer still on it,
                // a phone too, hears that it ended rather than being left on its last state.
                self.feed(Input::Fact(Fact::ProgramExited { is_failure: false }))
                    .await;
            }
            self.done();
            return;
        }
        if tap.is_account_stopping && !self.is_account_told {
            self.is_account_told = true;
            self.feed(Input::Fact(Fact::AccountStopping)).await;
            // Nothing is opened in it any more: a rebuild lets the host end too.
            self.hold = None;
        }
        if tap.is_ending && self.bridge_at.take().is_some() {
            self.feed(Input::Fact(Fact::ProgramExited { is_failure: false }))
                .await;
            self.hold = None;
            return;
        }
        let bridge = tap.bridge.filter(|role| {
            self.bridge
                .as_ref()
                .is_some_and(|link| link.generation == role.generation)
        });
        if let Some(role) = bridge {
            if role.state == TapRole::Running && !self.is_greeted {
                self.greet().await;
                self.feed(Input::Fact(Fact::BridgeOpened)).await;
            }
            self.read_lines(role.next).await;
            if role.state.is_over() && !self.is_bridge_told {
                // Every line it wrote was read: the host keeps none of them in memory past it.
                self.host.tap.forget_lines(role.generation);
                // Held still when the bridge never ran, the host ends with the account if that is
                // why, else with its bridge.
                if self.end_with_account() {
                    return;
                }
                self.hold = None;
                if self.break_off(Breakage::BridgeEnded) {
                    return;
                }
                self.is_bridge_told = true;
                self.feed(Input::Fact(Fact::BridgeExited)).await;
            }
        }
        let terminal = tap.terminal.filter(|role| {
            self.terminal
                .as_ref()
                .is_some_and(|link| link.generation == role.generation && !link.is_over)
        });
        if let Some(role) = terminal {
            let host = std::sync::Arc::clone(&self.host);
            self.screen.follow(&host, std_now()).await;
            if role.state == TapRole::Running {
                self.engine_started();
                self.drain().await;
            }
            if role.state.is_over() {
                self.terminal_ended(role.state).await;
            }
        }
        self.tell_records().await;
        self.after_input();
    }

    async fn read_lines(&mut self, until: u64) {
        let host = std::sync::Arc::clone(&self.host);
        loop {
            let Some(lines) = self.lines.as_mut() else {
                return;
            };
            let read = lines.read(&host, until).await;
            if read.is_empty() {
                return;
            }
            for (number, line) in read {
                self.on_line(number, &line).await;
            }
        }
    }

    async fn terminal_ended(&mut self, state: TapRole) {
        if let Some(link) = &mut self.terminal {
            link.is_over = true;
        }
        self.note_last_words();
        let is_failure = match state {
            // Its window ended it: that is no failure.
            _ if self.host.is_closed() => false,
            TapRole::Exited { status } => !matches!(status, None | Some(ExitStatus::Code(0))),
            _ => true,
        };
        // Its sign-in is the person's to mend: starting it again would fail the same way.
        self.refused = match state {
            TapRole::Failed { code } if crate::engines::choice::is_refusal(code) => Some(code),
            _ => None,
        };
        // The engine takes the exit a relaunch asked for as the relaunch's, once, and goes on;
        // a new `claude` that ends before its `hello` is the relaunch's to judge too.
        let relaunch = self.relaunch.take();
        let is_relaunching = relaunch.is_some() || self.conversation.is_relaunching();
        if !is_relaunching
            && is_failure
            && self.refused.is_none()
            && self.break_off(Breakage::ClaudeEnded)
        {
            return;
        }
        self.feed(Input::Fact(Fact::ProgramExited { is_failure }))
            .await;
        if let Some(mode) = relaunch
            && !self.conversation.is_ended()
        {
            self.start_again(mode).await;
            // One that could not even be opened says so now, not at the next thing to happen.
            self.drain().await;
        }
    }

    /// Its `claude` ended before its plugin said `hello`: what its terminal shows is why, such as
    /// an organization that does not allow its version, or no record of the conversation.
    fn note_last_words(&mut self) {
        if self.is_hello {
            return;
        }
        let shown = self
            .screen
            .read_tail(LAST_WORDS_ROWS, |_| true)
            .unwrap_or_default();
        // Without the rules and frames the CLI draws.
        let lines: Vec<&str> = shown
            .lines()
            .map(str::trim)
            .filter(|line| line.contains(char::is_alphanumeric))
            .collect();
        let words = crate::team::stream::clean_lines(&lines.join("\n"), MAX_LAST_WORDS);
        self.last_words = (!words.is_empty()).then_some(words);
    }

    /// The engine's `StartClaude`: the bridge is ready.
    pub(crate) async fn start_claude(&mut self, ready: cm_chat::wire::Ready) {
        if self.config.launch.plugin.is_some()
            && !crate::chat::plugin_tier::is_new_enough(ready.cli.as_deref())
        {
            self.refuse_old_cli(ready.cli.as_deref());
            return;
        }
        self.look_for_made_worktree().await;
        let args = launch::claude_args(
            &ready,
            &self.config.start,
            &self.config.launch,
            self.owned_fallback(),
        );
        self.taken = launch::taken(&ready, &self.config.start);
        if let LaunchStart::Resume { session } = &self.taken {
            self.own_session = Some(session.clone());
        }
        self.ready = Some(ready);
        self.open_terminal(args).await;
    }

    /// The worktree an earlier `claude` of this conversation made is asked for by its name only
    /// while it is there for certain: else the CLI may write over the branch left of a removed one.
    async fn look_for_made_worktree(&mut self) {
        let Some(path) = self.config.made_worktree.clone() else {
            return;
        };
        if is_surely_worktree(path).await {
            return;
        }
        tracing::info!(host = %self.host.id, "the worktree a conversation started in is not found; it starts in another");
        self.config.forget_made_worktree();
        self.worktree = WorktreeFollow::new(&self.host.cwd, self.config.launch.worktree.clone());
    }

    /// A plugin's conversation on a Claude Code its limits were never tried on: it ends without
    /// starting `claude`, never runs without them (`plugin_tier::is_new_enough`).
    fn refuse_old_cli(&mut self, cli: Option<&str>) {
        tracing::warn!(host = %self.host.id, cli = ?cli, "a plugin's conversation needs a newer Claude Code; it did not start");
        self.refused = Some(cm_proto::ErrorCode::ClaudeVersionTooOld);
        self.pending
            .push_back(Input::Fact(Fact::ProgramExited { is_failure: true }));
    }

    async fn open_terminal(&mut self, args: Vec<String>) {
        if self.host.is_closed() {
            self.pending
                .push_back(Input::Fact(Fact::ProgramExited { is_failure: false }));
            return;
        }
        let args = match &self.config.owned {
            Some(owned) => {
                let mut all = launch::owned_args(owned);
                all.extend(args);
                all
            }
            None => args,
        };
        let used = EngineUse::default();
        // A phone that has the terminal keeps it in the next `claude` too (`fit.rs`).
        let size = clamp_size(
            self.host
                .phone_size()
                .or(self.config.size)
                .or_else(|| self.host.terminal_size())
                .unwrap_or(DEFAULT_SIZE),
        );
        let spec = RoleSpec {
            program: cm_proto::Program::Claude { args },
            tty: Some(size),
            env: launch::claude_env(&self.host.app_version),
            clipboard: true,
            sub_session: self.config.is_sub_session,
            server: self.config.owned.as_ref().map(|owned| owned.server.clone()),
            own_env: self
                .config
                .owned
                .as_ref()
                .map(|owned| owned.env.clone())
                .unwrap_or_default(),
            engine: SessionEngine::Conversation {
                choice: self.config.launch.engine,
                last: self.config.launch.last_engine,
                used: used.clone(),
            },
        };
        match self
            .opener
            .open(&self.host, ChatHostRole::Terminal, spec)
            .await
        {
            Ok(owned) => {
                self.screen.begin(std_now(), owned.generation, size);
                self.terminal = Some(RoleLink::new(owned));
                self.engine_use = used;
                if let Some(start) = &mut self.lead_start {
                    start.opened(tokio::time::Instant::now());
                }
                self.start_prompt_opened();
            }
            Err(error) => {
                tracing::warn!(host = %self.host.id, code = %error.code, "could not start a chat's claude");
                if self.config.rebuild.is_some()
                    && !self.conversation.is_relaunching()
                    && self.break_off(Breakage::StartFailed)
                {
                    return;
                }
                self.pending
                    .push_back(Input::Fact(Fact::ProgramExited { is_failure: true }));
            }
        }
    }

    /// The engine's `Relaunch`: this `claude` ends, and the conversation goes on in a new one
    /// in `mode`; the chat's log goes on, and so does the window watching the terminal.
    pub(crate) async fn relaunch(&mut self, mode: PermissionModeId) {
        self.engine_relaunched();
        tracing::info!(host = %self.host.id, ?mode, "starting a chat's claude again");
        self.host.relaunching();
        match &self.terminal {
            Some(link) if !link.is_over => {
                self.relaunch = Some(mode);
                link.stop();
            }
            _ => self.start_again(mode).await,
        }
    }

    async fn start_again(&mut self, mode: PermissionModeId) {
        let Some(ready) = self.ready.clone() else {
            return;
        };
        if self.conversation.is_clearing() {
            self.start_cleared();
        }
        let start = start_again_as(self.own_session.as_deref(), &self.taken);
        let worktree = match &start {
            LaunchStart::Resume { .. } => None,
            _ => self.worktree.launch_again(),
        };
        // The model and effort a viewer picked go on with the conversation, as in a rebuild.
        let choice = LaunchChoice {
            provider: self.config.launch.provider,
            mode: Some(mode),
            model: self.picked_model.clone(),
            effort: self.effort.clone(),
            tier: None,
            worktree,
            engine: self.config.launch.engine,
            last_engine: self.config.launch.last_engine,
            plugin: self.config.launch.plugin.clone(),
        };
        let ready = cm_chat::wire::Ready {
            claimed: false,
            ..ready
        };
        let args = launch::claude_args(&ready, &start, &choice, self.owned_fallback());
        self.open_terminal(args).await;
    }

    /// `/clear` ran and nothing was said since: the next `claude` starts a session of its own, or
    /// what was cleared would be back.
    fn start_cleared(&mut self) {
        let session = uuid::Uuid::new_v4().hyphenated().to_string();
        self.taken = LaunchStart::New { session };
        self.own_session = None;
    }

    /// The mode of the daemon's own should its organization disable full access.
    fn owned_fallback(&self) -> Option<PermissionModeId> {
        self.config
            .owned
            .as_ref()
            .and_then(|owned| owned.fallback_mode)
    }

    /// A conversation taken up again says that the turn its last `claude` was at goes no further.
    /// A crew's goes on with it by itself.
    pub(super) async fn note_interrupted(&mut self) {
        let is_unfinished = std::mem::take(&mut self.config.is_turn_unfinished);
        let rebuild = self.config.rebuild.as_ref();
        let was_answering = rebuild.is_some_and(|rebuild| rebuild.was_answering);
        if self.config.owned.is_none() && (is_unfinished || was_answering) {
            let effects = self.conversation.note_interrupted(Timestamp::now());
            self.apply(effects).await;
        }
    }

    /// A queue a restart kept goes back to the engine, which sends it once it can, and so does
    /// a turn's end nobody saw, and a switch that goes before either. What was taken back out of
    /// it stays so.
    pub(super) async fn restore_queue(&mut self) {
        if let Some(switch) = self.config.switch.take() {
            self.conversation.take_up_switch(switch);
        }
        let withdrawn = std::mem::take(&mut self.config.withdrawn);
        self.conversation
            .take_up_withdrawn(Timestamp::now(), withdrawn);
        let mut waiting = Vec::new();
        for saved in std::mem::take(&mut self.config.queue) {
            self.images.adopt(&self.host, &saved.images);
            waiting.push(WaitingMessage {
                key: saved.key,
                text: saved.text,
                images: saved.images.into_iter().map(|image| image.image).collect(),
                is_held: saved.is_held,
            });
        }
        let limit = self.config.limit.take();
        // Until now the status kept it unseen (`refresh_status`); from here the engine does.
        let is_unseen = std::mem::take(&mut self.config.is_unseen);
        if waiting.is_empty() && !is_unseen {
            return;
        }
        let effects = self
            .conversation
            .restore(Timestamp::now(), waiting, limit, is_unseen);
        self.apply(effects).await;
        self.drain().await;
    }
}

/// How `claude` starts again: in the session the conversation writes, or, until something was
/// said and the CLI wrote no file, as it first did (a fork forks again).
fn start_again_as(own: Option<&str>, taken: &LaunchStart) -> LaunchStart {
    match own {
        Some(session) => LaunchStart::Resume {
            session: session.to_owned(),
        },
        None => taken.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_again_in_its_own_session_or_as_it_first_did() {
        const ORIGIN: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
        const OWN: &str = "1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
        let fork = LaunchStart::Fork {
            session: ORIGIN.into(),
        };
        assert_eq!(start_again_as(None, &fork), fork);
        assert_eq!(
            start_again_as(Some(OWN), &fork),
            LaunchStart::Resume {
                session: OWN.into()
            }
        );
        let new = LaunchStart::New {
            session: ORIGIN.into(),
        };
        assert_eq!(start_again_as(None, &new), new);
    }
}
