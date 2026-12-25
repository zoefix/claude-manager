//! Installing Claude Code with its official installer, watched for progress.
//!
//! What Linux downloads is measured at the gateway. An attempt that brings in too
//! little for too long (see `progress`) is ended — sshd kills the installer's whole
//! process group — and retried after a pause that doubles each time; all attempts
//! together get [`INSTALL_DEADLINE`]. Attempt, bytes and rate are published for the UI.

use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Duration;

use cm_guest::{GuestError, Session, SessionEvent, SessionInput, SessionRequest, Signal};
use tokio::sync::{broadcast, mpsc, watch};
use tokio::time::{Instant, MissedTickBehavior};

use cm_guest::ExitStatus;
use cm_model::ClaudeVersion;

use crate::claude_code;
use crate::error::{InstanceError, Result, chain, excerpt};
use crate::install_watch::DownloadWatch;
use crate::machine::Machine;
use crate::progress::{LinkMeter, STALL_MIN_BYTES, STALL_WINDOW, Samples};
use crate::runtime::{Inner, VM_LINK};
use crate::state::{InstanceEvent, LogSource};

/// Generous: the installer fetches ~180 MB, at times twice; 2 hours fit ~350 MB at
/// a steady ~49 KB/s.
pub(crate) const INSTALL_DEADLINE: Duration = Duration::from_secs(2 * 60 * 60);
const MAX_ATTEMPTS: u32 = 6;
const FIRST_PAUSE: Duration = Duration::from_secs(10);
const MAX_PAUSE: Duration = Duration::from_secs(5 * 60);
const SAMPLE_INTERVAL: Duration = Duration::from_secs(1);
/// How long a killed installer gets to report its end before the channel is dropped.
const KILL_GRACE: Duration = Duration::from_secs(10);
const MAX_LINE_CHARS: usize = 2000;
/// A line longer than this without a newline is logged in pieces.
const MAX_PARTIAL_BYTES: usize = 64 * 1024;
/// The official installer reports its own failures on stdout, curl on stderr.
const TAIL_LINES: usize = 3;
const ACTION: &str = "installing Claude Code";

/// How a setup download is going, while it runs: Claude Code's installer, or apt when the
/// packages that ship with the app could not be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InstallProgress {
    /// 1 for the first try, one more after each stalled or failed attempt.
    pub attempt: u32,
    /// What Linux has received during this attempt.
    pub bytes: u64,
    /// Average over the last few seconds.
    pub bytes_per_second: u64,
    /// Set while waiting to start the next attempt.
    pub retry_in: Option<Duration>,
    /// The download itself, when its full size is known.
    pub file: Option<FileProgress>,
}

/// Bytes of a download so far (at most `total`) and in all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileProgress {
    pub done: u64,
    pub total: u64,
}

enum Ended {
    Installed,
    /// The release the account is held to does not exist.
    Unreleased,
    /// Received this much over the stall window.
    Stalled(u64),
    /// The installer ended unsuccessfully; why, with its last lines.
    Exited(String),
    /// It could not be started or followed.
    Failed(InstanceError),
    OutOfTime,
    /// The account has no Claude any more.
    TakenAway,
}

