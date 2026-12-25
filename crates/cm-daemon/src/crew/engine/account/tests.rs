//! A member's conversation on the scripted chat engine: the engine's own logic on the bridge's
//! lines a test writes, without an account behind it.

mod asks;
mod cut;
mod held;
mod over;
mod start;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use cm_model::{InstanceId, Preferences};
use cm_proto::chat::{ChatRef, OpenChat};
use cm_proto::{
    ApiError, CodexModels, CodexSetup, CodexSignIn, CodexStatus, CrewActivityKind, CrewProblem,
    CrewQuestionKind, TeamMemberRef,
};
use futures::future::BoxFuture;
use jiff::Timestamp;
use serde_json::{Value, json};
use tokio::sync::{Semaphore, broadcast, watch};
use tokio::time::Instant;

use super::super::testing::{Lab, Running, SESSION, fresh, is_delivered, message, resume};
use super::super::{End, Input, Output, RunSpec, Start};
use super::{Accounts, run};
use crate::chat::{Archive, ChatService, Surroundings, Viewer};
use crate::chat_host::ChatHosts;
use crate::codex::{CodexAccounts, NoCodex, unseen};
use crate::events::EventBus;
use crate::testing::{ScriptedConversation, ScriptedRunners, ready_and_hello};

/// Longer than anything here takes, also on a busy computer.
const PATIENCE: Duration = Duration::from_secs(30);

struct World {
    chat: Arc<ChatService>,
    is_signed_out: AtomicBool,
    prepare: Mutex<Result<(), String>>,
    ready_wait: Mutex<Duration>,
    turn_wait: Mutex<Duration>,
    has_code_mode: AtomicBool,
    code_modes: super::CodeModes,
    record_bytes: Mutex<Option<u64>>,
    /// The tasks' sessions that were kept, or why none can be.
    kept: Mutex<Result<Vec<(String, String)>, String>>,
    /// Closed, conversations do not start.
    gate: Arc<Semaphore>,
    _preferences: watch::Sender<Preferences>,
}

impl Accounts for World {
    fn chat(&self) -> Option<Arc<ChatService>> {
        Some(Arc::clone(&self.chat))
    }
    fn codex(&self) -> Option<Arc<dyn CodexAccounts>> {
        Some(Arc::new(SignedIn(NoCodex::default())))
    }
    fn is_there(&self, _: InstanceId) -> bool {
        true
    }
    fn is_sign_in_ended(&self, _: InstanceId) -> bool {
        self.is_signed_out.load(Ordering::Relaxed)
    }
    fn is_stopping(&self, _: InstanceId) -> bool {
        false
    }
    fn keep_session(&self, task: &str, session: &str) -> BoxFuture<'static, Result<(), String>> {
        let kept = self.kept.lock().unwrap().as_mut().map_or_else(
            |problem| Err(problem.clone()),
            |kept| {
                kept.push((task.to_owned(), session.to_owned()));
                Ok(())
            },
        );
        Box::pin(std::future::ready(kept))
    }
    fn prepare(&self, _: InstanceId) -> BoxFuture<'static, Result<(), String>> {
        let prepared = self.prepare.lock().unwrap().clone();
        Box::pin(async move { prepared })
    }
    fn record_bytes(&self, _: InstanceId, _: &str) -> BoxFuture<'static, Option<u64>> {
        Box::pin(std::future::ready(*self.record_bytes.lock().unwrap()))
    }
    fn ready_wait(&self, _: InstanceId) -> BoxFuture<'static, Duration> {
        Box::pin(std::future::ready(*self.ready_wait.lock().unwrap()))
    }
    fn turn_wait(&self) -> Duration {
        *self.turn_wait.lock().unwrap()
    }
    fn has_code_mode(&self, _: InstanceId) -> BoxFuture<'static, bool> {
        let is_on = self.has_code_mode.load(Ordering::Relaxed);
        Box::pin(async move { is_on })
    }
    fn code_modes(&self) -> &super::CodeModes {
        &self.code_modes
    }
    fn limited_until(&self, _: InstanceId, _: Timestamp) -> Option<Timestamp> {
        Some(Timestamp::from_second(1_900_000_000).unwrap())
    }
}

