//! The tools over a conversation that runs, called as Codex calls them. Its runner is scripted:
//! the rules, their cards and what they answer are the daemon's own.

use std::sync::Mutex;
use std::time::Duration;

use bytes::Bytes;
use cm_chat_proto::{CardAnswer, ChatAction, ChatCommand, ChatRef};
use cm_model::{InstanceId, Preferences, Provider};
use cm_proto::{ApiError, ChatRecord, ViewerPlace};
use pretty_assertions::assert_eq;
use tokio::sync::watch;

use super::super::ToGuest;
use super::super::pipe::testing::{self, Program};
use super::*;
use crate::chat::engines::testing::Memory;
use crate::chat::runners::{LaunchChoice, LaunchStart, OwnServer, RunnerConfig};
use crate::chat::{
    Archive, Location, OwnedStart, RecentPage, RecordPlace, Sharing, Surroundings, Viewer,
};
use crate::chat_host::ChatHosts;
use crate::events::EventBus;
use crate::mcp::codex::{ConversationToken, Conversations};
use crate::testing::{ScriptedRunners, ready_and_hello};

const SESSION: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const OTHER: &str = "1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const TURN: &str = "2f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const FOLDER: &str = "/work/app";
/// Longer than anything here takes, also on a busy computer.
const PATIENCE: Duration = Duration::from_secs(30);

/// An account that has these agents now, and one folder.
struct Has(Arc<Mutex<Vec<Provider>>>);

#[async_trait]
impl Archive for Has {
    async fn recent(
        &self,
        _: Option<cm_proto::chat::InstanceId>,
        _: Option<&str>,
        _: Option<u32>,
    ) -> Result<RecentPage, ApiError> {
        Ok(RecentPage::default())
    }
    async fn locate(&self, _: &ChatRef) -> Result<Location, ApiError> {
        Ok(Location::Nowhere)
    }
    async fn providers(&self, _: InstanceId) -> Vec<Provider> {
        self.0.lock().expect("whole").clone()
    }
    async fn start_folder(&self, _: InstanceId, folder: &str) -> Result<String, ApiError> {
        match folder {
            FOLDER => Ok(folder.to_owned()),
            _ => Err(ApiError::invalid_request("no folder of the account's")),
        }
    }
    async fn sharing(&self, _: &str) -> Result<Sharing, ApiError> {
        Ok(Sharing::default())
    }
    async fn record_place(&self, _: InstanceId, _: &str) -> Result<Option<RecordPlace>, ApiError> {
        Ok(None)
    }
    async fn is_open_in(&self, _: InstanceId, _: &str) -> Result<bool, ApiError> {
        Ok(false)
    }
}

struct Lab {
    _dir: tempfile::TempDir,
    service: Arc<ChatService>,
    account: InstanceId,
    agents: Arc<Mutex<Vec<Provider>>>,
    known: Arc<Conversations>,
    token: ConversationToken,
    live: Arc<Live>,
}

impl Lab {
    /// A person's conversation with Codex, open in an account with these agents.
    async fn with(agents: &[Provider]) -> Self {
        let dir = tempfile::tempdir().expect("a folder");
        let (_, preferences) = watch::channel(Preferences::default());
        let hosts = ChatHosts::new(
            &dir.path().join("data"),
            &dir.path().join("run"),
            EventBus::new(),
            preferences,
            Duration::from_secs(60),
        );
        let agents = Arc::new(Mutex::new(agents.to_vec()));
        let service = ChatService::new(Surroundings {
            hosts,
            accounts: Arc::new(|_| true),
            archive: Arc::new(Has(Arc::clone(&agents))),
            engines: Arc::new(Memory::default()),
        });
        let runners = ScriptedRunners::default();
        service.use_starter(Arc::new(runners.clone()));
        let account = InstanceId::generate();
        let choice = LaunchChoice {
            provider: Provider::Codex,
            ..LaunchChoice::default()
        };
        let session = LaunchStart::Resume {
            session: SESSION.to_owned(),
        };
        let start = OwnedStart {
            instance: account,
            folder: FOLDER.to_owned(),
            record: ChatRecord(json!({})),
            config: RunnerConfig::new(session, choice),
        };
        let live = service.start_owned(start).await.expect("it starts");
        let script = runners.conversation(&live.host.id).expect("its script");
        script.lines(ready_and_hello());
        let known = Arc::<Conversations>::default();
        let token = known.token(account, SESSION, None);
        Self {
            _dir: dir,
            service,
            account,
            agents,
            known,
            token,
            live,
        }
    }

