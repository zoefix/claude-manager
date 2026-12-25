//! The MCP limits through the accounts' hubs: every connection's place, in its conversation, its
//! account and this computer, comes back however the connection ends; this computer's places
//! for programs are shared by every account; and every refusal says which limit refused it, to
//! Claude Code and in the log.
#![cfg(unix)]

use std::io::Write;

use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::limits::{MAX_CONNECTIONS, MAX_CONVERSATION_CONNECTIONS, Taken};
use super::pipe::testing::{self, Program};
use super::tests::{FakeLinux, NONCE, another_account, fixture, line, say};
use super::*;
use crate::events::EventBus;
use crate::feedback::ClaudeReports;

const CONVERSATION_FULL: &str = "this conversation has too many MCP connections open";
const ACCOUNT_FULL: &str = "this account has too many MCP connections open";
const COMPUTER_FULL: &str = "this computer has too many MCP programs running";
/// How long a busy computer may take to carry or refuse a connection.
const WAIT: Duration = Duration::from_secs(60);
/// The same for what the bridge's own timers would bring about later anyway: it looks at the
/// ports again every 20 seconds, and gives up on a connection only half ended after 30.
const SOON: Duration = Duration::from_secs(18);

fn session(index: usize) -> String {
    format!("00000000-0000-4000-8000-{index:012}")
}

/// An account's ready hub, played by the test, and the programs the bridge starts in its Linux.
struct Hub {
    bridge: Arc<AccountBridge>,
    hub: Program,
    started: mpsc::UnboundedReceiver<(Vec<String>, Program)>,
    /// Ends when the account goes away, as a real account's does.
    closing: CancellationToken,
    /// Ends when the account's Linux stops.
    connections: CancellationToken,
    serving: tokio::task::JoinHandle<Ended>,
    cwd: String,
    conn: u64,
}

impl Hub {
    async fn start(host: &Arc<McpHost>, instance: InstanceId, cwd: &Path) -> Self {
        // Hundreds of programs at once take more pipes than a terminal allows by default.
        let _ = cm_platform::raise_open_file_limit();
        let bridge = AccountBridge::new(instance);
        let (pipe, hub) = testing::pipe();
        let (programs, started) = mpsc::unbounded_channel();
        let launcher: Arc<dyn Launcher> = Arc::new(FakeLinux(programs));
        let closing = CancellationToken::new();
        let connections = closing.child_token();
        let serving = tokio::spawn(serve(
            pipe,
            Arc::clone(&bridge),
            Arc::clone(host),
            launcher,
            connections.clone(),
        ));
        say(&hub, json!({"ready": 1})).await;
        let mut hub = Self {
            bridge,
            hub,
            started,
            closing,
            connections,
            serving,
            cwd: cwd.to_str().unwrap().to_owned(),
            conn: 0,
        };
        let listen = hub.next_line(SOON).await;
        assert!(listen["listen"].is_array(), "{listen}");
        hub.answer_listen(&listen).await;
        hub
    }

    async fn next_line(&mut self, limit: Duration) -> Value {
        tokio::time::timeout(limit, line(&mut self.hub))
            .await
            .expect("the bridge said nothing")
    }

    /// Listens for what the bridge asks, as a hub does.
    async fn answer_listen(&self, request: &Value) {
        let ports: serde_json::Map<String, Value> = request["listen"]
            .as_array()
            .unwrap()
            .iter()
            .map(|wanted| (wanted["server"].as_str().unwrap().to_owned(), json!(41000)))
            .collect();
        say(&self.hub, json!({"listening": ports})).await;
    }

    async fn open(&mut self, server: &str, cwd: Option<&str>, session: Option<&str>) -> u64 {
        self.conn += 1;
        let conn = self.conn;
        let mut request = json!({"open": conn, "nonce": NONCE, "server": server, "cwd": cwd});
        if let Some(session) = session {
            request["caller"] = json!({"pid": 100 + conn, "session": session});
        }
        say(&self.hub, request).await;
        conn
    }

    /// Asks for a program on this computer for `session`'s Claude Code.
    async fn ask(&mut self, session: &str) -> u64 {
        let cwd = self.cwd.clone();
        self.open("user:echo", Some(&cwd), Some(session)).await
    }

    /// Asks for `server` for the conversation with Codex that shows `token`: all of them ask
    /// from the one process of Codex's server.
    async fn ask_of_codex(&mut self, server: &str, token: &codex::ConversationToken) -> u64 {
        self.conn += 1;
        let conn = self.conn;
        let request = json!({
            "open": conn,
            "nonce": NONCE,
            "server": server,
            "cwd": self.cwd,
            "caller": { "pid": 4242, "conversation": token.as_str() },
        });
        say(&self.hub, request).await;
        conn
    }

