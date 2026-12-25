//! Builds started with `detached: true`: they wait their turn like any other, and hold their
//! slot until they end, whatever becomes of the session that started them.

#![allow(clippy::unwrap_used)]

use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use nix::sys::signal::{Signal, kill, killpg};
use nix::unistd::Pid;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::build_slots::{BuildRequest, BuildSlots, SLOTS, Slot, SlotError};
use crate::context::Context;
use crate::server;

/// How long a busy computer may take over what is sure to come.
const LIMIT: Duration = Duration::from_secs(60);
/// The project of a session served in a process of its own.
const PROJECT_VARIABLE: &str = "HOSTCTL_TEST_PROJECT";
/// `./vitest <name>` counts as a build. It goes on until `<name>.go` says which code to end
/// with, for two minutes at most.
const VITEST: &str = r#"#!/bin/sh
echo $$ > "$1.pid"
left=2400
until [ -s "$1.go" ]; do
  sleep 0.05
  left=$((left - 1))
  [ "$left" -gt 0 ] || exit 99
done
exit "$(cat "$1.go")"
"#;

struct Project(tempfile::TempDir);

impl Project {
    fn new() -> Self {
        let project = Self(tempfile::tempdir().unwrap());
        let script = project.file("vitest");
        std::fs::write(&script, VITEST).unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        project
    }

