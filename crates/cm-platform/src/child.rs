//! Starting child processes that receive no descriptor beyond their standard streams.
//!
//! On macOS a new socket, pipe, accepted connection or descriptor received over a socket
//! (`SCM_RIGHTS`) is inheritable until close-on-exec is set a moment later: there is no
//! `SOCK_CLOEXEC`, `pipe2` or `MSG_CMSG_CLOEXEC`. Rust's `Command` does not set
//! `POSIX_SPAWN_CLOEXEC_DEFAULT`, so a child started by any thread in that moment would
//! inherit the descriptor: another account's network link, a proxy connection, an SSH
//! channel. Every child of a process that holds such descriptors therefore starts through
//! [`spawn_child`] or [`spawn_std_child`]. Just before the program runs, in the child, they
//! list the open descriptors (`proc_pidinfo`, into a buffer allocated before the fork) and
//! mark every one from 3 up close-on-exec; after `fork` no other thread exists that could
//! open one, so nothing undeclared reaches the program. The standard streams the `Command`
//! set up are already in place by then. Rust's `Command` uses `fork` and `exec` instead of
//! `posix_spawn` once such a hook is set.
//!
//! Programs that need more descriptors use `posix_spawn` with `POSIX_SPAWN_CLOEXEC_DEFAULT`
//! and an explicit descriptor map instead (the detached daemon).
#![allow(unsafe_code)]

use std::io;
#[cfg(target_os = "macos")]
use std::mem::size_of;

#[cfg(target_os = "linux")]
#[path = "linux/inventory.rs"]
mod inventory;
#[cfg(target_os = "linux")]
use inventory::Inventory;

/// The first descriptor after stdin, stdout and stderr.
const FIRST_UNDECLARED: libc::c_int = 3;
/// Room in the descriptor list for descriptors other threads open before the fork.
#[cfg(target_os = "macos")]
const HEADROOM: usize = 512;

/// Starts `command` with only its standard streams; see the module documentation.
#[allow(clippy::disallowed_methods)] // The one place tokio children start.
pub fn spawn_child(command: &mut tokio::process::Command) -> io::Result<tokio::process::Child> {
    let mut inventory = Inventory::new();
    // SAFETY: the hook runs in the child between fork and exec; `Inventory::seal` only makes
    // system calls (getpid, proc_pidinfo, fcntl) into memory allocated before the fork.
    unsafe {
        command.pre_exec(move || {
            inventory.seal();
            Ok(())
        });
    }
    #[cfg(target_os = "linux")]
    return crate::linux::start_once_written(|| command.spawn());
    #[cfg(not(target_os = "linux"))]
    command.spawn()
}

/// [`spawn_child`]; letting a program break away from its job only means something on
/// Windows.
pub fn spawn_child_allowing_breakaway(
    command: &mut tokio::process::Command,
) -> io::Result<tokio::process::Child> {
    spawn_child(command)
}

/// [`spawn_child`] for a blocking `std::process::Command`.
pub fn spawn_std_child(command: &mut std::process::Command) -> io::Result<std::process::Child> {
    spawn_std_with(command, Inventory::new())
}

/// [`spawn_std_child`] for another program of the app's own, which ends by itself when its
/// standard input does. What it opens in turn, such as a browser, outlives it; only Windows has
/// to be told so.
pub fn spawn_own_program(command: &mut std::process::Command) -> io::Result<std::process::Child> {
    use std::os::unix::process::CommandExt;
    spawn_std_child(command.process_group(0))
}

/// Runs `command` to completion through [`spawn_std_child`], collecting its output like
/// `Command::output`. Blocking.
pub fn std_child_output(command: &mut std::process::Command) -> io::Result<std::process::Output> {
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    spawn_std_child(command)?.wait_with_output()
}

#[allow(clippy::disallowed_methods)] // The one place std children start.
fn spawn_std_with(
    command: &mut std::process::Command,
    mut inventory: Inventory,
) -> io::Result<std::process::Child> {
    use std::os::unix::process::CommandExt;

    // SAFETY: as in `spawn_child`.
    unsafe {
        command.pre_exec(move || {
            inventory.seal();
            Ok(())
        });
    }
    #[cfg(target_os = "linux")]
    return crate::linux::start_once_written(|| command.spawn());
    #[cfg(not(target_os = "linux"))]
    command.spawn()
}