/// Installs Claude Code (the release `pinned`, or the latest when it is `None`), retrying
/// stalled or failed attempts; a release that does not exist is not retried. `NoClaude`, with
/// nothing left running, as soon as the account loses Claude.
pub(crate) async fn install(
    inner: &Arc<Inner>,
    machine: &Machine,
    pinned: Option<ClaudeVersion>,
) -> Result<()> {
    let report = Report::new(&inner.install_progress);
    let deadline = Instant::now() + INSTALL_DEADLINE;
    let script = claude_code::install_script(pinned);
    let mut attempt = 1;
    loop {
        let this = Attempt {
            script: &script,
            pinned,
            number: attempt,
        };
        let why = match run_attempt(inner, machine, &this, deadline, &report).await {
            Ended::Installed => return Ok(()),
            Ended::Unreleased => match pinned {
                Some(version) => return Err(InstanceError::ClaudeVersionUnreleased(version)),
                None => "the installer ended as if a release were missing".to_owned(),
            },
            Ended::Stalled(received) => format!(
                "the download stalled: {:.1} KiB/s on average over the last {} minutes, below {} KiB/s",
                received as f64 / 1024.0 / STALL_WINDOW.as_secs_f64(),
                STALL_WINDOW.as_secs() / 60,
                STALL_MIN_BYTES / 1024 / STALL_WINDOW.as_secs(),
            ),
            Ended::Exited(why) => why,
            Ended::Failed(error) => chain(&error),
            Ended::OutOfTime => {
                return Err(gave_up(format!(
                    "no success within {} hours",
                    INSTALL_DEADLINE.as_secs() / 3600
                )));
            }
            Ended::TakenAway => return Err(InstanceError::NoClaude),
        };
        let pause = pause_after(attempt);
        if attempt >= MAX_ATTEMPTS || Instant::now() + pause >= deadline {
            return Err(gave_up(format!(
                "{why} (attempt {attempt} of {MAX_ATTEMPTS})"
            )));
        }
        inner.warn(format!(
            "{ACTION}: {why}; trying again in {} s",
            pause.as_secs()
        ));
        report.retrying(attempt, pause);
        tokio::select! {
            () = tokio::time::sleep(pause) => {}
            () = claude_code::taken_away(inner.has_claude.subscribe()) => {
                return Err(InstanceError::NoClaude);
            }
        }
        attempt += 1;
    }
}

fn gave_up(detail: String) -> InstanceError {
    InstanceError::GuestCommand {
        action: ACTION,
        detail,
    }
}

/// 10 s, then twice as long each time, at most 5 minutes.
pub(crate) fn pause_after(attempt: u32) -> Duration {
    FIRST_PAUSE
        .saturating_mul(1 << attempt.saturating_sub(1).min(8))
        .min(MAX_PAUSE)
}

/// One try of the installer.
struct Attempt<'a> {
    script: &'a str,
    pinned: Option<ClaudeVersion>,
    number: u32,
}

async fn run_attempt(
    inner: &Arc<Inner>,
    machine: &Machine,
    attempt: &Attempt<'_>,
    deadline: Instant,
    report: &Report<'_>,
) -> Ended {
    let started = match start_installer(machine, attempt.script).await {
        Ok(session) => session,
        Err(error) => return Ended::Failed(error),
    };
    let mut watch = DownloadWatch::start(machine, attempt.pinned).await;
    // Dropping the watcher closes its channel, which ends it in Linux.
    follow_attempt(inner, started, &mut watch, attempt.number, deadline, report).await
}

async fn follow_attempt(
    inner: &Arc<Inner>,
    started: Session,
    watch: &mut DownloadWatch,
    attempt: u32,
    deadline: Instant,
    report: &Report<'_>,
) -> Ended {
    let Session { input, mut events } = started;
    let now = Instant::now();
    let mut meter = LinkMeter::start(VM_LINK, &inner.net.flows());
    let mut samples = Samples::new(now);
    let mut output = InstallerOutput::new(inner.events.clone());
    let mut ticks = tokio::time::interval_at(now + SAMPLE_INTERVAL, SAMPLE_INTERVAL);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let taken_away = claude_code::taken_away(inner.has_claude.subscribe());
    tokio::pin!(taken_away);
    report.running(attempt, 0, 0, None);
    loop {
        tokio::select! {
            event = events.recv() => match event {
                Some(SessionEvent::Stdout(bytes)) => output.push(false, &bytes),
                Some(SessionEvent::Stderr(bytes)) => output.push(true, &bytes),
                Some(SessionEvent::OpenUrl(_) | SessionEvent::Clipboard(_) | SessionEvent::Eof) => {}
                Some(SessionEvent::Exit(status)) => {
                    output.finish();
                    if status.is_success() {
                        return Ended::Installed;
                    }
                    if status == ExitStatus::Code(claude_code::UNRELEASED_EXIT) {
                        return Ended::Unreleased;
                    }
                    return Ended::Exited(format!(
                        "the installer ended with {status:?}: {}",
                        output.tail()
                    ));
                }
                None => return Ended::Failed(GuestError::Closed.into()),
            },
            _ = ticks.tick() => {
                let now = Instant::now();
                samples.record(now, meter.update(&inner.net.flows()));
                report.running(attempt, samples.bytes(), samples.rate(now), watch.current());
                if samples.is_stalled(now) {
                    tracing::warn!(instance = %inner.spec.id, attempt, bytes = samples.bytes(), "the Claude Code download stalled");
                    stop(&input, &mut events).await;
                    return Ended::Stalled(samples.recent(now));
                }
            }
            () = tokio::time::sleep_until(deadline) => {
                stop(&input, &mut events).await;
                return Ended::OutOfTime;
            }
            () = &mut taken_away => {
                stop(&input, &mut events).await;
                return Ended::TakenAway;
            }
        }
    }
}

