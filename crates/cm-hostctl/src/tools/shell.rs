//! `run` and the `job_*` tools.

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use serde_json::{Value, json};

use super::builds;
use super::{Tool, ToolError, ToolResult, object, parse, text, within};
use crate::context::Context;
use crate::paths::resolve_folder;
use crate::shell::{Exit, JobSignal, JobState, RunRequest, StartRequest, run, shorten};

const MAX_OUTPUT_CHARS: usize = 30_000;
const MAX_COMMAND_CHARS: usize = 100_000;
const MAX_STDIN_BYTES: usize = 10 * 1024 * 1024;

pub(super) const TOOLS: &[Tool] = &[
    Tool {
        name: "run",
        description: "Run a shell command on this computer (the user's Mac or Windows PC, not \
            Linux) and wait for it. macOS uses the user's login shell; Windows uses PowerShell. \
            Returns stdout, stderr and the exit code; long output keeps its start and end. \
            Builds, test suites and package installs run at lower priority, and at most two \
            run at once across all Claude Manager accounts, so one may first wait up to 10 \
            minutes for its turn, which `timeout_ms` does not count. Use job_start for long builds, servers, apps and \
            anything that keeps running.",
        schema: run_schema,
    },
    Tool {
        name: "job_start",
        description: "Start a shell command in the background on this computer and return a \
            job id at once. Jobs stop when this session ends unless `detached` is true \
            (detached output goes to a log that later sessions can read). Read output with \
            job_read. A build, test suite or package install, detached or not, runs at lower \
            priority and first waits, up to 10 minutes, for one of the two build slots all \
            accounts share; it holds the slot until it ends. While it waits it has not started: \
            if this session ends by then, it never does.",
        schema: job_start_schema,
    },
    Tool {
        name: "job_read",
        description: "Read a background job's output from where this session last read (or \
            from `offset`), with its state. `wait_ms` waits for new output while it runs.",
        schema: job_read_schema,
    },
    Tool {
        name: "job_write",
        description: "Write text to a background job's standard input, optionally closing it.",
        schema: job_write_schema,
    },
    Tool {
        name: "job_signal",
        description: "Interrupt (Ctrl+C), terminate or kill a background job and what it started.",
        schema: job_signal_schema,
    },
    Tool {
        name: "job_list",
        description: "List this session's background jobs and the detached ones.",
        schema: empty_schema,
    },
];

fn run_schema() -> Value {
    object(
        json!({
            "command": { "type": "string", "description": "The command, as typed in the shell." },
            "cwd": { "type": "string", "description": "Working folder: a path on this computer, a Linux path of a shared folder, or relative to the session's folder." },
            "timeout_ms": { "type": "integer", "minimum": 1, "maximum": 600000, "default": 120000 },
            "env": { "type": "object", "additionalProperties": { "type": "string" }, "description": "Extra environment variables." },
            "stdin": { "type": "string", "description": "Text given on standard input; none by default." },
        }),
        &["command"],
    )
}

fn job_start_schema() -> Value {
    object(
        json!({
            "command": { "type": "string" },
            "cwd": { "type": "string" },
            "env": { "type": "object", "additionalProperties": { "type": "string" } },
            "detached": { "type": "boolean", "default": false, "description": "Keep running after this session ends, for a build too, which keeps its slot until it ends." },
        }),
        &["command"],
    )
}

fn job_read_schema() -> Value {
    object(
        json!({
            "job": { "type": "string", "description": "Job id such as j1 or d1234." },
            "offset": { "type": "integer", "minimum": 0, "description": "Byte offset to read from; default: where this session last read." },
            "max_bytes": { "type": "integer", "minimum": 1, "maximum": 200000, "default": 30000 },
            "wait_ms": { "type": "integer", "minimum": 0, "maximum": 60000, "default": 0 },
        }),
        &["job"],
    )
}

fn job_write_schema() -> Value {
    object(
        json!({
            "job": { "type": "string" },
            "text": { "type": "string" },
            "close_stdin": { "type": "boolean", "default": false },
        }),
        &["job"],
    )
}

fn job_signal_schema() -> Value {
    object(
        json!({
            "job": { "type": "string" },
            "signal": { "type": "string", "enum": ["interrupt", "terminate", "kill"] },
        }),
        &["job", "signal"],
    )
}

