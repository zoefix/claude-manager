//! What the Linux parts share. The app does not run on Linux: these let the workspace be built and
//! tested there (`docs/conventions.md`).

pub(crate) mod processes;
pub(crate) mod volumes;

use std::io;
use std::thread;
use std::time::Duration;

/// Starts a program again for a second while its file is busy: it was just written, and a child
/// another thread is starting holds what wrote it until it runs a program of its own.
pub(crate) fn start_once_written<T>(mut start: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for _ in 0..100 {
        match start() {
            Err(error) if error.kind() == io::ErrorKind::ExecutableFileBusy => {
                thread::sleep(Duration::from_millis(10));
            }
            started => return started,
        }
    }
    start()
}

/// What only a Mac or a Windows PC can do.
pub(crate) fn unsupported(what: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        format!("Claude Manager does not support {what} on Linux"),
    )
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::process::Command;

    use super::*;

    #[test]
    fn a_program_starts_once_nobody_writes_it_any_more() {
        let directory = tempfile::tempdir().unwrap();
        let program = directory.path().join("program");
        fs::copy("/bin/true", &program).unwrap();
        let writer = fs::File::options().append(true).open(&program).unwrap();
        let closing = thread::spawn(move || {
            thread::sleep(Duration::from_millis(50));
            drop(writer);
        });
        let mut child = crate::spawn_std_child(&mut Command::new(&program)).unwrap();
        assert!(child.wait().unwrap().success());
        closing.join().unwrap();
    }
}
