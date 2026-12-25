//! A test's hold on one scripted conversation: the bridge's lines to play, what the engine
//! asked of the world, and what the service asked of the runner.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use cm_chat::conversation::{Fact, Input, Observation};
use cm_model::Provider;
use cm_proto::chat::desktop::AppRequestKind;
use cm_proto::chat::{ChatAppRequest, ChatRef, PermissionModeId};
use serde_json::{Value, json};

use super::runner::{Scripted, lock};
use crate::chat::runners::{LaunchChoice, LaunchStart, Runner, RunnerEvent};

#[derive(Clone)]
pub struct ScriptedConversation(pub(super) Arc<Scripted>);

impl ScriptedConversation {
    pub(super) fn host(&self) -> String {
        self.0.host.id.clone()
    }

    pub(super) fn runner(&self) -> Arc<dyn Runner> {
        Arc::clone(&self.0) as Arc<dyn Runner>
    }

    /// The session `claude` was to start or take up, and how.
    pub fn started_with(&self) -> Value {
        let config = &self.0.config;
        let worktree = config.launch.worktree.as_ref();
        json!({
            "session": config.start.session(),
            "isResumed": config.start.is_resumed(),
            "isFork": matches!(config.start, LaunchStart::Fork { .. }),
            "mode": config.launch.mode,
            "model": config.launch.model,
            "effort": config.launch.effort,
            "worktree": worktree.and_then(|worktree| worktree.name.clone()),
            "isInNewWorktree": worktree.is_some_and(|worktree| !worktree.is_existing),
            "parent": config.parent,
            "isSubSession": config.is_sub_session,
            "size": config.size.map(|size| [size.cols, size.rows]),
            "env": config.owned.as_ref().map(|owned| owned.env.clone()),
            "readySeconds": config.owned.as_ref().map(|owned| owned.ready_within.as_secs()),
            "leadInstructions": config.owned.as_ref().map(|owned| owned.instructions.clone()),
        })
    }

    /// Whether it says that Claude Code asks to trust its folder (`runner::start_prompt`).
    pub fn tells_trust(&self) -> bool {
        self.0.config.tells_trust
    }

    /// The lead's server a 駕駛員 conversation was started with.
    pub fn lead_server(&self) -> Option<String> {
        self.own_server()
    }

    /// The server of its own a conversation the daemon runs was started with.
    pub fn own_server(&self) -> Option<String> {
        let owned = self.0.config.owned.as_ref()?;
        Some(owned.server.id().to_owned())
    }

    /// What the engine typed into the terminal, in order: the messages that went in.
    pub fn typed(&self) -> Vec<String> {
        lock(&self.0.engine)
            .asked
            .iter()
            .filter_map(|asked| asked["request"].as_str())
            .filter(|request| request.starts_with("Type("))
            .map(str::to_owned)
            .collect()
    }

    /// The images the engine had saved in Linux, by id, in order.
    pub fn saved_images(&self) -> Vec<String> {
        lock(&self.0.engine)
            .asked
            .iter()
            .filter_map(|asked| asked["request"].as_str()?.strip_prefix("SaveImage"))
            .filter_map(|asked| asked.split('"').nth(1).map(str::to_owned))
            .collect()
    }

    /// Its terminal shows `count` `[Image #N]` markers.
    pub fn image_markers(&self, count: u32) {
        self.0
            .input(Input::Screen(Observation::ImageMarkers(count)));
    }

    /// It runs in `mode` now, with `model` and `effort`.
    pub fn runs_with(&self, mode: PermissionModeId, model: &str, effort: &str) {
        let mut engine = lock(&self.0.engine);
        engine.runs_with = LaunchChoice {
            mode: Some(mode),
            model: Some(model.to_owned()),
            effort: Some(effort.to_owned()),
            ..LaunchChoice::default()
        };
        self.0.refresh(&engine);
    }

    /// Its `claude` asks in the terminal whether to trust its folder, or no more.
    pub fn asks_trust(&self, is_asked: bool) {
        let asked = is_asked.then(|| cm_chat_proto::TerminalPrompt {
            title: "Is this a project you created or one you trust?".to_owned(),
            options: Vec::new(),
        });
        self.0.input(Input::Screen(Observation::Trust(asked)));
    }

    /// Its `claude` has not begun and stays at something nobody can read.
    pub fn stays_in_terminal(&self) {
        let unread = cm_chat_proto::TerminalPrompt {
            title: String::new(),
            options: Vec::new(),
        };
        let asked = Observation::Trust(Some(unread));
        self.0.input(Input::Screen(asked));
    }

    /// The conversation it runs now.
    pub fn chat(&self) -> ChatRef {
        self.0.status.borrow().chat.clone()
    }

    /// Its program has it under `session` from now on, whatever it went by: Codex names a new
    /// one first once its server made it, and again where that server lost it.
    pub fn named(&self, session: &str) {
        self.0.name(session);
    }

    /// The bridge writes `raw`; an answer to a question goes to whoever asked it.
    pub fn line(&self, raw: Value) {
        self.0.lines([raw]);
    }

    pub fn lines(&self, raws: impl IntoIterator<Item = Value>) {
        self.0.lines(raws);
    }

    /// The next lines are told as D's runner tells them (`chat/runner/apply.rs`): where the
    /// conversation stands at once, their events only as the runner is next asked something or
    /// takes more in.
    pub fn status_first(&self) {
        self.0.is_status_first.store(true, Ordering::SeqCst);
    }