    /// Asks for a forwarded port, which names no conversation.
    async fn ask_forwarded(&mut self) -> u64 {
        self.open("user:web", None, None).await
    }

    /// Asks for `cm-feedback`, which the daemon answers itself.
    async fn ask_feedback(&mut self, session: &str) -> u64 {
        let cwd = self.cwd.clone();
        self.open(builtin_feedback::ID, Some(&cwd), Some(session))
            .await
    }

    /// The `attach` the bridge started for the connection just asked for.
    async fn attached(&mut self) -> Program {
        tokio::time::timeout(WAIT, self.started.recv())
            .await
            .expect("the connection was not carried")
            .unwrap()
            .1
    }

    /// Why the hub was told to refuse `conn`.
    async fn refused(&mut self, conn: u64) -> String {
        loop {
            let message = self.next_line(WAIT).await;
            if message["listen"].is_array() {
                self.answer_listen(&message).await;
                continue;
            }
            assert_eq!(message["reject"], conn, "{message}");
            return message["reason"].as_str().unwrap().to_owned();
        }
    }

    async fn stop(self) {
        drop(self.hub.writes);
        assert_eq!(self.serving.await.unwrap(), Ended::Exited);
    }

    /// The account goes away as a real one does: its hub's service is dropped and everything
    /// that follows the account ends.
    async fn remove_account(self) {
        self.serving.abort();
        assert!(self.serving.await.unwrap_err().is_cancelled());
        self.closing.cancel();
    }
}