/// Every account's Codex is ready, with somebody signed in to it.
struct SignedIn(NoCodex);

#[async_trait]
impl CodexAccounts for SignedIn {
    fn status(&self, _: InstanceId) -> Option<CodexStatus> {
        Some(CodexStatus {
            setup: CodexSetup::Ready,
            sign_in: CodexSignIn::SignedIn {
                email: None,
                plan: None,
                is_key: true,
            },
            ..unseen()
        })
    }
    fn models(&self, account: InstanceId) -> CodexModels {
        self.0.models(account)
    }
    fn changes(&self) -> broadcast::Receiver<InstanceId> {
        self.0.changes()
    }
    async fn ready(&self, _: InstanceId) -> Result<(), ApiError> {
        Ok(())
    }
    async fn call(
        &self,
        account: InstanceId,
        method: &str,
        params: Value,
    ) -> Result<Value, ApiError> {
        self.0.call(account, method, params).await
    }
    fn heard(&self, account: InstanceId) -> broadcast::Receiver<Arc<Value>> {
        self.0.heard(account)
    }
    fn is_up(&self, _: InstanceId) -> bool {
        true
    }
}

struct Folders(Arc<Semaphore>);

#[async_trait]
impl Archive for Folders {
    async fn recent(
        &self,
        _: Option<cm_proto::chat::InstanceId>,
        _: Option<&str>,
        _: Option<u32>,
    ) -> Result<crate::chat::RecentPage, ApiError> {
        unreachable!("only started in")
    }
    async fn locate(&self, _: &ChatRef) -> Result<crate::chat::Location, ApiError> {
        Ok(crate::chat::Location::Nowhere)
    }
    async fn start_folder(&self, _: InstanceId, folder: &str) -> Result<String, ApiError> {
        let _open = self.0.acquire().await.unwrap();
        Ok(folder.to_owned())
    }
    async fn sharing(&self, _: &str) -> Result<crate::chat::Sharing, ApiError> {
        Ok(crate::chat::Sharing::default())
    }
    async fn record_place(
        &self,
        _: InstanceId,
        _: &str,
    ) -> Result<Option<crate::chat::RecordPlace>, ApiError> {
        unreachable!("only started in")
    }
    async fn is_open_in(&self, _: InstanceId, _: &str) -> Result<bool, ApiError> {
        Ok(false)
    }
}

struct Member {
    lab: Lab,
    world: Arc<World>,
    runners: ScriptedRunners,
    account: InstanceId,
}

impl Member {
    fn new() -> Self {
        let lab = Lab::new();
        let (preferences, receiver) = watch::channel(Preferences::default());
        let hosts = ChatHosts::new(
            &lab.dir.path().join("data"),
            &lab.dir.path().join("run"),
            EventBus::new(),
            receiver,
            Duration::from_secs(60),
        );
        let gate = Arc::new(Semaphore::new(1));
        let chat = ChatService::new(Surroundings {
            hosts,
            accounts: Arc::new(|_| true),
            archive: Arc::new(Folders(Arc::clone(&gate))),
            engines: Arc::new(crate::chat::engines::testing::Memory::default()),
        });
        let runners = ScriptedRunners::default();
        chat.use_starter(Arc::new(runners.clone()));
        Self {
            lab,
            world: Arc::new(World {
                chat,
                is_signed_out: AtomicBool::new(false),
                prepare: Mutex::new(Ok(())),
                ready_wait: Mutex::new(super::launch::READY),
                turn_wait: Mutex::new(super::TURN_WAIT),
                has_code_mode: AtomicBool::new(false),
                code_modes: super::CodeModes::default(),
                record_bytes: Mutex::default(),
                kept: Mutex::new(Ok(Vec::new())),
                gate,
                _preferences: preferences,
            }),
            runners,
            account: InstanceId::generate(),
        }
    }

    fn spec(&self, start: Start) -> RunSpec {
        self.lab.spec(TeamMemberRef::Account(self.account), start)
    }

    fn start(&self, spec: RunSpec) -> Running {
        let (world, account) = (Arc::clone(&self.world), self.account);
        Running::start(move |input, output| async move {
            run(&*world, account, spec, input, output).await
        })
    }

