//! The MCP bridge script (`assets/cm-mcp`) run with this computer's `python3` (3.9 or later)
//! in a scratch home folder, with the test playing Claude Manager's side: it reads the hub's
//! requests and starts `attach` itself. Skipped when no suitable `python3` is installed.
#![cfg(unix)]

use std::error::Error;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use cm_platform::spawn_std_child;
use serde_json::{Value, json};

const WAIT: Duration = Duration::from_secs(20);
type TestResult<T = ()> = Result<T, Box<dyn Error>>;

fn script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/cm-mcp")
}

fn has_python() -> bool {
    let output = cm_platform::std_child_output(
        Command::new("python3").args(["-c", "import sys; print(sys.version_info >= (3, 9))"]),
    );
    let is_usable = output.is_ok_and(|output| output.stdout.starts_with(b"True"));
    if !is_usable {
        eprintln!("skipped: no python3 3.9 or later");
    }
    is_usable
}

fn bridge(home: &Path, cwd: &Path, arguments: &[&str]) -> TestResult<Child> {
    bridge_in(home, cwd, arguments, None)
}

/// Like [`bridge`], as started by a Claude Code in `session`.
fn bridge_in(
    home: &Path,
    cwd: &Path,
    arguments: &[&str],
    session: Option<&str>,
) -> TestResult<Child> {
    let session = session.map(|session| ("CLAUDE_CODE_SESSION_ID", session));
    bridge_with(home, cwd, arguments, session.as_slice())
}

/// Like [`bridge`], with these variables, of which it gets no others from the test's own.
fn bridge_with(
    home: &Path,
    cwd: &Path,
    arguments: &[&str],
    variables: &[(&str, &str)],
) -> TestResult<Child> {
    let mut command = Command::new("python3");
    command
        .arg(script())
        .args(arguments)
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .env_remove("CM_CONVERSATION")
        .envs(variables.iter().copied())
        .env("HOME", home)
        .current_dir(cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(if arguments[0] == "connect" {
            Stdio::piped()
        } else {
            Stdio::inherit()
        });
    Ok(spawn_std_child(&mut command)?)
}

/// Lines from a reader, with a time limit for each.
struct Lines(mpsc::Receiver<String>);

impl Lines {
    fn of(reader: impl Read + Send + 'static) -> Self {
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(reader).lines() {
                let Ok(line) = line else { break };
                if sender.send(line).is_err() {
                    break;
                }
            }
        });
        Self(receiver)
    }

    fn next(&self) -> TestResult<String> {
        Ok(self.0.recv_timeout(WAIT)?)
    }

    fn json(&self) -> TestResult<Value> {
        Ok(serde_json::from_str(&self.next()?)?)
    }
}

struct Hub {
    child: Child,
    input: ChildStdin,
    output: Lines,
}

impl Hub {
    fn start(home: &Path) -> TestResult<Self> {
        let mut child = bridge(home, home, &["hub"])?;
        let input = child.stdin.take().ok_or("hub stdin")?;
        let output = Lines::of(child.stdout.take().ok_or("hub stdout")?);
        let hub = Self {
            child,
            input,
            output,
        };
        assert_eq!(hub.output.json()?, json!({"ready": 1}));
        Ok(hub)
    }

    fn send(&mut self, message: Value) -> TestResult {
        writeln!(self.input, "{message}")?;
        self.input.flush()?;
        Ok(())
    }

    fn stop(mut self) -> TestResult<std::process::ExitStatus> {
        drop(self.input);
        wait(&mut self.child)
    }
}

fn wait(child: &mut Child) -> TestResult<std::process::ExitStatus> {
    for _ in 0..200 {
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    let _ = child.wait();
    Err("the process did not end in time".into())
}

fn unix_client(path: &Path) -> TestResult<UnixStream> {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match UnixStream::connect(path) {
            Ok(client) => {
                client.set_nonblocking(true)?;
                return Ok(client);
            }
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::WouldBlock
                ) && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(error) => return Err(error.into()),
        }
    }
}