/// Where the child lists its open descriptors. Allocated before the fork, since the child
/// may not allocate; when the list could be incomplete, every possible slot is checked.
#[cfg(target_os = "macos")]
struct Inventory {
    entries: Vec<libc::proc_fdinfo>,
    /// One past the highest descriptor this process can have (the kernel caps the soft limit
    /// at `kern.maxfilesperproc`).
    limit: libc::c_int,
}

#[cfg(target_os = "macos")]
impl Inventory {
    fn new() -> Self {
        let mut inventory = Self::without_list();
        // SAFETY: a null buffer of size 0 only asks for the size the list needs right now.
        let needed = unsafe {
            libc::proc_pidinfo(
                libc::getpid(),
                libc::PROC_PIDLISTFDS,
                0,
                std::ptr::null_mut(),
                0,
            )
        };
        if let Ok(needed) = usize::try_from(needed) {
            let empty = libc::proc_fdinfo {
                proc_fd: 0,
                proc_fdtype: 0,
            };
            inventory.entries = vec![empty; needed / size_of::<libc::proc_fdinfo>() + HEADROOM];
        }
        inventory
    }

    /// Checks every slot up to the limit; slow when the limit is high.
    fn without_list() -> Self {
        Self {
            entries: Vec::new(),
            // SAFETY: getdtablesize takes no arguments and only reads process limits.
            limit: unsafe { libc::getdtablesize() },
        }
    }

    /// Marks every descriptor from 3 up close-on-exec. Runs in the child after `fork`: only
    /// system calls, no allocation, no locks.
    fn seal(&mut self) {
        let size = self.entries.len() * size_of::<libc::proc_fdinfo>();
        let written = match libc::c_int::try_from(size) {
            // SAFETY: the buffer is valid for `size` bytes and outlives the call.
            Ok(size) if size > 0 => unsafe {
                libc::proc_pidinfo(
                    libc::getpid(),
                    libc::PROC_PIDLISTFDS,
                    0,
                    self.entries.as_mut_ptr().cast(),
                    size,
                )
            },
            _ => 0,
        };
        match usize::try_from(written) {
            // A full buffer may have left some out.
            Ok(written) if written > 0 && written < size => {
                let count = written / size_of::<libc::proc_fdinfo>();
                for entry in &self.entries[..count] {
                    if entry.proc_fd >= FIRST_UNDECLARED {
                        mark_close_on_exec(entry.proc_fd);
                    }
                }
            }
            _ => (FIRST_UNDECLARED..self.limit).for_each(mark_close_on_exec),
        }
    }
}

fn mark_close_on_exec(fd: libc::c_int) {
    // SAFETY: fcntl accepts any integer; a free slot fails with EBADF.
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
    if flags >= 0 && flags & libc::FD_CLOEXEC == 0 {
        // SAFETY: `fd` is open in this process; only its descriptor flags change.
        unsafe { libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC) };
    }
}

#[cfg(test)]
mod tests {
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
    use std::process::{Command, Stdio};
    use std::sync::{Arc, Barrier};

    use nix::sys::socket::{
        AddressFamily, ControlMessage, ControlMessageOwned, MsgFlags, SockFlag, SockType, recvmsg,
        sendmsg, socketpair,
    };

    use super::*;

