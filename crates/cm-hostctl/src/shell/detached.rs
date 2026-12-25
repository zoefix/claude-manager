//! Commands started to outlive the connection. Their output goes to a file in the account's
//! state folder, listed there so later connections can still read and stop them, and their
//! exit code to a file beside it; another there tells when it was last told to stop.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

#[cfg(unix)]
use super::command::spawn_shell;
use super::command::{Priority, is_alive, kill_tree};
#[cfg(any(windows, test))]
use super::log::OutputLog;
use super::log::{Chunk, decode_whole};
use super::recording::start_of;
use super::wrapper::detached_command;
#[cfg(windows)]
use super::wrapper::hold_slot;
use crate::build_slots::Slot;

/// Entries kept in the list, newest last; older ones are forgotten with their logs once they
/// have ended.
const MAX_ENTRIES: usize = 50;
/// Keeps the logs of commands started within one second apart.
static LOGS: AtomicU32 = AtomicU32::new(0);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Detached {
    pub(crate) pid: u32,
    pub(crate) command: String,
    pub(crate) log: PathBuf,
    /// Seconds since the Unix epoch.
    pub(crate) started: u64,
    /// When the process started, to tell it from a later one with its pid.
    #[serde(default)]
    pub(crate) start_us: Option<u64>,
}

impl Detached {
    pub(crate) fn exit_file(&self) -> PathBuf {
        self.log.with_extension("exit")
    }

    fn stop_file(&self) -> PathBuf {
        self.log.with_extension("stop")
    }

    /// Those of a build that was refused its slot on Windows too.
    fn remove_files(&self) {
        for extension in ["log", "exit", "stop", "slot", "slot.taken"] {
            let _ = fs::remove_file(self.log.with_extension(extension));
        }
    }

    /// Any connection may ask later how it ended, so this is kept on disk.
    pub(crate) fn note_told_to_stop(&self) {
        if let Err(error) = fs::write(self.stop_file(), "stop\n") {
            tracing::warn!(%error, "could not note that a detached job was told to stop");
        }
    }

    /// How long after it was last told to stop it ended; `None` if it never was.
    pub(crate) fn ended_after_told_to_stop(&self) -> Option<Duration> {
        let written = |file: PathBuf| fs::metadata(file)?.modified();
        let told = written(self.stop_file()).ok()?;
        let ended = written(self.exit_file()).ok()?;
        Some(ended.duration_since(told).unwrap_or_default())
    }

    /// Whether it still runs, and not just a later process with its pid.
    pub(crate) fn is_running(&self) -> bool {
        match self.start_us {
            Some(start) => start_of(self.pid) == Some(start),
            None => is_alive(self.pid),
        }
    }

    /// The exit code, once it ended by itself or its command was stopped.
    pub(crate) fn exit_code(&self) -> Option<i32> {
        let mut text = String::new();
        File::open(self.exit_file())
            .ok()?
            .take(32)
            .read_to_string(&mut text)
            .ok()?;
        text.trim().parse().ok()
    }
}

#[derive(Debug, Clone)]
pub(crate) struct DetachedStore {
    folder: PathBuf,
}

impl DetachedStore {
    pub(crate) fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    pub(crate) fn list(&self) -> Vec<Detached> {
        self.read_list().unwrap_or_default()
    }