fn assert_unix_closed(mut client: UnixStream) -> TestResult {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match client.read(&mut [0]) {
            Ok(0) => return Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => return Ok(()),
            Err(error)
                if error.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(error) => return Err(error.into()),
            Ok(_) => return Err("the unfinished client unexpectedly received data".into()),
        }
    }
}

/// Plays the host for one connection: whatever the client sends comes back upper-cased.
fn attach_echo(home: &Path, conn: &Value, nonce: &Value) -> TestResult<Child> {
    let mut attach = attach_program(home, conn, nonce)?;
    let mut from_client = attach.stdout.take().ok_or("attach stdout")?;
    let mut to_client = attach.stdin.take().ok_or("attach stdin")?;
    std::thread::spawn(move || {
        let mut buffer = [0; 4096];
        loop {
            match from_client.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(count) => {
                    let upper = buffer[..count].to_ascii_uppercase();
                    if to_client.write_all(&upper).is_err() {
                        break;
                    }
                }
            }
        }
        // The host's side ends once the client's has.
        drop(to_client);
    });
    Ok(attach)
}

fn attach_program(home: &Path, conn: &Value, nonce: &Value) -> TestResult<Child> {
    let conn = conn.as_u64().ok_or("connection id")?.to_string();
    bridge(
        home,
        home,
        &["attach", &conn, nonce.as_str().ok_or("nonce")?],
    )
}

#[test]
fn a_stdio_connection_is_carried_both_ways() -> TestResult {
    if !has_python() {
        return Ok(());
    }
    let home = tempfile::tempdir()?;
    let project = home.path().join("my project");
    std::fs::create_dir(&project)?;
    let hub = Hub::start(home.path())?;
    let socket = home.path().join(".cache/cm-mcp/hub.sock");
    let mode = std::fs::metadata(&socket)?.permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let folder = std::fs::metadata(socket.parent().ok_or("socket parent")?)?;
    assert_eq!(folder.permissions().mode() & 0o777, 0o700);

    let mut client = bridge(home.path(), &project, &["connect", "user:echo"])?;
    let open = hub.output.json()?;
    assert_eq!(open["open"], 1);
    assert_eq!(open["server"], "user:echo");
    let cwd = PathBuf::from(open["cwd"].as_str().ok_or("cwd")?);
    assert_eq!(cwd.canonicalize()?, project.canonicalize()?);

    let mut attach = attach_echo(home.path(), &open["open"], &open["nonce"])?;
    let mut input = client.stdin.take().ok_or("client stdin")?;
    let output = Lines::of(client.stdout.take().ok_or("client stdout")?);
    writeln!(input, "{{\"jsonrpc\":\"2.0\",\"method\":\"ping\"}}")?;
    input.flush()?;
    assert_eq!(output.next()?, r#"{"JSONRPC":"2.0","METHOD":"PING"}"#);
    let large = "x".repeat(300_000);
    writeln!(input, "{large}")?;
    assert_eq!(output.next()?, large.to_ascii_uppercase());

    // Claude Code closing the server's input ends the connection everywhere.
    drop(input);
    assert!(wait(&mut client)?.success());
    assert!(wait(&mut attach)?.success());
    assert!(hub.stop()?.success());
    assert!(!socket.exists(), "the hub removes its socket");
    Ok(())
}

#[test]
fn attach_closes_both_output_streams_before_reading_the_final_host_response() -> TestResult {
    if !has_python() {
        return Ok(());
    }
    let home = tempfile::tempdir()?;
    let mut hub = Hub::start(home.path())?;
    hub.send(json!({"listen": [{"server": "user:half-close", "port": 0}]}))?;
    let listening = hub.output.json()?;
    let port = u16::try_from(
        listening["listening"]["user:half-close"]
            .as_u64()
            .ok_or("port")?,
    )?;
    let mut client = TcpStream::connect(("127.0.0.1", port))?;
    client.set_read_timeout(Some(WAIT))?;
    client.write_all(b"request")?;
    client.shutdown(Shutdown::Write)?;
    let open = hub.output.json()?;
    let mut attach = spawn_std_child(
        Command::new("python3")
            .arg(script())
            .args([
                "attach",
                &open["open"].to_string(),
                open["nonce"].as_str().ok_or("nonce")?,
            ])
            .env("HOME", home.path())
            .current_dir(home.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped()),
    )?;
    let mut output = Vec::new();
    attach
        .stdout
        .take()
        .ok_or("stdout")?
        .read_to_end(&mut output)?;
    assert_eq!(output, b"request");
    let (closed, observed) = mpsc::channel();
    let mut stderr = attach.stderr.take().ok_or("stderr")?;
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = closed.send(stderr.read_to_end(&mut bytes).map(|_| bytes));
    });
    assert!(observed.recv_timeout(Duration::from_secs(2))??.is_empty());
    assert!(
        attach.try_wait()?.is_none(),
        "input must remain writable after output EOF"
    );
    let mut input = attach.stdin.take().ok_or("stdin")?;
    input.write_all(b"final host response")?;
    drop(input);
    let mut response = Vec::new();
    client.read_to_end(&mut response)?;
    assert_eq!(response, b"final host response");
    assert!(wait(&mut attach)?.success());
    assert!(hub.stop()?.success());
    Ok(())
}