    /// The account stops, and `claude` with it.
    pub fn account_stopping(&self) {
        self.0.host.tap.change(|tap| tap.is_account_stopping = true);
        self.0.input(Input::Fact(Fact::AccountStopping));
        self.0
            .input(Input::Fact(Fact::ProgramExited { is_failure: false }));
        self.0.input(Input::Fact(Fact::BridgeExited));
    }

    /// Its `claude` ends by itself.
    pub fn ended(&self) {
        self.0
            .input(Input::Fact(Fact::ProgramExited { is_failure: true }));
        self.0.input(Input::Fact(Fact::BridgeExited));
    }

    /// Its `claude` was not started, or its account's Codex not reached, as its tools did not get
    /// ready.
    pub fn tools_late(&self) {
        let error = crate::mcp::session::tools_late();
        match self.0.config.launch.provider {
            Provider::Claude => self.0.host.never_started(error),
            Provider::Codex => self.0.host.refuse_bridge(error),
        }
        self.ended();
    }

    /// Its `claude`, or what its account's Codex runs in, broke off and is begun again at once: it
    /// is reached once it says `hello` again, and tells no end of the turn it was in.
    pub fn broke_off(&self) {
        self.0.begin_again();
    }

    /// The bridge commands of `kind` the engine sent.
    pub fn sent(&self, kind: &str) -> Vec<Value> {
        lock(&self.0.engine)
            .asked
            .iter()
            .filter(|asked| asked["type"] == kind)
            .cloned()
            .collect()
    }

    /// Claude asks the app `kind` (`sessions`, `startSession`, …).
    pub fn app_request(&self, id: &str, kind: Value, is_withdrawn: bool) {
        self.ask_app(ChatAppRequest {
            id: id.to_owned(),
            kind: serde_json::from_value(kind).unwrap_or(AppRequestKind::Unknown),
            input: None,
            is_withdrawn,
        });
    }

    /// Claude asks to start the sub-session that `input` describes: the app hears of it, then
    /// the card shows, as D's runner has it.
    pub fn start_request(&self, id: &str, input: Value) {
        self.ask_app(ChatAppRequest {
            id: id.to_owned(),
            kind: AppRequestKind::StartSession,
            input: Some(input.clone()),
            is_withdrawn: false,
        });
        self.line(json!({
            "type": "permission", "id": id, "kind": "session", "tool": "mcp__cm__start_session",
            "input": input,
        }));
    }

    fn ask_app(&self, request: ChatAppRequest) {
        {
            let mut pending = lock(&self.0.requests);
            pending.retain(|kept| kept.id != request.id);
            if !request.is_withdrawn {
                pending.push(request.clone());
            }
        }
        let _ = lock(&self.0.events).send(RunnerEvent::AppRequest(request));
    }

    /// The bridge answers question `request_id` with `raw`.
    pub fn answer(&self, request_id: &str, mut raw: Value) {
        raw["requestId"] = Value::from(request_id);
        self.0.lines([raw]);
    }

    /// Its `claude` could not get going, as a 駕駛員's runner says once its trust prompt cannot
    /// be answered or its start took too long.
    pub fn claude_stuck(&self) {
        self.stuck(crate::chat::handle::ClaudeStuck::NotReady);
    }

    /// Its `claude` asks whether to trust its folder, and cannot be answered.
    pub fn stuck_on_trust(&self) {
        self.stuck(crate::chat::handle::ClaudeStuck::TrustPrompt);
    }

    /// Its `claude` asks whether to turn on Code Mode.
    pub fn asks_code_mode(&self) {
        self.stuck(crate::chat::handle::ClaudeStuck::CodeMode);
    }

    fn stuck(&self, stuck: crate::chat::handle::ClaudeStuck) {
        let mut engine = lock(&self.0.engine);
        engine.stuck = Some(stuck);
        self.0.refresh(&engine);
    }

    /// A plugin's `claude` stops at the question whether to trust its folder: the conversation
    /// ends, refused with `folder_not_trusted`, as D's runner ends it (`runner::plugin_start`).
    pub fn folder_not_trusted(&self) {
        lock(&self.0.engine).refused = Some(cm_proto::ErrorCode::FolderNotTrusted);
        self.0
            .input(Input::Fact(Fact::ProgramExited { is_failure: true }));
    }

    /// The bridge writes `raws` just as the next page of items is read: what comes in while a
    /// viewer's read goes on.
    pub fn lines_at_next_read(&self, raws: impl IntoIterator<Item = Value>) {
        lock(&self.0.at_next_read).extend(raws);
    }

    /// It takes `wait` to close once it is told to, as one with Codex that stops what it runs.
    pub fn closes_after(&self, wait: Duration) {
        *lock(&self.0.closes_after) = wait;
    }

    /// Its `claude` ends before its plugin said `hello`, its terminal showing `words`.
    pub fn claude_refused(&self, words: &str) {
        lock(&self.0.engine).last_words = Some(words.to_owned());
        self.0
            .input(Input::Fact(Fact::ProgramExited { is_failure: true }));
    }

    pub fn desktop_changed(&self) {
        let _ = lock(&self.0.events).send(RunnerEvent::DesktopChanged);
    }

    /// What the conversation is to say it holds.
    pub fn set_bytes(&self, bytes: usize) {
        self.0.bytes.store(bytes, Ordering::Relaxed);
    }

    pub fn approx_bytes(&self) -> usize {
        self.0.approx()
    }

    /// How many times it was asked to drop its full texts.
    pub fn sheds(&self) -> usize {
        self.0.sheds.load(Ordering::Relaxed)
    }

    pub fn is_closed(&self) -> bool {
        self.0.closed.is_cancelled()
    }
}