    fn file(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn slots(&self, account: &str) -> BuildSlots {
        BuildSlots::new(self.file("slots"), account.to_owned())
    }

    /// A session of account A.
    fn session(&self) -> Context {
        session(self.0.path())
    }

    /// One that gives up at once when no slot is free.
    fn impatient(&self, account: &str) -> Context {
        let slots = self.slots(account).waiting(Duration::from_millis(300));
        self.session().with_build_slots(Some(slots))
    }

    /// Another account's build, once there is a slot for it.
    async fn other_build(&self, account: &str) -> Slot {
        let slots = self.slots(account).waiting(LIMIT);
        slots.take(&BuildRequest::default()).await.unwrap()
    }

    async fn is_full(&self) -> bool {
        let slots = self.slots("Z").waiting(Duration::ZERO);
        let deadline = Instant::now() + LIMIT;
        loop {
            match slots.take(&BuildRequest::default()).await {
                Ok(_) => return false,
                Err(SlotError::Busy { holders, .. }) if holders.len() == SLOTS => return true,
                // Somebody else was just looking at the line.
                Err(SlotError::Busy { .. }) => assert!(Instant::now() < deadline),
                Err(error) => panic!("{error}"),
            }
        }
    }

    /// Until a build is in line.
    async fn until_one_waits(&self) {
        let slots = self.slots("Z");
        let deadline = Instant::now() + LIMIT;
        while slots.state().await.unwrap().waiting.is_empty() {
            assert!(Instant::now() < deadline, "no build is in line");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Lets the build `name` end with `code`.
    fn end(&self, name: &str, code: u8) {
        std::fs::write(self.file(&format!("{name}.go")), code.to_string()).unwrap();
    }

    fn has_started(&self, name: &str) -> bool {
        self.file(&format!("{name}.pid")).exists()
    }

    /// The process that said its number in `<name>.pid`, such as a build's own.
    async fn process(&self, name: &str) -> Pid {
        let path = self.file(&format!("{name}.pid"));
        let deadline = Instant::now() + LIMIT;
        loop {
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            if text.ends_with('\n') {
                return Pid::from_raw(text.trim().parse().unwrap());
            }
            assert!(Instant::now() < deadline, "{name} did not start");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

fn session(project: &Path) -> Context {
    let (desktop, _run) = crate::platform::run_desktop();
    let account = "A".to_owned();
    let slots = BuildSlots::new(project.join("slots"), account.clone());
    let state = project.join("state");
    Context::new(desktop, project.to_owned(), Some(account), Some(state))
        .with_build_slots(Some(slots))
}

async fn call(name: &str, arguments: Value, session: &Context) -> (bool, String) {
    let result = super::call(name, arguments, session).await;
    let text = result["content"][0]["text"].as_str().unwrap().to_owned();
    (result["isError"].as_bool().unwrap(), text)
}

async fn start_detached(command: &str, session: &Context) -> (bool, String) {
    let arguments = json!({ "command": command, "detached": true });
    call("job_start", arguments, session).await
}

/// The process around a build, from what `job_start` said.
fn outer_process(started: &str) -> Pid {
    let (_, rest) = started.split_once("(pid ").expect(started);
    Pid::from_raw(rest.split_once(')').unwrap().0.parse().unwrap())
}

fn is_alive(process: Pid) -> bool {
    kill(process, None).is_ok()
}

/// The system takes a moment to clear away what was killed.
async fn until_gone(process: Pid) {
    let deadline = Instant::now() + LIMIT;
    while is_alive(process) {
        assert!(Instant::now() < deadline, "{process} still runs");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn a_detached_build_holds_a_slot_and_a_third_build_waits_for_it() {
    let project = Project::new();
    let _other = project.other_build("B").await;
    let session = project.session();
    let (is_error, started) = start_detached("./vitest one", &session).await;
    assert!(!is_error, "{started}");
    for part in [
        "detached: it keeps running after this session",
        "holds one of the 2 build slots on this computer until it ends",
    ] {
        assert!(started.contains(part), "{started}");
    }
    project.process("one").await;

    let third = json!({ "command": "./vitest third" });
    let (is_error, refused) = call("run", third, &project.impatient("C")).await;
    assert!(is_error, "{refused}");
    for part in ["account A, for", "account B, for", "was not started"] {
        assert!(refused.contains(part), "{refused}");
    }
    assert!(!project.has_started("third"));

    project.end("one", 0);
    project.other_build("C").await;
}

#[tokio::test]
async fn a_detached_build_waits_its_turn_before_it_starts() {
    let project = Project::new();
    let first = project.other_build("B").await;
    let _second = project.other_build("C").await;
    let (is_error, refused) = start_detached("./vitest never", &project.impatient("A")).await;
    assert!(is_error, "{refused}");
    assert!(refused.contains("was not started"), "{refused}");

    let session = project.session();
    let starting = tokio::spawn(async move { start_detached("./vitest one", &session).await });
    project.until_one_waits().await;
    assert!(!project.has_started("one"));
    drop(first);
    let (is_error, started) = starting.await.unwrap();
    assert!(!is_error, "{started}");
    assert!(started.contains("(it waited "), "{started}");
    let build = project.process("one").await;
    assert!(project.is_full().await);
    assert!(!project.has_started("never"));
    project.end("one", 0);
    until_gone(build).await;
}

#[tokio::test]
async fn a_detached_build_gives_its_slot_back_however_it_ends() {
    for how in [
        "done",
        "failed",
        "terminate",
        "kill",
        "outer process killed",
    ] {
        let project = Project::new();
        let _other = project.other_build("B").await;
        let (_, started) = start_detached("./vitest one", &project.session()).await;
        let outer = outer_process(&started);
        let build = project.process("one").await;
        assert!(project.is_full().await, "{how}");
        match how {
            "done" => project.end("one", 0),
            "failed" => project.end("one", 7),
            "outer process killed" => kill(outer, Signal::SIGKILL).unwrap(),
            signal => {
                let arguments = json!({ "job": format!("d{outer}"), "signal": signal });
                let (is_error, said) = call("job_signal", arguments, &project.session()).await;
                assert!(!is_error, "{said}");
            }
        }
        project.other_build("C").await;
        if how == "outer process killed" {
            assert!(is_alive(build));
            killpg(outer, Signal::SIGKILL).unwrap();
        }
        until_gone(build).await;
    }
}

#[tokio::test]
async fn what_a_detached_build_leaves_running_holds_no_slot() {
    let project = Project::new();
    let _other = project.other_build("B").await;
    let command = "./vitest one; sleep 300 & echo $! > left.pid";
    let (is_error, started) = start_detached(command, &project.session()).await;
    assert!(!is_error, "{started}");
    project.process("one").await;
    assert!(project.is_full().await);
    project.end("one", 0);
    let left = project.process("left").await;
    project.other_build("C").await;
    assert!(is_alive(left));
    kill(left, Signal::SIGKILL).unwrap();
}

#[tokio::test]
async fn a_detached_build_that_cannot_be_listed_does_not_run_on() {
    let project = Project::new();
    let _other = project.other_build("B").await;
    // Nothing can be written in the place of the list.
    std::fs::create_dir_all(project.file("state/detached.json")).unwrap();
    let (is_error, said) = start_detached("./vitest one", &project.session()).await;
    assert!(is_error, "{said}");
    assert!(said.contains("was stopped again"), "{said}");
    project.other_build("C").await;
    let mut logs = std::fs::read_dir(project.file("state/logs")).unwrap();
    assert!(logs.next().is_none(), "nobody would ever read them");
}

#[tokio::test]
async fn a_detached_command_that_is_no_build_never_waits() {
    let project = Project::new();
    let _first = project.other_build("B").await;
    let _second = project.other_build("C").await;
    let (is_error, started) = start_detached("echo hello", &project.impatient("A")).await;
    assert!(!is_error, "{started}");
    assert!(!started.contains("build slot"), "{started}");
}

#[tokio::test]
async fn a_detached_build_still_in_line_when_its_session_ends_never_starts() {
    let project = Project::new();
    let held = (
        project.other_build("B").await,
        project.other_build("C").await,
    );
    let (mut input, requests) = tokio::io::duplex(1 << 16);
    let (answers, mut output) = tokio::io::duplex(1 << 16);
    let serving = tokio::spawn(server::serve(
        tokio::io::BufReader::new(requests),
        answers,
        Arc::new(project.session()),
        None,
        std::future::pending(),
    ));
    let request = request("./vitest one");
    input.write_all(request.as_bytes()).await.unwrap();
    project.until_one_waits().await;

    drop(input);
    // Sooner than the time calls in flight may still take to answer.
    let ended = tokio::time::timeout(Duration::from_secs(15), serving).await;
    ended.expect("the build is still in line").unwrap().unwrap();
    let mut said = String::new();
    output.read_to_string(&mut said).await.unwrap();
    for part in ["This session ended while", "was not started"] {
        assert!(said.contains(part), "{said}");
    }
    drop(held);
    let _free = (
        project.other_build("B").await,
        project.other_build("C").await,
    );
    assert!(!project.has_started("one"));
}

#[tokio::test]
async fn a_detached_build_goes_on_with_its_slot_once_its_session_is_over() {
    for is_killed in [false, true] {
        let project = Project::new();
        let mut served = Served::start(&project);
        let started = served.ask(&request("./vitest one"));
        let build = project.process("one").await;
        if is_killed {
            served.kill();
        } else {
            served.end();
        }

        let later = project.session();
        let (_, queue) = call("build_queue", json!({}), &later).await;
        let folder = project.0.path().file_name().unwrap().to_str().unwrap();
        for part in [
            "1 of 2 build slots in use",
            "running: another Claude session of this account · for ",
            &format!("{folder} · `./vitest one`"),
        ] {
            assert!(queue.contains(part), "killed: {is_killed}: {queue}");
        }
        assert!(is_alive(build));
        let _other = project.other_build("B").await;
        assert!(project.is_full().await, "killed: {is_killed}");

        project.end("one", 0);
        project.other_build("C").await;
        let job = format!("d{}", outer_process(&started));
        let arguments = json!({ "job": job, "wait_ms": 60_000 });
        let (_, read) = call("job_read", arguments, &later).await;
        assert!(read.contains("exited with code 0"), "{read}");
    }
}

fn request(command: &str) -> String {
    let arguments = json!({ "command": command, "detached": true });
    let params = json!({ "name": "job_start", "arguments": arguments });
    let request = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": params });
    format!("{request}\n")
}

/// The control program of a session, in a process of its own.
struct Served {
    program: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Served {
    fn start(project: &Project) -> Self {
        let mut command = Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "tools::detached_builds_tests::serve_a_session",
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .env(PROJECT_VARIABLE, project.0.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let mut program = cm_platform::spawn_std_child(&mut command).unwrap();
        Self {
            input: program.stdin.take().unwrap(),
            output: BufReader::new(program.stdout.take().unwrap()),
            program,
        }
    }

    fn ask(&mut self, request: &str) -> String {
        self.input.write_all(request.as_bytes()).unwrap();
        loop {
            let mut line = String::new();
            let count = self.output.read_line(&mut line).unwrap();
            assert!(count > 0, "the session did not answer");
            // What the test program says of itself has no line of its own to end with.
            let Some(at) = line.find(r#"{"id""#).or_else(|| line.find(r#"{"jsonrpc""#)) else {
                continue;
            };
            let answer: Value = serde_json::from_str(&line[at..]).unwrap();
            assert_eq!(answer["result"]["isError"], false, "{answer}");
            let text = &answer["result"]["content"][0]["text"];
            return text.as_str().unwrap().to_owned();
        }
    }

    /// As when Claude Code leaves.
    fn end(mut self) {
        drop(self.input);
        assert!(self.program.wait().unwrap().success());
    }

    /// As when it has to go at once.
    fn kill(mut self) {
        self.program.kill().unwrap();
        self.program.wait().unwrap();
    }
}

/// Run by the test above in a child process: serves one session on its standard streams.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "a helper that a test runs in a child process"]
async fn serve_a_session() {
    let Some(project) = std::env::var_os(PROJECT_VARIABLE) else {
        return;
    };
    server::serve(
        tokio::io::BufReader::new(tokio::io::stdin()),
        tokio::io::stdout(),
        Arc::new(session(Path::new(&project))),
        None,
        std::future::pending(),
    )
    .await
    .unwrap();
}
