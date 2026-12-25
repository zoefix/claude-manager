//! An account with Codex on the simulated runtime, as the app's windows see it and as a test
//! brings things about there.

use std::time::Duration;

use cm_client::{Client, ConnectOptions, HeldEvent, HeldSession, start_held};
use cm_daemon::testing::{self, CodexPerson, GuestCodex};
use cm_daemon::{Endpoints, Options, RuntimeChoice, Timing};
use cm_model::{InstanceId, Provider};
use cm_proto::method::{self, Method, Unary};
use cm_proto::{
    AddProvider, ApiError, AttachParams, ChatHostRole, ChatHostSlot, ChatRecord, ClientKind,
    CodexSetup, CodexSignIn, CodexSignInStep, CodexSignInWay, CodexStatus, ConversationIndex,
    InstanceStatus, InstanceTarget, InstanceView, NewChatHost, Program, RemoveProvider,
    SignInToCodex, StartInstance, StopInstance, TerminalEnv,
};
use serde_json::{Value, json};
use tempfile::TempDir;

use super::{
    TestDaemon, WAIT, canonical, create_proxy, eventually, fast_timing, project_dir, share,
    test_shortcuts,
};

/// The release the simulated runtime has.
pub const VERSION: &str = "0.180.0";
const MINUTE: Duration = Duration::from_secs(60);

/// `instance.create` with the parameters as written.
pub enum Create {}

impl Method for Create {
    const NAME: &'static str = method::InstanceCreate::NAME;
    type Params = Value;
    type Output = InstanceView;
}

impl Unary for Create {}

/// A client that says it is a window of the app.
pub async fn window(daemon: &TestDaemon) -> Client {
    let options = ConnectOptions::existing(ClientKind::Gui, daemon.paths.socket());
    Client::connect(&options).await.unwrap()
}

pub fn target(id: InstanceId) -> InstanceTarget {
    InstanceTarget {
        instance: id.to_string(),
    }
}

/// An account that can start, with Claude and, as `has_codex` says, Codex.
pub async fn create(client: &Client, name: &str, has_codex: bool) -> InstanceId {
    let both = [Provider::Claude, Provider::Codex];
    let has = if has_codex { &both[..] } else { &both[..1] };
    create_with(client, name, has).await
}

/// An account that can start and has these.
pub async fn create_with(client: &Client, name: &str, has: &[Provider]) -> InstanceId {
    let proxy = create_proxy(client, name).await;
    let new = json!({
        "name": name, "timezone": "UTC", "proxyId": proxy,
        "hasClaude": has.contains(&Provider::Claude),
        "hasCodex": has.contains(&Provider::Codex),
    });
    client.call::<Create>(new).await.unwrap().instance.id
}

pub async fn view(client: &Client, id: InstanceId) -> InstanceView {
    client
        .call::<method::InstanceGet>(target(id))
        .await
        .unwrap()
}

pub async fn status(client: &Client, id: InstanceId) -> InstanceStatus {
    view(client, id).await.status
}

pub async fn codex(client: &Client, id: InstanceId) -> CodexStatus {
    status(client, id).await.codex.unwrap()
}

pub async fn start(client: &Client, id: InstanceId) {
    let start = StartInstance {
        instance: id.to_string(),
        wait: true,
    };
    client.call::<method::InstanceStart>(start).await.unwrap();
}

pub async fn stop(client: &Client, id: InstanceId) {
    let stop = StopInstance {
        instance: id.to_string(),
        force: false,
    };
    client.call::<method::InstanceStop>(stop).await.unwrap();
}

/// Waits until the account's Codex is as `is_so` says.
pub async fn until(client: &Client, id: InstanceId, is_so: impl Fn(&CodexStatus) -> bool) {
    eventually(|| async { is_so(&codex(client, id).await) }).await;
}

pub async fn until_installed(client: &Client, id: InstanceId) {
    until(client, id, |codex| codex.setup == CodexSetup::Ready).await;
}