#[test]
fn refusals_and_wrong_claims_reach_claude_code() -> TestResult {
    if !has_python() {
        return Ok(());
    }
    let home = tempfile::tempdir()?;
    let mut hub = Hub::start(home.path())?;

    let mut refused = bridge(home.path(), home.path(), &["connect", "user:nope"])?;
    let open = hub.output.json()?;
    hub.send(json!({"reject": open["open"], "reason": "not offered to this account"}))?;
    let status = wait(&mut refused)?;
    assert_eq!(status.code(), Some(1));
    let mut message = String::new();
    refused
        .stderr
        .take()
        .ok_or("refused stderr")?
        .read_to_string(&mut message)?;
    assert!(message.contains("not offered to this account"), "{message}");

    let mut client = bridge(home.path(), home.path(), &["connect", "user:echo"])?;
    let open = hub.output.json()?;
    for nonce in ["0".repeat(32), "é".repeat(32)] {
        let mut impostor = attach_echo(home.path(), &open["open"], &json!(nonce))?;
        assert_eq!(wait(&mut impostor)?.code(), Some(1));
    }
    // The real claim still works after the wrong one.
    let mut attach = attach_echo(home.path(), &open["open"], &open["nonce"])?;
    let mut input = client.stdin.take().ok_or("client stdin")?;
    let output = Lines::of(client.stdout.take().ok_or("client stdout")?);
    writeln!(input, "still here")?;
    assert_eq!(output.next()?, "STILL HERE");
    drop(input);
    assert!(wait(&mut client)?.success());
    assert!(wait(&mut attach)?.success());
    assert!(hub.stop()?.success());
    Ok(())
}

#[test]
fn the_host_hears_which_claude_code_asked() -> TestResult {
    if !has_python() {
        return Ok(());
    }
    let home = tempfile::tempdir()?;
    let mut hub = Hub::start(home.path())?;
    let session = "D8641674-88EF-48A8-93F1-7C297B30E7F4";
    let mut client = bridge_in(
        home.path(),
        home.path(),
        &["connect", "builtin:ssh"],
        Some(session),
    )?;
    let open = hub.output.json()?;
    // This test started it, as Claude Code starts its servers.
    assert_eq!(open["caller"]["pid"], std::process::id());
    assert_eq!(open["caller"]["session"], session.to_ascii_lowercase());
    hub.send(json!({"reject": open["open"], "reason": "done"}))?;
    wait(&mut client)?;

    for odd in [None, Some("not-a-session; rm -rf /")] {
        let mut client = bridge_in(home.path(), home.path(), &["connect", "builtin:ssh"], odd)?;
        let open = hub.output.json()?;
        assert_eq!(open["caller"]["pid"], std::process::id());
        assert!(open["caller"].get("session").is_none(), "{open}");
        hub.send(json!({"reject": open["open"], "reason": "done"}))?;
        wait(&mut client)?;
    }
    assert!(hub.stop()?.success());
    Ok(())
}

