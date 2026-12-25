#![allow(unsafe_code)]

use std::mem::MaybeUninit;
use std::process::{Child, Command, Stdio};
use std::time::Instant;

use super::*;

#[cfg(target_os = "macos")]
#[test]
fn mach_time_converts_with_the_timebase() {
    // Apple Silicon: 24 MHz ticks.
    assert_eq!(mach_duration(24_000_000, (125, 3)), Duration::from_secs(1));
    assert_eq!(mach_duration(1_500, (1, 1)), Duration::from_nanos(1_500));
    assert_eq!(
        mach_duration(u64::MAX, (125, 3)),
        Duration::from_nanos(u64::MAX)
    );
}

/// Ends `child` and says how much processor time the kernel counted for it in all.
fn ended(mut child: Child) -> Duration {
    child.kill().unwrap();
    let pid = libc::pid_t::try_from(child.id()).unwrap();
    let mut usage = MaybeUninit::<libc::rusage>::zeroed();
    // SAFETY: our own child, not waited for yet; `usage` is valid for writes of one record.
    let reaped = unsafe { libc::wait4(pid, std::ptr::null_mut(), 0, usage.as_mut_ptr()) };
    assert_eq!(reaped, pid);
    // SAFETY: the record started zeroed and the call filled it in.
    let usage = unsafe { usage.assume_init() };
    [usage.ru_utime, usage.ru_stime]
        .into_iter()
        .map(|time| {
            Duration::from_secs(time.tv_sec.unsigned_abs())
                + Duration::from_micros(time.tv_usec.unsigned_abs().into())
        })
        .sum()
}

#[test]
fn a_busy_child_uses_about_the_time_it_ran() {
    let child = crate::spawn_std_child(
        Command::new("/usr/bin/yes")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null()),
    )
    .unwrap();
    let identity = ProcessIdentity::of(child.id()).unwrap().unwrap();
    let started = Instant::now();
    let (usage, asked) = loop {
        let asked = Instant::now();
        let usage = process_usage(&identity).unwrap().unwrap();
        if usage.cpu_time >= Duration::from_millis(100) {
            break (usage, asked);
        }
        assert!(started.elapsed() < Duration::from_secs(60), "{usage:?}");
        std::thread::sleep(Duration::from_millis(10));
    };
    let total = ended(child);
    // However little a loaded Mac lets it run: since the reading it used no more than the
    // time that passed, but for what the kernel had not counted yet.
    let since = asked.elapsed() + Duration::from_millis(50);
    let rounding = Duration::from_micros(2);
    assert!(
        usage.cpu_time <= total + rounding && total <= usage.cpu_time + since,
        "{:?} read, {total:?} in all, {since:?} later",
        usage.cpu_time
    );
    assert!(usage.memory > 0);
    assert_eq!(process_usage(&identity).unwrap(), None);
}

#[test]
fn a_process_that_is_not_the_recorded_one_has_no_reading() {
    let me = ProcessIdentity::of(std::process::id()).unwrap().unwrap();
    assert!(process_usage(&me).unwrap().unwrap().memory > 0);
    let impostor = ProcessIdentity {
        start_time_us: me.start_time_us - 1,
        ..me.clone()
    };
    assert_eq!(process_usage(&impostor).unwrap(), None);
    let nobody = ProcessIdentity { pid: 0, ..me };
    assert_eq!(process_usage(&nobody).unwrap(), None);
}