/// Waits until no connection of the account's holds a place.
async fn all_given_back(bridge: &AccountBridge) {
    let deadline = tokio::time::Instant::now() + SOON;
    while bridge.taken().open > 0 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "places still taken: {:?}",
            bridge.taken()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Waits until `expected` programs hold this computer's places.
async fn programs_running(host: &McpHost, expected: usize) {
    let deadline = tokio::time::Instant::now() + SOON;
    while host.programs().running() != expected {
        assert!(
            tokio::time::Instant::now() < deadline,
            "{} programs hold places, not {expected}",
            host.programs().running()
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Ends a connection from Linux: Claude Code closing its side, or the channel going away.
async fn end(mut attach: Program, is_closed_by_claude: bool) {
    if is_closed_by_claude {
        // The program's output ends after it.
        drop(attach.writes);
        let ended = tokio::time::timeout(WAIT, attach.reads.recv()).await;
        assert!(matches!(ended, Ok(Some(ToGuest::Eof))));
    } else {
        drop(attach);
    }
}

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Captured {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap_or_else(PoisonError::into_inner)).into_owned()
    }

    /// The log's refusals so far.
    fn refusals(&self) -> Vec<String> {
        self.text()
            .lines()
            .filter(|line| line.contains("refused an MCP connection"))
            .map(str::to_owned)
            .collect()
    }
}

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Captures this thread's log, where a test's tasks run. The subscriber is registered twice:
/// with only one in the program, the first thread to reach a log line decides for all of them
/// whether anyone wants it, and other tests' threads have no subscriber.
fn capture() -> (
    Captured,
    (tracing::subscriber::DefaultGuard, tracing::Dispatch),
) {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = Arc::new(
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::INFO)
            .with_ansi(false)
            .with_writer(move || writer.clone())
            .finish(),
    );
    let second = tracing::Dispatch::new(Arc::clone(&subscriber));
    let guard = tracing::subscriber::set_default(subscriber);
    (captured, (guard, second))
}

fn assert_parts(line: &str, present: &[&str], absent: &[&str]) {
    for part in present {
        assert!(line.contains(part), "{part} in {line}");
    }
    for part in absent {
        assert!(!line.contains(part), "{part} in {line}");
    }
}

#[tokio::test]
async fn every_connection_gives_its_place_back_however_it_ends() {
    let fixture = fixture().await;
    let mut hub = Hub::start(&fixture.host, fixture.sharing, &fixture.repo).await;
    let conversations = 3;
    let per_round = conversations * MAX_CONVERSATION_CONNECTIONS;
    let rounds = 3;
    assert!(rounds * per_round > MAX_CONNECTIONS);

    // Conversations opened and closed one after another, more connections in all than the
    // account has places: each one's end as Claude Code ends them, or as Linux drops them.
    for round in 0..rounds {
        let mut attached = Vec::new();
        for index in 0..per_round {
            hub.ask(&session(round * 10 + index % conversations)).await;
            attached.push(hub.attached().await);
        }
        assert_eq!(
            hub.bridge.taken(),
            Taken {
                open: per_round,
                callers: conversations
            },
            "round {round}"
        );
        assert_eq!(fixture.host.programs().running(), per_round);
        let conn = hub.ask(&session(round * 10)).await;
        assert_eq!(hub.refused(conn).await, CONVERSATION_FULL, "round {round}");
        for (index, attach) in attached.into_iter().enumerate() {
            end(attach, index % 2 == 0).await;
        }
        all_given_back(&hub.bridge).await;
        assert_eq!(hub.bridge.taken().callers, 0, "round {round}");
        programs_running(&fixture.host, 0).await;
        if round + 1 < rounds {
            // Past a burst, new connections come one per quarter second.
            tokio::time::sleep(Duration::from_millis(2500)).await;
        }
    }

    // Linux stopping ends whatever is still open.
    let last = session(99);
    hub.ask(&last).await;
    let first = hub.attached().await;
    hub.ask(&last).await;
    let second = hub.attached().await;
    assert_eq!(hub.bridge.taken().open, 2);
    hub.connections.cancel();
    all_given_back(&hub.bridge).await;
    assert_eq!(hub.bridge.taken().callers, 0);
    programs_running(&fixture.host, 0).await;
    drop((first, second));
    hub.stop().await;
}

#[tokio::test]
async fn refusals_say_which_limit_refused_them() {
    let (captured, _guard) = capture();
    let fixture = fixture().await;
    let mut hub = Hub::start(&fixture.host, fixture.sharing, &fixture.repo).await;

    let full = session(1);
    let mut attached = Vec::new();
    for _ in 0..MAX_CONVERSATION_CONNECTIONS {
        hub.ask(&full).await;
        attached.push(hub.attached().await);
    }
    let conn = hub.ask(&full).await;
    assert_eq!(hub.refused(conn).await, CONVERSATION_FULL);
    // Forwarded ports name no conversation: they count toward the account alone.
    for _ in MAX_CONVERSATION_CONNECTIONS..MAX_CONNECTIONS {
        hub.ask_forwarded().await;
        attached.push(hub.attached().await);
    }
    assert_eq!(
        hub.bridge.taken(),
        Taken {
            open: MAX_CONNECTIONS,
            callers: 1
        }
    );
    let conn = hub.ask(&session(2)).await;
    assert_eq!(hub.refused(conn).await, ACCOUNT_FULL);
    let conn = hub.ask_forwarded().await;
    assert_eq!(hub.refused(conn).await, ACCOUNT_FULL);

    let refusals = captured.refusals();
    assert_eq!(refusals.len(), 3, "{}", captured.text());
    assert_parts(
        &refusals[0],
        &[
            "limit=\"conversation\"",
            CONVERSATION_FULL,
            "open=16 ",
            "callers=1 ",
            "conversation_open=16",
        ],
        &[],
    );
    assert_parts(
        &refusals[1],
        &[
            "limit=\"account\"",
            ACCOUNT_FULL,
            "open=128 ",
            "callers=1 ",
            "conversation_open=0",
        ],
        &[],
    );
    assert_parts(
        &refusals[2],
        &["limit=\"account\"", "open=128 ", "callers=1"],
        &["conversation_open"],
    );

    drop(attached);
    all_given_back(&hub.bridge).await;
    hub.stop().await;
}

/// Each has places of its own, and the crew's tools only while the daemon runs it; what they
/// show stands in no log.
#[tokio::test]
async fn conversations_with_codex_are_told_apart_by_their_tokens() {
    let (captured, _guard) = capture();
    let fixture = fixture().await;
    let mut hub = Hub::start(&fixture.host, fixture.sharing, &fixture.repo).await;
    let known = fixture.host.conversations();
    let tokens = [1, 2].map(|index| known.token(fixture.sharing, &session(index), None));
    let mut attached = Vec::new();
    for _ in 0..MAX_CONVERSATION_CONNECTIONS {
        hub.ask_of_codex("user:echo", &tokens[0]).await;
        attached.push(hub.attached().await);
    }
    let conn = hub.ask_of_codex("user:echo", &tokens[0]).await;
    assert_eq!(hub.refused(conn).await, CONVERSATION_FULL);
    hub.ask_of_codex("user:echo", &tokens[1]).await;
    attached.push(hub.attached().await);
    let taken = Taken {
        open: MAX_CONVERSATION_CONNECTIONS + 1,
        callers: 2,
    };
    assert_eq!(hub.bridge.taken(), taken);

    let refused = "these tools are not open to this conversation";
    let run = "builtin:task/t7k2a/k0123456789ab".to_owned();
    let member = crate::chat::runners::OwnServer::Member(run);
    for (server, own, reason) in [
        ("builtin:own/task", None, refused),
        ("builtin:own/crew", Some(&member), refused),
        ("builtin:own/task", Some(&member), "the crew is unavailable"),
    ] {
        known.runs_for(&tokens[1], own);
        let conn = hub.ask_of_codex(server, &tokens[1]).await;
        assert_eq!(hub.refused(conn).await, reason, "{server}");
    }
    // Another account's conversation shows nothing here.
    let stranger = known.token(fixture.lonely, &session(3), None);
    known.runs_for(&stranger, Some(&member));
    let conn = hub.ask_of_codex("builtin:own/task", &stranger).await;
    assert_eq!(hub.refused(conn).await, refused);

    let text = captured.text();
    assert!(text.contains("refused an MCP connection"), "{text}");
    for token in tokens.iter().chain([&stranger]) {
        assert!(!text.contains(token.as_str()));
    }
    drop(attached);
    all_given_back(&hub.bridge).await;
    hub.stop().await;
}

#[tokio::test]
async fn only_programs_take_a_place_on_this_computer() {
    let reports = tempfile::tempdir().unwrap();
    let launch = Launch {
        program: "/bin/cat".into(),
        args: Vec::new(),
        env: Vec::new(),
        cwd: "/".into(),
        server: "user:echo".into(),
        is_host_control: false,
    };
    assert!(Target::Run(launch).starts_program());
    assert!(
        !Target::Connect {
            host: "127.0.0.1".into(),
            port: 3845,
        }
        .starts_program()
    );
    assert!(
        !Target::Feedback {
            reports: ClaudeReports::new(reports.path().join("claude"), EventBus::new()),
            cwd: "/home/zoe".into(),
        }
        .starts_program()
    );
}

#[tokio::test]
async fn every_account_shares_this_computers_places_for_programs() {
    let (captured, _guard) = capture();
    let fixture = fixture().await;
    let reports = tempfile::tempdir().unwrap();
    fixture.host.bind_feedback(ClaudeReports::new(
        reports.path().join("claude"),
        EventBus::new(),
    ));
    let third = another_account(&fixture, "Third").await;
    let host = &fixture.host;
    let mut work = Hub::start(host, fixture.sharing, &fixture.repo).await;
    let mut spare = Hub::start(host, fixture.lonely, &fixture.repo).await;
    let mut other = Hub::start(host, third, &fixture.repo).await;

    // Two accounts, each with all of its places, run every program this computer allows.
    let mut programs: [Vec<Program>; 2] = Default::default();
    for (hub, attached) in [&mut spare, &mut other].into_iter().zip(&mut programs) {
        for index in 0..MAX_CONNECTIONS {
            hub.ask(&session(index / MAX_CONVERSATION_CONNECTIONS))
                .await;
            attached.push(hub.attached().await);
        }
    }
    assert_eq!(host.programs().running(), 256);

    // The third account has places of its own, but this computer has none for its program.
    let conn = work.ask(&session(1)).await;
    assert_eq!(work.refused(conn).await, COMPUTER_FULL);
    all_given_back(&work.bridge).await;
    // A forwarded port and a server the daemon answers itself start no program.
    work.ask_forwarded().await;
    let forwarded = work.attached().await;
    work.ask_feedback(&session(1)).await;
    let feedback = work.attached().await;
    assert_eq!(host.programs().running(), 256);
    assert_eq!(work.bridge.taken().open, 2);

    let refusals = captured.refusals();
    assert_eq!(refusals.len(), 1, "{}", captured.text());
    assert_parts(
        &refusals[0],
        &[
            "limit=\"computer\"",
            COMPUTER_FULL,
            "server=user:echo",
            "open=1 ",
            "callers=1 ",
            "programs=256",
        ],
        &[],
    );

    // Programs that end, as Claude Code closes them or as Linux drops them, make room.
    let [mut spare_programs, other_programs] = programs;
    for (index, attach) in spare_programs.drain(..16).enumerate() {
        end(attach, index % 2 == 0).await;
    }
    programs_running(host, 240).await;
    work.ask(&session(1)).await;
    let program = work.attached().await;
    assert_eq!(host.programs().running(), 241);

    // An account's Linux stopping gives back the places of all of its programs.
    spare.connections.cancel();
    all_given_back(&spare.bridge).await;
    programs_running(host, 129).await;
    drop(spare_programs);

    // So does an account going away.
    let other_bridge = Arc::clone(&other.bridge);
    other.remove_account().await;
    all_given_back(&other_bridge).await;
    programs_running(host, 1).await;
    drop(other_programs);

    end(program, true).await;
    programs_running(host, 0).await;
    drop((forwarded, feedback));
    all_given_back(&work.bridge).await;
    work.stop().await;
    spare.stop().await;
}