    /// A copy of `fd` at or above `floor` that a child would inherit: no close-on-exec, which
    /// is how every received or new descriptor starts out on macOS.
    fn inheritable_copy(fd: &impl AsRawFd, floor: RawFd) -> OwnedFd {
        // SAFETY: F_DUPFD takes an integer argument and returns a new descriptor or -1.
        let copy = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_DUPFD, floor) };
        assert!(copy >= floor, "{}", io::Error::last_os_error());
        // SAFETY: fcntl just created this descriptor and nothing else owns it.
        unsafe { OwnedFd::from_raw_fd(copy) }
    }

    /// A shell that says whether descriptor `fd` is open in it.
    fn probe(fd: RawFd) -> Command {
        let mut command = Command::new("/bin/sh");
        command
            .arg("-c")
            .arg(format!(
                "if [ -e /dev/fd/{fd} ]; then echo inherited; else echo closed; fi"
            ))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    fn answer(child: std::process::Child) -> String {
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "probe exited with {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    #[test]
    fn an_inheritable_descriptor_stays_out_of_the_child() {
        let (_reader, writer) = std::io::pipe().unwrap();
        let leaky = inheritable_copy(&writer, 300);
        let fd = leaky.as_raw_fd();

        // Without the guard the child gets it, so the probe can tell.
        #[allow(clippy::disallowed_methods)]
        let unguarded = probe(fd).spawn().unwrap();
        assert_eq!(answer(unguarded), "inherited");

        let guarded = spawn_std_child(&mut probe(fd)).unwrap();
        assert_eq!(answer(guarded), "closed");
    }

    /// Descriptors received over a socket stay inheritable until close-on-exec is set; children
    /// started meanwhile by other threads must not get them.
    #[test]
    fn children_started_while_a_descriptor_arrives_never_get_it() {
        let (sender, receiver) = socketpair(
            AddressFamily::Unix,
            SockType::Stream,
            None,
            SockFlag::empty(),
        )
        .unwrap();
        let (_reader, writer) = std::io::pipe().unwrap();
        sendmsg::<()>(
            sender.as_raw_fd(),
            &[io::IoSlice::new(b"x")],
            &[ControlMessage::ScmRights(&[writer.as_raw_fd()])],
            MsgFlags::empty(),
            None,
        )
        .unwrap();
        let mut buffer = [0u8; 1];
        let mut iov = [io::IoSliceMut::new(&mut buffer)];
        let mut space = nix::cmsg_space!([RawFd; 1]);
        let message = recvmsg::<()>(
            receiver.as_raw_fd(),
            &mut iov,
            Some(&mut space),
            MsgFlags::empty(),
        )
        .unwrap();
        let received: Vec<OwnedFd> = message
            .cmsgs()
            .unwrap()
            .flat_map(|control| match control {
                ControlMessageOwned::ScmRights(fds) => fds,
                _ => Vec::new(),
            })
            // SAFETY: the kernel installed these descriptors for this message only.
            .map(|fd| unsafe { OwnedFd::from_raw_fd(fd) })
            .collect();
        assert_eq!(received.len(), 1);
        // Still without close-on-exec, exactly as between recvmsg and fcntl.
        let fd = received[0].as_raw_fd();
        // SAFETY: F_GETFD on a descriptor we own.
        assert_eq!(
            unsafe { libc::fcntl(fd, libc::F_GETFD) } & libc::FD_CLOEXEC,
            0
        );

        let start = Arc::new(Barrier::new(4));
        let spawners: Vec<_> = (0..4)
            .map(|_| {
                let start = Arc::clone(&start);
                std::thread::spawn(move || {
                    start.wait();
                    (0..5)
                        .map(|_| answer(spawn_std_child(&mut probe(fd)).unwrap()))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        for spawner in spawners {
            for answer in spawner.join().unwrap() {
                assert_eq!(answer, "closed");
            }
        }
        drop(received);
    }

    #[test]
    fn checking_every_slot_also_keeps_descriptors_out() {
        let (_reader, writer) = std::io::pipe().unwrap();
        let leaky = inheritable_copy(&writer, 320);
        let child = spawn_std_with(&mut probe(leaky.as_raw_fd()), Inventory::without_list());
        assert_eq!(answer(child.unwrap()), "closed");
    }

    #[tokio::test]
    async fn tokio_children_keep_their_standard_streams_only() {
        let (_reader, writer) = std::io::pipe().unwrap();
        let leaky = inheritable_copy(&writer, 310);
        let fd = leaky.as_raw_fd();
        let mut command = tokio::process::Command::new("/bin/sh");
        command
            .arg("-c")
            .arg(format!(
                "read line; echo \"$line\"; [ -e /dev/fd/{fd} ] && echo inherited; exit 0"
            ))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true);
        let mut child = spawn_child(&mut command).unwrap();
        let mut stdin = child.stdin.take().unwrap();
        tokio::io::AsyncWriteExt::write_all(&mut stdin, b"hello\n")
            .await
            .unwrap();
        drop(stdin);
        let output = child.wait_with_output().await.unwrap();
        assert!(output.status.success());
        assert_eq!(String::from_utf8(output.stdout).unwrap(), "hello\n");
    }

    #[test]
    fn output_collects_both_streams() {
        let output =
            std_child_output(Command::new("/bin/sh").args(["-c", "echo out; echo err >&2"]))
                .unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, b"out\n");
        assert_eq!(output.stderr, b"err\n");
    }
}