/// Codex starts the servers of all its conversations itself, so its pid says nothing.
#[test]
fn the_host_hears_which_conversation_of_codex_asked() -> TestResult {
    if !has_python() {
        return Ok(());
    }
    let home = tempfile::tempdir()?;
    let mut hub = Hub::start(home.path())?;
    let connect = ["connect", "builtin:ssh"];
    for shown in [
        "7C2F4E1A-0B3D-4E5F-8A9B-1C2D3E4F5A6B",
        "8c2f4e1a-0b3d-4e5f-8a9b-1c2d3e4f5a6b",
    ] {
        let variables = [("CM_CONVERSATION", shown)];
        let mut client = bridge_with(home.path(), home.path(), &connect, &variables)?;
        let open = hub.output.json()?;
        let expected = json!({
            "pid": std::process::id(),
            "conversation": shown.to_ascii_lowercase(),
        });
        assert_eq!(open["caller"], expected);
        hub.send(json!({"reject": open["open"], "reason": "done"}))?;
        wait(&mut client)?;
    }

    let variables = [("CM_CONVERSATION", "none of ours; rm -rf /")];
    let mut client = bridge_with(home.path(), home.path(), &connect, &variables)?;
    let open = hub.output.json()?;
    assert_eq!(open["caller"], json!({ "pid": std::process::id() }));
    hub.send(json!({"reject": open["open"], "reason": "done"}))?;
    wait(&mut client)?;

    // Of the servers `codex` in a terminal has: all of its conversations would count as one.
    let variables = [("CM_CONVERSATION", "any")];
    let mut client = bridge_with(home.path(), home.path(), &connect, &variables)?;
    let open = hub.output.json()?;
    assert_eq!(open.get("caller"), None);
    hub.send(json!({"reject": open["open"], "reason": "done"}))?;
    wait(&mut client)?;
    assert!(hub.stop()?.success());
    Ok(())
}

#[test]
fn forwarded_ports_are_carried_without_losing_early_bytes() -> TestResult {
    if !has_python() {
        return Ok(());
    }
    let home = tempfile::tempdir()?;
    let mut hub = Hub::start(home.path())?;
    hub.send(json!({"listen": [{"server": "user:web", "port": 0}]}))?;
    let listening = hub.output.json()?;
    let port = listening["listening"]["user:web"]
        .as_u64()
        .ok_or("forwarded port")?;
    let port = u16::try_from(port)?;

    let mut stream = TcpStream::connect(("127.0.0.1", port))?;
    stream.set_read_timeout(Some(WAIT))?;
    // Sent before anything claims the connection, as an HTTP client does.
    stream.write_all(b"GET /mcp HTTP/1.1\r\n")?;
    let open = hub.output.json()?;
    assert_eq!(open["server"], "user:web");
    assert_eq!(open["cwd"], Value::Null);
    let mut attach = attach_echo(home.path(), &open["open"], &open["nonce"])?;
    let mut reply = [0; 19];
    stream.read_exact(&mut reply)?;
    assert_eq!(&reply, b"GET /MCP HTTP/1.1\r\n");
    drop(stream);
    assert!(wait(&mut attach)?.success());

    // A listener that is no longer wanted closes.
    hub.send(json!({"listen": []}))?;
    assert_eq!(hub.output.json()?, json!({"listening": {}}));
    assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
    assert!(hub.stop()?.success());
    Ok(())
}

#[test]
fn configs_are_written_privately() -> TestResult {
    if !has_python() {
        return Ok(());
    }
    let home = tempfile::tempdir()?;
    let mut writer = bridge(home.path(), home.path(), &["write-config", "session-7"])?;
    let config = json!({"mcpServers": {"chrome": {"type": "stdio", "command": "/x"}}});
    let mut input = writer.stdin.take().ok_or("config stdin")?;
    write!(input, "{config}")?;
    drop(input);
    let mut path = String::new();
    writer
        .stdout
        .take()
        .ok_or("config stdout")?
        .read_to_string(&mut path)?;
    assert!(wait(&mut writer)?.success());
    let path = PathBuf::from(path.trim());
    assert_eq!(
        path,
        home.path().join(".cache/cm-mcp/configs/session-7.json")
    );
    let written: Value = serde_json::from_slice(&std::fs::read(&path)?)?;
    assert_eq!(written, config);
    let mode = std::fs::metadata(&path)?.permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);

    for (name, body) in [("../escape", "{\"mcpServers\":{}}"), ("ok", "[]")] {
        let mut refused = bridge(home.path(), home.path(), &["write-config", name])?;
        let mut input = refused.stdin.take().ok_or("refused stdin")?;
        let _ = write!(input, "{body}");
        drop(input);
        assert_eq!(wait(&mut refused)?.code(), Some(1), "{name}");
    }
    Ok(())
}

