//! How busy this computer's processors are as a whole, for the lineup's "this computer"
//! reading (`host.usage`): `host_statistics(HOST_CPU_LOAD_INFO)` on a Mac, `GetSystemTimes` on
//! Windows, `/proc/stat` on Linux. One system call per reading, so it can be asked every few
//! seconds.

use std::io;

/// Processor time every core spent since the computer started, in the platform's own ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuTimes {
    /// Time spent running anything (user, system, nice).
    pub busy: u64,
    /// Busy and idle together.
    pub total: u64,
}

impl CpuTimes {
    /// Share of all processors that were busy between `earlier` and `self`, 0–100; `None` when
    /// no time passed between them, or the counters went back.
    pub fn percent_since(&self, earlier: &Self) -> Option<f64> {
        let total = self.total.checked_sub(earlier.total)?;
        let busy = self.busy.checked_sub(earlier.busy)?;
        if total == 0 {
            return None;
        }
        // Tick counts stay far below 2^52, where f64 stays exact.
        #[allow(clippy::cast_precision_loss)]
        let share = busy as f64 / total as f64;
        Some((share * 100.0).clamp(0.0, 100.0))
    }
}

/// The processors' times now.
pub fn cpu_times() -> io::Result<CpuTimes> {
    system::cpu_times()
}

#[cfg(windows)]
#[path = "windows/cpu.rs"]
mod system;

#[cfg(target_os = "linux")]
#[path = "linux/cpu.rs"]
mod system;

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod system {
    use std::io;
    use std::sync::{Mutex, OnceLock, PoisonError};

    use super::CpuTimes;

    unsafe extern "C" {
        fn mach_host_self() -> libc::mach_port_t;
    }

    /// The kernel's counters are 32-bit sums over every core, which wrap within weeks on a
    /// Mac with many cores; each reading extends them from the previous one.
    static COUNTERS: Mutex<Option<Widened>> = Mutex::new(None);

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) struct Widened {
        raw: [u32; 4],
        wide: [u64; 4],
    }

    pub(super) fn cpu_times() -> io::Result<CpuTimes> {
        let mut counters = COUNTERS.lock().unwrap_or_else(PoisonError::into_inner);
        // Read under the lock: a reading older than the last one kept would look wrapped.
        let raw = load()?;
        let wide = widen(&mut counters, raw);
        let busy = wide[state(libc::CPU_STATE_USER)]
            .saturating_add(wide[state(libc::CPU_STATE_SYSTEM)])
            .saturating_add(wide[state(libc::CPU_STATE_NICE)]);
        Ok(CpuTimes {
            busy,
            total: busy.saturating_add(wide[state(libc::CPU_STATE_IDLE)]),
        })
    }

    fn state(index: libc::c_int) -> usize {
        usize::try_from(index).expect("the CPU_STATE_* constants are small and non-negative")
    }

    fn host() -> libc::mach_port_t {
        static HOST: OnceLock<libc::mach_port_t> = OnceLock::new();
        // SAFETY: no arguments; it returns a send right to the host port, kept for the
        // process's life rather than taken and released on every reading.
        *HOST.get_or_init(|| unsafe { mach_host_self() })
    }

    fn load() -> io::Result<[u32; 4]> {
        let mut info = libc::host_cpu_load_info { cpu_ticks: [0; 4] };
        let mut count: libc::mach_msg_type_number_t = libc::HOST_CPU_LOAD_INFO_COUNT;
        // SAFETY: `info` is a writable `host_cpu_load_info`, which is `count` integers long as
        // HOST_CPU_LOAD_INFO expects.
        let result = unsafe {
            libc::host_statistics(
                host(),
                libc::HOST_CPU_LOAD_INFO,
                (&raw mut info).cast(),
                &raw mut count,
            )
        };
        if result != libc::KERN_SUCCESS {
            return Err(io::Error::other(format!(
                "host_statistics failed with {result}"
            )));
        }
        Ok(info.cpu_ticks)
    }

    /// `raw` as ever-growing counters, given the previous reading in `kept`.
    pub(super) fn widen(kept: &mut Option<Widened>, raw: [u32; 4]) -> [u64; 4] {
        let next = match *kept {
            Some(previous) => {
                let mut wide = previous.wide;
                for (index, value) in wide.iter_mut().enumerate() {
                    let step = raw[index].wrapping_sub(previous.raw[index]);
                    *value = value.saturating_add(u64::from(step));
                }
                Widened { raw, wide }
            }
            None => Widened {
                raw,
                wide: raw.map(u64::from),
            },
        };
        *kept = Some(next);
        next.wide
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn readings_only_grow() {
        let first = cpu_times().unwrap();
        let second = cpu_times().unwrap();
        assert!(first.total > 0, "the computer has run for a while");
        assert!(first.busy <= first.total);
        assert!(second.busy >= first.busy, "{first:?} then {second:?}");
        assert!(second.total >= first.total, "{first:?} then {second:?}");
    }

    /// A Mac's counters can stand still for most of a second, so this spins until they move.
    #[test]
    fn a_busy_moment_reads_as_some_share() {
        let first = cpu_times().unwrap();
        let started = Instant::now();
        let mut spins = 0_u64;
        let share = loop {
            spins = std::hint::black_box(spins.wrapping_add(1));
            if !spins.is_multiple_of(4096) {
                continue;
            }
            let second = cpu_times().unwrap();
            if second.busy > first.busy && started.elapsed() > Duration::from_millis(300) {
                break second.percent_since(&first).expect("time passed");
            }
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "{first:?} never moved"
            );
        };
        assert!(share > 0.0 && share <= 100.0, "{share}");
    }

    #[test]
    fn shares_need_time_and_growing_counters() {
        let earlier = CpuTimes {
            busy: 100,
            total: 400,
        };
        assert_eq!(earlier.percent_since(&earlier), None, "no time passed");
        let later = CpuTimes {
            busy: 150,
            total: 500,
        };
        assert_eq!(later.percent_since(&earlier), Some(50.0));
        assert_eq!(earlier.percent_since(&later), None, "counters went back");
        let busy_back = CpuTimes {
            busy: 90,
            total: 500,
        };
        assert_eq!(busy_back.percent_since(&earlier), None);
        let idle_only = CpuTimes {
            busy: 100,
            total: 900,
        };
        assert_eq!(idle_only.percent_since(&earlier), Some(0.0));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn wrapped_kernel_counters_keep_growing() {
        let mut kept = None;
        assert_eq!(
            system::widen(&mut kept, [10, 20, u32::MAX - 5, 0]),
            [10, 20, u64::from(u32::MAX - 5), 0]
        );
        let wide = system::widen(&mut kept, [15, 20, 4, 1]);
        assert_eq!(wide, [15, 20, u64::from(u32::MAX - 5) + 10, 1]);
        assert_eq!(
            system::widen(&mut kept, [15, 20, 4, 1]),
            wide,
            "no time passed"
        );
    }
}
