//! Processes as `/proc` shows them, under the names macOS has for the same facts, so that one code
//! reads both.

use std::fs;
use std::io;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

/// Exited but not yet reaped.
pub(crate) const ZOMBIE: u32 = 5;
const RUNNING: u32 = 2;
/// The unit `/proc` counts time in for programs (`USER_HZ`), whatever the kernel ticks at.
const TICKS_PER_SECOND: u64 = 100;

/// What macOS keeps in its `proc_bsdinfo`.
pub(crate) struct ProcessInfo {
    pub(crate) pbi_status: u32,
    pub(crate) pbi_ppid: u32,
    pub(crate) pbi_pgid: u32,
    pub(crate) pbi_uid: u32,
    pub(crate) pbi_ruid: u32,
    start_ticks: u64,
}

pub(crate) fn bsd_info(pid: libc::pid_t) -> io::Result<Option<ProcessInfo>> {
    let (Some(stat), Some(status)) = (stat(pid)?, status(pid)?) else {
        return Ok(None);
    };
    // A thread has a folder of its own there, though no process by that number exists.
    let is_process = status_field(&status, "Tgid").is_some_and(|id| id.parse() == Ok(pid));
    let mut users = status_field(&status, "Uid")
        .unwrap_or_default()
        .split_whitespace()
        .map_while(|id| id.parse().ok());
    let (Some(real), Some(effective)) = (users.next(), users.next()) else {
        return Err(io::Error::other("/proc does not say whose the process is"));
    };
    Ok(is_process.then_some(ProcessInfo {
        pbi_status: if stat.is_zombie { ZOMBIE } else { RUNNING },
        pbi_ppid: stat.parent,
        pbi_pgid: stat.group.unsigned_abs(),
        pbi_uid: effective,
        pbi_ruid: real,
        start_ticks: stat.start_ticks,
    }))
}

/// When a process started, in microseconds since the Unix epoch.
pub(crate) fn start_time_us(info: &ProcessInfo) -> u64 {
    boot_time_us().saturating_add(info.start_ticks * (1_000_000 / TICKS_PER_SECOND))
}

/// When this computer started, read once: setting its clock moves what the kernel says.
fn boot_time_us() -> u64 {
    static BOOT: OnceLock<u64> = OnceLock::new();
    *BOOT.get_or_init(|| {
        let stat = fs::read_to_string("/proc/stat").unwrap_or_default();
        let seconds = stat.lines().find_map(|line| line.strip_prefix("btime "));
        seconds
            .and_then(|seconds| seconds.trim().parse::<u64>().ok())
            .unwrap_or_default()
            .saturating_mul(1_000_000)
    })
}

/// The numbers of the children of `parent`, those not yet reaped included.
pub(crate) fn child_pids(parent: u32) -> io::Result<Vec<u32>> {
    pids_where(|stat| stat.parent == parent)
}

pub(crate) fn group_pids(group: u32) -> Vec<u32> {
    pids_where(|stat| stat.group.unsigned_abs() == group).unwrap_or_default()
}

/// Whether all that is left of a group ended and only waits to be collected, which `killpg` still
/// answers for. Not where `/proc` does not say.
pub(crate) fn has_only_ended(group: u32) -> bool {
    pids_where(|stat| stat.group.unsigned_abs() == group && !stat.is_zombie)
        .is_ok_and(|living| living.is_empty())
}

fn pids_where(is_wanted: impl Fn(&Stat) -> bool) -> io::Result<Vec<u32>> {
    let mut found = Vec::new();
    for pid in pids()? {
        if stat(pid)?.is_some_and(|stat| is_wanted(&stat)) {
            found.extend(u32::try_from(pid));
        }
    }
    Ok(found)
}

pub(crate) fn pids() -> io::Result<Vec<libc::pid_t>> {
    let names = fs::read_dir("/proc")?.map(|entry| Ok(entry?.file_name()));
    let names = names.collect::<io::Result<Vec<_>>>()?;
    Ok(names
        .iter()
        .filter_map(|name| name.to_str()?.parse().ok())
        .collect())
}

pub(crate) fn executable_path(pid: libc::pid_t) -> io::Result<Option<PathBuf>> {
    let Some(path) = still_there(fs::read_link(format!("/proc/{pid}/exe")))? else {
        return Ok(None);
    };
    // What the kernel adds once the file is replaced, as an update does.
    let kept = path
        .to_str()
        .and_then(|text| text.strip_suffix(" (deleted)"));
    Ok(Some(kept.map(PathBuf::from).unwrap_or(path)))
}

