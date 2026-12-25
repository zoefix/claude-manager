//! What a member's job started, followed while any of it runs and noted in its record, as a
//! hand-in command's is: a daemon that starts again cannot tell the job's group from another's,
//! and what was noted is how it still finds, counts and stops what the job left running. Unlike a
//! hand-in command's, a service the job started for the person (`gpg-agent`, a `tmux` server) is
//! let go once launchd took it over: it is not the job's to count or stop.

use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use cm_platform::{ProcessTree, group_exists};

use super::HostJobs;
use super::alive::is_same;
use super::own::folders;
use super::record::{ProcessMark, RecordKind, record_path, records, rewrite};

/// How often it is looked at: often at first, when a command that puts something in the
/// background ends, then now and then.
const LOOK_FIRST: Duration = Duration::from_millis(100);
const FIRST_FOR: Duration = Duration::from_secs(10);
const LOOK: Duration = Duration::from_secs(1);
/// Most processes noted in one record.
const MAX_NOTED: usize = 256;

/// The shells of jobs this daemon started and has not reaped yet: until it does, a shell's
/// number, and its group's, cannot be another's, whatever its record says.
static UNREAPED: Mutex<Vec<cm_platform::ProcessMark>> = Mutex::new(Vec::new());

/// One job to follow.
pub(super) struct Following {
    pub(super) record: PathBuf,
    /// Its shell while this daemon is its parent: reaped as it ends.
    pub(super) child: Option<Child>,
    /// Its shell, which leads its group.
    pub(super) leader: Option<cm_platform::ProcessMark>,
    pub(super) noted: Vec<ProcessMark>,
    /// The group was looked at since it began: what is in it is the job's, also after its shell
    /// ended.
    pub(super) knows_group: bool,
}

/// Whether the shell `pid` that started at `start_us` is one of this daemon's jobs, ended or
/// not, that it has not reaped yet.
pub(super) fn is_unreaped(pid: u32, start_us: u64) -> bool {
    unreaped().contains(&cm_platform::ProcessMark { pid, start_us })
}

fn unreaped() -> MutexGuard<'static, Vec<cm_platform::ProcessMark>> {
    UNREAPED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Follows it on a thread of its own until nothing of it runs. A shell that is never reaped, as
/// when the thread cannot start, stays unreaped: its number stays its own.
pub(super) fn follow(following: Following) {
    if following.child.is_some()
        && let Some(leader) = following.leader
    {
        unreaped().push(leader);
    }
    let spawned = std::thread::Builder::new()
        .name("cm-job-follow".to_owned())
        .spawn(move || run(following));
    if let Err(error) = spawned {
        tracing::warn!(%error, "could not follow a member's job");
    }
}

impl HostJobs {
    /// After a restart: follows again what the jobs of the run before still run.
    pub(super) fn follow_own_left(&self) {
        let Some(own) = &self.own else {
            return;
        };
        for folder in folders(own) {
            for (name, record) in records(&folder.path) {
                if record.kind != RecordKind::Detached {
                    continue;
                }
                let leader = record
                    .start_us
                    .filter(|_| is_same(record.pid, record.start_us))
                    .map(|start_us| cm_platform::ProcessMark {
                        pid: record.pid,
                        start_us,
                    });
                let is_left = record.descendants.iter().any(|mark| {
                    cm_platform::ProcessMark {
                        pid: mark.pid,
                        start_us: mark.start_us,
                    }
                    .is_running()
                });
                if leader.is_some() || is_left {
                    follow(Following {
                        record: record_path(&folder.path, &name),
                        child: None,
                        leader,
                        noted: record.descendants,
                        knows_group: false,
                    });
                }
            }
        }
    }
}

fn run(mut following: Following) {
    let began = Instant::now();
    let leader = following.leader;
    let marks = following.noted.iter().map(|mark| cm_platform::ProcessMark {
        pid: mark.pid,
        start_us: mark.start_us,
    });
    let mut tree =
        ProcessTree::noted(leader, leader.into_iter().chain(marks)).letting_services_go();
    loop {
        // Until its shell is reaped, its group's number is the job's: what is in the group is
        // noted before the shell is reaped, so that the record always tells the group apart.
        let has_shell_ended = !leader.is_some_and(cm_platform::ProcessMark::is_running);
        // Once left empty, its group's number may be taken again: what is in it is no longer told.
        let is_group_gone =
            following.child.is_none() && leader.is_some_and(|leader| !group_exists(leader.pid));
        let lost_group = following.knows_group && is_group_gone;
        following.knows_group &= !is_group_gone;
        if following.knows_group {
            tree.follow_in_group();
        } else {
            tree.follow();
        }
        let seen: Vec<ProcessMark> = tree
            .marks()
            .iter()
            .filter(|mark| Some(**mark) != leader)
            .take(MAX_NOTED)
            .map(|mark| ProcessMark {
                pid: mark.pid,
                start_us: mark.start_us,
            })
            .collect();
        let is_over = following.child.is_none() && tree.marks().is_empty();
        if seen != following.noted || is_over || lost_group {
            note(&following.record, &seen, is_over || is_group_gone);
            following.noted = seen;
        }
        if is_over {
            return;
        }
        if has_shell_ended
            && following
                .child
                .as_mut()
                .is_some_and(|child| !matches!(child.try_wait(), Ok(None)))
        {
            following.child = None;
            if let Some(leader) = leader {
                unreaped().retain(|shell| *shell != leader);
            }
            // At once, as its group may be left empty now.
            continue;
        }
        let wait = if began.elapsed() < FIRST_FOR {
            LOOK_FIRST
        } else {
            LOOK
        };
        std::thread::sleep(wait);
    }
}

/// Notes what of the job runs, and once its group was left empty, that its number may be
/// another's. One forgotten meanwhile is not written again.
fn note(path: &Path, seen: &[ProcessMark], is_group_gone: bool) {
    let noted = rewrite(path, |record| {
        record.descendants = seen.to_vec();
        record.group_gone |= is_group_gone;
    });
    if let Err(error) = noted {
        tracing::warn!(%error, "could not note what a member's job started");
    }
}
