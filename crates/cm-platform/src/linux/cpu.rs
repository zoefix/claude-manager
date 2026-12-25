//! The first line of `/proc/stat`: the time of every core together, by what it was spent on.

use std::io;

use super::CpuTimes;

pub(super) fn cpu_times() -> io::Result<CpuTimes> {
    let text = std::fs::read_to_string("/proc/stat")?;
    let ticks: Vec<u64> = text
        .lines()
        .find_map(|line| line.strip_prefix("cpu "))
        .unwrap_or_default()
        .split_whitespace()
        .map_while(|count| count.parse().ok())
        .collect();
    // What follows is guests' time, which user time holds already.
    let [user, nice, system, idle, waiting, irq, softirq, stolen, ..] = ticks[..] else {
        return Err(io::Error::other("/proc/stat does not hold the cores' time"));
    };
    let busy: u64 = [user, nice, system, irq, softirq, stolen].iter().sum();
    Ok(CpuTimes {
        busy,
        total: busy + idle + waiting,
    })
}