/// So many minutes go by, each at once but for a moment for what is due by then.
pub async fn pass(minutes: u32) {
    for _ in 0..minutes {
        tokio::time::pause();
        tokio::time::advance(MINUTE).await;
        tokio::time::resume();
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Time goes by until `is_so`; how many minutes that took.
pub async fn minutes_until(is_so: impl Fn() -> bool) -> u32 {
    let mut minutes = 0;
    while !is_so() {
        assert!(minutes < 30, "not even after half an hour");
        pass(1).await;
        minutes += 1;
    }
    minutes
}

/// How often its service was asked this since somebody last wanted to know what it was asked.
pub fn times_asked(guest: &GuestCodex, method: &str) -> usize {
    let asked = guest.take_asked();
    asked.iter().filter(|asked| asked.0 == method).count()
}

/// How far the sign-in under way is.
pub fn step(codex: &CodexStatus) -> Option<&CodexSignInStep> {
    codex.signing_in.as_ref().map(|signing_in| &signing_in.step)
}

/// Whether the person is to sign in now.
pub fn is_waiting(codex: &CodexStatus) -> bool {
    matches!(step(codex), Some(CodexSignInStep::Waiting { .. }))
}

/// Somebody with a ChatGPT account, as Codex names them.
pub fn signed_in(email: &str) -> CodexSignIn {
    CodexSignIn::SignedIn {
        email: Some(email.into()),
        plan: Some("plus".into()),
        is_key: false,
    }
}

/// The account `Work`, which has both unless told otherwise, and a window that looks at it.
pub struct Work {
    pub daemon: TestDaemon,
    pub window: Client,
    pub id: InstanceId,
}

impl Work {
    /// It has not started yet.
    pub async fn new() -> Self {
        Self::with_timing(fast_timing()).await
    }

    pub async fn with_timing(timing: Timing) -> Self {
        Self::on(TestDaemon::start_with_timing(timing).await).await
    }

    pub async fn on(daemon: TestDaemon) -> Self {
        let window = window(&daemon).await;
        let id = create(&window, "Work", true).await;
        Self { daemon, window, id }
    }

    /// It has Claude alone, and has not started yet.
    pub async fn without_codex() -> Self {
        Self::with_only(Provider::Claude).await
    }

    /// It has one of the two alone, and has not started yet.
    pub async fn with_only(provider: Provider) -> Self {
        let daemon = TestDaemon::start().await;
        let window = window(&daemon).await;
        let id = create_with(&window, "Work", &[provider]).await;
        Self { daemon, window, id }
    }

    /// It runs, and the account with this email is signed in to its Codex.
    pub async fn signed_in(email: &str) -> Self {
        let work = Self::new().await;
        work.guest().set_person(CodexPerson::SignedIn(email.into()));
        start(&work.window, work.id).await;
        work.until(|codex| codex.sign_in == signed_in(email)).await;
        work
    }

    /// What goes on in its Linux.
    pub fn guest(&self) -> GuestCodex {
        testing::guest_codex(self.daemon.paths.data_dir(), self.id).unwrap()
    }

    pub async fn codex(&self) -> CodexStatus {
        codex(&self.window, self.id).await
    }

    pub async fn until(&self, is_so: impl Fn(&CodexStatus) -> bool) {
        until(&self.window, self.id, is_so).await;
    }

    /// A request about this account that says nothing else.
    pub async fn ask<M: Unary<Params = InstanceTarget>>(&self) -> Result<M::Output, ApiError> {
        self.window.call::<M>(target(self.id)).await
    }

    /// Begins to sign in.
    pub async fn sign_in(&self, way: CodexSignInWay) -> CodexStatus {
        let instance = self.id.to_string();
        let asked = SignInToCodex { instance, way };
        let begun = self.window.call::<method::CodexSignInStart>(asked).await;
        begun.unwrap()
    }

    /// The same, until it is the person's turn.
    pub async fn await_person(&self, way: CodexSignInWay) {
        self.sign_in(way).await;
        self.until(is_waiting).await;
    }

    pub async fn add(&self, provider: Provider) -> Result<InstanceView, ApiError> {
        let asked = AddProvider {
            instance: self.id.to_string(),
            provider,
        };
        self.window.call::<method::InstanceAddProvider>(asked).await
    }

    pub async fn add_codex(&self) -> Result<InstanceView, ApiError> {
        self.add(Provider::Codex).await
    }

    pub async fn remove(
        &self,
        provider: Provider,
        deletes_records: bool,
    ) -> Result<InstanceView, ApiError> {
        let asked = RemoveProvider {
            instance: self.id.to_string(),
            provider,
            deletes_records,
        };
        self.window
            .call::<method::InstanceRemoveProvider>(asked)
            .await
    }

    pub async fn remove_codex(&self, deletes_records: bool) -> Result<InstanceView, ApiError> {
        self.remove(Provider::Codex, deletes_records).await
    }

    /// Opens a conversation with its Codex in `folder`, whose relay a shell plays: a turn begins,
    /// and is over once the relay is given a line.
    pub async fn talk(&self, folder: &TempDir) -> (String, HeldSession) {
        self.talk_with(Provider::Codex, folder).await
    }

    /// The same with its `provider`.
    pub async fn talk_with(&self, provider: Provider, folder: &TempDir) -> (String, HeldSession) {
        let cwd = folder.path().to_str().unwrap().to_owned();
        let new = NewChatHost {
            instance: self.id.to_string(),
            cwd: cwd.clone(),
            record: ChatRecord(json!({ "v": 1, "tab": "t1" })),
            provider: Some(provider),
        };
        let host = self.window.call::<method::ChatHostCreate>(new).await;
        let host = host.unwrap().id;
        let [begins, ends] = turn_of(provider);
        let script = format!("echo '{begins}'\nread -r _\necho '{ends}'\nexec sleep 60");
        let relay = AttachParams {
            instance: self.id.to_string(),
            program: Program::Shell {
                argv: Some(["sh", "-c", &script].map(str::to_owned).into()),
            },
            cwd,
            tty: None,
            env: TerminalEnv::default(),
            origin: "test".into(),
            clipboard: false,
            sub_session: false,
        };
        let slot = ChatHostSlot {
            id: host.clone(),
            role: ChatHostRole::Bridge,
        };
        let options = ConnectOptions::existing(ClientKind::Gui, self.daemon.paths.socket());
        let relay = start_held(&options, relay, slot).await.unwrap();
        (host, relay)
    }

    /// Everything the database holds of what was seen of its Codex; `None` while some of it was
    /// not saved.
    pub fn saved(&self) -> Option<String> {
        let database = rusqlite::Connection::open(self.daemon.paths.state_db()).unwrap();
        let all = "SELECT version || sign_in || models || quota FROM codex_accounts";
        let mut found = database.prepare(all).unwrap();
        let mut rows = found.query([]).unwrap();
        rows.next().unwrap()?.get(0).unwrap()
    }

    /// A daemon that starts again with what this one leaves.
    pub async fn restart(self) -> Self {
        let Self { daemon, id, .. } = self;
        let daemon = TestDaemon::start_in(daemon.stop().await, fast_timing()).await;
        let window = window(&daemon).await;
        Self { daemon, window, id }
    }
}

/// What a relay says as a turn with `provider` begins, and as it is over.
pub fn turn_of(provider: Provider) -> [&'static str; 2] {
    match provider {
        Provider::Claude => [
            r#"{"type":"event","event":{"kind":"turn_start","turn":"t1"}}"#,
            r#"{"type":"event","event":{"kind":"turn_end","turn":"t1","reason":"end_turn","detail":""}}"#,
        ],
        Provider::Codex => [
            r#"{"method":"turn/started","params":{"threadId":"t1"}}"#,
            r#"{"method":"turn/completed","params":{"threadId":"t1"}}"#,
        ],
    }
}

/// Until the relay said `what`. The daemon goes by it by then.
pub async fn hear(relay: &mut HeldSession, what: &str) {
    let heard = async {
        let mut said = Vec::new();
        while !String::from_utf8_lossy(&said).contains(what) {
            if let HeldEvent::Stdout(bytes) = relay.next_event().await.unwrap() {
                said.extend_from_slice(&bytes);
            }
        }
    };
    tokio::time::timeout(WAIT, heard).await.unwrap();
}

/// A daemon whose home folder, and so whose conversation library, is in `dir`.
pub async fn at_home_in(dir: TempDir) -> TestDaemon {
    let shortcuts = test_shortcuts(dir.path(), "/bin/zsh");
    let home = shortcuts.home.clone();
    TestDaemon::launch_with(dir, move |paths, secrets, open_app| Options {
        paths: paths.clone(),
        runtime: RuntimeChoice::Fake,
        secrets,
        home,
        timing: fast_timing(),
        shortcuts,
        endpoints: Endpoints::unchecked(),
        open_app,
    })
    .await
}

/// The account `Work`, which has not started yet, a folder it was given, and the conversations
/// that its Codex has.
pub struct Talks {
    pub work: Work,
    pub folder: TempDir,
    pub project: String,
}

impl Talks {
    pub async fn new() -> Self {
        let work = Work::on(at_home_in(TempDir::new().unwrap()).await).await;
        let folder = project_dir();
        share(&work.window, folder.path(), work.id).await;
        let project = canonical(folder.path()).to_str().unwrap().to_owned();
        Self {
            work,
            folder,
            project,
        }
    }

    /// Its Codex has this one, begun and last spoken in so many seconds after the others, which
    /// nothing tells.
    pub fn has(&self, id: &str, seconds: i64) {
        let at = 1_798_000_000 + seconds;
        self.work.guest().put_thread(json!({
            "id": id, "cwd": self.project, "preview": "Fix the login page",
            "createdAt": at, "updatedAt": at, "recencyAt": at,
        }));
    }

    pub async fn index(&self) -> ConversationIndex {
        let index = self.work.ask::<method::ConversationsIndex>();
        index.await.unwrap()
    }

    pub async fn listed(&self) -> Vec<String> {
        let index = self.index().await;
        let listed = index.conversations.into_iter();
        listed.map(|conversation| conversation.session).collect()
    }

    /// Waits until its list has these, the last spoken in first.
    pub async fn until_listed(&self, expected: &[&str]) {
        eventually(|| async { self.listed().await == expected }).await;
    }

    pub async fn start(&self) {
        start(&self.work.window, self.work.id).await;
    }

    /// The daemon starts again with what this one leaves. The account is stopped then, and its
    /// Codex has what it had.
    pub async fn restart(self) -> Self {
        let Self {
            work,
            folder,
            project,
        } = self;
        let before = work.guest();
        let Work { daemon, id, .. } = work;
        let daemon = at_home_in(daemon.stop().await).await;
        let window = window(&daemon).await;
        let work = Work { daemon, window, id };
        before.goes_on_as(&work.guest());
        Self {
            work,
            folder,
            project,
        }
    }
}