/// `/proc/<pid>/stat`, as far as it is needed here.
struct Stat {
    is_zombie: bool,
    parent: u32,
    group: libc::pid_t,
    cpu_ticks: u64,
    start_ticks: u64,
}

fn stat(pid: libc::pid_t) -> io::Result<Option<Stat>> {
    let Some(text) = still_there(text(pid, "stat"))? else {
        return Ok(None);
    };
    let stat = parse_stat(&text)
        .ok_or_else(|| io::Error::other("/proc describes the process in an unknown way"))?;
    Ok(Some(stat).filter(Stat::is_there))
}

impl Stat {
    /// Not once it is being reaped, which leaves it no group.
    fn is_there(&self) -> bool {
        self.group >= 0
    }
}

fn parse_stat(text: &str) -> Option<Stat> {
    // The program's name comes second, in parentheses, and may hold spaces and parentheses.
    let (_, fields) = text.rsplit_once(')')?;
    let fields: Vec<&str> = fields.split_whitespace().collect();
    let number = |at: usize| fields.get(at)?.parse::<u64>().ok();
    Some(Stat {
        is_zombie: matches!(*fields.first()?, "Z" | "X"),
        parent: number(1)?.try_into().ok()?,
        group: fields.get(2)?.parse().ok()?,
        cpu_ticks: number(11)?.saturating_add(number(12)?),
        start_ticks: number(19)?,
    })
}

/// The processor time a live process used so far, on all its threads.
pub(crate) fn cpu_time(pid: libc::pid_t) -> io::Result<Option<Duration>> {
    Ok(stat(pid)?
        .filter(|stat| !stat.is_zombie)
        .map(|stat| Duration::from_millis(stat.cpu_ticks * (1000 / TICKS_PER_SECOND))))
}

/// `/proc/<pid>/status`: one `Name:\tvalue` a line.
pub(crate) fn status(pid: libc::pid_t) -> io::Result<Option<String>> {
    still_there(text(pid, "status"))
}

pub(crate) fn status_field<'a>(status: &'a str, name: &str) -> Option<&'a str> {
    status.lines().find_map(|line| {
        let (found, value) = line.split_once(':')?;
        (found == name).then(|| value.trim())
    })
}

/// Both hold the program's name, which the kernel may cut in the middle of a character.
fn text(pid: libc::pid_t, name: &str) -> io::Result<String> {
    let bytes = fs::read(format!("/proc/{pid}/{name}"))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// `None` for a process that is gone, or went while it was read.
fn still_there<T>(read: io::Result<T>) -> io::Result<Option<T>> {
    match read {
        Ok(found) => Ok(Some(found)),
        Err(error) if matches!(error.raw_os_error(), Some(libc::ENOENT | libc::ESRCH)) => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_with_parentheses_does_not_shift_the_fields() {
        let line = "42 (a) b) R) S 7 9 9 0 -1 4194560 1 0 0 0 250 50 0 0 20 0 1 0 12345 1 1";
        let stat = parse_stat(line).unwrap();
        assert_eq!((stat.parent, stat.group), (7, 9));
        assert_eq!((stat.cpu_ticks, stat.start_ticks), (300, 12345));
        assert!(!stat.is_zombie && stat.is_there());
        assert!(parse_stat("42 (cut").is_none());
        assert!(parse_stat("42 (cut) S 7").is_none());
    }

    #[test]
    fn a_process_being_reaped_is_gone() {
        let line = "42 (a) Z 0 -1 -1 0 -1 4194572 0 0 0 0 0 0 0 0 20 0 0 0 12345 0 0";
        assert!(!parse_stat(line).unwrap().is_there());
    }

    #[test]
    fn a_thread_is_no_process() {
        let id = std::thread::spawn(|| nix::unistd::gettid().as_raw())
            .join()
            .unwrap();
        assert!(bsd_info(id).unwrap().is_none());
        let (sender, thread) = std::sync::mpsc::channel();
        let (stop, stopped) = std::sync::mpsc::channel::<()>();
        let living = std::thread::spawn(move || {
            sender.send(nix::unistd::gettid().as_raw()).unwrap();
            let _ = stopped.recv();
        });
        assert!(bsd_info(thread.recv().unwrap()).unwrap().is_none());
        drop(stop);
        living.join().unwrap();
        assert!(bsd_info(nix::unistd::getpid().as_raw()).unwrap().is_some());
    }
}