    fn tools_of(&self, account: InstanceId, token: &ConversationToken) -> Sessions {
        Sessions {
            chats: Arc::downgrade(&self.service),
            run: OwnRun::new(Arc::clone(&self.known), account, token.clone()),
            choice: None,
        }
    }

    fn tools(&self) -> Sessions {
        self.tools_of(self.account, &self.token)
    }

    async fn calls(&self, name: &str, given: Value, meta: Value) -> Value {
        called(&self.tools(), name, given, meta).await
    }

    /// The person presses Start or Skip on the card of `call`; whether it waited for them.
    async fn is_answered(&self, call: &str, is_started: bool) -> bool {
        let viewer = Viewer::window("main", ViewerPlace::Tab, 1, Vec::new());
        let command = ChatCommand {
            chat: self.live.chat(),
            key: "k1".to_owned(),
            action: ChatAction::Answer {
                card: format!("{call}@{TURN}"),
                answer: CardAnswer::SubSession { is_started },
            },
            viewer: None,
        };
        let rules = &self.service.sub_sessions;
        let answered = rules.answer(&self.live, &viewer, &command).await;
        answered.is_some_and(|answered| answered.is_ok())
    }

    /// The person presses Skip on the card of `call`, once it is there.
    async fn skips(&self, call: &str) {
        let deadline = tokio::time::Instant::now() + PATIENCE;
        while !self.is_answered(call, false).await {
            assert!(tokio::time::Instant::now() < deadline, "a card in time");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

async fn called(tools: &Sessions, name: &str, given: Value, meta: Value) -> Value {
    let call = tools.call_with(name.to_owned(), given, meta, Progress::none());
    let answer = tokio::time::timeout(PATIENCE, call).await;
    answer.expect("an answer in time")
}

/// What Codex says of a call beside its arguments.
fn meta(call: &str, thread: &str) -> Value {
    json!({
        "callId": call,
        "threadId": thread,
        "x-codex-turn-metadata": { "thread_id": thread, "turn_id": TURN },
    })
}

fn task(fields: Value) -> Value {
    let mut task = json!({
        "title": "Fix the login",
        "prompt": "Find out why it fails.",
        "context": "Read AGENTS.md first.",
    });
    for (key, value) in fields.as_object().expect("fields") {
        task[key.as_str()] = value.clone();
    }
    task
}

fn words(answer: &Value) -> &str {
    answer["content"][0]["text"].as_str().expect("words")
}

/// What its card says came of a start; none where the answer says nothing for one.
fn outcome(answer: &Value) -> Option<(bool, Option<SubSessionRefusal>)> {
    let label = answer.get("_meta")?[START_OUTCOME].as_str()?;
    let outcome = SubSessionOutcome::of_label(label).expect("a label of the rules'");
    Some((outcome.is_started, outcome.refusal))
}

const NONE_OPEN: &str = "This conversation has no open sub-sessions.";

#[tokio::test]
async fn a_start_nobody_asked_for_waits_until_the_person_chooses() {
    let lab = Lab::with(&[Provider::Codex]).await;
    let asked = lab.calls(START_SESSION, task(json!({})), meta("c-one", SESSION));
    let (told, ()) = tokio::join!(asked, lab.skips("c-one"));
    assert_eq!(told["isError"], false);
    let begins = "The person chose Skip: the sub-session \"Fix the login\" was not started.";
    assert!(words(&told).starts_with(begins), "{told}");
    assert_eq!(outcome(&told), Some((false, None)));
}

#[tokio::test]
async fn a_start_that_cannot_go_says_why_to_the_model_and_on_its_card() {
    let lab = Lab::with(&[Provider::Codex]).await;
    // What the model gave is checked before the rules see it.
    let given = task(json!({ "title": " " }));
    let told = lab
        .calls(START_SESSION, given, meta("c-one", SESSION))
        .await;
    assert_eq!(told["isError"], true);
    assert_eq!(words(&told), "Give the sub-session a short title.");
    let invalid = Some(SubSessionRefusal::Invalid);
    assert_eq!(outcome(&told), Some((false, invalid)));
    // This the rules refuse.
    let given = task(json!({ "folder": "/work/other" }));
    let told = lab
        .calls(START_SESSION, given, meta("c-two", SESSION))
        .await;
    assert_eq!(told["isError"], true);
    let folder = Some(SubSessionRefusal::Folder);
    assert_eq!(outcome(&told), Some((false, folder)));
}

/// The tools are listed once, and stay as the account was then.
#[tokio::test]
async fn an_agent_the_account_has_since_can_be_asked_for() {
    let lab = Lab::with(&[Provider::Codex]).await;
    let tools = lab.tools();
    // What the rules refuse if it comes to them.
    let given = task(json!({ "agent": "claude", "folder": "/work/other" }));
    let told = called(&tools, START_SESSION, given.clone(), meta("c-one", SESSION)).await;
    assert_eq!(words(&told), "agent must be one this account has: codex.");
    let invalid = Some(SubSessionRefusal::Invalid);
    assert_eq!(outcome(&told), Some((false, invalid)));

    lab.agents.lock().expect("whole").push(Provider::Claude);
    let told = called(&tools, START_SESSION, given, meta("c-two", SESSION)).await;
    let folder = Some(SubSessionRefusal::Folder);
    assert_eq!(outcome(&told), Some((false, folder)), "{told}");
}

#[tokio::test]
async fn a_subagent_may_only_list_them() {
    let lab = Lab::with(&[Provider::Codex]).await;
    let message = json!({ "session": OTHER, "message": "Go on." });
    for (tool, given) in [(START_SESSION, task(json!({}))), (SEND_TO_SESSION, message)] {
        let told = lab.calls(tool, given, meta("c-one", OTHER)).await;
        assert_eq!((words(&told), &told["isError"]), (ONLY_MAIN, &json!(true)));
        assert_eq!(outcome(&told), None);
    }
    let told = lab
        .calls(LIST_SESSIONS, json!({}), meta("c-one", OTHER))
        .await;
    assert_eq!((words(&told), &told["isError"]), (NONE_OPEN, &json!(false)));
}

/// Its card could never be answered: it would wait for good.
#[tokio::test]
async fn a_call_that_does_not_say_which_it_is_is_refused_at_once() {
    let lab = Lab::with(&[Provider::Codex]).await;
    for meta in [
        Value::Null,
        json!({ "threadId": SESSION }),
        json!({ "callId": "c-one" }),
    ] {
        let told = lab.calls(START_SESSION, task(json!({})), meta).await;
        let expected = (UNKNOWN_CALL, &json!(true));
        assert_eq!((words(&told), &told["isError"]), expected);
    }
}

/// One that comes again while it still waits for its card hears so, and does not wait for good.
#[tokio::test]
async fn a_call_that_comes_twice_is_carried_out_once() {
    let lab = Lab::with(&[Provider::Codex]).await;
    let first = lab.calls(START_SESSION, task(json!({})), meta("c-one", SESSION));
    let again = async {
        let again = lab.calls(START_SESSION, task(json!({})), meta("c-one", SESSION));
        let again = again.await;
        // The first waits yet.
        lab.skips("c-one").await;
        again
    };
    let (first, again) = tokio::join!(first, again);
    assert_eq!(first["isError"], false);
    assert!(
        words(&first).starts_with("The person chose Skip"),
        "{first}"
    );
    assert_eq!(again["isError"], true, "{again}");
}

#[tokio::test]
async fn a_message_goes_to_its_own_sub_sessions_alone() {
    let lab = Lab::with(&[Provider::Codex]).await;
    let send = |session: &str| json!({ "session": session, "message": "Go on." });
    for (call, session) in [("c-one", OTHER), ("c-two", SESSION)] {
        let told = lab
            .calls(SEND_TO_SESSION, send(session), meta(call, SESSION))
            .await;
        assert_eq!(told["isError"], true, "{told}");
        let begins = "No open sub-session of this conversation has that id.";
        assert!(words(&told).starts_with(begins), "{told}");
        assert_eq!(told.get("_meta"), None);
    }
    let told = lab
        .calls(SEND_TO_SESSION, send("the login"), meta("c-3", SESSION))
        .await;
    let unknown = "session must be an id that start_session or list_sessions gave.";
    assert_eq!(words(&told), unknown);
}

#[tokio::test]
async fn only_a_persons_open_conversation_reaches_any() {
    let lab = Lab::with(&[Provider::Codex]).await;
    let list = |tools: Sessions| async move {
        let told = called(&tools, LIST_SESSIONS, json!({}), meta("c-one", SESSION)).await;
        words(&told).to_owned()
    };
    // The crew runs it for now.
    let run = OwnServer::Member("builtin:task/t7k2a/k0123456789ab".to_owned());
    lab.known.runs_for(&lab.token, Some(&run));
    assert_eq!(list(lab.tools()).await, NOT_OPEN);
    lab.known.runs_for(&lab.token, None);
    // One that is not open, and one of another account that says it is this one.
    let closed = lab.known.token(lab.account, OTHER, None);
    assert_eq!(list(lab.tools_of(lab.account, &closed)).await, NOT_OPEN);
    let stranger = InstanceId::generate();
    let theirs = lab.known.token(stranger, SESSION, None);
    assert_eq!(list(lab.tools_of(stranger, &theirs)).await, NOT_OPEN);
    assert_eq!(list(lab.tools_of(stranger, &lab.token)).await, NOT_OPEN);
    assert_eq!(list(lab.tools()).await, NONE_OPEN);
}

/// Codex's server names a new conversation only once it is open there.
#[tokio::test]
async fn it_is_found_by_any_name_it_goes_by() {
    let lab = Lab::with(&[Provider::Codex]).await;
    for (stand_in, named) in [(TURN, SESSION), (SESSION, OTHER)] {
        let known = Arc::<Conversations>::default();
        let token = known.token(lab.account, stand_in, None);
        known.named(lab.account, stand_in, named);
        let tools = Sessions {
            run: OwnRun::new(known, lab.account, token),
            ..lab.tools()
        };
        assert!(tools.conversation().is_some(), "{stand_in}");
    }
}

/// One connection of the conversation's, initialized.
struct Connection {
    program: Program,
    cancel: CancellationToken,
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl Connection {
    async fn of(lab: &Lab) -> Self {
        let (pipe, program) = testing::pipe();
        let cancel = CancellationToken::new();
        let Sessions { chats, run, .. } = lab.tools();
        tokio::spawn(serve(chats, run, pipe, cancel.clone()));
        let mut connection = Self { program, cancel };
        connection.says(0, "initialize", json!({})).await;
        let answer = connection.hears().await;
        assert_eq!(answer["result"]["serverInfo"]["name"], "cm");
        let told = answer["result"]["instructions"].as_str();
        assert_eq!(told, Some(SETTINGS.instructions));
        // Codex tells its model some 250 letters of it and no more.
        assert!(told.is_some_and(|told| told.len() <= 240));
        connection
    }

    async fn writes(&self, message: Value) {
        let line = Bytes::from(format!("{message}\n"));
        self.program.writes.send(line).await.expect("it reads");
    }

    async fn says(&self, id: u32, method: &str, params: Value) {
        let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.writes(message).await;
    }

    async fn asks(&self, id: u32, tool: &str, given: Value) {
        let meta = meta(&format!("c-{id}"), SESSION);
        let params = json!({ "name": tool, "arguments": given, "_meta": meta });
        self.says(id, "tools/call", params).await;
    }

    async fn hears(&mut self) -> Value {
        let heard = tokio::time::timeout(PATIENCE, self.program.reads.recv()).await;
        let Ok(Some(ToGuest::Data(bytes))) = heard else {
            panic!("expected an answer");
        };
        serde_json::from_slice(&bytes).expect("one message")
    }
}

#[tokio::test]
async fn the_agents_are_named_only_where_there_are_two() {
    for (agents, named) in [
        (vec![Provider::Codex], None),
        (
            vec![Provider::Claude, Provider::Codex],
            Some(json!(["claude", "codex"])),
        ),
    ] {
        let lab = Lab::with(&agents).await;
        let mut connection = Connection::of(&lab).await;
        connection.says(1, "tools/list", json!({})).await;
        let answer = connection.hears().await;
        let tools = &answer["result"]["tools"];
        assert_eq!(tools.as_array().map(Vec::len), Some(3));
        let takes = &tools[0]["inputSchema"]["properties"];
        assert_eq!(takes.pointer("/agent/enum").cloned(), named);
        if named.is_none() {
            assert_eq!(*tools, asked::definitions(None));
        }
    }
}

/// Codex takes a call back when its turn is stopped.
#[tokio::test]
async fn a_call_taken_back_takes_its_card_along() {
    let lab = Lab::with(&[Provider::Codex]).await;
    let mut connection = Connection::of(&lab).await;
    connection.asks(1, START_SESSION, task(json!({}))).await;
    // The calls are taken in turn: once this one has its answer, the start waits for its card.
    connection.asks(2, LIST_SESSIONS, json!({})).await;
    let answer = connection.hears().await;
    assert_eq!(
        (&answer["id"], words(&answer["result"])),
        (&json!(2), NONE_OPEN)
    );
    let taken_back = json!({
        "jsonrpc": "2.0",
        "method": "notifications/cancelled",
        "params": { "requestId": 1 },
    });
    connection.writes(taken_back).await;
    // An answer to it now would come before this one's.
    connection.asks(3, LIST_SESSIONS, json!({})).await;
    assert_eq!(connection.hears().await["id"], 3);
    assert!(!lab.is_answered("c-1", true).await, "nothing waits for it");
}