#[test]
fn a_streaming_get_and_a_post_use_independent_connections() -> TestResult {
    if !has_python() {
        return Ok(());
    }
    let home = tempfile::tempdir()?;
    let mut hub = Hub::start(home.path())?;
    hub.send(json!({"listen": [{"server": "user:sse", "port": 0}]}))?;
    let listening = hub.output.json()?;
    let port = u16::try_from(
        listening["listening"]["user:sse"]
            .as_u64()
            .ok_or("SSE port")?,
    )?;

    let mut events = TcpStream::connect(("127.0.0.1", port))?;
    events.set_read_timeout(Some(WAIT))?;
    events.write_all(b"GET /events HTTP/1.1\r\n\r\n")?;
    let first = hub.output.json()?;
    let mut event_attach = attach_program(home.path(), &first["open"], &first["nonce"])?;
    let event_requests = Lines::of(event_attach.stdout.take().ok_or("SSE stdout")?);
    assert_eq!(event_requests.next()?, "GET /events HTTP/1.1");
    let mut send_events = event_attach.stdin.take().ok_or("SSE stdin")?;
    send_events.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\nevent: endpoint\ndata: /messages\n\n")?;
    send_events.flush()?;
    let event_lines = Lines::of(events.try_clone()?);
    assert_eq!(event_lines.next()?, "HTTP/1.1 200 OK");
    assert_eq!(event_lines.next()?, "Content-Type: text/event-stream");
    assert_eq!(event_lines.next()?, "");
    assert_eq!(event_lines.next()?, "event: endpoint");
    assert_eq!(event_lines.next()?, "data: /messages");
    assert_eq!(event_lines.next()?, "");

    let mut post = TcpStream::connect(("127.0.0.1", port))?;
    post.set_read_timeout(Some(WAIT))?;
    post.write_all(b"POST /messages HTTP/1.1\r\nContent-Length: 2\r\n\r\n{}")?;
    post.shutdown(Shutdown::Write)?;
    let second = hub.output.json()?;
    assert_ne!(first["open"], second["open"]);
    assert_ne!(first["nonce"], second["nonce"]);
    let mut post_attach = attach_program(home.path(), &second["open"], &second["nonce"])?;
    let post_requests = Lines::of(post_attach.stdout.take().ok_or("POST stdout")?);
    assert_eq!(post_requests.next()?, "POST /messages HTTP/1.1");
    let mut send_post = post_attach.stdin.take().ok_or("POST stdin")?;
    send_post.write_all(b"HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\n\r\n")?;
    drop(send_post);
    let mut response = String::new();
    post.read_to_string(&mut response)?;
    assert_eq!(
        response,
        "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\n\r\n"
    );
    assert!(wait(&mut post_attach)?.success());

    send_events
        .write_all(b"event: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}\n\n")?;
    send_events.flush()?;
    assert_eq!(event_lines.next()?, "event: message");
    assert_eq!(
        event_lines.next()?,
        r#"data: {"jsonrpc":"2.0","id":1,"result":{}}"#
    );
    events.shutdown(Shutdown::Both)?;
    drop(send_events);
    assert!(wait(&mut event_attach)?.success());
    assert!(hub.stop()?.success());
    Ok(())
}

#[test]
fn unfinished_handshakes_are_bounded_and_closed_when_the_hub_stops() -> TestResult {
    if !has_python() {
        return Ok(());
    }
    let home = tempfile::tempdir()?;
    let hub = Hub::start(home.path())?;
    let socket = home.path().join(".cache/cm-mcp/hub.sock");
    let mut clients = Vec::new();
    for _ in 0..64 {
        clients.push(unix_client(&socket)?);
    }
    assert_unix_closed(unix_client(&socket)?)?;

    assert!(hub.stop()?.success());
    for client in clients {
        assert_unix_closed(client)?;
    }
    assert!(!socket.exists());
    Ok(())
}