    fn read_list(&self) -> io::Result<Vec<Detached>> {
        match fs::read(self.list_path()) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes).unwrap_or_default()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }

    /// The newest with this pid: the system gives it to another process some time later.
    pub(crate) fn find(&self, pid: u32) -> Option<Detached> {
        self.list().into_iter().rfind(|entry| entry.pid == pid)
    }

    /// Starts `script` in its own process group (Unix) or outside our job (Windows), with
    /// output appended to a new log, and lists it.
    pub(crate) fn start(
        &self,
        script: &str,
        cwd: &Path,
        env: &[(String, String)],
        priority: Priority,
        slot: Option<Slot>,
    ) -> io::Result<Starting> {
        let logs = self.folder.join("logs");
        cm_platform::create_private_dir(&logs).map_err(io::Error::other)?;
        let started = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        let number = LOGS.fetch_add(1, Ordering::Relaxed);
        let log = logs.join(format!("{started}-{}-{number}.log", std::process::id()));
        let command = detached_command(script, env, priority, &log.with_extension("exit"));
        let pid = spawn(command, cwd, priority, &log, slot.as_ref())?;
        let starting = Starting {
            entry: Detached {
                pid,
                command: script.to_owned(),
                log,
                started,
                start_us: start_of(pid),
            },
            slot,
            store: self.clone(),
            is_on_its_own: false,
        };
        self.add(starting.entry.clone()).map_err(|error| {
            io::Error::other(format!(
                "the command was stopped again: it could not be put on the list of detached \
                 jobs ({error})"
            ))
        })?;
        Ok(starting)
    }

    fn add(&self, entry: Detached) -> io::Result<()> {
        self.change(|entries| {
            entries.push(entry);
            let mut excess = entries.len().saturating_sub(MAX_ENTRIES);
            entries.retain(|old| {
                if excess == 0 || old.is_running() {
                    return true;
                }
                excess -= 1;
                old.remove_files();
                false
            });
        })
    }

    /// Takes back a command that was stopped before it was on its own.
    fn forget(&self, entry: &Detached) {
        // At worst it stays listed, as one that ended.
        let _ = self.change(|entries| entries.retain(|kept| kept != entry));
        entry.remove_files();
    }

    /// One change at a time: every session of the account shares the list.
    fn change(&self, change: impl FnOnce(&mut Vec<Detached>)) -> io::Result<()> {
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.folder.join("detached.lock"))?;
        lock.lock()?;
        let mut entries = self.read_list()?;
        change(&mut entries);
        let bytes = serde_json::to_vec_pretty(&entries).map_err(io::Error::other)?;
        let temporary = self.folder.join("detached.json.tmp");
        fs::write(&temporary, bytes)?;
        fs::rename(&temporary, self.list_path())
    }

    fn list_path(&self) -> PathBuf {
        self.folder.join("detached.json")
    }
}

/// A detached command that runs but is not on its own yet; on Windows a build only waits for
/// its slot until then. Dropped before that, it is stopped and taken off the list: one that no
/// list has could be neither found nor stopped later.
pub(crate) struct Starting {
    pub(crate) entry: Detached,
    slot: Option<Slot>,
    store: DetachedStore,
    is_on_its_own: bool,
}

impl Starting {
    /// Leaves it alone, with its build slot, which it gives back when it ends.
    pub(crate) fn leave(mut self) -> io::Result<Detached> {
        if let Some(slot) = self.slot.take() {
            #[cfg(unix)]
            slot.leave();
            #[cfg(windows)]
            slot.hand_over(&asking_file(&self.entry.log), || self.entry.is_running())
                .map_err(|error| with_end_of(&self.entry.log, &error))?;
        }
        self.is_on_its_own = true;
        Ok(self.entry.clone())
    }
}

impl Drop for Starting {
    fn drop(&mut self) {
        if !self.is_on_its_own {
            kill_tree(self.entry.pid, true);
            self.store.forget(&self.entry);
        }
    }
}

/// With which the process around a build on Windows asks for its slot.
#[cfg(windows)]
fn asking_file(log: &Path) -> PathBuf {
    log.with_extension("slot")
}

/// `error` with the end of the log, which goes with a refused build: only there is said what went
/// wrong in the process around it.
#[cfg(any(windows, test))]
fn with_end_of(log: &Path, error: &io::Error) -> io::Error {
    let mut said = OutputLog::default();
    said.push(&fs::read(log).unwrap_or_default());
    match said.tail(2_000).trim() {
        "" => io::Error::other(error.to_string()),
        end => io::Error::other(format!("{error}; its log ends with:\n{end}")),
    }
}

/// Up to `max_bytes` of a detached command's log from `offset`.
pub(crate) fn read_log(path: &Path, offset: u64, max_bytes: usize) -> io::Result<Chunk> {
    let mut file = File::open(path)?;
    let length = file.metadata()?.len();
    let from = offset.min(length);
    file.seek(SeekFrom::Start(from))?;
    let mut bytes = Vec::new();
    file.take(max_bytes as u64).read_to_end(&mut bytes)?;
    let has_more = from + (bytes.len() as u64) < length;
    let (text, used) = decode_whole(&bytes, has_more);
    Ok(Chunk {
        text,
        next: from + used as u64,
        skipped: 0,
    })
}