pub(super) fn empty_schema() -> Value {
    object(json!({}), &[])
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RunArguments {
    command: String,
    cwd: Option<String>,
    timeout_ms: Option<u64>,
    env: Option<BTreeMap<String, String>>,
    stdin: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JobStartArguments {
    command: String,
    cwd: Option<String>,
    env: Option<BTreeMap<String, String>>,
    #[serde(default)]
    detached: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JobReadArguments {
    job: String,
    offset: Option<u64>,
    max_bytes: Option<usize>,
    wait_ms: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JobWriteArguments {
    job: String,
    text: Option<String>,
    #[serde(default)]
    close_stdin: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JobSignalArguments {
    job: String,
    signal: SignalName,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum SignalName {
    Interrupt,
    Terminate,
    Kill,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoArguments {}

pub(super) async fn call(name: &str, arguments: &Value, context: &Context) -> Option<ToolResult> {
    Some(match name {
        "run" => run_tool(parse(arguments), context).await,
        "job_start" => job_start(parse(arguments), context).await,
        "job_read" => job_read(parse(arguments), context).await,
        "job_write" => job_write(parse(arguments), context).await,
        "job_signal" => job_signal(parse(arguments), context),
        "job_list" => parse::<NoArguments>(arguments).and_then(|_| job_list(context)),
        _ => return None,
    })
}

async fn run_tool(arguments: Result<RunArguments, ToolError>, context: &Context) -> ToolResult {
    let arguments = arguments?;
    let script = command(arguments.command)?;
    let timeout = within(
        "timeout_ms",
        arguments.timeout_ms.unwrap_or(120_000),
        1,
        600_000,
    )?;
    if arguments
        .stdin
        .as_ref()
        .is_some_and(|stdin| stdin.len() > MAX_STDIN_BYTES)
    {
        return Err(ToolError::Invalid("stdin is larger than 10 MiB".into()));
    }
    let cwd =
        resolve_folder(arguments.cwd.as_deref(), context.folder()).map_err(ToolError::Invalid)?;
    let env = environment(arguments.env)?;
    let priority = builds::priority_of(&script);
    let slot = builds::slot_for(priority, &script, &cwd, context).await?;
    let outcome = run(
        RunRequest {
            script,
            cwd,
            env,
            stdin: arguments.stdin,
            timeout: Duration::from_millis(timeout),
            priority,
        },
        &context.processes,
    )
    .await?;
    let waited = builds::run_note(slot.as_ref());
    drop(slot);
    let headline = match outcome.exit {
        Exit::Code(code) => format!("exit code {code}"),
        Exit::Signal(signal) => format!("killed by signal {signal}"),
        Exit::TimedOut => format!(
            "timed out after {} s; it and what it started were stopped",
            timeout / 1000
        ),
    };
    let mut report = format!(
        "{headline} · {:.2} s{waited}",
        outcome.elapsed.as_secs_f64()
    );
    if !outcome.stdout.is_empty() {
        report.push_str("\nstdout:\n");
        report.push_str(&outcome.stdout.render(MAX_OUTPUT_CHARS));
    }
    if !outcome.stderr.is_empty() {
        report.push_str("\nstderr:\n");
        report.push_str(&outcome.stderr.render(MAX_OUTPUT_CHARS));
    }
    if outcome.stdout.is_empty() && outcome.stderr.is_empty() {
        report.push_str("\n(no output)");
    }
    text(report)
}

async fn job_start(
    arguments: Result<JobStartArguments, ToolError>,
    context: &Context,
) -> ToolResult {
    let arguments = arguments?;
    let script = command(arguments.command)?;
    let cwd =
        resolve_folder(arguments.cwd.as_deref(), context.folder()).map_err(ToolError::Invalid)?;
    let env = environment(arguments.env)?;
    let priority = builds::priority_of(&script);
    // A server or watcher would hold a slot for hours; it still runs at lower priority.
    let slot = if builds::keeps_running(&script) {
        None
    } else {
        builds::slot_for(priority, &script, &cwd, context).await?
    };
    let note = builds::job_note(slot.as_ref());
    let job = context
        .jobs
        .start(StartRequest {
            script,
            cwd,
            env,
            is_detached: arguments.detached,
            priority,
            slot,
        })
        .await?;
    text(format!(
        "started job {} (pid {}){}{note}; read its output with job_read",
        job.id,
        job.pid,
        if job.is_detached {
            ", detached: it keeps running after this session"
        } else {
            ""
        }
    ))
}

async fn job_read(arguments: Result<JobReadArguments, ToolError>, context: &Context) -> ToolResult {
    let arguments = arguments?;
    let max_bytes = within(
        "max_bytes",
        arguments.max_bytes.unwrap_or(30_000),
        1,
        200_000,
    )?;
    let wait = within("wait_ms", arguments.wait_ms.unwrap_or(0), 0, 60_000)?;
    let read = context
        .jobs
        .read(
            &arguments.job,
            arguments.offset,
            max_bytes,
            Duration::from_millis(wait),
        )
        .await?;
    let mut report = format!(
        "job {}: {} · next offset {}",
        arguments.job,
        describe(&read.state),
        read.chunk.next
    );
    if read.chunk.skipped > 0 {
        report.push_str(&format!(
            "\n[{} older bytes are no longer kept]",
            read.chunk.skipped
        ));
    }
    if read.chunk.text.is_empty() {
        report.push_str("\n(no new output)");
    } else {
        report.push('\n');
        report.push_str(&read.chunk.text);
    }
    text(report)
}

async fn job_write(
    arguments: Result<JobWriteArguments, ToolError>,
    context: &Context,
) -> ToolResult {
    let arguments = arguments?;
    context
        .jobs
        .write(
            &arguments.job,
            arguments.text.as_deref(),
            arguments.close_stdin,
        )
        .await?;
    text(if arguments.close_stdin {
        "written; input closed"
    } else {
        "written"
    })
}

fn job_signal(arguments: Result<JobSignalArguments, ToolError>, context: &Context) -> ToolResult {
    let arguments = arguments?;
    let signal = match arguments.signal {
        SignalName::Interrupt => JobSignal::Interrupt,
        SignalName::Terminate => JobSignal::Terminate,
        SignalName::Kill => JobSignal::Kill,
    };
    context.jobs.signal(&arguments.job, signal)?;
    text(format!(
        "signal sent to {}; job_read shows when it ends",
        arguments.job
    ))
}

fn job_list(context: &Context) -> ToolResult {
    let jobs = context.jobs.list();
    if jobs.is_empty() {
        return text("no jobs");
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let lines: Vec<String> = jobs
        .iter()
        .map(|job| {
            format!(
                "{} · pid {} · {} · started {} s ago{} · {}",
                job.id,
                job.pid,
                describe(&job.state),
                now.saturating_sub(job.started),
                if job.is_detached { " · detached" } else { "" },
                shorten(&job.command.replace('\n', " "), 120)
            )
        })
        .collect();
    text(lines.join("\n"))
}

fn describe(state: &JobState) -> String {
    match state {
        JobState::Running => "running".to_owned(),
        JobState::Exited(Exit::Code(code)) => format!("exited with code {code}"),
        JobState::Exited(Exit::Signal(signal)) => format!("killed by signal {signal}"),
        JobState::Exited(Exit::TimedOut) => "stopped".to_owned(),
        JobState::Stopped(code) => format!("stopped (exit code {code})"),
        JobState::Ended => "ended".to_owned(),
    }
}

fn command(command: String) -> Result<String, ToolError> {
    if command.trim().is_empty() {
        return Err(ToolError::Invalid("command is empty".into()));
    }
    if command.chars().count() > MAX_COMMAND_CHARS {
        return Err(ToolError::Invalid(
            "command is longer than 100,000 characters".into(),
        ));
    }
    Ok(command)
}

fn environment(env: Option<BTreeMap<String, String>>) -> Result<Vec<(String, String)>, ToolError> {
    let env = env.unwrap_or_default();
    if env.len() > 100 {
        return Err(ToolError::Invalid(
            "at most 100 environment variables".into(),
        ));
    }
    env.into_iter()
        .map(|(name, value)| {
            let is_valid = !name.is_empty()
                && !name.starts_with(|first: char| first.is_ascii_digit())
                && name
                    .chars()
                    .all(|character| character.is_ascii_alphanumeric() || character == '_');
            if !is_valid || value.contains('\0') {
                return Err(ToolError::Invalid(format!(
                    "invalid environment variable `{name}`"
                )));
            }
            Ok((name, value))
        })
        .collect()
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::tools::Content;

    fn only_text(result: ToolResult) -> String {
        match result.unwrap().into_iter().next() {
            Some(Content::Text(text)) => text,
            _ => panic!("expected text"),
        }
    }

    #[test]
    fn checks_environment_names() {
        let good = BTreeMap::from([("NODE_ENV".to_owned(), "test".to_owned())]);
        assert_eq!(environment(Some(good)).unwrap().len(), 1);
        for bad in ["1A", "A-B", ""] {
            let env = BTreeMap::from([(bad.to_owned(), String::new())]);
            assert!(environment(Some(env)).is_err(), "{bad}");
        }
    }

    #[tokio::test]
    async fn runs_commands_and_reports_their_output() {
        let (desktop, _run) = crate::platform::run_desktop();
        let context = Context::new(desktop, std::env::temp_dir(), None, None);
        let report = only_text(
            call(
                "run",
                &json!({ "command": "echo hi; echo oops >&2; exit 2" }),
                &context,
            )
            .await
            .unwrap(),
        );
        assert!(report.starts_with("exit code 2"), "{report}");
        assert!(report.contains("stdout:\nhi\n"), "{report}");
        assert!(report.contains("stderr:\noops\n"), "{report}");
        assert!(
            call("run", &json!({ "command": " " }), &context)
                .await
                .unwrap()
                .is_err()
        );
        assert!(
            call("run", &json!({ "cmd": "x" }), &context)
                .await
                .unwrap()
                .is_err()
        );
        context.finish().await;
    }
}