    /// A run whose Claude Code got going, and its conversation.
    async fn started(&self, start: Start) -> (Running, ScriptedConversation) {
        self.started_as(self.spec(start)).await
    }

    async fn started_as(&self, spec: RunSpec) -> (Running, ScriptedConversation) {
        let mut run = self.start(spec);
        let started = run
            .until("a start", |output| matches!(output, Output::Started { .. }))
            .await;
        let Output::Started { chat, host, .. } = started else {
            unreachable!();
        };
        assert!(chat.is_some());
        let conversation = self.runners.conversation(&host.unwrap()).unwrap();
        conversation.lines(ready_and_hello());
        (run, conversation)
    }
}

fn event(raw: Value) -> Value {
    json!({ "type": "event", "event": raw })
}

fn user(text: &str) -> Value {
    event(json!({ "kind": "user", "text": text, "origin": "composer", "images": 0 }))
}

fn turn_start(turn: &str) -> Value {
    event(json!({ "kind": "turn_start", "turn": turn }))
}

fn says(turn: &str, words: &str) -> Value {
    event(json!({ "kind": "text", "turn": turn, "block": format!("{turn}-b"), "text": words }))
}

fn turn_end(turn: &str, reason: &str, detail: &str) -> Value {
    event(json!({ "kind": "turn_end", "turn": turn, "reason": reason, "detail": detail }))
}

fn tool_start(id: &str, tool: &str, input: &Value) -> Value {
    event(json!({ "kind": "tool_start", "id": id, "tool": tool, "input": input, "agent": null }))
}

fn tool_end(id: &str) -> Value {
    event(
        json!({ "kind": "tool_end", "id": id, "isError": false, "text": "ok", "agent": null, "task": null, "worktree": null }),
    )
}

fn fills(conversation: &ScriptedConversation) -> Vec<Value> {
    conversation.sent("fill_prompt")
}