fn open_log(path: &Path) -> io::Result<File> {
    OpenOptions::new().create(true).append(true).open(path)
}

#[cfg(unix)]
fn spawn(
    mut command: tokio::process::Command,
    cwd: &Path,
    priority: Priority,
    log: &Path,
    slot: Option<&Slot>,
) -> io::Result<u32> {
    let log = open_log(log)?;
    let stdin = match slot {
        Some(slot) => slot.as_stdin()?,
        None => Stdio::null(),
    };
    command
        .current_dir(cwd)
        .stdin(stdin)
        .stdout(log.try_clone()?)
        .stderr(log)
        .process_group(0);
    let mut child = spawn_shell(&mut command, priority)?;
    let pid = child
        .id()
        .ok_or_else(|| io::Error::other("the command exited before it started"))?;
    // Reap it while we live; afterwards it belongs to launchd.
    tokio::spawn(async move {
        let _ = child.wait().await;
    });
    Ok(pid)
}

#[cfg(windows)]
#[allow(clippy::disallowed_methods)] // Must not join cm_platform's kill-on-close job: it outlives us.
fn spawn(
    mut command: tokio::process::Command,
    cwd: &Path,
    priority: Priority,
    log: &Path,
    slot: Option<&Slot>,
) -> io::Result<u32> {
    use std::os::windows::process::CommandExt;

    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;

    let class = match priority {
        Priority::Normal => 0,
        Priority::Low => BELOW_NORMAL_PRIORITY_CLASS,
    };
    if let Some(slot) = slot {
        hold_slot(&mut command, &slot.lock_path(), &asking_file(log));
    }
    let log = open_log(log)?;
    let mut command = command.into_std();
    command.current_dir(cwd).stdin(Stdio::null());
    let mut start = |flags: u32| -> io::Result<std::process::Child> {
        command
            .stdout(log.try_clone()?)
            .stderr(log.try_clone()?)
            .creation_flags(flags | class)
            .spawn()
    };
    let detached = CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB;
    let child = match start(detached) {
        Ok(child) => child,
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            tracing::warn!(
                "the job does not allow breakaway; the command ends with the connection"
            );
            start(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW)?
        }
        Err(error) => return Err(error),
    };
    Ok(child.id())
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// Lets the command go on alone, as a session does.
    fn left(starting: io::Result<Starting>) -> Detached {
        starting.unwrap().leave().unwrap()
    }

    /// A command that ended long ago, with its files.
    fn ended_before(state: &Path, number: u32) -> Detached {
        let entry = Detached {
            pid: 1_000_000 + number,
            command: format!("echo {number}"),
            log: state.join(format!("{number}.log")),
            started: 1,
            start_us: Some(1),
        };
        fs::write(&entry.log, "said\n").unwrap();
        fs::write(entry.exit_file(), "0\n").unwrap();
        entry
    }

    #[test]
    fn commands_started_by_several_sessions_at_once_are_all_listed() {
        let state = tempfile::tempdir().unwrap();
        let store = DetachedStore::new(state.path().to_owned());
        let numbers = AtomicU32::new(0);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    for _ in 0..MAX_ENTRIES / 8 {
                        let number = numbers.fetch_add(1, Ordering::Relaxed);
                        store.add(ended_before(state.path(), number)).unwrap();
                    }
                });
            }
        });
        let mut listed: Vec<u32> = store.list().iter().map(|entry| entry.pid).collect();
        listed.sort_unstable();
        let started: Vec<u32> = (0..numbers.into_inner()).map(|it| 1_000_000 + it).collect();
        assert_eq!(listed, started);
    }

    #[tokio::test]
    async fn forgets_the_oldest_that_ended_but_none_that_runs() {
        let state = tempfile::tempdir().unwrap();
        let store = DetachedStore::new(state.path().to_owned());
        let running = left(store.start("sleep 300", state.path(), &[], Priority::Normal, None));
        let count = u32::try_from(MAX_ENTRIES).unwrap();
        for number in 0..count {
            store.add(ended_before(state.path(), number)).unwrap();
        }
        let list = store.list();
        crate::shell::command::kill_tree(running.pid, true);
        assert_eq!(list.len(), MAX_ENTRIES);
        assert_eq!(list[0], running);
        assert_eq!(list[1].pid, 1_000_001);
        assert!(!state.path().join("0.log").exists());
        assert!(!state.path().join("0.exit").exists());
        assert!(list[1].log.exists());
    }

    #[test]
    fn a_number_used_again_means_the_newest_command() {
        let state = tempfile::tempdir().unwrap();
        let store = DetachedStore::new(state.path().to_owned());
        let older = ended_before(state.path(), 7);
        let newer = Detached {
            log: state.path().join("newer.log"),
            ..older.clone()
        };
        store.add(older).unwrap();
        store.add(newer.clone()).unwrap();
        assert_eq!(store.find(newer.pid), Some(newer));
    }

    #[test]
    fn a_refused_build_says_how_its_log_ends() {
        let state = tempfile::tempdir().unwrap();
        let log = state.path().join("1.log");
        let refused = || with_end_of(&log, &io::Error::other("not started")).to_string();
        assert_eq!(refused(), "not started");
        fs::write(&log, "\r\n").unwrap();
        assert_eq!(refused(), "not started");
        let long = format!("{}\r\nAccess is denied.\r\n", "x".repeat(5_000));
        fs::write(&log, long).unwrap();
        let said = refused();
        assert!(said.starts_with("not started; its log ends with:\nxxx"));
        assert!(said.ends_with("xxx\r\nAccess is denied."), "{said}");
        assert!(said.len() < 2_100, "{}", said.len());
    }

    #[tokio::test]
    async fn outlives_the_caller_and_can_be_found_and_read_later() {
        let state = tempfile::tempdir().unwrap();
        let store = DetachedStore::new(state.path().to_owned());
        let entry = left(store.start(
            "echo first; until [ -e go ]; do sleep 0.05; done; echo second",
            state.path(),
            &[],
            Priority::Normal,
            None,
        ));
        let again = DetachedStore::new(state.path().to_owned());
        assert_eq!(again.find(entry.pid), Some(entry.clone()));
        assert!(entry.is_running());
        assert_eq!(entry.exit_code(), None);
        std::fs::write(state.path().join("go"), "").unwrap();
        assert_eq!(ended(&entry).await, Some(0));
        let chunk = read_log(&entry.log, 0, 1024).unwrap();
        assert_eq!(chunk.text, "first\nsecond\n");
        let rest = read_log(&entry.log, chunk.next, 1024).unwrap();
        assert_eq!(rest.text, "");
        assert!(!entry.is_running());
    }

    /// Waits up to a minute, as long as a busy computer may take.
    async fn until(is_so: impl Fn() -> bool) {
        for _ in 0..3000 {
            if is_so() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("not in time");
    }

    async fn ended(entry: &Detached) -> Option<i32> {
        until(|| !entry.is_running()).await;
        entry.exit_code()
    }

    #[tokio::test]
    async fn records_the_exit_code_also_when_stopped() {
        let state = tempfile::tempdir().unwrap();
        let store = DetachedStore::new(state.path().to_owned());
        let failing = left(store.start("exit 7", state.path(), &[], Priority::Low, None));
        assert_eq!(ended(&failing).await, Some(7));
        let stopped = left(store.start(
            "echo up; sleep 300; echo late",
            state.path(),
            &[],
            Priority::Normal,
            None,
        ));
        let said = || read_log(&stopped.log, 0, 1024).unwrap().text;
        until(|| said() == "up\n").await;
        crate::shell::command::kill_tree(stopped.pid, false);
        assert_eq!(ended(&stopped).await, Some(128 + 15));
        let log = said();
        #[cfg(target_os = "linux")] // The shell the command runs in notes it there.
        let log = log.trim_end_matches("Terminated\n");
        assert_eq!(log, "up\n");
        assert_ne!(failing.log, stopped.log);
    }
}