async fn start_installer(machine: &Machine, script: &str) -> Result<Session> {
    let client = machine.connected_client().await?;
    let session = client
        .session(SessionRequest {
            cwd: machine.user.home.clone().into(),
            argv: vec!["sh".into(), "-c".into(), script.into()],
            pty: None,
            env: Vec::new(),
        })
        .await?;
    // Nothing more comes from us; nothing in the installer should wait for input.
    session.input.eof().await?;
    Ok(session)
}

/// sshd delivers the signal to the installer's whole process group (curl, the
/// installer and `claude install` alike). Dropping the events afterwards closes
/// the channel, whether or not the end was reported in time.
async fn stop(input: &SessionInput, events: &mut mpsc::Receiver<SessionEvent>) {
    if let Err(error) = input.signal(Signal::KILL).await {
        tracing::debug!(%error, "cannot signal the installer");
    }
    let ended = tokio::time::timeout(KILL_GRACE, async {
        while let Some(event) = events.recv().await {
            if matches!(event, SessionEvent::Exit(_)) {
                return;
            }
        }
    })
    .await;
    if ended.is_err() {
        tracing::warn!("the installer did not end after KILL; closing its channel");
    }
}

/// Publishes progress; clears it when the download ends either way.
pub(crate) struct Report<'a> {
    progress: &'a watch::Sender<Option<InstallProgress>>,
}

impl<'a> Report<'a> {
    pub(crate) fn new(progress: &'a watch::Sender<Option<InstallProgress>>) -> Self {
        Self { progress }
    }

    pub(crate) fn running(
        &self,
        attempt: u32,
        bytes: u64,
        bytes_per_second: u64,
        file: Option<FileProgress>,
    ) {
        self.set(InstallProgress {
            attempt,
            bytes,
            bytes_per_second,
            retry_in: None,
            file,
        });
    }

    /// Keeps how far the attempt got, so the bar does not jump while waiting.
    pub(crate) fn retrying(&self, attempt: u32, pause: Duration) {
        let last = *self.progress.borrow();
        self.set(InstallProgress {
            attempt,
            bytes: last.map_or(0, |progress| progress.bytes),
            bytes_per_second: 0,
            retry_in: Some(pause),
            file: last.and_then(|progress| progress.file),
        });
    }

    fn set(&self, next: InstallProgress) {
        self.progress.send_if_modified(|current| {
            let is_changed = *current != Some(next);
            *current = Some(next);
            is_changed
        });
    }
}

impl Drop for Report<'_> {
    fn drop(&mut self) {
        self.progress.send_replace(None);
    }
}

/// The installer's output as log lines, and the end of its stderr for errors.
struct InstallerOutput {
    events: broadcast::Sender<InstanceEvent>,
    /// Unfinished lines: stdout, stderr.
    partial: [Vec<u8>; 2],
    /// The last few non-empty lines of either stream.
    tail: VecDeque<String>,
}

impl InstallerOutput {
    fn new(events: broadcast::Sender<InstanceEvent>) -> Self {
        Self {
            events,
            partial: [Vec::new(), Vec::new()],
            tail: VecDeque::with_capacity(TAIL_LINES),
        }
    }

    fn push(&mut self, is_stderr: bool, data: &[u8]) {
        let index = usize::from(is_stderr);
        self.partial[index].extend_from_slice(data);
        while let Some(end) = memchr_newline(&self.partial[index]) {
            let line: Vec<u8> = self.partial[index].drain(..=end).collect();
            self.line(is_stderr, &line[..end]);
        }
        if self.partial[index].len() > MAX_PARTIAL_BYTES {
            let line = std::mem::take(&mut self.partial[index]);
            self.line(is_stderr, &line);
        }
    }