/// Waits until `wanted` holds of the conversation.
async fn until(what: &str, wanted: impl Fn() -> bool) {
    tokio::time::timeout(PATIENCE, async {
        while !wanted() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{what} in time"));
}

/// Waits until `text` is put into the box, and has Claude Code take it.
async fn takes(conversation: &ScriptedConversation, text: &str) {
    let has = |fill: &Value| {
        fill["text"]
            .as_str()
            .is_some_and(|filled| filled.contains(text))
    };
    until(text, || fills(conversation).iter().any(has)).await;
    let fill = fills(conversation).into_iter().rev().find(has).unwrap();
    let enters = || {
        let typed = conversation.typed();
        typed.iter().filter(|typed| typed.contains("\\r")).count()
    };
    let before = enters();
    conversation.line(event(json!({
        "kind": "prompt_filled", "requestId": fill["requestId"], "isFilled": true, "refusal": null,
    })));
    until("Enter", || enters() > before).await;
    conversation.line(user(fill["text"].as_str().unwrap().trim()));
}

#[tokio::test]
async fn a_members_conversation_that_was_seen_is_told_to_the_crew_alone() {
    let member = Member::new();
    let service = &member.world.chat;
    let mut told = service.subscribe_hidden_seen();
    let mut listed = service.subscribe();
    let mut run = member.start(member.spec(fresh("Fix it")));
    run.until("a start", |output| {
        matches!(output, Output::Started { chat: Some(_), .. })
    })
    .await;
    let chat = service.lives()[0].chat();
    assert!(
        told.try_recv().is_err(),
        "one that starts was seen by nobody"
    );
    service.seen(&chat).await.unwrap();
    assert_eq!(told.try_recv().unwrap(), chat);

    // A record nothing runs is seen too, when it is the crew's.
    let record = cm_proto::chat::ChatRef {
        session: "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f".into(),
        ..chat
    };
    assert!(service.seen(&record).await.is_err());
    service.hidden.add_member(&record.session);
    service.seen(&record).await.unwrap();
    assert_eq!(told.try_recv().unwrap(), record);
    assert!(listed.try_recv().is_err(), "no list hears of any");
    run.input.send(Input::Stop).await.unwrap();
}

#[tokio::test]
async fn a_member_is_a_conversation_of_its_own_with_full_access_and_its_task_server() {
    let member = Member::new();
    let mut spec = member.spec(fresh("/clear is broken"));
    spec.model = Some("opus".into());
    spec.effort = Some("high".into());
    let mut run = member.start(spec);
    run.until("a start", |output| {
        matches!(
            output,
            Output::Started {
                session: None,
                chat: Some(_),
                host: Some(_),
                ..
            }
        )
    })
    .await;
    let chats = member.world.chat.lives();
    assert_eq!(chats.len(), 1);
    assert!(chats[0].is_teams(), "in no account's list");
    let chat = chats[0].chat();
    assert!(member.world.chat.hidden.is_hidden(&chat.session));
    let conversation = member.runners.find(&chat).unwrap();
    let with = conversation.started_with();
    assert_eq!(
        (&with["mode"], &with["model"]),
        (&json!("bypass"), &json!("opus"))
    );
    assert_eq!(with["isResumed"], false);
    assert_eq!(with["leadInstructions"], "You are a member.");
    assert_eq!(
        conversation.own_server().as_deref(),
        Some("builtin:task/t4k2az/k0123456789ab")
    );
    conversation.lines(ready_and_hello());
    // Never a slash command.
    takes(&conversation, "[Claude Manager] /clear is broken").await;
    // Nobody may be at its terminal to close the `/model` menu.
    assert!(
        conversation
            .typed()
            .iter()
            .all(|typed| !typed.contains("/model")),
        "{:?}",
        conversation.typed()
    );
    let session = run
        .until("its session", |output| matches!(output, Output::Session(_)))
        .await;
    assert!(matches!(session, Output::Session(session) if session == chat.session));
    run.input.send(Input::Stop).await.unwrap();
    assert_eq!(run.ended().await.0, End::Stopped);
    assert!(conversation.is_closed());
    assert!(member.world.chat.lives().is_empty());
}

#[tokio::test]
async fn it_says_what_it_does_and_how_its_turn_ended() {
    let member = Member::new();
    let (mut run, conversation) = member.started(fresh("Do it")).await;
    takes(&conversation, "Do it").await;
    conversation.lines([
        turn_start("t1"),
        tool_start("c1", "Bash", &json!({"command": "cargo test"})),
    ]);
    run.until("the command", |output| {
        matches!(output, Output::Activity { kind: CrewActivityKind::Command, text: Some(text) } if text == "cargo test")
    })
    .await;
    conversation.lines([
        tool_end("c1"),
        says("t1", "All done."),
        turn_end("t1", "answer", ""),
    ]);
    assert_eq!(run.turn_ended().await.as_deref(), Some("All done."));
    run.input.send(Input::Stop).await.unwrap();
    assert_eq!(run.ended().await.0, End::Stopped);
}

#[tokio::test]
async fn it_says_the_model_and_effort_claude_code_works_with() {
    let member = Member::new();
    let (mut run, conversation) = member.started(fresh("Do it")).await;
    takes(&conversation, "Do it").await;
    let settings = |model: &str, effort: Option<&str>| {
        event(json!({ "kind": "step", "model": model, "effort": effort }))
    };
    conversation.lines([turn_start("t1"), settings("claude-opus-5-5", Some("high"))]);
    let said = run
        .until("what it works with", |output| {
            matches!(output, Output::Settings { .. })
        })
        .await;
    assert!(
        matches!(
            &said,
            Output::Settings { model: Some(model), effort: Some(effort) }
                if model == "claude-opus-5-5" && effort == "high"
        ),
        "{said:?}"
    );
    // The same again is not said again; a switch is.
    conversation.lines([
        settings("claude-opus-5-5", Some("high")),
        settings("claude-sonnet-5-5", Some("max")),
    ]);
    let said = run
        .until("the switch", |output| {
            matches!(output, Output::Settings { .. })
        })
        .await;
    assert!(
        matches!(&said, Output::Settings { model: Some(model), .. } if model == "claude-sonnet-5-5"),
        "{said:?}"
    );
    run.input.send(Input::Stop).await.unwrap();
    let (end, rest) = run.ended().await;
    assert_eq!(end, End::Stopped);
    assert!(
        !rest
            .iter()
            .any(|output| matches!(output, Output::Settings { .. })),
        "{rest:?}"
    );
}

#[tokio::test]
async fn a_message_goes_in_for_the_next_step_and_the_persons_words_are_told_apart() {
    let member = Member::new();
    let (mut run, conversation) = member.started(fresh("Do it")).await;
    takes(&conversation, "Do it").await;
    conversation.lines([
        turn_start("t1"),
        tool_start("c1", "Bash", &json!({"command": "cargo test"})),
    ]);
    run.until("the command", |output| {
        matches!(
            output,
            Output::Activity {
                kind: CrewActivityKind::Command,
                ..
            }
        )
    })
    .await;
    run.send(message("m1", "also the docs"), false).await;
    takes(&conversation, "also the docs").await;
    run.delivered("m1").await;
    conversation.lines([
        event(json!({ "kind": "user", "text": "Wake up", "origin": "scheduled", "images": 0 })),
        user("and I say this"),
        tool_end("c1"),
    ]);
    run.until("the person's words", |output| match output {
        Output::PersonSpoke { text } => {
            assert_eq!(text, "and I say this", "nobody else's");
            true
        }
        _ => false,
    })
    .await;
    // Read at the turn's end: Claude Code begins the next by itself, which is no end to say.
    conversation.lines([
        says("t1", "Ok."),
        turn_end("t1", "answer", ""),
        turn_start("t2"),
    ]);
    conversation.lines([says("t2", "Docs too."), turn_end("t2", "answer", "")]);
    assert_eq!(run.turn_ended().await.as_deref(), Some("Docs too."));
    run.input.send(Input::Stop).await.unwrap();
    let (_, rest) = run.ended().await;
    assert!(
        !rest
            .iter()
            .any(|output| matches!(output, Output::TurnEnded { .. }))
    );
}

#[tokio::test]
async fn an_interrupt_ends_the_turn_for_the_message() {
    let member = Member::new();
    let (mut run, conversation) = member.started(fresh("Do it")).await;
    takes(&conversation, "Do it").await;
    conversation.line(turn_start("t1"));
    run.until("the turn", |output| {
        matches!(
            output,
            Output::Activity {
                kind: CrewActivityKind::Thinking,
                ..
            }
        )
    })
    .await;
    run.send(message("m1", "stop that"), true).await;
    until("an abort", || !conversation.sent("abort").is_empty()).await;
    conversation.line(turn_end("t1", "aborted", ""));
    takes(&conversation, "stop that").await;
    run.delivered("m1").await;
    conversation.lines([
        turn_start("t2"),
        says("t2", "Yes."),
        turn_end("t2", "answer", ""),
    ]);
    assert_eq!(run.turn_ended().await.as_deref(), Some("Yes."));
}

#[tokio::test]
async fn a_pause_waits_for_the_step_under_way_or_its_deadline() {
    let member = Member::new();
    let (mut run, conversation) = member.started(fresh("Do it")).await;
    takes(&conversation, "Do it").await;
    conversation.lines([
        turn_start("t1"),
        tool_start("c1", "Bash", &json!({"command": "cargo test"})),
    ]);
    run.until("the command", |output| {
        matches!(
            output,
            Output::Activity {
                kind: CrewActivityKind::Command,
                ..
            }
        )
    })
    .await;
    let deadline = Instant::now() + Duration::from_secs(600);
    run.input.send(Input::PauseSoon { deadline }).await.unwrap();
    run.send(message("m1", "while pausing"), false).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(conversation.sent("abort").is_empty(), "the step goes on");
    conversation.line(tool_end("c1"));
    until("an abort", || !conversation.sent("abort").is_empty()).await;
    conversation.line(turn_end("t1", "aborted", ""));
    let (end, rest) = run.ended().await;
    assert_eq!(end, End::Paused);
    assert!(!is_delivered(&rest, "m1"));

    let (run, conversation) = member.started(fresh("Do it")).await;
    takes(&conversation, "Do it").await;
    conversation.lines([
        turn_start("t1"),
        tool_start("c1", "Bash", &json!({"command": "sleep 900"})),
    ]);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let deadline = Instant::now() + Duration::from_millis(100);
    run.input.send(Input::PauseSoon { deadline }).await.unwrap();
    until("an abort", || !conversation.sent("abort").is_empty()).await;
    conversation.line(turn_end("t1", "aborted", ""));
    assert_eq!(run.ended().await.0, End::Paused);
}

#[tokio::test]
async fn a_run_taken_up_resumes_its_conversation() {
    let member = Member::new();
    let (mut run, conversation) = member.started(resume(Some(message("m1", "go on")))).await;
    let with = conversation.started_with();
    assert_eq!(
        (&with["session"], &with["isResumed"]),
        (&json!(SESSION), &json!(true))
    );
    takes(&conversation, "go on").await;
    run.delivered("m1").await;
    drop(run);
    let (_run, conversation) = member.started(resume(None)).await;
    takes(&conversation, "Continue where you left off.").await;
}

#[tokio::test]
async fn failures_say_what_they_are() {
    let member = Member::new();
    for (said, expected) in [
        (
            "You've hit your 5-hour limit · resets 7pm (Asia/Taipei)",
            "Limit",
        ),
        ("You've hit your weekly limit", "Limit"),
        ("Not logged in · Please run /login", "Unavailable"),
        ("API Error: 529 Overloaded", "Transient"),
        (
            "API Error: Server is temporarily limiting requests (not your usage limit) · Number of request tokens has exceeded your per-minute rate limit",
            "Transient",
        ),
        (
            "API Error: Claude Code is unable to respond to this request, which appears to violate our Usage Policy",
            "Refused",
        ),
    ] {
        let (run, conversation) = member.started(fresh("Do it")).await;
        takes(&conversation, "Do it").await;
        conversation.lines([turn_start("t1"), turn_end("t1", "error", said)]);
        let (end, _) = run.ended().await;
        assert!(format!("{end:?}").starts_with(expected), "{said}: {end:?}");
        if let End::Limit { until, .. } = end {
            assert!(until.is_some(), "its words, else its readings");
        }
    }
    // As an answer rather than an error.
    let (run, conversation) = member.started(fresh("Do it")).await;
    takes(&conversation, "Do it").await;
    conversation.lines([
        turn_start("t1"),
        says("t1", "API Error: Claude Code is unable to respond to this request, which appears to violate our Usage Policy"),
        turn_end("t1", "answer", ""),
    ]);
    assert!(matches!(run.ended().await.0, End::Refused { .. }));
}

#[tokio::test]
async fn a_claude_that_would_not_start_says_why() {
    let member = Member::new();
    let mut run = member.start(member.spec(fresh("Do it")));
    run.started().await;
    let conversation = member
        .runners
        .find(&member.world.chat.lives()[0].chat())
        .unwrap();
    conversation.claude_refused(
        "Claude Code 2.1.332 is newer than the maximum version (2.1.300) allowed by your organization.",
    );
    assert!(matches!(
        run.ended().await.0,
        End::Unavailable {
            problem: CrewProblem::VersionNotAllowed,
            ..
        }
    ));

    let mut run = member.start(member.spec(fresh("Do it")));
    run.started().await;
    let conversation = member
        .runners
        .find(&member.world.chat.lives()[0].chat())
        .unwrap();
    conversation.claude_stuck();
    assert!(matches!(run.ended().await.0, End::CannotStart { .. }));

    let (run, conversation) = member.started(fresh("Do it")).await;
    takes(&conversation, "Do it").await;
    conversation.claude_refused("");
    assert!(matches!(run.ended().await.0, End::Exited { .. }));

    *member.world.prepare.lock().unwrap() = Err("the account stopped before it was ready".into());
    let (end, _) = member.start(member.spec(fresh("Do it"))).ended().await;
    assert!(matches!(end, End::CannotStart { .. }), "{end:?}");
    member.world.is_signed_out.store(true, Ordering::Relaxed);
    let (end, _) = member.start(member.spec(fresh("Do it"))).ended().await;
    assert!(
        matches!(
            end,
            End::Unavailable {
                problem: CrewProblem::SignedOut,
                ..
            }
        ),
        "{end:?}"
    );
}

#[tokio::test]
async fn its_account_stopping_ends_it() {
    let member = Member::new();
    let (run, conversation) = member.started(fresh("Do it")).await;
    takes(&conversation, "Do it").await;
    conversation.account_stopping();
    let (end, _) = run.ended().await;
    assert_eq!(
        end,
        End::Exited {
            detail: "its account stopped".into()
        }
    );
}