#[test]
fn a_new_hub_replaces_the_socket_of_a_crashed_hub() -> TestResult {
    if !has_python() {
        return Ok(());
    }
    let home = tempfile::tempdir()?;
    let mut crashed = Hub::start(home.path())?;
    let mut pending = bridge(home.path(), home.path(), &["connect", "user:echo"])?;
    crashed.output.json()?;
    crashed.child.kill()?;
    assert!(!wait(&mut crashed.child)?.success());
    assert_eq!(wait(&mut pending)?.code(), Some(1));
    let replacement = Hub::start(home.path())?;
    let mut client = bridge(home.path(), home.path(), &["connect", "user:echo"])?;
    let open = replacement.output.json()?;
    let mut attach = attach_echo(home.path(), &open["open"], &open["nonce"])?;
    let mut input = client.stdin.take().ok_or("replacement stdin")?;
    let output = Lines::of(client.stdout.take().ok_or("replacement stdout")?);
    writeln!(input, "recovered")?;
    assert_eq!(output.next()?, "RECOVERED");
    drop(input);
    assert!(wait(&mut client)?.success());
    assert!(wait(&mut attach)?.success());
    assert!(replacement.stop()?.success());
    Ok(())
}

/// `cm-mcp open-url`, as `open-url` runs it for an account whose browser is in Linux.
fn open_link(home: &Path, url: &str) -> TestResult<(Option<i32>, String)> {
    let mut child = spawn_std_child(
        Command::new("python3")
            .arg(script())
            .args(["open-url", url])
            .env("HOME", home)
            .current_dir(home)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped()),
    )?;
    let status = wait(&mut child)?;
    let mut message = String::new();
    child
        .stderr
        .take()
        .ok_or("stderr")?
        .read_to_string(&mut message)?;
    Ok((status.code(), message))
}

#[test]
fn a_link_to_open_reaches_the_host_as_one_line() -> TestResult {
    if !has_python() {
        return Ok(());
    }
    let home = tempfile::tempdir()?;
    let hub = Hub::start(home.path())?;
    for url in [
        "https://claude.ai/oauth/authorize?code=true&state=a%20b",
        "http://localhost:5173/page#é",
        "claude://login/google-auth?code=1",
    ] {
        let (code, message) = open_link(home.path(), url)?;
        assert_eq!(code, Some(0), "{message}");
        assert_eq!(hub.output.json()?, json!({"browse": url}));
    }
    let long = format!("https://example.com/{}", "a".repeat(5000));
    for url in [
        "file:///etc/passwd",
        "javascript:alert(1)",
        "https://example.com/a b",
        "https://example.com/\n{\"ready\":1}",
        long.as_str(),
        "",
    ] {
        let (code, message) = open_link(home.path(), url)?;
        assert_eq!(code, Some(1), "{url}: {message}");
        assert!(!message.contains("example.com"), "{message}");
    }
    // The hub checks for itself, and passed none of the refused ones on.
    let socket = home.path().join(".cache/cm-mcp/hub.sock");
    let mut client = UnixStream::connect(&socket)?;
    client.set_read_timeout(Some(WAIT))?;
    writeln!(client, "{}", json!({"browse": "file:///etc/passwd"}))?;
    let mut reply = String::new();
    client.read_to_string(&mut reply)?;
    assert!(reply.starts_with(r#"{"error":"#), "{reply}");
    let (code, _) = open_link(home.path(), "https://example.com/last")?;
    assert_eq!(code, Some(0));
    assert_eq!(
        hub.output.json()?,
        json!({"browse": "https://example.com/last"})
    );
    assert!(hub.stop()?.success());

    let (code, message) = open_link(home.path(), "https://example.com/gone")?;
    assert_eq!(code, Some(1), "no hub, no link taken: {message}");
    Ok(())
}