    fn finish(&mut self) {
        for is_stderr in [false, true] {
            let line = std::mem::take(&mut self.partial[usize::from(is_stderr)]);
            if !line.is_empty() {
                self.line(is_stderr, &line);
            }
        }
    }

    fn line(&mut self, is_stderr: bool, bytes: &[u8]) {
        let text = String::from_utf8_lossy(bytes);
        let mut line: String = text
            .trim_end_matches('\r')
            .chars()
            .take(MAX_LINE_CHARS)
            .collect();
        if !line.trim().is_empty() {
            if self.tail.len() == TAIL_LINES {
                self.tail.pop_front();
            }
            self.tail.push_back(line.clone());
        }
        if is_stderr {
            line.insert_str(0, "! ");
        }
        // Nobody listening is fine.
        let _ = self.events.send(InstanceEvent::Log {
            source: LogSource::Provisioning,
            line,
        });
    }

    fn tail(&self) -> String {
        let lines: Vec<&str> = self.tail.iter().map(String::as_str).collect();
        excerpt(&lines.join(" / "))
    }
}

fn memchr_newline(bytes: &[u8]) -> Option<usize> {
    bytes.iter().position(|byte| *byte == b'\n')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pauses_double_up_to_five_minutes() {
        let pauses: Vec<u64> = (1..=8)
            .map(|attempt| pause_after(attempt).as_secs())
            .collect();
        assert_eq!(pauses, [10, 20, 40, 80, 160, 300, 300, 300]);
    }

    #[test]
    fn the_installer_is_the_official_command_with_pipefail() {
        let script = claude_code::install_script(None);
        assert!(script.contains("-fsSL https://claude.ai/install.sh | bash"));
        assert!(script.contains("curl --proto =https --proto-redir =https "));
        assert!(script.contains("-o pipefail"));
        assert!(!script.contains("sudo"));
        // A pinned release is the account's own installer (`claude_code` tests it).
        assert!(!claude_code::install_script(Some(ClaudeVersion::MINIMUM)).contains("sudo"));
    }

    #[test]
    fn output_becomes_bounded_log_lines() {
        let (events, mut received) = broadcast::channel(16);
        let mut output = InstallerOutput::new(events);
        output.push(false, b"Setting up Cla");
        output.push(false, b"ude Code...\r\nInstalling");
        output.push(true, b"curl: (28) Operation timed out\nx");
        assert_eq!(
            output.tail(),
            "Setting up Claude Code... / curl: (28) Operation timed out"
        );
        output.push(true, &vec![b'y'; MAX_PARTIAL_BYTES + 1]);
        output.finish();
        let mut lines = Vec::new();
        while let Ok(InstanceEvent::Log { line, .. }) = received.try_recv() {
            lines.push(line);
        }
        assert_eq!(lines[0], "Setting up Claude Code...");
        assert_eq!(lines[1], "! curl: (28) Operation timed out");
        assert_eq!(lines[2].chars().count(), MAX_LINE_CHARS + 2);
        assert_eq!(lines[3], "Installing");
        assert_eq!(lines.len(), 4);
        let tail = output.tail();
        assert!(
            tail.starts_with('…') && tail.ends_with("yyy / Installing"),
            "{tail}"
        );
        assert!(tail.chars().count() <= cm_guest::MAX_EXCERPT_CHARS + 1);
    }

    #[test]
    fn progress_is_cleared_when_the_installation_ends() {
        let (progress, observed) = watch::channel(None);
        {
            let report = Report::new(&progress);
            let file = Some(FileProgress {
                done: 40_000_000,
                total: 102_117_787,
            });
            report.running(2, 42_000_000, 1_200_000, file);
            assert_eq!(
                *observed.borrow(),
                Some(InstallProgress {
                    attempt: 2,
                    bytes: 42_000_000,
                    bytes_per_second: 1_200_000,
                    retry_in: None,
                    file,
                })
            );
            report.retrying(2, Duration::from_secs(20));
            assert_eq!(
                observed
                    .borrow()
                    .map(|progress| (progress.bytes, progress.retry_in)),
                Some((42_000_000, Some(Duration::from_secs(20))))
            );
        }
        assert_eq!(*observed.borrow(), None);
    }
}
